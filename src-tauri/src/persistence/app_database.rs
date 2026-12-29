use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, ErrorCode, OptionalExtension, params};

use crate::browser::browser_history::{
    BrowserHistoryEntry, MAX_BROWSER_HISTORY_ENTRIES, history_address, history_title,
    valid_history_profile_key,
};
use crate::browser::browser_registry::{
    BrowserInstanceRow, BrowserTabRow, owner_columns, owner_from_columns, persisted_address,
};
use crate::workspace::workspace_models::{Folder, Repo, WorktreeMeta};

use super::schema_migrations::{self, MigrationError};

#[derive(Debug, thiserror::Error)]
pub enum DatabaseError {
    #[error("could not prepare the app data directory {path}: {source}")]
    DataDirectory {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("app database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    Migration(#[from] MigrationError),
    #[error("invalid stored data: {0}")]
    InvalidData(String),
}

/// A chat conversation as the screen saves it; `items` is its transcript, as the screen wrote it.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatRecord {
    pub id: String,
    pub worktree: String,
    pub agent: String,
    pub title: String,
    pub started_at: u32,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub items: String,
}

/// App state in a single SQLite file. One connection behind a mutex is enough
/// while all writers live in this process; revisit when the PTY daemon (a second
/// process) starts writing, which WAL mode already tolerates.
pub struct AppDatabase {
    connection: Mutex<Connection>,
}

impl AppDatabase {
    pub fn open(path: &Path) -> Result<Self, DatabaseError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|source| DatabaseError::DataDirectory {
                path: parent.to_owned(),
                source,
            })?;
        }

        let connection = match open_and_migrate(path) {
            Err(DatabaseError::Sqlite(error)) if is_not_a_database(&error) => {
                // Keep the unreadable file for recovery instead of overwriting it.
                set_aside(path)?;
                open_and_migrate(path)?
            }
            other => other?,
        };
        Ok(Self {
            connection: Mutex::new(connection),
        })
    }

    pub fn list_repos(&self) -> Result<Vec<Repo>, DatabaseError> {
        let connection = self.lock();
        let mut statement = connection
            .prepare("SELECT id, name, path, folder_id FROM repos ORDER BY created_at, rowid")?;
        let repos = statement
            .query_map([], repo_from_row)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(repos)
    }

    pub fn find_repo(&self, repo_id: &str) -> Result<Option<Repo>, DatabaseError> {
        Ok(self
            .lock()
            .query_row(
                "SELECT id, name, path, folder_id FROM repos WHERE id = ?1",
                [repo_id],
                repo_from_row,
            )
            .optional()?)
    }

    /// Registers `candidate`, or returns the repo already registered for that
    /// path. Done in SQL so two concurrent adds cannot create duplicates.
    pub fn get_or_insert_repo(&self, candidate: &Repo) -> Result<Repo, DatabaseError> {
        let mut connection = self.lock();
        let transaction = connection.transaction()?;
        transaction.execute(
            "INSERT INTO repos (id, name, path, folder_id, created_at) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(path) DO NOTHING",
            params![
                candidate.id,
                candidate.name,
                candidate.path,
                candidate.folder_id,
                now_seconds()
            ],
        )?;
        let repo = transaction.query_row(
            "SELECT id, name, path, folder_id FROM repos WHERE path = ?1",
            [&candidate.path],
            repo_from_row,
        )?;
        transaction.commit()?;
        Ok(repo)
    }

    pub fn list_folders(&self) -> Result<Vec<Folder>, DatabaseError> {
        let connection = self.lock();
        let mut statement = connection.prepare(
            "SELECT id, name, parent_id, collapsed, source_path FROM folders ORDER BY created_at, rowid",
        )?;
        let folders = statement
            .query_map([], folder_from_row)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(folders)
    }

    pub fn find_folder(&self, folder_id: &str) -> Result<Option<Folder>, DatabaseError> {
        Ok(self
            .lock()
            .query_row(
                "SELECT id, name, parent_id, collapsed, source_path FROM folders WHERE id = ?1",
                [folder_id],
                folder_from_row,
            )
            .optional()?)
    }

    pub fn insert_folder(&self, folder: &Folder) -> Result<(), DatabaseError> {
        self.lock().execute(
            "INSERT INTO folders (id, name, parent_id, collapsed, source_path, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                folder.id,
                folder.name,
                folder.parent_id,
                i64::from(folder.collapsed),
                folder.source_path,
                now_seconds()
            ],
        )?;
        Ok(())
    }

    /// Returns whether a folder was found and renamed.
    pub fn rename_folder(&self, folder_id: &str, name: &str) -> Result<bool, DatabaseError> {
        let changed = self.lock().execute(
            "UPDATE folders SET name = ?2 WHERE id = ?1",
            params![folder_id, name],
        )?;
        Ok(changed > 0)
    }

    pub fn move_folder(
        &self,
        folder_id: &str,
        parent_id: Option<&str>,
    ) -> Result<bool, DatabaseError> {
        let changed = self.lock().execute(
            "UPDATE folders SET parent_id = ?2 WHERE id = ?1",
            params![folder_id, parent_id],
        )?;
        Ok(changed > 0)
    }

    pub fn set_folder_collapsed(
        &self,
        folder_id: &str,
        collapsed: bool,
    ) -> Result<bool, DatabaseError> {
        let changed = self.lock().execute(
            "UPDATE folders SET collapsed = ?2 WHERE id = ?1",
            params![folder_id, i64::from(collapsed)],
        )?;
        Ok(changed > 0)
    }

    /// Deletes a folder and moves what was inside it one level up, so nothing
    /// is lost. Returns whether the folder existed. All in one transaction.
    pub fn delete_folder(&self, folder_id: &str) -> Result<bool, DatabaseError> {
        let mut connection = self.lock();
        let transaction = connection.transaction()?;
        let parent: Option<Option<String>> = transaction
            .query_row(
                "SELECT parent_id FROM folders WHERE id = ?1",
                [folder_id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(parent) = parent else {
            return Ok(false);
        };
        transaction.execute(
            "UPDATE folders SET parent_id = ?2 WHERE parent_id = ?1",
            params![folder_id, parent],
        )?;
        transaction.execute(
            "UPDATE repos SET folder_id = ?2 WHERE folder_id = ?1",
            params![folder_id, parent],
        )?;
        transaction.execute(
            "DELETE FROM linked_exclusions WHERE root_id = ?1",
            [folder_id],
        )?;
        transaction.execute("DELETE FROM folders WHERE id = ?1", [folder_id])?;
        transaction.commit()?;
        Ok(true)
    }

    /// Makes a linked folder ordinary: the folders and repos its disk held are stored as they were
    /// found, and the folder stops reading the disk. Returns whether the folder was a linked one.
    pub fn unlink_folder(
        &self,
        folder_id: &str,
        found_folders: &[Folder],
        found_repos: &[Repo],
    ) -> Result<bool, DatabaseError> {
        let mut connection = self.lock();
        let transaction = connection.transaction()?;
        let created_at = now_seconds();
        let unlinked = transaction.execute(
            "UPDATE folders SET source_path = NULL WHERE id = ?1 AND source_path IS NOT NULL",
            [folder_id],
        )?;
        if unlinked == 0 {
            return Ok(false);
        }
        for folder in found_folders {
            transaction.execute(
                "INSERT INTO folders (id, name, parent_id, collapsed, source_path, created_at)
                 VALUES (?1, ?2, ?3, 0, NULL, ?4)",
                params![folder.id, folder.name, folder.parent_id, created_at],
            )?;
        }
        for repo in found_repos {
            // A path registered in the meantime keeps its row.
            transaction.execute(
                "INSERT INTO repos (id, name, path, folder_id, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(path) DO NOTHING",
                params![repo.id, repo.name, repo.path, repo.folder_id, created_at],
            )?;
        }
        transaction.execute(
            "DELETE FROM linked_exclusions WHERE root_id = ?1",
            [folder_id],
        )?;
        transaction.commit()?;
        Ok(true)
    }

    /// Paths the user removed from a linked folder, which its scans must skip.
    pub fn linked_exclusions(&self, root_id: &str) -> Result<HashSet<String>, DatabaseError> {
        let connection = self.lock();
        let mut statement =
            connection.prepare("SELECT path FROM linked_exclusions WHERE root_id = ?1")?;
        let paths = statement
            .query_map([root_id], |row| row.get::<_, String>(0))?
            .collect::<Result<HashSet<_>, _>>()?;
        Ok(paths)
    }

    /// Returns whether a repo was found and moved.
    pub fn move_repo(&self, repo_id: &str, folder_id: Option<&str>) -> Result<bool, DatabaseError> {
        let changed = self.lock().execute(
            "UPDATE repos SET folder_id = ?2 WHERE id = ?1",
            params![repo_id, folder_id],
        )?;
        Ok(changed > 0)
    }

    /// A manually moved discovery keeps its original ID. The old source may
    /// not rediscover it, even if the user removes the explicit entry later.
    pub fn place_linked_repo(
        &self,
        repo: &Repo,
        root_id: &str,
        folder_id: Option<&str>,
    ) -> Result<(), DatabaseError> {
        let mut connection = self.lock();
        let transaction = connection.transaction()?;
        transaction.execute(
            "INSERT INTO repos (id, name, path, folder_id, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![repo.id, repo.name, repo.path, folder_id, now_seconds()],
        )?;
        transaction.execute(
            "INSERT OR IGNORE INTO linked_exclusions (root_id, path) VALUES (?1, ?2)",
            params![root_id, repo.path],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// Returns whether a repo was removed. Its worktree metadata is forgotten by the caller, which
    /// knows the worktree paths.
    pub fn delete_repo(&self, repo_id: &str) -> Result<bool, DatabaseError> {
        let changed = self
            .lock()
            .execute("DELETE FROM repos WHERE id = ?1", [repo_id])?;
        Ok(changed > 0)
    }

    /// Keeps a repo that a linked folder found out of that folder's later scans.
    pub fn exclude_linked_repo(&self, root_id: &str, path: &str) -> Result<(), DatabaseError> {
        self.lock().execute(
            "INSERT OR IGNORE INTO linked_exclusions (root_id, path) VALUES (?1, ?2)",
            params![root_id, path],
        )?;
        Ok(())
    }

    /// Metadata of every worktree the app remembers, by worktree path.
    pub fn worktree_meta(&self) -> Result<BTreeMap<String, WorktreeMeta>, DatabaseError> {
        let connection = self.lock();
        let mut statement = connection.prepare("SELECT path, base_ref FROM worktree_meta")?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                WorktreeMeta {
                    base_ref: row.get(1)?,
                },
            ))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn set_worktree_meta(&self, path: &str, meta: &WorktreeMeta) -> Result<(), DatabaseError> {
        self.lock().execute(
            "INSERT INTO worktree_meta (path, base_ref, created_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(path) DO UPDATE SET base_ref = excluded.base_ref",
            params![path, meta.base_ref, now_seconds()],
        )?;
        Ok(())
    }

    pub fn delete_worktree_meta(&self, path: &str) -> Result<(), DatabaseError> {
        self.lock()
            .execute("DELETE FROM worktree_meta WHERE path = ?1", [path])?;
        Ok(())
    }

    pub fn list_chats(&self) -> Result<Vec<ChatRecord>, DatabaseError> {
        let connection = self.lock();
        let mut statement = connection.prepare(
            "SELECT id, worktree, agent, title, started_at, model, effort, items
             FROM chats ORDER BY started_at, rowid",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(ChatRecord {
                id: row.get(0)?,
                worktree: row.get(1)?,
                agent: row.get(2)?,
                title: row.get(3)?,
                started_at: row.get(4)?,
                model: row.get(5)?,
                effort: row.get(6)?,
                items: row.get(7)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Keeps the agent's id already stored when this save does not bring one.
    pub fn save_chat(
        &self,
        chat: &ChatRecord,
        agent_session: Option<&str>,
    ) -> Result<(), DatabaseError> {
        self.lock().execute(
            "INSERT INTO chats (id, worktree, agent, title, started_at, model, effort, items, agent_session)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET model = excluded.model, effort = excluded.effort,
                 items = excluded.items,
                 agent_session = COALESCE(excluded.agent_session, agent_session)",
            params![
                chat.id,
                chat.worktree,
                chat.agent,
                chat.title,
                chat.started_at,
                chat.model,
                chat.effort,
                chat.items,
                agent_session
            ],
        )?;
        Ok(())
    }

    pub fn chat_agent_session(&self, id: &str) -> Result<Option<String>, DatabaseError> {
        let connection = self.lock();
        let mut statement = connection.prepare("SELECT agent_session FROM chats WHERE id = ?1")?;
        let mut rows = statement.query([id])?;
        Ok(match rows.next()? {
            Some(row) => row.get(0)?,
            None => None,
        })
    }

    pub fn delete_chat(&self, id: &str) -> Result<(), DatabaseError> {
        self.lock()
            .execute("DELETE FROM chats WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Every persisted browser instance, in creation order.
    pub fn load_browser_registry(
        &self,
    ) -> Result<(Vec<BrowserInstanceRow>, Vec<BrowserTabRow>), DatabaseError> {
        let connection = self.lock();
        let mut instance_statement = connection.prepare(
            "SELECT id, owner_kind, owner_id, title, profile_id, selected_tab_id, agent_tab_id,
                    created_at, updated_at
             FROM browser_instances ORDER BY created_at, rowid",
        )?;
        let rows = instance_statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, i64>(7)?,
                row.get::<_, i64>(8)?,
            ))
        })?;
        let mut instances = Vec::new();
        for row in rows {
            let (
                id,
                owner_kind,
                owner_id,
                title,
                profile_id,
                selected_tab_id,
                agent_tab_id,
                created_at,
                updated_at,
            ) = row?;
            let owner =
                owner_from_columns(&owner_kind, &owner_id).map_err(DatabaseError::InvalidData)?;
            instances.push(BrowserInstanceRow {
                id,
                owner,
                title,
                profile_id,
                selected_tab_id,
                agent_tab_id,
                created_at: u32::try_from(created_at).unwrap_or(u32::MAX),
                updated_at: u32::try_from(updated_at).unwrap_or(u32::MAX),
            });
        }

        let mut tab_statement = connection.prepare(
            "SELECT id, instance_id, position, title, url, created_at, updated_at
             FROM browser_tabs ORDER BY instance_id, position, rowid",
        )?;
        let tabs = tab_statement
            .query_map([], |row| {
                let url: String = row.get(4)?;
                Ok(BrowserTabRow {
                    id: row.get(0)?,
                    instance_id: row.get(1)?,
                    position: u32::try_from(row.get::<_, i64>(2)?).unwrap_or(u32::MAX),
                    title: row.get(3)?,
                    url: persisted_address(&url),
                    created_at: u32::try_from(row.get::<_, i64>(5)?).unwrap_or(u32::MAX),
                    updated_at: u32::try_from(row.get::<_, i64>(6)?).unwrap_or(u32::MAX),
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok((instances, tabs))
    }

    /// Replaces the whole persisted browser registry in one transaction. The browser service
    /// serializes registry writes under its own lock; this keeps a failure from half-writing a layout.
    pub fn replace_browser_registry(
        &self,
        instances: &[BrowserInstanceRow],
        tabs: &[BrowserTabRow],
    ) -> Result<(), DatabaseError> {
        let mut connection = self.lock();
        let transaction = connection.transaction()?;
        transaction.execute("DELETE FROM browser_tabs", [])?;
        transaction.execute("DELETE FROM browser_instances", [])?;
        for instance in instances {
            let (owner_kind, owner_id) = owner_columns(&instance.owner);
            transaction.execute(
                "INSERT INTO browser_instances
                    (id, owner_kind, owner_id, title, profile_id, selected_tab_id, agent_tab_id,
                     created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    instance.id,
                    owner_kind,
                    owner_id,
                    instance.title,
                    instance.profile_id,
                    instance.selected_tab_id,
                    instance.agent_tab_id,
                    i64::from(instance.created_at),
                    i64::from(instance.updated_at),
                ],
            )?;
        }
        for tab in tabs {
            let url = persisted_address(&tab.url);
            transaction.execute(
                "INSERT INTO browser_tabs
                    (id, instance_id, position, title, url, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    tab.id,
                    tab.instance_id,
                    i64::from(tab.position),
                    tab.title,
                    url,
                    i64::from(tab.created_at),
                    i64::from(tab.updated_at),
                ],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Updates only the metadata row of one tab and its instance's timestamp, used by page
    /// events instead of rewriting the whole layout.
    pub fn update_browser_tab_page(&self, tab: &BrowserTabRow) -> Result<(), DatabaseError> {
        let mut connection = self.lock();
        let transaction = connection.transaction()?;
        let url = persisted_address(&tab.url);
        transaction.execute(
            "UPDATE browser_tabs SET title = ?2, url = ?3, updated_at = ?4 WHERE id = ?1",
            params![tab.id, tab.title, url, i64::from(tab.updated_at),],
        )?;
        transaction.execute(
            "UPDATE browser_instances SET updated_at = ?2 WHERE id = ?1",
            params![tab.instance_id, i64::from(tab.updated_at)],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// Records one effective visit and keeps only the newest history rows for this identity.
    pub fn record_browser_history(
        &self,
        profile_key: &str,
        url: &str,
        title: &str,
        visited_at: u32,
    ) -> Result<(), DatabaseError> {
        validate_history_profile_key(profile_key)?;
        let url = history_address(url).ok_or_else(|| {
            DatabaseError::InvalidData("invalid browser history address".to_owned())
        })?;
        let title = history_title(title).unwrap_or_default();
        let mut connection = self.lock();
        let transaction = connection.transaction()?;
        let visit_order: i64 = transaction.query_row(
            "SELECT COALESCE(MAX(visit_order), 0) + 1 FROM browser_history",
            [],
            |row| row.get(0),
        )?;
        transaction.execute(
            "INSERT INTO browser_history (profile_key, url, title, visited_at, visits, visit_order)
             VALUES (?1, ?2, ?3, ?4, 1, ?5)
             ON CONFLICT(profile_key, url) DO UPDATE SET
                 title = CASE
                     WHEN excluded.title <> '' THEN excluded.title
                     ELSE browser_history.title
                 END,
                 visited_at = excluded.visited_at,
                 visits = browser_history.visits + 1,
                 visit_order = excluded.visit_order",
            params![profile_key, url, title, i64::from(visited_at), visit_order],
        )?;
        transaction.execute(
            "DELETE FROM browser_history
             WHERE profile_key = ?1
               AND url NOT IN (
                   SELECT url FROM browser_history
                   WHERE profile_key = ?1
                   ORDER BY visited_at DESC, visit_order DESC, url ASC
                   LIMIT ?2
               )",
            params![profile_key, i64::from(MAX_BROWSER_HISTORY_ENTRIES),],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// Updates the title of an existing history entry; a missing row is left absent.
    pub fn update_browser_history_title(
        &self,
        profile_key: &str,
        url: &str,
        title: &str,
    ) -> Result<(), DatabaseError> {
        validate_history_profile_key(profile_key)?;
        let url = history_address(url).ok_or_else(|| {
            DatabaseError::InvalidData("invalid browser history address".to_owned())
        })?;
        let Some(title) = history_title(title) else {
            return Ok(());
        };
        self.lock().execute(
            "UPDATE browser_history SET title = ?3 WHERE profile_key = ?1 AND url = ?2",
            params![profile_key, url, title],
        )?;
        Ok(())
    }

    /// Lists one identity's history, newest first, optionally matching address or title.
    pub fn list_browser_history(
        &self,
        profile_key: &str,
        query: &str,
        limit: u32,
    ) -> Result<Vec<BrowserHistoryEntry>, DatabaseError> {
        validate_history_profile_key(profile_key)?;
        let query = query.trim();
        let pattern = format!("%{}%", escape_like_pattern(query));
        let limit = i64::from(limit.min(MAX_BROWSER_HISTORY_ENTRIES));
        let connection = self.lock();
        let mut statement = connection.prepare(
            "SELECT url, title, visited_at, visits
             FROM browser_history
             WHERE profile_key = ?1
               AND (?2 = ''
                    OR url LIKE ?3 ESCAPE '\\'
                    OR title LIKE ?3 ESCAPE '\\')
             ORDER BY visited_at DESC, visit_order DESC, url ASC
             LIMIT ?4",
        )?;
        let entries = statement
            .query_map(params![profile_key, query, pattern, limit], |row| {
                Ok(BrowserHistoryEntry {
                    url: row.get(0)?,
                    title: row.get(1)?,
                    visited_at: u32::try_from(row.get::<_, i64>(2)?).unwrap_or(u32::MAX),
                    visits: u32::try_from(row.get::<_, i64>(3)?).unwrap_or(u32::MAX),
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(entries)
    }

    pub fn delete_browser_history(
        &self,
        profile_key: &str,
        url: &str,
    ) -> Result<(), DatabaseError> {
        validate_history_profile_key(profile_key)?;
        let url = history_address(url).ok_or_else(|| {
            DatabaseError::InvalidData("invalid browser history address".to_owned())
        })?;
        self.lock().execute(
            "DELETE FROM browser_history WHERE profile_key = ?1 AND url = ?2",
            params![profile_key, url],
        )?;
        Ok(())
    }

    pub fn clear_browser_history(&self, profile_key: &str) -> Result<(), DatabaseError> {
        validate_history_profile_key(profile_key)?;
        self.lock().execute(
            "DELETE FROM browser_history WHERE profile_key = ?1",
            [profile_key],
        )?;
        Ok(())
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, Connection> {
        // Each statement is atomic in SQLite, so a poisoned lock holds no half-applied state.
        self.connection
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

fn open_and_migrate(path: &Path) -> Result<Connection, DatabaseError> {
    let mut connection = Connection::open(path)?;
    connection.busy_timeout(Duration::from_secs(5))?;
    // WAL lets readers and a writer overlap and is safe with NORMAL syncing.
    connection
        .pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get::<_, String>(0))?;
    connection.pragma_update(None, "synchronous", "NORMAL")?;
    connection.pragma_update(None, "foreign_keys", true)?;
    schema_migrations::migrate(&mut connection)?;
    Ok(connection)
}

fn is_not_a_database(error: &rusqlite::Error) -> bool {
    matches!(
        error,
        rusqlite::Error::SqliteFailure(failure, _) if failure.code == ErrorCode::NotADatabase
    )
}

fn set_aside(path: &Path) -> Result<(), DatabaseError> {
    let seconds = now_seconds();
    for suffix in ["", "-wal", "-shm"] {
        let mut source = path.as_os_str().to_owned();
        source.push(suffix);
        let source = PathBuf::from(source);
        if !source.exists() {
            continue;
        }
        let mut target = path.as_os_str().to_owned();
        target.push(format!(".corrupt-{seconds}{suffix}"));
        fs::rename(&source, PathBuf::from(target)).map_err(|error| {
            DatabaseError::DataDirectory {
                path: source,
                source: error,
            }
        })?;
    }
    Ok(())
}

/// Repos are only ever stored as ordinary ones now: a repo a linked folder finds is read from disk.
fn repo_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Repo> {
    Ok(Repo {
        id: row.get(0)?,
        name: row.get(1)?,
        path: row.get(2)?,
        folder_id: row.get(3)?,
        linked_root_id: None,
        missing: false,
    })
}

/// A folder with a `source_path` is a linked folder: its own id is its `linked_root_id`.
fn folder_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Folder> {
    let id: String = row.get(0)?;
    let source_path: Option<String> = row.get(4)?;
    Ok(Folder {
        linked_root_id: source_path.as_ref().map(|_| id.clone()),
        id,
        name: row.get(1)?,
        parent_id: row.get(2)?,
        collapsed: row.get::<_, i64>(3)? != 0,
        source_path,
        missing: false,
    })
}

fn validate_history_profile_key(profile_key: &str) -> Result<(), DatabaseError> {
    if valid_history_profile_key(profile_key) {
        Ok(())
    } else {
        Err(DatabaseError::InvalidData(
            "invalid browser history profile key".to_owned(),
        ))
    }
}

fn escape_like_pattern(input: &str) -> String {
    let mut escaped = String::with_capacity(input.len());
    for character in input.chars() {
        if matches!(character, '\\' | '%' | '_') {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

fn now_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chat_keeps_the_agents_id_across_saves() {
        let directory = tempfile::tempdir().expect("temp dir");
        let database = AppDatabase::open(&directory.path().join("app.db")).expect("database");
        let mut chat = ChatRecord {
            id: "c".into(),
            worktree: "/app".into(),
            agent: "claude".into(),
            title: "Hi".into(),
            started_at: 1,
            model: None,
            effort: None,
            items: "[]".into(),
        };
        database.save_chat(&chat, Some("agent-1")).expect("save");
        chat.items = "[1]".into();
        database.save_chat(&chat, None).expect("save again");

        assert_eq!(database.list_chats().expect("list"), [chat]);
        assert_eq!(
            database.chat_agent_session("c").expect("id").as_deref(),
            Some("agent-1")
        );
        database.delete_chat("c").expect("delete");
        assert!(database.list_chats().expect("list").is_empty());
    }

    fn database() -> (AppDatabase, tempfile::TempDir) {
        let dir = tempfile::tempdir().expect("temp dir");
        let database = AppDatabase::open(&dir.path().join("nested").join("app.db")).expect("open");
        (database, dir)
    }

    fn repo(id: &str, path: &str) -> Repo {
        Repo {
            id: id.to_owned(),
            name: id.to_owned(),
            path: path.to_owned(),
            folder_id: None,
            linked_root_id: None,
            missing: false,
        }
    }

    fn folder(id: &str, parent: Option<&str>) -> Folder {
        Folder {
            id: id.to_owned(),
            name: id.to_owned(),
            parent_id: parent.map(str::to_owned),
            collapsed: false,
            source_path: None,
            linked_root_id: None,
            missing: false,
        }
    }

    fn meta(base_ref: &str) -> WorktreeMeta {
        WorktreeMeta {
            base_ref: base_ref.to_owned(),
        }
    }

    #[test]
    fn starts_empty_and_creates_missing_directories() {
        let (database, _dir) = database();
        assert!(database.list_repos().expect("list").is_empty());
    }

    #[test]
    fn data_survives_reopening() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("app.db");
        let first = AppDatabase::open(&path).expect("open");
        first
            .get_or_insert_repo(&repo("a", "/work/a"))
            .expect("insert");
        first
            .set_worktree_meta("/work/a-worktrees/x", &meta("main"))
            .expect("meta");
        drop(first);

        let reopened = AppDatabase::open(&path).expect("reopen");

        assert_eq!(
            reopened.list_repos().expect("list"),
            vec![repo("a", "/work/a")]
        );
        assert_eq!(
            reopened.worktree_meta().expect("meta")["/work/a-worktrees/x"],
            meta("main")
        );
    }

    #[test]
    fn registering_the_same_path_twice_returns_the_first_repo() {
        let (database, _dir) = database();
        let first = database
            .get_or_insert_repo(&repo("a", "/work/a"))
            .expect("first");

        let second = database
            .get_or_insert_repo(&repo("b", "/work/a"))
            .expect("second");

        assert_eq!(second, first);
        assert_eq!(database.list_repos().expect("list").len(), 1);
    }

    #[test]
    fn repos_are_listed_in_registration_order() {
        let (database, _dir) = database();
        for id in ["c", "a", "b"] {
            database
                .get_or_insert_repo(&repo(id, &format!("/work/{id}")))
                .expect("insert");
        }

        let ids: Vec<_> = database
            .list_repos()
            .expect("list")
            .into_iter()
            .map(|r| r.id)
            .collect();

        assert_eq!(ids, ["c", "a", "b"]);
    }

    #[test]
    fn deleting_a_repo_leaves_the_worktree_metadata_to_the_caller() {
        let (database, _dir) = database();
        database
            .get_or_insert_repo(&repo("a", "/work/a"))
            .expect("a");
        database
            .set_worktree_meta("/wt/a1", &meta("main"))
            .expect("a meta");

        assert!(database.delete_repo("a").expect("delete"));
        assert!(!database.delete_repo("a").expect("delete again"));

        assert!(database.find_repo("a").expect("find").is_none());
        assert_eq!(
            database.worktree_meta().expect("meta")["/wt/a1"],
            meta("main")
        );
    }

    #[test]
    fn worktree_metadata_is_keyed_by_the_worktree_path_alone() {
        let (database, _dir) = database();
        database
            .set_worktree_meta("/wt/x", &meta("main"))
            .expect("first");
        database
            .set_worktree_meta("/wt/x", &meta("dev"))
            .expect("second");
        database
            .set_worktree_meta("/wt/y", &meta("main"))
            .expect("third");

        let all = database.worktree_meta().expect("meta");
        assert_eq!(all["/wt/x"], meta("dev"));
        assert_eq!(all.len(), 2);

        database.delete_worktree_meta("/wt/x").expect("delete");
        assert_eq!(database.worktree_meta().expect("meta").len(), 1);
    }

    #[test]
    fn unreadable_file_is_set_aside_not_overwritten() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("app.db");
        fs::write(
            &path,
            "this is definitely not a sqlite database, just text padding",
        )
        .expect("write");

        let database = AppDatabase::open(&path).expect("open");

        assert!(database.list_repos().expect("list").is_empty());
        let backups: Vec<_> = fs::read_dir(dir.path())
            .expect("list dir")
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().contains("corrupt"))
            .collect();
        assert_eq!(backups.len(), 1);
        assert!(
            fs::read_to_string(backups[0].path())
                .expect("read backup")
                .starts_with("this is definitely not")
        );
    }

    #[test]
    fn a_database_from_a_newer_build_is_refused_and_left_untouched() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("app.db");
        drop(AppDatabase::open(&path).expect("create"));
        Connection::open(&path)
            .expect("raw open")
            .pragma_update(None, "user_version", 999)
            .expect("bump version");

        let result = AppDatabase::open(&path);

        assert!(matches!(
            result,
            Err(DatabaseError::Migration(MigrationError::SchemaTooNew {
                found: 999,
                ..
            }))
        ));
        assert!(path.exists());
    }

    #[test]
    fn folders_round_trip_with_their_parent_and_collapsed_state() {
        let (database, _dir) = database();
        database.insert_folder(&folder("work", None)).expect("work");
        database
            .insert_folder(&folder("client", Some("work")))
            .expect("client");
        database
            .set_folder_collapsed("work", true)
            .expect("collapse");

        let listed = database.list_folders().expect("list");

        assert_eq!(
            listed.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(),
            ["work", "client"]
        );
        assert_eq!(listed[1].parent_id.as_deref(), Some("work"));
        assert!(listed[0].collapsed);
    }

    #[test]
    fn a_repo_can_be_moved_into_a_folder_and_back_to_the_top() {
        let (database, _dir) = database();
        database
            .get_or_insert_repo(&repo("a", "/work/a"))
            .expect("repo");
        database
            .insert_folder(&folder("work", None))
            .expect("folder");

        assert!(database.move_repo("a", Some("work")).expect("move in"));
        assert_eq!(
            database
                .find_repo("a")
                .expect("find")
                .expect("repo")
                .folder_id
                .as_deref(),
            Some("work")
        );

        assert!(database.move_repo("a", None).expect("move out"));
        assert_eq!(
            database
                .find_repo("a")
                .expect("find")
                .expect("repo")
                .folder_id,
            None
        );
    }

    #[test]
    fn a_repo_cannot_be_placed_in_a_folder_that_does_not_exist() {
        let (database, _dir) = database();
        database
            .get_or_insert_repo(&repo("a", "/work/a"))
            .expect("repo");

        assert!(
            database.move_repo("a", Some("ghost")).is_err(),
            "foreign keys must be enforced"
        );
    }

    #[test]
    fn deleting_a_folder_moves_its_folders_and_repos_up_one_level() {
        let (database, _dir) = database();
        database.insert_folder(&folder("work", None)).expect("work");
        database
            .insert_folder(&folder("client", Some("work")))
            .expect("client");
        database
            .insert_folder(&folder("deep", Some("client")))
            .expect("deep");
        database
            .get_or_insert_repo(&repo("a", "/work/a"))
            .expect("repo a");
        database.move_repo("a", Some("client")).expect("place a");

        assert!(database.delete_folder("client").expect("delete"));

        let folders = database.list_folders().expect("list");
        assert_eq!(
            folders.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(),
            ["work", "deep"]
        );
        assert_eq!(folders[1].parent_id.as_deref(), Some("work"));
        assert_eq!(
            database
                .find_repo("a")
                .expect("find")
                .expect("repo")
                .folder_id
                .as_deref(),
            Some("work")
        );
    }

    #[test]
    fn deleting_a_top_level_folder_moves_its_contents_to_the_top() {
        let (database, _dir) = database();
        database.insert_folder(&folder("work", None)).expect("work");
        database
            .insert_folder(&folder("client", Some("work")))
            .expect("client");
        database
            .get_or_insert_repo(&repo("a", "/work/a"))
            .expect("repo");
        database.move_repo("a", Some("work")).expect("place");

        database.delete_folder("work").expect("delete");

        assert_eq!(database.list_folders().expect("list")[0].parent_id, None);
        assert_eq!(
            database
                .find_repo("a")
                .expect("find")
                .expect("repo")
                .folder_id,
            None
        );
    }

    #[test]
    fn deleting_a_missing_folder_reports_it() {
        let (database, _dir) = database();
        assert!(!database.delete_folder("nope").expect("delete"));
    }
}

/// A terminal session the app knows: enough to find it again, and to resume its agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalSessionRecord {
    pub id: String,
    pub worktree_path: String,
    /// The agent's harness name, or None for a plain shell.
    pub harness: Option<String>,
    pub command: Option<String>,
    /// The shell the session runs, so it can be started again the same way.
    pub shell: String,
    /// What the agent's own conversation is called, to resume it.
    pub resume_id: Option<String>,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub exit_code: Option<i32>,
    /// Set when the app quit, or stopped, with the session open. Restorable only with an agent and its conversation.
    pub open_at_quit: bool,
    /// The name the agent keeps for its conversation.
    pub agent_title: Option<String>,
}

fn terminal_session_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<TerminalSessionRecord> {
    Ok(TerminalSessionRecord {
        id: row.get(0)?,
        worktree_path: row.get(1)?,
        harness: row.get(2)?,
        command: row.get(3)?,
        shell: row.get(4)?,
        resume_id: row.get(5)?,
        started_at: row.get(6)?,
        ended_at: row.get(7)?,
        exit_code: row.get(8)?,
        open_at_quit: row.get(9)?,
        agent_title: row.get(10)?,
    })
}

const TERMINAL_SESSION_COLUMNS: &str = "id, worktree_path, harness, command, shell, resume_id, started_at, ended_at, exit_code, open_at_quit, agent_title";

impl AppDatabase {
    pub fn insert_terminal_session(
        &self,
        record: &TerminalSessionRecord,
    ) -> Result<(), DatabaseError> {
        self.lock().execute(
            "INSERT INTO terminal_sessions (id, worktree_path, harness, command, shell, resume_id, started_at, open_at_quit, agent_title)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                record.id,
                record.worktree_path,
                record.harness,
                record.command,
                record.shell,
                record.resume_id,
                record.started_at,
                record.open_at_quit,
                record.agent_title,
            ],
        )?;
        Ok(())
    }

    pub fn set_terminal_resume_id(&self, id: &str, resume_id: &str) -> Result<(), DatabaseError> {
        self.lock().execute(
            "UPDATE terminal_sessions SET resume_id = ?2 WHERE id = ?1",
            params![id, resume_id],
        )?;
        Ok(())
    }

    /// The agent a session runs, once it is known: a shell that starts one by hand names it later.
    pub fn set_terminal_harness(&self, id: &str, harness: &str) -> Result<(), DatabaseError> {
        self.lock().execute(
            "UPDATE terminal_sessions SET harness = ?2 WHERE id = ?1",
            params![id, harness],
        )?;
        Ok(())
    }

    pub fn set_terminal_input_draft(&self, id: &str, draft: bool) -> Result<(), DatabaseError> {
        self.lock().execute(
            "UPDATE terminal_sessions SET input_draft = ?2 WHERE id = ?1 AND ended_at IS NULL",
            params![id, draft],
        )?;
        Ok(())
    }

    /// Remote worktree keys whose team has a worker with a session in the database.
    pub fn remote_worker_worktrees(&self) -> Result<Vec<String>, DatabaseError> {
        let connection = self.lock();
        let mut query = connection.prepare(
            "SELECT DISTINCT worktree FROM team_members
             WHERE session_id IS NOT NULL AND worktree LIKE 'lynx-ssh:%'",
        )?;
        Ok(query
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?)
    }

    pub fn terminal_input_drafts(&self) -> Result<Vec<String>, DatabaseError> {
        let connection = self.lock();
        let mut query = connection.prepare(
            "SELECT id FROM terminal_sessions WHERE ended_at IS NULL AND input_draft = 1",
        )?;
        Ok(query
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?)
    }

    /// The terminal coordinators whose reports survived a restart without a hand-over.
    pub fn terminal_report_recipients(&self) -> Result<Vec<String>, DatabaseError> {
        let connection = self.lock();
        let mut query = connection.prepare(
            "SELECT DISTINCT s.id FROM terminal_sessions s
             JOIN team_members t ON t.notify_session = s.id
             JOIN team_messages m ON m.member_id = t.id
             WHERE s.ended_at IS NULL AND m.unread = 1
             AND m.kind IN ('done', 'failed', 'noReport', 'needsYou')",
        )?;
        Ok(query
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?)
    }

    /// The first end wins: a session that already ended keeps its time and code.
    pub fn end_terminal_session(
        &self,
        id: &str,
        exit_code: Option<i32>,
    ) -> Result<(), DatabaseError> {
        self.lock().execute(
            "UPDATE terminal_sessions SET ended_at = ?2, exit_code = ?3, input_draft = 0
             WHERE id = ?1 AND ended_at IS NULL",
            params![id, now_seconds(), exit_code],
        )?;
        Ok(())
    }

    /// A delayed event from a previous conversation must not rename this terminal.
    pub fn set_title_for_conversation(
        &self,
        id: &str,
        resume_id: &str,
        title: &str,
    ) -> Result<bool, DatabaseError> {
        let changed = self.lock().execute(
            "UPDATE terminal_sessions SET agent_title = ?3
             WHERE id = ?1 AND resume_id = ?2 AND ended_at IS NULL
             AND agent_title IS NOT ?3",
            params![id, resume_id, title],
        )?;
        Ok(changed > 0)
    }

    pub fn terminal_session(
        &self,
        id: &str,
    ) -> Result<Option<TerminalSessionRecord>, DatabaseError> {
        let connection = self.lock();
        let mut statement = connection.prepare(&format!(
            "SELECT {TERMINAL_SESSION_COLUMNS} FROM terminal_sessions WHERE id = ?1"
        ))?;
        Ok(statement.query_row([id], terminal_session_row).optional()?)
    }

    /// Sessions the app started that have not ended yet, oldest first.
    pub fn open_terminal_sessions(&self) -> Result<Vec<TerminalSessionRecord>, DatabaseError> {
        let connection = self.lock();
        let mut statement = connection.prepare(&format!(
            "SELECT {TERMINAL_SESSION_COLUMNS} FROM terminal_sessions
             WHERE ended_at IS NULL ORDER BY started_at, id"
        ))?;
        let rows = statement.query_map([], terminal_session_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Marks a session the app is closing with as open at quit. A session that already ended is
    /// left alone: it was not open when the app stopped.
    pub fn mark_open_at_quit(&self, id: &str) -> Result<(), DatabaseError> {
        self.lock().execute(
            "UPDATE terminal_sessions SET open_at_quit = 1 WHERE id = ?1 AND ended_at IS NULL",
            params![id],
        )?;
        Ok(())
    }

    /// Sessions that can be restored, oldest first. A local agent needs a named conversation
    /// to resume; an SSH terminal reattaches to the same remote pane if still alive.
    pub fn restorable_terminal_sessions(
        &self,
    ) -> Result<Vec<TerminalSessionRecord>, DatabaseError> {
        let connection = self.lock();
        let mut statement = connection.prepare(&format!(
            "SELECT {TERMINAL_SESSION_COLUMNS} FROM terminal_sessions
             WHERE open_at_quit = 1 AND (
                 substr(worktree_path, 1, 11) = 'lynx-ssh://'
                 OR (harness IS NOT NULL AND resume_id IS NOT NULL)
             )
             ORDER BY started_at, id"
        ))?;
        let rows = statement.query_map([], terminal_session_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// A reattached session is running again without losing any saved input draft.
    pub fn mark_terminal_reattached(&self, id: &str) -> Result<(), DatabaseError> {
        self.lock().execute(
            "UPDATE terminal_sessions SET open_at_quit = 0 WHERE id = ?1 AND ended_at IS NULL",
            params![id],
        )?;
        Ok(())
    }

    /// A restored session runs again under its id: it is open, and no longer waits to be restored.
    pub fn reopen_terminal_session(&self, id: &str) -> Result<(), DatabaseError> {
        self.lock().execute(
            "UPDATE terminal_sessions SET ended_at = NULL, exit_code = NULL, open_at_quit = 0, input_draft = 0
             WHERE id = ?1",
            params![id],
        )?;
        Ok(())
    }

    /// Ends a remote pane after its host confirmed Close; never offer to
    /// reconnect it again even if the transport exit arrives afterward.
    pub fn finish_ssh_terminal(&self, id: &str) -> Result<(), DatabaseError> {
        self.lock().execute(
            "UPDATE terminal_sessions
             SET ended_at = coalesce(ended_at, ?2), open_at_quit = 0, input_draft = 0
             WHERE id = ?1 AND substr(worktree_path, 1, 11) = 'lynx-ssh://'",
            params![id, now_seconds()],
        )?;
        Ok(())
    }

    /// A task-scoped permission cannot reopen a terminal after the task or the app ends.
    pub(crate) fn expire_terminal_session(&self, id: &str) -> Result<(), DatabaseError> {
        self.lock().execute(
            "UPDATE terminal_sessions
             SET ended_at = coalesce(ended_at, ?2), open_at_quit = 0, input_draft = 0
             WHERE id = ?1",
            params![id, now_seconds()],
        )?;
        Ok(())
    }

    /// Forgets a session that waits to be restored. A session that does not wait is left alone.
    pub fn delete_terminal_session(&self, id: &str) -> Result<(), DatabaseError> {
        self.lock().execute(
            "DELETE FROM terminal_sessions WHERE id = ?1 AND open_at_quit = 1",
            params![id],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod terminal_session_tests {
    use super::*;

    fn database() -> AppDatabase {
        let dir = tempfile::tempdir().expect("temp dir");
        AppDatabase::open(&dir.path().join("app.db")).expect("open")
    }

    fn record(id: &str, harness: Option<&str>) -> TerminalSessionRecord {
        TerminalSessionRecord {
            id: id.to_owned(),
            worktree_path: "/work/a".to_owned(),
            harness: harness.map(str::to_owned),
            command: None,
            shell: "/bin/sh".to_owned(),
            resume_id: None,
            started_at: 10,
            ended_at: None,
            exit_code: None,
            open_at_quit: false,
            agent_title: None,
        }
    }

    #[test]
    fn a_session_is_open_until_it_ends_and_the_first_end_wins() {
        let database = database();
        database
            .insert_terminal_session(&record("s1", None))
            .expect("insert");
        assert_eq!(database.open_terminal_sessions().expect("open").len(), 1);

        database.end_terminal_session("s1", Some(3)).expect("end");
        database
            .end_terminal_session("s1", Some(9))
            .expect("end again");

        assert!(database.open_terminal_sessions().expect("open").is_empty());
        let ended = database.terminal_session("s1").expect("read").expect("row");
        assert_eq!(ended.exit_code, Some(3), "the first end keeps its code");
    }

    #[test]
    fn a_quit_marks_only_the_sessions_that_are_still_open() {
        let database = database();
        database
            .insert_terminal_session(&record("open", None))
            .expect("insert");
        database
            .insert_terminal_session(&record("ended", None))
            .expect("insert");
        database.end_terminal_session("ended", None).expect("end");

        database.mark_open_at_quit("open").expect("mark");
        database.mark_open_at_quit("ended").expect("mark");

        assert!(
            database
                .terminal_session("open")
                .expect("read")
                .expect("row")
                .open_at_quit
        );
        assert!(
            !database
                .terminal_session("ended")
                .expect("read")
                .expect("row")
                .open_at_quit
        );
    }

    #[test]
    fn a_restored_session_runs_again_under_its_id_and_a_closed_one_is_forgotten() {
        let database = database();
        database
            .insert_terminal_session(&record("kept", Some("claude")))
            .expect("insert");
        database
            .set_terminal_resume_id("kept", "conv")
            .expect("resume id");
        database.mark_open_at_quit("kept").expect("mark");
        database.end_terminal_session("kept", Some(1)).expect("end");
        database
            .insert_terminal_session(&record("closed", Some("codex")))
            .expect("insert");
        database
            .set_terminal_resume_id("closed", "conv-closed")
            .expect("resume id");
        database.mark_open_at_quit("closed").expect("mark");
        database.end_terminal_session("closed", None).expect("end");

        let waiting: Vec<String> = database
            .restorable_terminal_sessions()
            .expect("list")
            .into_iter()
            .map(|record| record.id)
            .collect();
        assert_eq!(waiting, ["closed", "kept"], "same start time, so by id");

        database.reopen_terminal_session("kept").expect("reopen");
        let running = database
            .terminal_session("kept")
            .expect("read")
            .expect("row");
        assert_eq!(running.ended_at, None);
        assert_eq!(running.exit_code, None);
        assert!(!running.open_at_quit, "a running session waits for nothing");
        assert_eq!(running.resume_id.as_deref(), Some("conv"));
        assert_eq!(database.open_terminal_sessions().expect("open").len(), 1);

        database.delete_terminal_session("closed").expect("delete");
        database.delete_terminal_session("kept").expect("delete");
        assert!(database.terminal_session("closed").expect("read").is_none());
        assert!(
            database.terminal_session("kept").expect("read").is_some(),
            "only a session that waits can be forgotten"
        );
    }

    #[test]
    fn the_agent_title_is_read_back_with_its_session() {
        let database = database();
        let mut titled = record("agent", Some("claude"));
        titled.agent_title = Some("Refactor the auth flow".to_owned());
        database.insert_terminal_session(&titled).expect("insert");

        assert_eq!(
            database
                .terminal_session("agent")
                .expect("read")
                .expect("row")
                .agent_title
                .as_deref(),
            Some("Refactor the auth flow")
        );
    }
}

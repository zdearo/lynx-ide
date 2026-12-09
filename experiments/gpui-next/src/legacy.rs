//! Read-only compatibility adapter for an explicitly selected Lynx Desktop `app.db`.
//!
//! Never opens the profile with the desktop's migrating database handle. SQLite reads only the
//! stable, checkpointed file, Git decides which worktrees actually exist, and the adapter does not
//! read bot settings, credentials, chat histories, command lines, or permission grants.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use rusqlite::{Connection, OpenFlags, Row};
use uuid::Uuid;

const MAX_DB_BYTES: u64 = 256 * 1024 * 1024;
const MAX_PROJECTS: usize = 250;
const MAX_FOLDERS: usize = 512;
const MAX_WORKTREES: usize = 512;
const MAX_MEMBERS: usize = 2_048;
const MAX_NOTES: usize = 256;
const MAX_NOTE_BYTES: usize = 32 * 1024;
const MAX_EXCLUSIONS: usize = 20_000;
const MAX_LINKED_ENTRIES: usize = 5_000;
const MAX_LINKED_DEPTH: usize = 8;
const MAX_GIT_BYTES: u64 = 2 * 1024 * 1024;
const GIT_TIMEOUT: Duration = Duration::from_millis(1_500);
const SCAN_BUDGET: Duration = Duration::from_secs(8);

// Same namespace as Lynx Desktop's workspace/linked_projection.rs. It keeps IDs stable
// when a linked project is discovered from the same canonical path by either application.
const LINKED_PATH_IDS: Uuid = Uuid::from_u128(0x8ab6_e03b_8843_45f2_8a63_0169_35a9_c793);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LegacySnapshot {
    pub schema_version: i64,
    pub projects: Vec<LegacyProject>,
    pub folders: Vec<LegacyFolder>,
    pub members: Vec<LegacyMember>,
    pub notes: Vec<LegacyNote>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyFolder {
    pub id: String,
    pub name: String,
    pub parent_id: Option<String>,
    pub source_path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyProject {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub folder_id: Option<String>,
    pub worktrees: Vec<LegacyWorktree>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyWorktree {
    pub path: PathBuf,
    pub branch: Option<String>,
    pub base_ref: Option<String>,
    pub is_main: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyMember {
    pub id: String,
    pub worktree: PathBuf,
    pub kind: String,
    pub role: String,
    pub harness: Option<String>,
    pub parent_id: Option<String>,
    pub orchestrator: bool,
    /// Persisted task state, not a live agent signal.
    pub task_state: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyNote {
    pub worktree: PathBuf,
    pub name: String,
    pub markdown: String,
    pub truncated: bool,
}

#[derive(Debug)]
pub enum LegacyError {
    Missing,
    NotAFile,
    TooLarge,
    Uncheckpointed,
    Changed,
    Unsupported,
    Io(io::Error),
    Sql(rusqlite::Error),
}

impl fmt::Display for LegacyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => write!(
                f,
                "No Lynx profile exists at that path. Select an app.db file."
            ),
            Self::NotAFile => write!(f, "Select the regular app.db file, not a folder or device."),
            Self::TooLarge => write!(f, "Lynx profile exceeds the 256 MiB import limit."),
            Self::Uncheckpointed => write!(
                f,
                "The Lynx profile has a pending SQLite journal. Close Lynx normally and retry; its data was not changed."
            ),
            Self::Changed => write!(
                f,
                "The Lynx profile changed during import. Close Lynx and retry."
            ),
            Self::Unsupported => write!(f, "This database has no supported Lynx project registry."),
            Self::Io(error) => write!(f, "Could not read the Lynx profile: {error}"),
            Self::Sql(error) => write!(f, "Could not read the Lynx SQLite profile: {error}"),
        }
    }
}

impl std::error::Error for LegacyError {}

impl From<rusqlite::Error> for LegacyError {
    fn from(value: rusqlite::Error) -> Self {
        Self::Sql(value)
    }
}

fn io_error(error: io::Error) -> LegacyError {
    if error.kind() == io::ErrorKind::NotFound {
        LegacyError::Missing
    } else {
        LegacyError::Io(error)
    }
}

struct RawProfile {
    snapshot: LegacySnapshot,
    candidates: Vec<LegacyProject>,
    base_refs: HashMap<PathBuf, String>,
    exclusions: HashMap<String, HashSet<PathBuf>>,
}

impl LegacySnapshot {
    /// Import an explicitly selected main app.db. This can run Git and must not run on the UI thread.
    pub fn read(database: &Path) -> Result<Self, LegacyError> {
        read_database(database)
    }
}

#[derive(Debug, PartialEq, Eq)]
struct DbStamp {
    len: u64,
    modified: SystemTime,
    #[cfg(unix)]
    file_id: (u64, u64),
}

impl DbStamp {
    fn of(path: &Path) -> Result<Self, LegacyError> {
        let meta = fs::metadata(path).map_err(io_error)?;
        if !meta.is_file() {
            return Err(LegacyError::NotAFile);
        }
        if meta.len() > MAX_DB_BYTES {
            return Err(LegacyError::TooLarge);
        }
        if has_pending_journal(path)? {
            return Err(LegacyError::Uncheckpointed);
        }
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Ok(Self {
            len: meta.len(),
            modified: meta.modified().map_err(io_error)?,
            #[cfg(unix)]
            file_id: (meta.dev(), meta.ino()),
        })
    }
}

fn has_pending_journal(database: &Path) -> Result<bool, LegacyError> {
    for suffix in ["-wal", "-journal"] {
        let mut path = database.as_os_str().to_os_string();
        path.push(suffix);
        let metadata = fs::symlink_metadata(PathBuf::from(path));
        match metadata {
            Ok(metadata) if !metadata.is_file() || metadata.len() > 0 => return Ok(true),
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(LegacyError::Io(error)),
        }
    }
    Ok(false)
}

fn file_uri(path: &Path) -> String {
    use std::fmt::Write;

    #[cfg(unix)]
    let bytes = {
        use std::os::unix::ffi::OsStrExt;
        path.as_os_str().as_bytes().to_vec()
    };
    #[cfg(not(unix))]
    let bytes = without_verbatim_prefix(path.to_owned())
        .to_string_lossy()
        .replace('\\', "/")
        .into_bytes();

    let mut uri = String::from("file:");
    let bytes = if let Some(unc) = bytes.strip_prefix(b"//") {
        uri.push_str("%2F%2F");
        unc
    } else {
        if !bytes.starts_with(b"/") {
            uri.push('/');
        }
        &bytes
    };
    for &byte in bytes {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'.' | b'-' | b'_' | b'~' | b':') {
            uri.push(char::from(byte));
        } else {
            // Encoding URI syntax in the path stops names like "app?draft#1.db"
            // from changing the options.
            let _ = write!(uri, "%{byte:02X}");
        }
    }
    uri.push_str("?mode=ro&immutable=1");
    uri
}

fn read_database(path: &Path) -> Result<LegacySnapshot, LegacyError> {
    let path = fs::canonicalize(path).map_err(io_error)?;
    let stamp = DbStamp::of(&path)?;
    // Unlike a regular readonly WAL connection, this cannot create or write a shared
    // memory sidecar. The pre/post stamp checks are conservative: a live database is
    // not imported through this path.
    let conn = Connection::open_with_flags(
        file_uri(&path),
        OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    conn.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF;")?;
    let snapshot = (|| {
        let raw = read_schema(&conn)?;
        let (mut snapshot, aliases) = resolve_projects(raw);
        read_team(&conn, &mut snapshot, &aliases)?;
        Ok(snapshot)
    })();
    drop(conn);
    if DbStamp::of(&path)? != stamp {
        return Err(LegacyError::Changed);
    }
    snapshot
}

fn columns(conn: &Connection, table: &str) -> rusqlite::Result<HashSet<String>> {
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = ?1)",
        [table],
        |row| row.get(0),
    )?;
    if !exists {
        return Ok(HashSet::new());
    }
    let mut statement = conn.prepare("SELECT name FROM pragma_table_info(?1)")?;
    statement.query_map([table], |row| row.get(0))?.collect()
}

fn has(columns: &HashSet<String>, expected: &[&str]) -> bool {
    expected.iter().all(|name| columns.contains(*name))
}

fn optional(
    columns: &HashSet<String>,
    column: &'static str,
    fallback: &'static str,
) -> &'static str {
    if columns.contains(column) {
        column
    } else {
        fallback
    }
}

fn read_rows<T>(
    conn: &Connection,
    sql: &str,
    limit: usize,
    label: &str,
    eligible_paths: Option<&str>,
    warnings: &mut Vec<String>,
    decode: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
) -> rusqlite::Result<Vec<T>> {
    let mut statement = conn.prepare(sql)?;
    let mut values = Vec::new();
    let mut skipped = 0;
    let limit_arg = limit as i64 + 1;
    let bindings: [&dyn rusqlite::ToSql; 2] = [&limit_arg, &eligible_paths];
    let parameters = &bindings[..if eligible_paths.is_some() { 2 } else { 1 }];
    for (index, row) in statement.query_map(parameters, decode)?.enumerate() {
        if index == limit {
            warnings.push(format!("Profile {label} were limited to {limit} records."));
            break;
        }
        match row {
            Ok(value) => values.push(value),
            // A malformed or invalid UTF-8 row cannot poison the rest of the
            // snapshot. Do not hide I/O, query, or database corruption errors.
            Err(
                rusqlite::Error::InvalidColumnType(..)
                | rusqlite::Error::FromSqlConversionFailure(..)
                | rusqlite::Error::IntegralValueOutOfRange(..),
            ) => skipped += 1,
            Err(error) => return Err(error),
        }
    }
    if skipped > 0 {
        warnings.push(format!("Ignored {skipped} malformed {label} records."));
    }
    Ok(values)
}

fn read_schema(conn: &Connection) -> Result<RawProfile, LegacyError> {
    let schema_version = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let mut snapshot = LegacySnapshot {
        schema_version,
        ..LegacySnapshot::default()
    };
    let repo = columns(conn, "repos")?;
    if !has(&repo, &["id", "name", "path"]) {
        return Err(LegacyError::Unsupported);
    }
    let folder_id = optional(&repo, "folder_id", "NULL");
    let present = if repo.contains("missing") {
        " AND missing = 0"
    } else {
        ""
    };
    let candidates = read_rows(
        conn,
        &format!(
            "SELECT id, substr(name,1,120), path, substr({folder_id},1,128)
             FROM repos WHERE id <> '' AND length(id) <= 128 AND length(path) <= 8192{present}
             ORDER BY rowid LIMIT ?1"
        ),
        MAX_PROJECTS,
        "projects",
        None,
        &mut snapshot.warnings,
        |r| {
            Ok(LegacyProject {
                id: r.get(0)?,
                name: r.get(1)?,
                path: PathBuf::from(r.get::<_, String>(2)?),
                folder_id: r.get(3)?,
                worktrees: vec![],
            })
        },
    )?;

    let folders = columns(conn, "folders")?;
    if has(&folders, &["id", "name", "parent_id"]) {
        let source = optional(&folders, "source_path", "NULL");
        let present = if folders.contains("missing") {
            " AND missing = 0"
        } else {
            ""
        };
        // Old schemas persisted the projected tree. A root's own source_path is the
        // directory to scan, not the cached child rows from that same linked root.
        snapshot.folders = read_rows(
            conn,
            &format!(
                "SELECT id, substr(name,1,120), substr(parent_id,1,128),
                     CASE WHEN length({source}) <= 8192 THEN {source} END
                 FROM folders WHERE id <> '' AND length(id) <= 128{present}
                 ORDER BY rowid LIMIT ?1"
            ),
            MAX_FOLDERS,
            "folders",
            None,
            &mut snapshot.warnings,
            |r| {
                Ok(LegacyFolder {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    parent_id: r.get(2)?,
                    source_path: r.get::<_, Option<String>>(3)?.map(PathBuf::from),
                })
            },
        )?;
    }

    let meta = columns(conn, "worktree_meta")?;
    let mut base_refs = HashMap::new();
    if has(&meta, &["path", "base_ref"]) {
        for (path, base) in read_rows(
            conn,
            "SELECT path, substr(base_ref,1,1024) FROM worktree_meta WHERE length(path) <= 8192
             ORDER BY rowid DESC LIMIT ?1",
            MAX_WORKTREES * 2,
            "worktree metadata",
            None,
            &mut snapshot.warnings,
            |r| {
                Ok((
                    PathBuf::from(r.get::<_, String>(0)?),
                    r.get::<_, String>(1)?,
                ))
            },
        )? {
            base_refs.entry(path).or_insert(base);
        }
    }

    let mut exclusions: HashMap<String, HashSet<PathBuf>> = HashMap::new();
    let excluded = columns(conn, "linked_exclusions")?;
    if has(&excluded, &["root_id", "path"]) {
        let mut exclusion_warnings = Vec::new();
        for (id, path) in read_rows(
            conn,
            "SELECT root_id, path FROM linked_exclusions
             WHERE length(root_id) <= 128 AND length(path) <= 8192 ORDER BY rowid LIMIT ?1",
            MAX_EXCLUSIONS,
            "linked exclusions",
            None,
            &mut exclusion_warnings,
            |r| Ok((r.get(0)?, PathBuf::from(r.get::<_, String>(1)?))),
        )? {
            exclusions.entry(id).or_default().insert(path);
        }
        if !exclusion_warnings.is_empty() {
            // If not all exclusions could be checked, do not resurrect a repo the
            // user removed. Hand-registered projects are still safe to import.
            snapshot.warnings.extend(exclusion_warnings);
            snapshot
                .warnings
                .push("Skipped linked-folder discovery because exclusions were incomplete.".into());
            for folder in &mut snapshot.folders {
                folder.source_path = None;
            }
        }
    }

    Ok(RawProfile {
        snapshot,
        candidates,
        base_refs,
        exclusions,
    })
}

fn read_team(
    conn: &Connection,
    snapshot: &mut LegacySnapshot,
    aliases: &HashMap<PathBuf, PathBuf>,
) -> Result<(), LegacyError> {
    if aliases.is_empty() {
        return Ok(());
    }
    // Filter at the source. A stale worktree's persisted rows cannot consume the
    // display budget, and no retired worktree's note body is fetched.
    let eligible_paths = serde_json::json!(
        aliases
            .keys()
            .filter_map(|path| path.to_str())
            .collect::<Vec<_>>()
    )
    .to_string();
    let members = columns(conn, "team_members")?;
    if has(&members, &["id", "worktree", "kind", "role"]) {
        let harness = optional(&members, "harness", "NULL");
        let parent = optional(&members, "parent_id", "NULL");
        let orchestrator = optional(&members, "orchestrator", "0");
        let state = optional(&members, "task_state", "NULL");
        snapshot.members = read_rows(
            conn,
            &format!(
                "SELECT id, worktree, kind, substr(role,1,120), substr({harness},1,80),
                     substr({parent},1,128), {orchestrator}, substr({state},1,64)
                 FROM team_members WHERE kind IN ('agent','bot')
                     AND length(id) <= 128 AND worktree IN (SELECT value FROM json_each(?2))
                 ORDER BY rowid LIMIT ?1"
            ),
            MAX_MEMBERS,
            "team members",
            Some(&eligible_paths),
            &mut snapshot.warnings,
            |r| {
                Ok(LegacyMember {
                    id: r.get(0)?,
                    worktree: PathBuf::from(r.get::<_, String>(1)?),
                    kind: r.get(2)?,
                    role: r.get(3)?,
                    harness: r.get(4)?,
                    parent_id: r.get(5)?,
                    orchestrator: r.get::<_, i64>(6)? != 0,
                    task_state: r.get(7)?,
                })
            },
        )?;
    }

    let notes = columns(conn, "team_notes")?;
    if has(&notes, &["worktree", "name", "content"]) {
        snapshot.notes = read_rows(
            conn,
            &format!(
                "SELECT worktree, substr(name,1,120),
                     substr(CAST(content AS BLOB),1,{MAX_NOTE_BYTES}),
                     length(CAST(content AS BLOB)) > {MAX_NOTE_BYTES}
                 FROM team_notes WHERE worktree IN (SELECT value FROM json_each(?2))
                 ORDER BY rowid LIMIT ?1"
            ),
            MAX_NOTES,
            "team notes",
            Some(&eligible_paths),
            &mut snapshot.warnings,
            |r| {
                let mut markdown: Vec<u8> = r.get(2)?;
                let truncated = r.get(3)?;
                if truncated
                    && let Err(e) = std::str::from_utf8(&markdown)
                    && e.error_len().is_none()
                {
                    markdown.truncate(e.valid_up_to());
                }
                Ok(LegacyNote {
                    worktree: PathBuf::from(r.get::<_, String>(0)?),
                    name: r.get(1)?,
                    markdown: String::from_utf8_lossy(&markdown).into_owned(),
                    truncated,
                })
            },
        )?;
    }

    snapshot
        .members
        .retain_mut(|m| replace_known_path(&mut m.worktree, aliases));
    snapshot
        .notes
        .retain_mut(|n| replace_known_path(&mut n.worktree, aliases));
    Ok(())
}

fn resolve_projects(raw: RawProfile) -> (LegacySnapshot, HashMap<PathBuf, PathBuf>) {
    let RawProfile {
        mut snapshot,
        mut candidates,
        base_refs,
        exclusions,
    } = raw;
    let deadline = Instant::now() + SCAN_BUDGET;
    let mut discovered = Vec::new();
    let mut linked = LinkedScan {
        remaining: MAX_LINKED_ENTRIES,
        deadline,
        warnings: &mut snapshot.warnings,
    };
    let mut taken: HashSet<PathBuf> = candidates
        .iter()
        .filter_map(|repo| canonical_directory(&repo.path))
        .collect();
    for root in snapshot.folders.clone() {
        let Some(path) = root.source_path.as_deref() else {
            continue;
        };
        let Some(path) = canonical_directory(path) else {
            linked
                .warnings
                .push(format!("A linked folder is unavailable: {}.", root.name));
            continue;
        };
        linked_folder(
            &path,
            &root.id,
            exclusions.get(&root.id),
            &mut taken,
            &mut candidates,
            &mut discovered,
            &mut linked,
            0,
        );
        if linked.remaining == 0 || Instant::now() >= deadline || candidates.len() >= MAX_PROJECTS {
            linked
                .warnings
                .push("Linked-folder discovery reached its safety budget.".into());
            break;
        }
    }

    let mut known: HashSet<String> = snapshot.folders.iter().map(|f| f.id.clone()).collect();
    snapshot.folders.extend(
        discovered
            .into_iter()
            .filter(|f| known.insert(f.id.clone())),
    );

    let mut projects_seen = HashSet::new();
    let mut worktree_aliases = HashMap::new();
    let mut total_worktrees = 0;
    let mut unavailable = 0;
    for mut candidate in candidates {
        if Instant::now() >= deadline || total_worktrees >= MAX_WORKTREES {
            snapshot.warnings.push(
                "Git discovery reached its safety budget; some worktrees were skipped.".into(),
            );
            break;
        }
        let Some(path) = canonical_directory(&candidate.path) else {
            unavailable += 1;
            continue;
        };
        if projects_seen.contains(&path) {
            continue;
        }
        if !path.join(".git").exists() {
            unavailable += 1;
            continue;
        }
        let timeout = GIT_TIMEOUT.min(deadline.saturating_duration_since(Instant::now()));
        let Ok(reported) = git_worktrees(&path, timeout) else {
            unavailable += 1;
            continue;
        };
        // A stale .git marker can resolve to a different repo. Accept only a project
        // that is itself one of this list's existing worktrees, not a parent match.
        if !reported
            .iter()
            .any(|r| !r.unusable && canonical_directory(&r.path).as_ref() == Some(&path))
        {
            unavailable += 1;
            continue;
        }
        let original = std::mem::replace(&mut candidate.path, path.clone());
        worktree_aliases.insert(original, path.clone());
        projects_seen.insert(path);
        let mut per_project = HashSet::new();
        for worktree in reported.into_iter().filter(|r| !r.unusable) {
            if total_worktrees >= MAX_WORKTREES {
                break;
            }
            let Some(path) = canonical_directory(&worktree.path) else {
                continue;
            };
            if !path.join(".git").exists() || !per_project.insert(path.clone()) {
                continue;
            }
            let base_ref = base_refs
                .get(&path)
                .or_else(|| base_refs.get(&worktree.path))
                .cloned();
            worktree_aliases.insert(worktree.path, path.clone());
            worktree_aliases.insert(path.clone(), path.clone());
            candidate.worktrees.push(LegacyWorktree {
                path,
                branch: worktree.branch,
                base_ref,
                is_main: worktree.is_main,
            });
            total_worktrees += 1;
        }
        snapshot.projects.push(candidate);
    }
    if total_worktrees >= MAX_WORKTREES {
        snapshot.warnings.push(format!(
            "Worktree discovery is capped at {MAX_WORKTREES} entries."
        ));
    }
    if unavailable > 0 {
        snapshot.warnings.push(format!(
            "Skipped {unavailable} missing or unreadable Git projects."
        ));
    }
    // Only an authoritative Git listing may contribute an imported worktree.
    (snapshot, worktree_aliases)
}

fn replace_known_path(path: &mut PathBuf, aliases: &HashMap<PathBuf, PathBuf>) -> bool {
    let Some(canonical) = aliases.get(path) else {
        return false;
    };
    *path = canonical.clone();
    true
}

fn canonical_directory(path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() {
        return None;
    }
    fs::canonicalize(path)
        .ok()
        .map(without_verbatim_prefix)
        .filter(|p| p.is_dir())
}

fn without_verbatim_prefix(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        if let Some(unc) = text.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{unc}"));
        }
        if let Some(drive) = text.strip_prefix(r"\\?\") {
            return PathBuf::from(drive);
        }
    }
    path
}

struct LinkedScan<'a> {
    remaining: usize,
    deadline: Instant,
    warnings: &'a mut Vec<String>,
}

fn linked_id(path: &Path) -> String {
    Uuid::new_v5(&LINKED_PATH_IDS, path.to_string_lossy().as_bytes()).to_string()
}

fn path_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

#[allow(clippy::too_many_arguments)]
fn linked_folder(
    path: &Path,
    parent_id: &str,
    excluded: Option<&HashSet<PathBuf>>,
    taken: &mut HashSet<PathBuf>,
    projects: &mut Vec<LegacyProject>,
    folders: &mut Vec<LegacyFolder>,
    budget: &mut LinkedScan<'_>,
    depth: usize,
) {
    if depth >= MAX_LINKED_DEPTH || budget.remaining == 0 || Instant::now() >= budget.deadline {
        return;
    }
    let Ok(entries) = fs::read_dir(path) else {
        return;
    };
    let mut dirs = Vec::new();
    for entry in entries {
        if budget.remaining == 0 || Instant::now() >= budget.deadline {
            break;
        }
        budget.remaining -= 1;
        let Ok(entry) = entry else { continue };
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue; // file_type() does not follow symlinks.
        }
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        dirs.push(entry.path());
    }
    dirs.sort();
    for child in dirs {
        if projects.len() >= MAX_PROJECTS || Instant::now() >= budget.deadline {
            break;
        }
        let git_dir = child.join(".git");
        if git_dir.is_dir() {
            if !excluded.is_some_and(|set| set.contains(&child)) && taken.insert(child.clone()) {
                projects.push(LegacyProject {
                    id: linked_id(&child),
                    name: path_name(&child),
                    path: child,
                    folder_id: Some(parent_id.into()),
                    worktrees: vec![],
                });
            }
            continue;
        }
        if git_dir.exists()
            || matches!(
                path_name(&child).as_str(),
                "node_modules" | "target" | "venv" | "__pycache__"
            )
        {
            continue;
        }
        let id = linked_id(&child);
        let index = folders.len();
        if index >= MAX_FOLDERS {
            break;
        }
        let before = projects.len();
        folders.push(LegacyFolder {
            id: id.clone(),
            name: path_name(&child),
            parent_id: Some(parent_id.into()),
            source_path: Some(child.clone()),
        });
        linked_folder(
            &child,
            &id,
            excluded,
            taken,
            projects,
            folders,
            budget,
            depth + 1,
        );
        if before == projects.len() {
            folders.truncate(index);
        }
    }
}

struct ReportedWorktree {
    path: PathBuf,
    branch: Option<String>,
    is_main: bool,
    unusable: bool,
}

fn git_worktrees(repo: &Path, timeout: Duration) -> Result<Vec<ReportedWorktree>, ()> {
    let start = Instant::now();
    // NUL separators preserve legal newline/quote/spaces in worktree paths. Fall
    // back to the older porcelain form for pre-2.38 Git.
    git_output(repo, &["worktree", "list", "--porcelain", "-z"], timeout)
        .map(|out| parse_worktrees(&out, true))
        .or_else(|()| {
            let remaining = timeout.saturating_sub(start.elapsed());
            if remaining.is_zero() {
                return Err(());
            }
            git_output(repo, &["worktree", "list", "--porcelain"], remaining)
                .map(|out| parse_worktrees(&out, false))
        })
}

fn git_output(repo: &Path, args: &[&str], timeout: Duration) -> Result<Vec<u8>, ()> {
    if timeout.is_zero() {
        return Err(());
    }
    let mut child = Command::new("git")
        .args(args)
        .current_dir(repo)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_INDEX_FILE")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| ())?;
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(());
    };
    let (send, receive) = mpsc::sync_channel(1);
    let start = Instant::now();
    if thread::Builder::new()
        .spawn(move || {
            let mut bytes = Vec::new();
            let result = stdout.take(MAX_GIT_BYTES + 1).read_to_end(&mut bytes);
            let _ = send.send(result.map(|_| bytes));
        })
        .is_err()
    {
        let _ = child.kill();
        let _ = child.wait();
        return Err(());
    }
    if let Ok(Ok(output)) = receive.recv_timeout(timeout)
        && output.len() as u64 <= MAX_GIT_BYTES
    {
        while start.elapsed() < timeout {
            match child.try_wait() {
                Ok(Some(status)) => return status.success().then_some(output).ok_or(()),
                Ok(None) => thread::sleep(Duration::from_millis(2)),
                Err(_) => break,
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    Err(())
}

fn parse_worktrees(out: &[u8], nul: bool) -> Vec<ReportedWorktree> {
    let mut parsed = Vec::new();
    let delimiter = if nul { 0 } else { b'\n' };
    for line in out.split(|b| *b == delimiter) {
        let line = if nul {
            line
        } else {
            line.strip_suffix(b"\r").unwrap_or(line)
        };
        if let Some(raw) = line.strip_prefix(b"worktree ") {
            if parsed.len() == MAX_WORKTREES {
                break;
            }
            // Older porcelain quotes unusual paths when -z is unavailable; do
            // not interpret a C-quoted string as an authorized path.
            let raw = if !nul && raw.starts_with(b"\"") {
                b""
            } else {
                raw
            };
            let path = match std::str::from_utf8(raw) {
                Ok(s) => PathBuf::from(s),
                Err(_) => PathBuf::new(),
            };
            parsed.push(ReportedWorktree {
                path,
                branch: None,
                is_main: parsed.is_empty(),
                unusable: raw.is_empty(),
            });
        } else if let Some(item) = parsed.last_mut() {
            if let Some(text) = line.strip_prefix(b"branch refs/heads/") {
                item.branch = std::str::from_utf8(text).ok().map(str::to_owned);
            } else if line == b"bare" || line == b"prunable" || line.starts_with(b"prunable ") {
                item.unusable = true;
            }
        }
    }
    parsed
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;
    use std::process::Output;

    fn run_git(repo: &Path, args: &[&str]) -> Output {
        let result = Command::new("git")
            .args(args)
            .current_dir(repo)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_COMMON_DIR")
            .env_remove("GIT_INDEX_FILE")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", repo.join(".no-global-config"))
            .env("GIT_TERMINAL_PROMPT", "0")
            .output()
            .expect("installed Git");
        assert!(
            result.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        result
    }

    fn repository(path: &Path) {
        fs::create_dir_all(path).unwrap();
        run_git(path, &["init", "--quiet"]);
        run_git(path, &["symbolic-ref", "HEAD", "refs/heads/main"]);
        fs::write(path.join("tracked.txt"), "fixture\n").unwrap();
        run_git(path, &["add", "tracked.txt"]);
        run_git(
            path,
            &[
                "-c",
                "user.name=Lynx Test",
                "-c",
                "user.email=lynx@example.invalid",
                "-c",
                "commit.gpgSign=false",
                "commit",
                "--quiet",
                "-m",
                "fixture",
            ],
        );
    }

    /// Extract current SQL literals without compiling or importing the real migration module;
    /// the executable must never gain a migration entry point as a side effect of adapter tests.
    fn migration_literals() -> Vec<String> {
        let file = include_str!("../../../src-tauri/src/persistence/schema_migrations.rs");
        let (_, array) = file.split_once("const MIGRATIONS: &[&str] = &[").unwrap();
        let (array, _) = array.split_once("\n];").unwrap();
        let mut cursor = array.chars().peekable();
        let mut sql = Vec::new();
        while let Some(c) = cursor.next() {
            match c {
                '/' if cursor.peek() == Some(&'/') => {
                    for comment in cursor.by_ref() {
                        if comment == '\n' {
                            break;
                        }
                    }
                }
                '"' => {
                    let mut literal = String::from('"');
                    while let Some(c) = cursor.next() {
                        match c {
                            '\n' => literal.push_str("\\n"),
                            '\r' => literal.push_str("\\r"),
                            '\t' => literal.push_str("\\t"),
                            '\\' => {
                                literal.push('\\');
                                literal.push(cursor.next().unwrap());
                            }
                            '"' => {
                                literal.push('"');
                                break;
                            }
                            c => literal.push(c),
                        }
                    }
                    sql.push(serde_json::from_str(&literal).expect("desktop SQL literal"));
                }
                _ => {}
            }
        }
        assert!(!sql.is_empty());
        sql
    }

    fn database(path: &Path, versions: usize) -> Connection {
        let db = Connection::open(path).unwrap();
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;")
            .unwrap();
        for (idx, sql) in migration_literals().iter().take(versions).enumerate() {
            db.execute_batch(sql)
                .unwrap_or_else(|e| panic!("desktop schema {}: {e}", idx + 1));
            db.pragma_update(None, "user_version", idx as i64 + 1)
                .unwrap();
        }
        db
    }

    #[test]
    fn imports_current_schema_and_existing_git_worktrees_without_writes() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo #01");
        let child = dir.path().join("branch with space");
        repository(&repo);
        run_git(
            &repo,
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                "feature/ux",
                child.to_str().unwrap(),
            ],
        );
        let db_path = dir.path().join(if cfg!(windows) {
            "app#1.db"
        } else {
            "app?draft#1.db"
        });
        let db = database(&db_path, usize::MAX);
        db.execute(
            "INSERT INTO folders (id,name,created_at) VALUES ('ws','Work',1)",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO repos (id,name,path,folder_id,created_at)
                    VALUES ('r','Lynx',?1,'ws',1)",
            [repo.to_str().unwrap()],
        )
        .unwrap();
        db.execute(
            "INSERT INTO repos (id,name,path,created_at)
                    VALUES ('stale','Missing',?1,2)",
            [dir.path().join("gone").to_str().unwrap()],
        )
        .unwrap();
        db.execute(
            "INSERT INTO worktree_meta (path,base_ref,created_at) VALUES (?1,'main',1)",
            [child.to_str().unwrap()],
        )
        .unwrap();
        db.execute(
            "INSERT INTO team_members (id,worktree,kind,role,harness,task_state)
                    VALUES ('m',?1,'agent','Reviewer','codex','pending')",
            [child.to_str().unwrap()],
        )
        .unwrap();
        db.execute(
            "INSERT INTO team_members (id,worktree,kind,role,bot_id)
                    VALUES ('bot-card',?1,'bot','Coordinator','opaque-bot-id')",
            [repo.to_str().unwrap()],
        )
        .unwrap();
        db.execute(
            "INSERT INTO team_notes (worktree,name,content) VALUES (?1,'Spec','# Behavior')",
            [child.to_str().unwrap()],
        )
        .unwrap();
        db.execute(
            "INSERT INTO team_notes (worktree,name,content) VALUES (?1,'Orphan',
                    'not in an imported worktree')",
            [dir.path().join("retired").to_str().unwrap()],
        )
        .unwrap();
        db.execute(
            "INSERT INTO team_messages (id,member_id,kind,body,created_at)
                    VALUES ('msg','m','done','PRIVATE_TRANSCRIPT',1)",
            [],
        )
        .unwrap();
        drop(db);

        let before = fs::read(&db_path).unwrap();
        let got = LegacySnapshot::read(&db_path).unwrap();
        assert_eq!(got.schema_version as usize, migration_literals().len());
        assert_eq!(got.folders[0].id, "ws");
        assert_eq!(got.projects.len(), 1);
        let project = &got.projects[0];
        assert_eq!(project.folder_id.as_deref(), Some("ws"));
        assert_eq!(project.worktrees.len(), 2);
        assert!(project.worktrees[0].is_main);
        assert_eq!(project.worktrees[1].branch.as_deref(), Some("feature/ux"));
        assert_eq!(project.worktrees[1].base_ref.as_deref(), Some("main"));
        assert_eq!(got.members.len(), 2);
        assert_eq!(got.members[0].task_state.as_deref(), Some("pending"));
        assert_eq!(got.members[1].role, "Coordinator");
        assert_eq!(got.notes.len(), 1);
        assert_eq!(got.notes[0].markdown, "# Behavior");
        assert!(!format!("{got:?}").contains("PRIVATE_TRANSCRIPT"));
        assert!(!format!("{got:?}").contains("opaque-bot-id"));
        assert!(
            got.warnings
                .iter()
                .any(|w| w.contains("missing or unreadable Git"))
        );
        assert_eq!(fs::read(&db_path).unwrap(), before);
        assert!(!has_pending_journal(&db_path).unwrap());
        let mut shm = db_path.as_os_str().to_os_string();
        shm.push("-shm");
        assert!(!PathBuf::from(shm).exists());
    }

    #[test]
    fn older_version_without_teams_or_groups_is_not_migrated() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("project");
        repository(&repo);
        let db_path = dir.path().join("old.db");
        let db = database(&db_path, 1);
        db.execute(
            "INSERT INTO repos (id,name,path,created_at) VALUES ('r','Repo',?1,1)",
            [repo.to_str().unwrap()],
        )
        .unwrap();
        drop(db);
        let before = fs::read(&db_path).unwrap();
        let got = LegacySnapshot::read(&db_path).unwrap();
        assert_eq!(got.schema_version, 1);
        assert!(got.folders.is_empty() && got.members.is_empty() && got.notes.is_empty());
        assert_eq!(got.projects[0].worktrees[0].branch.as_deref(), Some("main"));
        assert_eq!(fs::read(&db_path).unwrap(), before);
    }

    #[test]
    fn discovers_linked_projects_with_desktop_ids_and_honors_exclusions() {
        let dir = tempfile::tempdir().unwrap();
        let linked = dir.path().join("Code");
        let nested = linked.join("team");
        let include = nested.join("include");
        let excluded = nested.join("excluded");
        repository(&include);
        repository(&excluded);
        repository(&linked.join(".hidden").join("private"));
        let db_path = dir.path().join("app.db");
        let db = database(&db_path, usize::MAX);
        db.execute(
            "INSERT INTO folders (id,name,source_path,created_at) VALUES ('ws','Work',?1,1)",
            [linked.to_str().unwrap()],
        )
        .unwrap();
        db.execute(
            "INSERT INTO linked_exclusions (root_id,path) VALUES ('ws',?1)",
            [excluded.to_str().unwrap()],
        )
        .unwrap();
        drop(db);
        let got = LegacySnapshot::read(&db_path).unwrap();
        assert_eq!(got.projects.len(), 1);
        assert_eq!(got.projects[0].id, linked_id(&include));
        assert_eq!(
            got.projects[0].folder_id.as_deref(),
            Some(linked_id(&nested).as_str())
        );
        assert_eq!(got.folders[1].parent_id.as_deref(), Some("ws"));
    }

    #[test]
    fn refuses_pending_wal_and_leaves_both_files_intact() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("hot.db");
        let wal = dir.path().join("hot.db-wal");
        let db = database(&db_path, 1);
        db.execute(
            "INSERT INTO repos (id,name,path,created_at) VALUES ('r','Pending','/new',1)",
            [],
        )
        .unwrap();
        let old_db = fs::read(&db_path).unwrap();
        let old_wal = fs::read(&wal).unwrap();
        assert!(matches!(
            LegacySnapshot::read(&db_path),
            Err(LegacyError::Uncheckpointed)
        ));
        assert_eq!(fs::read(&db_path).unwrap(), old_db);
        assert_eq!(fs::read(&wal).unwrap(), old_wal);
    }

    #[test]
    fn missing_corrupt_and_unrelated_databases_are_not_recreated() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("missing.db");
        assert!(matches!(
            LegacySnapshot::read(&db),
            Err(LegacyError::Missing)
        ));
        assert!(!db.exists());
        fs::write(&db, b"not SQLite").unwrap();
        assert!(matches!(
            LegacySnapshot::read(&db),
            Err(LegacyError::Sql(_))
        ));
        assert_eq!(fs::read(&db).unwrap(), b"not SQLite");
        fs::remove_file(&db).unwrap();
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch("CREATE TABLE arbitrary (secret TEXT);")
            .unwrap();
        drop(conn);
        assert!(matches!(
            LegacySnapshot::read(&db),
            Err(LegacyError::Unsupported)
        ));
    }

    #[test]
    fn notes_are_bounded_by_bytes_and_never_split_a_unicode_character() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("project");
        repository(&repo);
        let db_path = dir.path().join("app.db");
        let db = database(&db_path, usize::MAX);
        db.execute(
            "INSERT INTO repos (id,name,path,created_at) VALUES ('r','Repo',?1,1)",
            [repo.to_str().unwrap()],
        )
        .unwrap();
        let initial = "a".repeat(MAX_NOTE_BYTES - 2);
        let long = format!("{initial}🧪end");
        db.execute(
            "INSERT INTO team_notes (worktree,name,content) VALUES (?1,'Long',?2)",
            params![repo.to_str().unwrap(), long],
        )
        .unwrap();
        drop(db);
        let got = LegacySnapshot::read(&db_path).unwrap();
        assert!(got.notes[0].truncated);
        assert_eq!(got.notes[0].markdown, initial);
    }

    #[test]
    fn retired_worktrees_cannot_crowd_out_live_workspace_notes() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("project");
        repository(&repo);
        let db_path = dir.path().join("app.db");
        let db = database(&db_path, usize::MAX);
        db.execute(
            "INSERT INTO repos (id,name,path,created_at) VALUES ('r','Repo',?1,1)",
            [repo.to_str().unwrap()],
        )
        .unwrap();
        for index in 0..MAX_NOTES + 1 {
            db.execute(
                "INSERT INTO team_notes (worktree,name,content) VALUES ('/retired',?1,'old')",
                [format!("Old note {index}")],
            )
            .unwrap();
        }
        db.execute(
            "INSERT INTO team_notes (worktree,name,content) VALUES (?1,'Current','in scope')",
            [repo.to_str().unwrap()],
        )
        .unwrap();
        drop(db);
        let got = LegacySnapshot::read(&db_path).unwrap();
        assert_eq!(got.notes.len(), 1);
        assert_eq!(got.notes[0].name, "Current");
        assert!(
            !got.warnings
                .iter()
                .any(|warning| warning.contains("notes were limited"))
        );
    }

    #[test]
    fn nul_porcelain_does_not_split_newlines_or_quotes_inside_paths() {
        let result = parse_worktrees(
            &b"worktree /tmp/where \"quotes\"\nfit\0branch refs/heads/main\0\0worktree /tmp/gone\0prunable reason\0\0"[..],
            true,
        );
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].path, Path::new("/tmp/where \"quotes\"\nfit"));
        assert_eq!(result[0].branch.as_deref(), Some("main"));
        assert!(result[1].unusable);
    }
}

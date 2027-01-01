//! Forward-only schema migrations, tracked with SQLite's `user_version`.
//! Never edit a released migration: append a new one.

use rusqlite::Connection;

const MIGRATIONS: &[&str] = &[
    // 1: repos and what the app remembers about their worktrees
    "CREATE TABLE repos (
         id         TEXT PRIMARY KEY,
         name       TEXT NOT NULL,
         path       TEXT NOT NULL UNIQUE,
         created_at INTEGER NOT NULL
     );
     CREATE TABLE worktree_meta (
         repo_id    TEXT NOT NULL REFERENCES repos(id) ON DELETE CASCADE,
         path       TEXT NOT NULL,
         base_ref   TEXT NOT NULL,
         created_at INTEGER NOT NULL,
         PRIMARY KEY (repo_id, path)
     );",
    // 2: folders that group repos and other folders. A repo without a folder is at the top level.
    "CREATE TABLE folders (
         id         TEXT PRIMARY KEY,
         name       TEXT NOT NULL,
         parent_id  TEXT REFERENCES folders(id),
         collapsed  INTEGER NOT NULL DEFAULT 0,
         created_at INTEGER NOT NULL
     );
     ALTER TABLE repos ADD COLUMN folder_id TEXT REFERENCES folders(id);",
    // 3: folders linked to a directory on disk. The scan finds repos and folders under it and
    // marks them with the linked folder's id; `linked_exclusions` remembers the repos the user
    // removed so the next scan does not bring them back.
    "ALTER TABLE folders ADD COLUMN source_path TEXT;
     ALTER TABLE folders ADD COLUMN linked_root_id TEXT;
     ALTER TABLE folders ADD COLUMN missing INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE repos ADD COLUMN linked_root_id TEXT;
     ALTER TABLE repos ADD COLUMN missing INTEGER NOT NULL DEFAULT 0;
     CREATE UNIQUE INDEX folders_source_path ON folders(source_path) WHERE source_path IS NOT NULL;
     CREATE TABLE linked_exclusions (
         root_id TEXT NOT NULL,
         path    TEXT NOT NULL,
         PRIMARY KEY (root_id, path)
     );",
    // 8: the terminal sessions the app knows, so they can be reattached or resumed after a restart
    "CREATE TABLE terminal_sessions (
         id            TEXT PRIMARY KEY,
         worktree_path TEXT NOT NULL,
         harness       TEXT,
         command       TEXT,
         shell         TEXT NOT NULL,
         resume_id     TEXT,
         started_at    INTEGER NOT NULL,
         ended_at      INTEGER,
         exit_code     INTEGER
     );
     CREATE INDEX terminal_sessions_worktree ON terminal_sessions (worktree_path);",
    // 9: orchestration runs, their tasks, and the workers (dispatches) started for the tasks
    "CREATE TABLE orchestration_runs (
         id                  TEXT PRIMARY KEY,
         coordinator_session TEXT NOT NULL,
         worktree_path       TEXT NOT NULL,
         title               TEXT NOT NULL,
         state               TEXT NOT NULL,
         budget              TEXT,
         created_at          INTEGER NOT NULL
     );
     CREATE INDEX orchestration_runs_session ON orchestration_runs (coordinator_session);
     CREATE TABLE orchestration_tasks (
         id         TEXT PRIMARY KEY,
         run_id     TEXT NOT NULL REFERENCES orchestration_runs (id),
         spec       TEXT NOT NULL,
         depends_on TEXT NOT NULL,
         state      TEXT NOT NULL,
         created_at INTEGER NOT NULL
     );
     CREATE TABLE orchestration_dispatches (
         id            TEXT PRIMARY KEY,
         run_id        TEXT NOT NULL REFERENCES orchestration_runs (id),
         task_id       TEXT NOT NULL REFERENCES orchestration_tasks (id),
         session_id    TEXT NOT NULL,
         worktree_path TEXT NOT NULL,
         harness       TEXT NOT NULL,
         state         TEXT NOT NULL,
         started_at    INTEGER NOT NULL
     );
     CREATE INDEX orchestration_dispatches_session ON orchestration_dispatches (session_id);",
    // 10: what workers send to their coordinator (reports, and what the app noticed), until it is read
    "CREATE TABLE orchestration_messages (
         id          TEXT PRIMARY KEY,
         run_id      TEXT NOT NULL REFERENCES orchestration_runs (id),
         dispatch_id TEXT,
         task_id     TEXT,
         kind        TEXT NOT NULL,
         body        TEXT NOT NULL,
         unread      INTEGER NOT NULL DEFAULT 1,
         created_at  INTEGER NOT NULL
     );
     CREATE INDEX orchestration_messages_unread ON orchestration_messages (run_id, unread);",
    // Runs keep no approval state or budget: the user's orchestration settings decide instead.
    "ALTER TABLE orchestration_runs DROP COLUMN state;
     ALTER TABLE orchestration_runs DROP COLUMN budget;",
    // The team: runs with their members, and the lines of conversation between members. Who may
    // orchestrate whom is checked by the team rules; these checks keep a row from being half-formed.
    "CREATE TABLE team_runs (
         id    TEXT PRIMARY KEY,
         title TEXT NOT NULL
     );
     CREATE TABLE team_members (
         id           TEXT PRIMARY KEY,
         run_id       TEXT NOT NULL REFERENCES team_runs (id) ON DELETE CASCADE,
         kind         TEXT NOT NULL CHECK (kind IN ('agent', 'bot')),
         role         TEXT NOT NULL,
         harness      TEXT,
         bot_id       TEXT,
         parent_id    TEXT REFERENCES team_members (id) ON DELETE SET NULL,
         orchestrator INTEGER NOT NULL DEFAULT 0,
         task         TEXT NOT NULL DEFAULT '',
         acceptance   TEXT NOT NULL DEFAULT '',
         CHECK (
             (kind = 'agent' AND harness IS NOT NULL AND bot_id IS NULL)
             OR (kind = 'bot' AND harness IS NULL AND bot_id IS NOT NULL)
         ),
         CHECK (parent_id IS NULL OR parent_id <> id)
     );
     CREATE TABLE team_pairs (
         a TEXT NOT NULL REFERENCES team_members (id) ON DELETE CASCADE,
         b TEXT NOT NULL REFERENCES team_members (id) ON DELETE CASCADE,
         PRIMARY KEY (a, b),
         CHECK (a < b)
     );",
    // The agents' place: the worktree an agent works in and the terminal session it runs in. Only an
    // agent has either, and a session needs a worktree; the checks keep a row from being half-formed.
    "ALTER TABLE team_members ADD COLUMN worktree TEXT
         CHECK (worktree IS NULL OR (kind = 'agent' AND worktree <> ''));
     ALTER TABLE team_members ADD COLUMN session_id TEXT
         CHECK (
             session_id IS NULL
             OR (kind = 'agent' AND session_id <> '' AND worktree IS NOT NULL)
         );",
    // The team is one per worktree: runs go, and every member names the worktree whose team it is in.
    // The team is unreleased, so its rows from the run schema are dropped, not moved. Pairs go first,
    // since they point at members.
    "DROP TABLE team_pairs;
     DROP TABLE team_members;
     DROP TABLE team_runs;
     CREATE TABLE team_members (
         id           TEXT PRIMARY KEY,
         worktree     TEXT NOT NULL CHECK (worktree <> ''),
         kind         TEXT NOT NULL CHECK (kind IN ('agent', 'bot')),
         role         TEXT NOT NULL,
         harness      TEXT,
         bot_id       TEXT,
         parent_id    TEXT REFERENCES team_members (id) ON DELETE SET NULL,
         orchestrator INTEGER NOT NULL DEFAULT 0,
         task         TEXT NOT NULL DEFAULT '',
         acceptance   TEXT NOT NULL DEFAULT '',
         session_id   TEXT CHECK (session_id IS NULL OR (kind = 'agent' AND session_id <> '')),
         CHECK (
             (kind = 'agent' AND harness IS NOT NULL AND bot_id IS NULL)
             OR (kind = 'bot' AND harness IS NULL AND bot_id IS NOT NULL)
         ),
         CHECK (parent_id IS NULL OR parent_id <> id)
     );
     CREATE TABLE team_pairs (
         a TEXT NOT NULL REFERENCES team_members (id) ON DELETE CASCADE,
         b TEXT NOT NULL REFERENCES team_members (id) ON DELETE CASCADE,
         PRIMARY KEY (a, b),
         CHECK (a < b)
     );",
    // Whether a member's branch is open in the team tree, kept with the team so it is the same on every screen.
    "ALTER TABLE team_members ADD COLUMN expanded INTEGER NOT NULL DEFAULT 0 CHECK (expanded IN (0, 1));",
    // The team does the work: a member given a task is the worker that does it, so the run tables go. A member
    // may have no agent yet (it is not started), and it keeps its task, its state and what it waits for. SQLite
    // cannot change a CHECK in place, so the members and their lines are copied into new tables and renamed.
    "CREATE TABLE team_members_next (
         id                 TEXT PRIMARY KEY,
         worktree           TEXT NOT NULL CHECK (worktree <> ''),
         kind               TEXT NOT NULL CHECK (kind IN ('agent', 'bot')),
         role               TEXT NOT NULL,
         harness            TEXT,
         bot_id             TEXT,
         parent_id          TEXT REFERENCES team_members_next (id) ON DELETE SET NULL,
         orchestrator       INTEGER NOT NULL DEFAULT 0,
         task               TEXT NOT NULL DEFAULT '',
         acceptance         TEXT NOT NULL DEFAULT '',
         session_id         TEXT CHECK (session_id IS NULL OR (kind = 'agent' AND session_id <> '')),
         expanded           INTEGER NOT NULL DEFAULT 0 CHECK (expanded IN (0, 1)),
         task_state         TEXT CHECK (
             task_state IS NULL
             OR (kind = 'agent' AND task_state IN ('pending', 'running', 'done', 'failed', 'cancelled'))
         ),
         dispatch_state     TEXT CHECK (
             dispatch_state IS NULL
             OR (kind = 'agent' AND session_id IS NOT NULL AND dispatch_state IN ('running', 'stopped'))
         ),
         execution_worktree TEXT CHECK (
             execution_worktree IS NULL OR (kind = 'agent' AND execution_worktree <> '')
         ),
         notify_session     TEXT CHECK (notify_session IS NULL OR notify_session <> ''),
         CHECK (
             (kind = 'agent' AND bot_id IS NULL)
             OR (kind = 'bot' AND harness IS NULL AND bot_id IS NOT NULL)
         ),
         CHECK (parent_id IS NULL OR parent_id <> id)
     );
     INSERT INTO team_members_next (
         id, worktree, kind, role, harness, bot_id, parent_id, orchestrator, task, acceptance,
         session_id, expanded, task_state
     )
     SELECT id, worktree, kind, role, harness, bot_id, parent_id, orchestrator, task, acceptance,
            session_id, expanded,
            CASE WHEN kind = 'agent' AND parent_id IS NOT NULL THEN 'pending' END
     FROM team_members ORDER BY rowid;
     CREATE TABLE team_pairs_next (
         a TEXT NOT NULL REFERENCES team_members_next (id) ON DELETE CASCADE,
         b TEXT NOT NULL REFERENCES team_members_next (id) ON DELETE CASCADE,
         PRIMARY KEY (a, b),
         CHECK (a < b)
     );
     INSERT INTO team_pairs_next (a, b) SELECT a, b FROM team_pairs;
     DROP TABLE team_pairs;
     DROP TABLE team_members;
     ALTER TABLE team_members_next RENAME TO team_members;
     ALTER TABLE team_pairs_next RENAME TO team_pairs;
     CREATE TABLE team_dependencies (
         member_id  TEXT NOT NULL REFERENCES team_members (id) ON DELETE CASCADE,
         depends_on TEXT NOT NULL REFERENCES team_members (id) ON DELETE CASCADE,
         PRIMARY KEY (member_id, depends_on),
         CHECK (member_id <> depends_on)
     );
     CREATE TABLE team_messages (
         id         TEXT PRIMARY KEY,
         member_id  TEXT NOT NULL REFERENCES team_members (id) ON DELETE CASCADE,
         kind       TEXT NOT NULL CHECK (kind IN ('done', 'failed', 'noReport', 'needsYou')),
         body       TEXT NOT NULL,
         unread     INTEGER NOT NULL DEFAULT 1 CHECK (unread IN (0, 1)),
         created_at INTEGER NOT NULL
     );
     CREATE INDEX team_messages_member ON team_messages (member_id, unread);
     DROP TABLE orchestration_messages;
     DROP TABLE orchestration_dispatches;
     DROP TABLE orchestration_tasks;
     DROP TABLE orchestration_runs;",
    // Role presets (a name and the prompt a worker of that role reads) and the notes a team shares, by worktree.
    "CREATE TABLE team_roles (
         name   TEXT NOT NULL PRIMARY KEY COLLATE NOCASE,
         prompt TEXT NOT NULL
     );
     CREATE TABLE team_notes (
         worktree TEXT NOT NULL,
         name     TEXT NOT NULL COLLATE NOCASE,
         content  TEXT NOT NULL,
         PRIMARY KEY (worktree, name)
     );",
    // Questions and answers between members. A line keeps who sent it and who receives it; reports and notices
    // have neither. SQLite cannot change a CHECK in place, so the lines are copied into a new table and renamed.
    "CREATE TABLE team_messages_next (
         id             TEXT PRIMARY KEY,
         member_id      TEXT NOT NULL REFERENCES team_members (id) ON DELETE CASCADE,
         kind           TEXT NOT NULL CHECK (
             kind IN ('done', 'failed', 'noReport', 'needsYou', 'question', 'answer')
         ),
         body           TEXT NOT NULL,
         unread         INTEGER NOT NULL DEFAULT 1 CHECK (unread IN (0, 1)),
         created_at     INTEGER NOT NULL,
         from_member_id TEXT REFERENCES team_members (id) ON DELETE CASCADE,
         to_member_id   TEXT REFERENCES team_members (id) ON DELETE CASCADE,
         CHECK (kind IN ('question', 'answer') OR (from_member_id IS NULL AND to_member_id IS NULL)),
         CHECK (
             kind NOT IN ('question', 'answer')
             OR (from_member_id IS NOT NULL AND to_member_id IS NOT NULL)
         )
     );
     INSERT INTO team_messages_next (id, member_id, kind, body, unread, created_at)
     SELECT id, member_id, kind, body, unread, created_at FROM team_messages ORDER BY rowid;
     DROP TABLE team_messages;
     ALTER TABLE team_messages_next RENAME TO team_messages;
     CREATE INDEX team_messages_member ON team_messages (member_id, unread);
     -- 1 when the member's worker starts only once its team is released; 0, as before, when it starts at once.
     ALTER TABLE team_members ADD COLUMN start_when_released INTEGER NOT NULL DEFAULT 0
         CHECK (start_when_released IN (0, 1));",
    // 1 when the session was open at quit, so it comes back restorable; agent_title is the name the agent keeps.
    "ALTER TABLE terminal_sessions ADD COLUMN open_at_quit INTEGER NOT NULL DEFAULT 0
         CHECK (open_at_quit IN (0, 1));
     ALTER TABLE terminal_sessions ADD COLUMN agent_title TEXT;",
    // A note linked to members of its worktree's team: context for them, and nothing they start. The composite keys
    // keep a link inside one team, and a link goes with its note or with its member.
    "CREATE UNIQUE INDEX team_members_in_worktree ON team_members (worktree, id);
     CREATE TABLE team_note_members (
         worktree  TEXT NOT NULL,
         note      TEXT NOT NULL COLLATE NOCASE,
         member_id TEXT NOT NULL,
         PRIMARY KEY (worktree, note, member_id),
         FOREIGN KEY (worktree, note) REFERENCES team_notes (worktree, name) ON DELETE CASCADE,
         FOREIGN KEY (worktree, member_id) REFERENCES team_members (worktree, id) ON DELETE CASCADE
     );
     CREATE INDEX team_note_members_member ON team_note_members (member_id);",
    // What the turn that ended with a message changed, as JSON. One row per message, gone with it.
    "CREATE TABLE team_turn_changes (
         message_id TEXT PRIMARY KEY REFERENCES team_messages (id) ON DELETE CASCADE,
         changes    TEXT NOT NULL CHECK (changes <> '')
     );",
    // The questions between members, each with its state. Only what the app can verify is a state; the rest of the
    // history stays in `team_messages`, where the questions kept before this table are.
    "CREATE TABLE team_queries (
         id            TEXT PRIMARY KEY,
         worktree      TEXT NOT NULL,
         asker_id      TEXT NOT NULL REFERENCES team_members (id) ON DELETE CASCADE,
         target_id     TEXT NOT NULL REFERENCES team_members (id) ON DELETE CASCADE,
         state         TEXT NOT NULL CHECK (state IN ('waiting', 'answered', 'endedWithoutAnswer')),
         question      TEXT NOT NULL,
         answer        TEXT,
         report_asked  INTEGER NOT NULL DEFAULT 0 CHECK (report_asked IN (0, 1)),
         created_at    INTEGER NOT NULL,
         answered_at   INTEGER,
         CHECK (state <> 'answered' OR answer IS NOT NULL)
     );
     CREATE INDEX team_queries_target ON team_queries (target_id, state);",
    // A terminal session belongs to one member at most. A duplicate left by the old screen's adoption keeps the
    // member running a worker on it, else the oldest; the others lose the session and their worker, and a task
    // still running with no worker becomes cancelled. Then the index refuses a second owner.
    "WITH ranked AS (
         SELECT rowid AS member_row, ROW_NUMBER() OVER (
             PARTITION BY session_id
             ORDER BY (dispatch_state IS 'running') DESC, rowid
         ) AS place
         FROM team_members
         WHERE session_id IS NOT NULL
     )
     UPDATE team_members
     SET session_id = NULL,
         dispatch_state = NULL,
         task_state = CASE WHEN task_state = 'running' THEN 'cancelled' ELSE task_state END
     WHERE rowid IN (SELECT member_row FROM ranked WHERE place > 1);
     CREATE UNIQUE INDEX team_members_one_session ON team_members (session_id) WHERE session_id IS NOT NULL;",
    // Linked folders stop storing what they find: the disk is read on each load. Worktree metadata is
    // keyed by the worktree path, so it no longer needs a repo row (its rows are copied before any repo
    // row goes). If two repo rows recorded the same worktree, keep its latest metadata. Folders and repos
    // a linked folder made are removed; the user's own rows under them move up to the linked folder.
    // This includes other linked roots, which keep their paths in `source_path`.
    "CREATE TABLE worktree_meta_next (
         path       TEXT PRIMARY KEY,
         base_ref   TEXT NOT NULL,
         created_at INTEGER NOT NULL
     );
     WITH ranked AS (
         SELECT path, base_ref, created_at, ROW_NUMBER() OVER (
             PARTITION BY path ORDER BY created_at DESC, rowid DESC
         ) AS place
         FROM worktree_meta
     )
     INSERT INTO worktree_meta_next (path, base_ref, created_at)
         SELECT path, base_ref, created_at FROM ranked WHERE place = 1;
     DROP TABLE worktree_meta;
     ALTER TABLE worktree_meta_next RENAME TO worktree_meta;
     UPDATE folders SET parent_id = (SELECT p.linked_root_id FROM folders p WHERE p.id = folders.parent_id)
         WHERE (linked_root_id IS NULL OR linked_root_id = id)
           AND parent_id IN (SELECT id FROM folders WHERE linked_root_id IS NOT NULL AND linked_root_id <> id);
     UPDATE repos SET folder_id = (SELECT f.linked_root_id FROM folders f WHERE f.id = repos.folder_id)
         WHERE linked_root_id IS NULL
           AND folder_id IN (SELECT id FROM folders WHERE linked_root_id IS NOT NULL AND linked_root_id <> id);
     DELETE FROM repos WHERE linked_root_id IS NOT NULL;
     DELETE FROM folders WHERE linked_root_id IS NOT NULL AND linked_root_id <> id;
     ALTER TABLE folders DROP COLUMN linked_root_id;
     ALTER TABLE folders DROP COLUMN missing;
     ALTER TABLE repos DROP COLUMN linked_root_id;
     ALTER TABLE repos DROP COLUMN missing;",
    // Keep only whether there is unsent input in a daemon-owned terminal, never the input itself.
    "ALTER TABLE terminal_sessions ADD COLUMN input_draft INTEGER NOT NULL DEFAULT 0;",
    // Linked and remote projects are projected views, not rows in the repos table.
    "CREATE TABLE sidebar_icons (
         kind      TEXT NOT NULL CHECK (kind IN ('project', 'host')),
         target_id TEXT NOT NULL,
         png       BLOB NOT NULL CHECK (length(png) BETWEEN 1 AND 49152),
         PRIMARY KEY (kind, target_id)
     ) WITHOUT ROWID;",
    REMOTE_REGISTRY,
    TEAM_WORK_HISTORY,
    // Native work windows, their geometry and the claims each one owns.
    "CREATE TABLE app_windows (
         label        TEXT PRIMARY KEY,
         number       INTEGER NOT NULL UNIQUE,
         parent_label TEXT REFERENCES app_windows(label) ON DELETE SET NULL,
         x            INTEGER,
         y            INTEGER,
         width        INTEGER CHECK (width IS NULL OR width > 0),
         height       INTEGER CHECK (height IS NULL OR height > 0),
         created_at   INTEGER NOT NULL,
         CHECK ((label = 'main' AND number = 1) OR (label <> 'main' AND number >= 2))
     );
     CREATE TABLE window_claims (
         kind  TEXT NOT NULL CHECK (kind IN ('workspace', 'project', 'worktree', 'terminal', 'bot')),
         id    TEXT NOT NULL CHECK (id <> ''),
         label TEXT NOT NULL REFERENCES app_windows(label) ON DELETE CASCADE,
         PRIMARY KEY (kind, id)
     );
     CREATE INDEX window_claims_label ON window_claims (label);",
    // Persistent logical browser instances and their multi-tab layout. Stable string ids are kept
    // apart from the live engine PageId; no secrets, cookies, page content or agent access are stored.
    "CREATE TABLE browser_instances (
         id              TEXT PRIMARY KEY,
         owner_kind      TEXT NOT NULL CHECK (owner_kind IN ('personal', 'workspace', 'bot')),
         owner_id        TEXT NOT NULL DEFAULT '',
         title           TEXT NOT NULL DEFAULT '',
         profile_id      TEXT NOT NULL DEFAULT 'default',
         selected_tab_id TEXT,
         agent_tab_id    TEXT,
         created_at      INTEGER NOT NULL,
         updated_at      INTEGER NOT NULL,
         CHECK (
             (owner_kind = 'personal' AND owner_id = '')
             OR (owner_kind <> 'personal' AND owner_id <> '')
         ),
         CHECK (owner_kind <> 'personal' OR agent_tab_id IS NULL)
     );
     CREATE TABLE browser_tabs (
         id          TEXT PRIMARY KEY,
         instance_id TEXT NOT NULL REFERENCES browser_instances(id) ON DELETE CASCADE,
         position    INTEGER NOT NULL DEFAULT 0 CHECK (position >= 0),
         title       TEXT NOT NULL DEFAULT '',
         url         TEXT NOT NULL DEFAULT '',
         created_at  INTEGER NOT NULL,
         updated_at  INTEGER NOT NULL
     );
     CREATE INDEX browser_tabs_instance ON browser_tabs(instance_id, position);",
    // Sanitized navigation history scoped by opaque owner/profile identity. No page contents,
    // cookies, passwords, query strings or temporary-profile rows are stored.
    "CREATE TABLE browser_history (
         profile_key TEXT NOT NULL CHECK (length(profile_key) = 64),
         url         TEXT NOT NULL,
         title       TEXT NOT NULL DEFAULT '',
         visited_at  INTEGER NOT NULL CHECK (visited_at >= 0),
         visits      INTEGER NOT NULL DEFAULT 1 CHECK (visits > 0),
         visit_order INTEGER NOT NULL DEFAULT 0,
         PRIMARY KEY (profile_key, url)
     );
     CREATE INDEX browser_history_recent
         ON browser_history(profile_key, visited_at DESC, visit_order DESC);",
    // Only the user's per-node opt-in is stored here. Role profiles belong to the worktree.
    "CREATE TABLE team_role_profiles (
         member_id TEXT PRIMARY KEY REFERENCES team_members(id) ON DELETE CASCADE,
         role_id TEXT NOT NULL,
         revision TEXT NOT NULL
     );",
    // Global or project-owned roles. Linked and SSH projects can have derived IDs;
    // the same registered identity must be used to see or assign a project role.
    "CREATE TABLE team_role_catalog (
         id TEXT PRIMARY KEY,
         name TEXT NOT NULL,
         name_key TEXT NOT NULL,
         instructions TEXT NOT NULL,
         revision TEXT NOT NULL,
         version TEXT NOT NULL,
         project_id TEXT CHECK (project_id IS NULL OR length(project_id) > 0)
     );
     CREATE UNIQUE INDEX team_role_catalog_scope_name
         ON team_role_catalog (COALESCE(project_id, ''), name_key);",
    // Workspaces take an icon too. SQLite cannot widen a CHECK, so the table is rebuilt.
    "CREATE TABLE sidebar_icons_next (
         kind      TEXT NOT NULL CHECK (kind IN ('project', 'host', 'workspace')),
         target_id TEXT NOT NULL,
         png       BLOB NOT NULL CHECK (length(png) BETWEEN 1 AND 49152),
         PRIMARY KEY (kind, target_id)
     ) WITHOUT ROWID;
     INSERT INTO sidebar_icons_next SELECT kind, target_id, png FROM sidebar_icons;
     DROP TABLE sidebar_icons;
     ALTER TABLE sidebar_icons_next RENAME TO sidebar_icons;",
    // Chat conversations: what the screen shows, and the agent's own id that resumes it.
    "CREATE TABLE chats (
         id            TEXT PRIMARY KEY,
         worktree      TEXT NOT NULL,
         agent         TEXT NOT NULL,
         title         TEXT NOT NULL,
         started_at    INTEGER NOT NULL,
         model         TEXT,
         effort        TEXT,
         items         TEXT NOT NULL,
         agent_session TEXT
     );",
    // A conversation is one row per message and per part of an answer, written as it happens.
    // The single-transcript table never shipped, so it is replaced rather than converted.
    "DROP TABLE chats;
     CREATE TABLE chats (
         id            TEXT PRIMARY KEY,
         worktree      TEXT NOT NULL,
         agent         TEXT NOT NULL,
         title         TEXT NOT NULL,
         started_at    INTEGER NOT NULL,
         model         TEXT,
         effort        TEXT,
         agent_session TEXT
     );
     CREATE TABLE chat_messages (
         id         INTEGER PRIMARY KEY,
         chat_id    TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
         role       TEXT NOT NULL CHECK (role IN ('user', 'assistant')),
         created_at INTEGER NOT NULL,
         ended_at   INTEGER
     );
     CREATE INDEX chat_messages_chat ON chat_messages (chat_id, id);
     CREATE TABLE chat_parts (
         message_id INTEGER NOT NULL REFERENCES chat_messages(id) ON DELETE CASCADE,
         ordinal    INTEGER NOT NULL,
         kind       TEXT NOT NULL,
         call_id    TEXT,
         data       TEXT NOT NULL,
         PRIMARY KEY (message_id, ordinal)
     ) WITHOUT ROWID;",
    "ALTER TABLE chats ADD COLUMN mode TEXT;",
    // A worker's conversation belongs to the chat that started it, and to the team member it was for.
    "ALTER TABLE chats ADD COLUMN parent TEXT;
     ALTER TABLE chats ADD COLUMN member TEXT;
     ALTER TABLE chats ADD COLUMN role TEXT;",
    "ALTER TABLE chats ADD COLUMN usage TEXT;",
    // Messages waiting for the conversation to be free. No foreign key: the first message queues
    // before its conversation exists.
    "CREATE TABLE chat_queue (
         id       INTEGER PRIMARY KEY AUTOINCREMENT,
         chat_id  TEXT NOT NULL,
         message  TEXT NOT NULL
     );
     CREATE INDEX chat_queue_chat ON chat_queue (chat_id, id);",
    // The id an imported message had where it came from.
    "ALTER TABLE chat_messages ADD COLUMN key TEXT;",
    // The hash of the context a conversation's agent session was started with.
    "ALTER TABLE chats ADD COLUMN context TEXT;",
    // The hash of the memory a conversation's agent was last told.
    "ALTER TABLE chats ADD COLUMN memory TEXT;",
    // A conversation the person put away: kept, but not listed.
    "ALTER TABLE chats ADD COLUMN archived INTEGER NOT NULL DEFAULT 0;",
    // A conversation on an SSH host: the last record taken from it, and whether a turn was running.
    "ALTER TABLE chats ADD COLUMN remote_seq INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE chats ADD COLUMN remote_busy INTEGER NOT NULL DEFAULT 0;",
    // What the person sent to a conversation on a host, until the host says it has it. No foreign
    // key: closing a conversation is one of these, and it outlives the row.
    "CREATE TABLE chat_outbox (
         id       TEXT PRIMARY KEY,
         chat_id  TEXT NOT NULL,
         worktree TEXT NOT NULL,
         command  TEXT NOT NULL
     );",
];

const REMOTE_REGISTRY: &str = "CREATE TABLE remote_hosts (
         id TEXT PRIMARY KEY,
         label TEXT NOT NULL,
         alias TEXT NOT NULL UNIQUE COLLATE NOCASE,
         server_directory TEXT
     );
     CREATE TABLE remote_checkouts (
         id TEXT PRIMARY KEY,
         host_id TEXT NOT NULL REFERENCES remote_hosts(id),
         path TEXT NOT NULL,
         git_common_dir TEXT NOT NULL,
         git_identity TEXT NOT NULL,
         branch TEXT,
         head TEXT NOT NULL,
         linked_repo_id TEXT,
         scope_id TEXT,
         display_name TEXT,
         UNIQUE(host_id, path)
     );
     CREATE TABLE remote_registry_import (id INTEGER PRIMARY KEY CHECK (id = 1));";

// Separate assignments and their reports from the reusable worker.
const TEAM_WORK_HISTORY: &str = "ALTER TABLE team_members ADD COLUMN work_item_id TEXT;
     ALTER TABLE team_messages ADD COLUMN work_item_id TEXT;
     ALTER TABLE team_messages ADD COLUMN report_origin TEXT;
     ALTER TABLE team_messages ADD COLUMN report_session TEXT;
     CREATE INDEX team_messages_work_item ON team_messages (work_item_id, report_origin, created_at);
     CREATE TABLE team_work_history (
         id                 TEXT PRIMARY KEY,
         member_id          TEXT NOT NULL,
         owner_id           TEXT NOT NULL REFERENCES team_members (id) ON DELETE CASCADE,
         origin             TEXT,
         role               TEXT NOT NULL,
         task               TEXT NOT NULL,
         acceptance         TEXT NOT NULL,
         team_worktree      TEXT NOT NULL,
         execution_worktree TEXT NOT NULL,
         task_state         TEXT NOT NULL
             CHECK (task_state IN ('pending', 'running', 'done', 'failed', 'cancelled'))
     );
     CREATE INDEX team_work_owner ON team_work_history (owner_id, origin);
     CREATE INDEX team_work_member ON team_work_history (member_id);
     CREATE TABLE team_work_archived_reports (
         assignment_id TEXT NOT NULL REFERENCES team_work_history (id) ON DELETE CASCADE,
         id            TEXT NOT NULL,
         kind          TEXT NOT NULL,
         body          TEXT NOT NULL,
         created_at    INTEGER NOT NULL,
         source_order  INTEGER NOT NULL,
         PRIMARY KEY (assignment_id, id)
     );";

#[derive(Debug, thiserror::Error)]
pub enum MigrationError {
    #[error(
        "the app database was created by a newer version (schema {found}, this build supports {supported})"
    )]
    SchemaTooNew { found: u32, supported: u32 },
    #[error("migration to schema {version} failed: {source}")]
    Failed {
        version: u32,
        #[source]
        source: rusqlite::Error,
    },
    #[error("could not read the schema version: {0}")]
    ReadVersion(#[source] rusqlite::Error),
}

pub fn migrate(connection: &mut Connection) -> Result<(), MigrationError> {
    let current: u32 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(MigrationError::ReadVersion)?;
    let supported = u32::try_from(MIGRATIONS.len()).unwrap_or(u32::MAX);
    if current > supported {
        // Downgrading would silently drop data the newer build relies on.
        return Err(MigrationError::SchemaTooNew {
            found: current,
            supported,
        });
    }

    for version in current + 1..=supported {
        let sql = MIGRATIONS[version as usize - 1];
        let run = if sql == TEAM_WORK_HISTORY {
            merge_parallel_schema(connection, version)
        } else {
            apply(connection, version, sql)
        };
        run.map_err(|source| MigrationError::Failed { version, source })?;
    }
    Ok(())
}

/// A preview of the bot branch wrote work history at the version main used for the SSH registry.
fn merge_parallel_schema(connection: &mut Connection, version: u32) -> rusqlite::Result<()> {
    let transaction = connection.transaction()?;
    let (has_registry, has_history): (bool, bool) = transaction.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'remote_hosts'),
                EXISTS (SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'team_work_history')",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if has_history && !has_registry {
        transaction.execute_batch(REMOTE_REGISTRY)?;
    } else {
        transaction.execute_batch(TEAM_WORK_HISTORY)?;
    }
    transaction.pragma_update(None, "user_version", version)?;
    transaction.commit()
}

/// Each migration and its version bump commit together, so a crash mid-way
/// leaves the previous version intact.
fn apply(connection: &mut Connection, version: u32, sql: &str) -> rusqlite::Result<()> {
    let transaction = connection.transaction()?;
    transaction.execute_batch(sql)?;
    transaction.pragma_update(None, "user_version", version)?;
    transaction.commit()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(connection: &Connection) -> u32 {
        connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .expect("read version")
    }

    #[test]
    fn parallel_schema_versions_keep_their_original_data() {
        let shared = MIGRATIONS
            .iter()
            .position(|sql| *sql == REMOTE_REGISTRY)
            .expect("the first divergent migration");
        for preview in [false, true] {
            let mut connection = Connection::open_in_memory().expect("open");
            for (i, sql) in MIGRATIONS.iter().take(shared).enumerate() {
                apply(&mut connection, i as u32 + 1, sql).expect("shared schema");
            }
            let previous = if preview {
                TEAM_WORK_HISTORY
            } else {
                REMOTE_REGISTRY
            };
            apply(&mut connection, shared as u32 + 1, previous).expect("branch schema");
            let host_count = u32::from(!preview);
            let history_count = u32::from(preview);
            if preview {
                connection.execute_batch(
                    "INSERT INTO team_members (id, worktree, kind, role, bot_id) VALUES ('owner', '/repo', 'bot', 'Lead', 'bot-id');
                     INSERT INTO team_work_history
                        (id, member_id, owner_id, role, task, acceptance, team_worktree, execution_worktree, task_state)
                        VALUES ('work', 'writer', 'owner', 'Writer', 'Keep me', '', '/repo', '/repo', 'done');"
                ).expect("saved bot work");
            } else {
                connection.execute_batch(
                    "INSERT INTO remote_hosts (id, label, alias) VALUES ('host', 'Keep me', 'example');
                     INSERT INTO remote_checkouts (id, host_id, path, git_common_dir, git_identity, head)
                        VALUES ('checkout', 'host', '/repo', '/repo/.git', 'git', 'abc');"
                ).expect("saved host and checkout");
            }
            migrate(&mut connection).expect("combine the schemas");
            migrate(&mut connection).expect("the merged schema is idempotent");
            let counts: (u32, u32) = connection
                .query_row(
                    "SELECT (SELECT count(*) FROM remote_checkouts WHERE host_id = 'host'),
                        (SELECT count(*) FROM team_work_history WHERE task = 'Keep me')",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .expect("both schemas exist");
            assert_eq!(counts, (host_count, history_count));
            assert_eq!(version(&connection), MIGRATIONS.len() as u32);
        }
    }

    #[test]
    fn browser_upgrade_preserves_stable_window_claims() {
        let mut connection = Connection::open_in_memory().expect("open");
        for (index, sql) in MIGRATIONS.iter().take(25).enumerate() {
            apply(&mut connection, index as u32 + 1, sql).expect("stable migration");
        }
        connection
            .execute_batch(
                "INSERT INTO app_windows (label, number, created_at) VALUES ('main', 1, 0);
                 INSERT INTO window_claims (kind, id, label) VALUES ('worktree', '/repo', 'main');",
            )
            .expect("persist stable window state");

        migrate(&mut connection).expect("upgrade from 0.9.19");
        migrate(&mut connection).expect("reopen upgraded database");
        let saved: (u32, u32) = connection
            .query_row(
                "SELECT (SELECT count(*) FROM window_claims WHERE id = '/repo'),
                        (SELECT count(*) FROM sqlite_master
                         WHERE type = 'table' AND name IN ('browser_instances', 'browser_tabs', 'browser_history'))",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("preserve windows and add browser tables");
        assert_eq!(saved, (1, 3));
        assert_eq!(version(&connection) as usize, MIGRATIONS.len());
    }

    #[test]
    fn role_upgrade_preserves_the_shipped_browser_and_team_state() {
        let mut connection = Connection::open_in_memory().expect("open");
        for (index, sql) in MIGRATIONS.iter().take(27).enumerate() {
            apply(&mut connection, index as u32 + 1, sql).expect("0.10.0 migration");
        }
        assert_eq!(version(&connection), 27);
        connection
            .execute_batch(
                "INSERT INTO app_windows (label, number, created_at) VALUES ('main', 1, 0);
                 INSERT INTO window_claims (kind, id, label) VALUES ('worktree', '/repo', 'main');
                 INSERT INTO team_members (id, worktree, kind, role, harness)
                     VALUES ('agent', '/repo', 'agent', 'Reviewer', 'claude');
                 INSERT INTO browser_instances (id, owner_kind, owner_id, selected_tab_id, created_at, updated_at)
                     VALUES ('browser', 'workspace', '/repo', 'tab', 1, 2);
                 INSERT INTO browser_tabs (id, instance_id, title, url, created_at, updated_at)
                     VALUES ('tab', 'browser', 'Example', 'https://example.test/', 1, 2);
                 INSERT INTO browser_history (profile_key, url, title, visited_at, visits)
                     VALUES (printf('%064d', 1), 'https://example.test/', 'Example', 2, 3);",
            )
            .expect("persist browser, window, and team state");

        migrate(&mut connection).expect("upgrade shipped database");
        connection
            .execute_batch(
                "INSERT INTO team_role_catalog (id, name, name_key, instructions, revision, version, project_id)
                     VALUES ('global', 'Reviewer', 'reviewer', 'Review', 'r1', '1', NULL),
                            ('project', 'Reviewer', 'reviewer', 'Inspect', 'r2', '1', 'project-id');
                 INSERT INTO team_role_profiles (member_id, role_id, revision)
                     VALUES ('agent', 'project', 'r2');",
            )
            .expect("both role scopes and the per-node opt-in are writable");
        migrate(&mut connection).expect("reopen upgraded database");

        let saved: (u32, u32, u32, u32, u32) = connection
            .query_row(
                "SELECT
                     (SELECT count(*) FROM window_claims WHERE id = '/repo' AND label = 'main'),
                     (SELECT count(*) FROM browser_tabs AS t JOIN browser_instances AS b
                         ON t.id = b.selected_tab_id AND t.instance_id = b.id
                         WHERE b.owner_id = '/repo' AND t.url = 'https://example.test/'),
                     (SELECT visits FROM browser_history WHERE url = 'https://example.test/'),
                     (SELECT count(*) FROM team_role_catalog WHERE name_key = 'reviewer'
                         AND ((id = 'global' AND project_id IS NULL)
                             OR (id = 'project' AND project_id = 'project-id'))),
                     (SELECT count(*) FROM team_role_profiles AS r JOIN team_members AS m
                         ON r.member_id = m.id
                         WHERE m.role = 'Reviewer' AND r.role_id = 'project' AND r.revision = 'r2')",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
            )
            .expect("preserve the saved work and role assignments");
        assert_eq!(saved, (1, 1, 3, 2, 1));
        assert_eq!(version(&connection) as usize, MIGRATIONS.len());
    }

    #[test]
    fn fresh_database_reaches_the_latest_version() {
        let mut connection = Connection::open_in_memory().expect("open");

        migrate(&mut connection).expect("migrate");

        assert_eq!(version(&connection) as usize, MIGRATIONS.len());
    }

    #[test]
    fn introducing_sidebar_icons_preserves_projects_and_team_notes() {
        let previous = MIGRATIONS
            .iter()
            .position(|sql| sql.contains("CREATE TABLE sidebar_icons"))
            .expect("sidebar icon migration");
        let mut connection = Connection::open_in_memory().expect("open");
        for (index, sql) in MIGRATIONS.iter().enumerate().take(previous) {
            apply(&mut connection, index as u32 + 1, sql).expect("previous schema");
        }
        connection
            .execute_batch(
                "INSERT INTO repos (id, name, path, created_at)
                 VALUES ('repo', 'Project', '/projects/fixture', 1);
                 INSERT INTO team_notes (worktree, name, content)
                 VALUES ('/projects/fixture', 'plan', 'Preserve this note');",
            )
            .expect("populate previous profile");

        migrate(&mut connection).expect("upgrade the populated profile");

        let (project, note, icons): (String, String, u32) = connection
            .query_row(
                "SELECT (SELECT name FROM repos WHERE id = 'repo'),
                        (SELECT content FROM team_notes WHERE name = 'plan'),
                        (SELECT COUNT(*) FROM sidebar_icons)",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("read upgraded data");
        assert_eq!(project, "Project");
        assert_eq!(note, "Preserve this note");
        assert_eq!(icons, 0);
        assert_eq!(version(&connection) as usize, MIGRATIONS.len());
    }

    #[test]
    fn migrating_twice_is_a_no_op() {
        let mut connection = Connection::open_in_memory().expect("open");
        migrate(&mut connection).expect("first");
        connection
            .execute(
                "INSERT INTO repos (id, name, path, created_at) VALUES ('a', 'a', '/a', 0)",
                [],
            )
            .expect("insert");

        migrate(&mut connection).expect("second");

        let count: u32 = connection
            .query_row("SELECT COUNT(*) FROM repos", [], |row| row.get(0))
            .expect("count");
        assert_eq!(count, 1);
    }

    #[test]
    fn every_migration_applies_cleanly_in_order() {
        // Guards against a migration that only works on top of a populated schema.
        let mut connection = Connection::open_in_memory().expect("open");
        for (index, sql) in MIGRATIONS.iter().enumerate() {
            apply(&mut connection, index as u32 + 1, sql).expect("apply");
            assert_eq!(version(&connection) as usize, index + 1);
        }
    }

    #[test]
    fn a_failing_migration_leaves_the_previous_version() {
        let mut connection = Connection::open_in_memory().expect("open");
        migrate(&mut connection).expect("migrate");
        let before = version(&connection);

        let result = apply(
            &mut connection,
            before + 1,
            "CREATE TABLE repos (x); -- already exists",
        );

        assert!(result.is_err());
        assert_eq!(version(&connection), before);
    }

    #[test]
    fn the_notes_a_team_keeps_survive_the_links_and_a_link_stays_in_its_worktree() {
        // Before the links table, the notes are the ones the earlier migrations left.
        let links = MIGRATIONS
            .iter()
            .position(|sql| sql.contains("CREATE TABLE team_note_members"))
            .expect("a migration adds the note links");
        let mut connection = Connection::open_in_memory().expect("open");
        for (index, sql) in MIGRATIONS.iter().enumerate().take(links) {
            apply(&mut connection, index as u32 + 1, sql).expect("apply");
        }
        connection
            .execute_batch(
                "INSERT INTO team_members (id, worktree, kind, role, harness, orchestrator)
                 VALUES ('writer', '/repo', 'agent', 'Writer', 'codex', 0);
                 INSERT INTO team_notes (worktree, name, content)
                 VALUES ('/repo', 'plano', 'Use o guia'), ('/outro', 'plano', 'Outro guia');",
            )
            .expect("the team and its notes before the links");

        migrate(&mut connection).expect("migrate");
        connection
            .pragma_update(None, "foreign_keys", true)
            .expect("foreign keys");

        let content: String = connection
            .query_row(
                "SELECT content FROM team_notes WHERE name = 'plano'",
                [],
                |row| row.get(0),
            )
            .expect("the note is kept");
        assert_eq!(content, "Use o guia");
        connection
            .execute(
                "INSERT INTO team_note_members (worktree, note, member_id) VALUES ('/repo', 'plano', 'writer')",
                [],
            )
            .expect("a member of the note's worktree can be linked");
        assert!(
            connection
                .execute(
                    "INSERT INTO team_note_members (worktree, note, member_id) VALUES ('/outro', 'plano', 'writer')",
                    [],
                )
                .is_err(),
            "a member of another worktree cannot be linked to the note"
        );
    }

    #[test]
    fn the_team_keeps_its_members_and_lines_when_the_runs_go() {
        // Before the last migration the team is the one the earlier migrations left, with its runs beside it.
        let last = MIGRATIONS
            .iter()
            .position(|sql| sql.contains("DROP TABLE orchestration_runs"))
            .expect("a migration drops the runs");
        let mut connection = Connection::open_in_memory().expect("open");
        for (index, sql) in MIGRATIONS.iter().enumerate().take(last) {
            apply(&mut connection, index as u32 + 1, sql).expect("apply");
        }
        connection
            .execute_batch(
                "INSERT INTO team_members (id, worktree, kind, role, harness, parent_id, orchestrator, task, acceptance, session_id)
                 VALUES ('lead', '/repo', 'agent', 'Lead', 'claude', NULL, 1, '', '', 'lead-session'),
                        ('writer', '/repo', 'agent', 'Writer', 'codex', 'lead', 0, 'Escreva', 'Pronto', NULL);
                 INSERT INTO team_pairs (a, b) VALUES ('lead', 'writer');",
            )
            .expect("members and a line");

        migrate(&mut connection).expect("migrate");

        let count = |sql: &str| -> i64 {
            connection
                .query_row(sql, [], |row| row.get(0))
                .expect("count")
        };
        assert_eq!(count("SELECT COUNT(*) FROM team_members"), 2);
        assert_eq!(count("SELECT COUNT(*) FROM team_pairs"), 1);
        assert_eq!(
            count(
                "SELECT COUNT(*) FROM team_members WHERE id = 'writer' AND task_state = 'pending'"
            ),
            1,
            "a member under an orchestrator starts pending"
        );
        assert_eq!(
            count("SELECT COUNT(*) FROM team_members WHERE id = 'lead' AND task_state IS NULL"),
            1,
            "an orchestrator has no task"
        );
        assert_eq!(
            count("SELECT COUNT(*) FROM sqlite_master WHERE name LIKE 'orchestration_%'"),
            0,
            "the run tables are gone"
        );
    }

    #[test]
    fn the_team_of_runs_is_dropped_when_the_team_moves_to_worktrees() {
        // Before the migration that drops runs, each member belonged to a run and had no worktree.
        let drop_runs = MIGRATIONS
            .iter()
            .position(|sql| sql.contains("DROP TABLE team_runs"))
            .expect("a migration drops the runs");
        let mut connection = Connection::open_in_memory().expect("open");
        for (index, sql) in MIGRATIONS.iter().enumerate().take(drop_runs) {
            apply(&mut connection, index as u32 + 1, sql).expect("apply");
        }
        connection
            .execute_batch(
                "INSERT INTO team_runs (id, title) VALUES ('run', 'Auth');
                 INSERT INTO team_members (id, run_id, kind, role, harness, orchestrator)
                 VALUES ('lead', 'run', 'agent', 'Lead', 'claude', 1);
                 INSERT INTO team_members (id, run_id, kind, role, harness)
                 VALUES ('builder', 'run', 'agent', 'Builder', 'codex');
                 INSERT INTO team_pairs (a, b) VALUES ('builder', 'lead');",
            )
            .expect("insert");

        migrate(&mut connection).expect("migrate");

        // The team was never released, so its old rows are dropped rather than moved to a worktree.
        let left: u32 = connection
            .query_row("SELECT COUNT(*) FROM team_members", [], |row| row.get(0))
            .expect("count");
        let runs: u32 = connection
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE name = 'team_runs'",
                [],
                |row| row.get(0),
            )
            .expect("count");
        assert_eq!((left, runs), (0, 0));
    }

    #[test]
    fn a_member_names_a_worktree_and_a_bot_never_has_a_session() {
        let mut connection = Connection::open_in_memory().expect("open");
        migrate(&mut connection).expect("migrate");
        let refused = |sql: &str| connection.execute(sql, []).is_err();

        connection
            .execute_batch(
                "INSERT INTO team_members (id, worktree, kind, role, harness, orchestrator)
                 VALUES ('lead', '/repo', 'agent', 'Lead', 'claude', 1);
                 INSERT INTO team_members (id, worktree, kind, role, bot_id, orchestrator)
                 VALUES ('docs', '/repo', 'bot', 'Docs', 'docs', 1);
                 INSERT INTO team_members (id, worktree, kind, role, harness, session_id)
                 VALUES ('builder', '/repo', 'agent', 'Builder', 'claude', 'session');",
            )
            .expect("a bot and agents in a worktree are stored");
        assert!(refused(
            "INSERT INTO team_members (id, kind, role, harness)
             VALUES ('nowhere', 'agent', 'Tester', 'claude')"
        ));
        assert!(refused(
            "INSERT INTO team_members (id, worktree, kind, role, harness)
             VALUES ('empty', '', 'agent', 'Tester', 'claude')"
        ));
        assert!(refused(
            "INSERT INTO team_members (id, worktree, kind, role, bot_id, session_id)
             VALUES ('bot', '/repo', 'bot', 'Docs', 'docs', 'session')"
        ));
        assert!(refused(
            "INSERT INTO team_members (id, worktree, kind, role, harness, session_id)
             VALUES ('blank', '/repo', 'agent', 'Tester', 'claude', '')"
        ));
    }

    #[test]
    fn the_old_lines_survive_the_rebuild_and_questions_keep_both_members() {
        // Before the rebuild the lines are reports and notices, with no one on the other end.
        let rebuild = MIGRATIONS
            .iter()
            .position(|sql| sql.contains("CREATE TABLE team_messages_next"))
            .expect("a migration rebuilds the messages");
        let mut connection = Connection::open_in_memory().expect("open");
        for (index, sql) in MIGRATIONS.iter().enumerate().take(rebuild) {
            apply(&mut connection, index as u32 + 1, sql).expect("apply");
        }
        connection
            .execute_batch(
                "INSERT INTO team_members (id, worktree, kind, role, harness, orchestrator)
                 VALUES ('lead', '/repo', 'agent', 'Lead', 'claude', 1),
                        ('writer', '/repo', 'agent', 'Writer', 'codex', 0);
                 INSERT INTO team_messages (id, member_id, kind, body, unread, created_at)
                 VALUES ('m1', 'writer', 'done', 'Pronto', 1, 10),
                        ('m2', 'writer', 'failed', 'Quebrou', 0, 20),
                        ('m3', 'writer', 'noReport', 'Sem relatório', 1, 30),
                        ('m4', 'lead', 'needsYou', 'Precisa de você', 1, 40);",
            )
            .expect("the lines before the rebuild");

        migrate(&mut connection).expect("migrate");
        connection
            .pragma_update(None, "foreign_keys", true)
            .expect("foreign keys");

        let lines: Vec<(String, String, String, i64, i64)> = {
            let mut statement = connection
                .prepare(
                    "SELECT id, kind, body, unread, created_at FROM team_messages ORDER BY created_at",
                )
                .expect("prepare");
            statement
                .query_map([], |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                })
                .expect("query")
                .collect::<Result<_, _>>()
                .expect("rows")
        };
        let expected = [
            ("m1", "done", "Pronto", 1, 10),
            ("m2", "failed", "Quebrou", 0, 20),
            ("m3", "noReport", "Sem relatório", 1, 30),
            ("m4", "needsYou", "Precisa de você", 1, 40),
        ];
        assert_eq!(
            lines,
            expected.map(|(id, kind, body, unread, at)| (
                id.to_string(),
                kind.to_string(),
                body.to_string(),
                unread,
                at
            )),
            "the old lines keep their kind, text, read flag and time"
        );
        let without_ends: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM team_messages WHERE from_member_id IS NULL AND to_member_id IS NULL",
                [],
                |row| row.get(0),
            )
            .expect("count");
        assert_eq!(without_ends, 4, "the old lines have no sender or receiver");
        let index: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = 'team_messages_member'",
                [],
                |row| row.get(0),
            )
            .expect("count");
        assert_eq!(index, 1, "the index is rebuilt on the new table");
        let at_once: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM team_members WHERE start_when_released = 0",
                [],
                |row| row.get(0),
            )
            .expect("count");
        assert_eq!(at_once, 2, "members from before start their worker at once");

        connection
            .execute_batch(
                "INSERT INTO team_messages (id, member_id, kind, body, unread, created_at, from_member_id, to_member_id)
                 VALUES ('q1', 'writer', 'question', 'Qual porta?', 1, 50, 'writer', 'lead'),
                        ('a1', 'writer', 'answer', 'Porta 8080', 1, 60, 'lead', 'writer');",
            )
            .expect("a question and its answer");
        let refused = |sql: &str| connection.execute(sql, []).is_err();
        assert!(
            refused(
                "INSERT INTO team_messages (id, member_id, kind, body, unread, created_at)
                 VALUES ('q2', 'writer', 'question', 'Sem de/para', 1, 70)"
            ),
            "a question needs a sender and a receiver"
        );
        assert!(
            refused(
                "INSERT INTO team_messages (id, member_id, kind, body, unread, created_at, from_member_id)
                 VALUES ('q3', 'writer', 'question', 'Sem para', 1, 70, 'writer')"
            ),
            "a question needs a receiver too"
        );
        assert!(
            refused(
                "INSERT INTO team_messages (id, member_id, kind, body, unread, created_at, from_member_id, to_member_id)
                 VALUES ('d2', 'writer', 'done', 'Com de/para', 1, 70, 'writer', 'lead')"
            ),
            "a report carries no sender or receiver"
        );
        assert!(
            refused(
                "INSERT INTO team_messages (id, member_id, kind, body, unread, created_at, from_member_id, to_member_id)
                 VALUES ('q4', 'writer', 'question', 'Ninguém', 1, 70, 'ghost', 'lead')"
            ),
            "the sender must be a member"
        );
        assert!(
            refused("UPDATE team_members SET start_when_released = 2 WHERE id = 'lead'"),
            "the flag is 0 or 1"
        );
    }

    #[test]
    fn a_session_held_twice_keeps_one_owner_and_the_index_refuses_a_second() {
        // A database from before the index, with two members on one session and a third on it too.
        let index_migration = MIGRATIONS
            .iter()
            .position(|sql| sql.contains("CREATE UNIQUE INDEX team_members_one_session"))
            .expect("a migration adds the index");
        let last = index_migration + 1;
        let mut connection = Connection::open_in_memory().expect("open");
        for (index, sql) in MIGRATIONS.iter().enumerate().take(index_migration) {
            apply(&mut connection, index as u32 + 1, sql).expect("apply");
        }
        let rows = [
            ("adopted", "done", None::<&str>),
            ("worker", "running", Some("running")),
            ("loose", "running", None),
        ];
        for (id, task_state, dispatch) in rows {
            connection
                .execute(
                    "INSERT INTO team_members (id, worktree, kind, role, session_id, task_state, dispatch_state)
                     VALUES (?1, '/repo', 'agent', 'Role', 's1', ?2, ?3)",
                    rusqlite::params![id, task_state, dispatch],
                )
                .expect("insert the duplicate");
        }

        apply(&mut connection, last as u32, MIGRATIONS[last - 1]).expect("the index migration");

        let owner = |id: &str| -> (Option<String>, Option<String>, String) {
            connection
                .query_row(
                    "SELECT session_id, dispatch_state, task_state FROM team_members WHERE id = ?1",
                    [id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .expect("read")
        };
        // The member running a worker keeps the session; the others let it go.
        assert_eq!(owner("worker").0.as_deref(), Some("s1"));
        assert_eq!(owner("adopted"), (None, None, "done".to_owned()));
        // A task still running with no worker left is cancelled, not left running.
        assert_eq!(owner("loose"), (None, None, "cancelled".to_owned()));
        let second = connection.execute(
            "UPDATE team_members SET session_id = 's1' WHERE id = 'adopted'",
            [],
        );
        assert!(second.is_err(), "the index refuses a second owner");
    }

    #[test]
    fn duplicate_session_without_a_running_worker_keeps_the_oldest_owner() {
        let before_session_index = MIGRATIONS
            .iter()
            .position(|sql| sql.contains("CREATE UNIQUE INDEX team_members_one_session"))
            .expect("the session ownership migration");
        let mut connection = Connection::open_in_memory().expect("open");
        connection
            .pragma_update(None, "foreign_keys", true)
            .expect("enforce foreign keys");
        for (index, sql) in MIGRATIONS.iter().enumerate().take(before_session_index) {
            apply(&mut connection, index as u32 + 1, sql).expect("apply");
        }
        connection
            .execute_batch(
                "INSERT INTO team_members (id, worktree, kind, role, session_id, dispatch_state)
                     VALUES ('oldest', '/repo', 'agent', 'Oldest', 's1', NULL),
                            ('stopped', '/repo', 'agent', 'Stopped', 's1', 'stopped');",
            )
            .expect("seed the previous version");
        migrate(&mut connection).expect("migrate");
        let kept: String = connection
            .query_row(
                "SELECT id FROM team_members WHERE session_id = 's1'",
                [],
                |row| row.get(0),
            )
            .expect("the surviving owner");
        assert_eq!(kept, "oldest");
    }

    #[test]
    fn linked_upgrade_keeps_shared_worktree_metadata_and_nested_link_roots() {
        let before_linked_projection = MIGRATIONS
            .iter()
            .position(|sql| sql.contains("CREATE TABLE worktree_meta_next"))
            .expect("the linked projection migration");
        let mut connection = Connection::open_in_memory().expect("open");
        connection
            .pragma_update(None, "foreign_keys", true)
            .expect("enforce foreign keys");
        for (index, sql) in MIGRATIONS.iter().enumerate().take(before_linked_projection) {
            apply(&mut connection, index as u32 + 1, sql).expect("apply");
        }
        connection
            .execute_batch(
                "INSERT INTO folders (id, name, parent_id, collapsed, source_path, linked_root_id, created_at)
                     VALUES ('root', 'Code', NULL, 0, '/code', 'root', 1),
                            ('mirrored', 'Mirrored', 'root', 0, '/code/mirrored', 'root', 2),
                            ('other', 'Other', 'mirrored', 1, '/other', 'other', 3);
                 INSERT INTO repos (id, name, path, folder_id, linked_root_id, created_at)
                     VALUES ('scan', 'Scanned', '/code/mirrored/one', 'mirrored', 'root', 1),
                            ('saved', 'Saved', '/saved', NULL, NULL, 2),
                            ('more', 'More', '/more', NULL, NULL, 3);
                 INSERT INTO worktree_meta (repo_id, path, base_ref, created_at)
                     VALUES ('scan', '/elsewhere/wt', 'old', 1),
                            ('saved', '/elsewhere/wt', 'first', 3),
                            ('more', '/elsewhere/wt', 'latest', 3),
                            ('scan', '/elsewhere/unique', 'keep', 4);
                 INSERT INTO linked_exclusions (root_id, path)
                     VALUES ('other', '/other/excluded');",
            )
            .expect("seed the previous version");

        migrate(&mut connection).expect("migrate");

        let nested: (String, String, bool) = connection
            .query_row(
                "SELECT parent_id, source_path, collapsed FROM folders WHERE id = 'other'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("nested linked root survived");
        assert_eq!(nested, ("root".to_owned(), "/other".to_owned(), true));

        let chosen: (String, i64) = connection
            .query_row(
                "SELECT base_ref, created_at FROM worktree_meta WHERE path = '/elsewhere/wt'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("one row for the worktree");
        assert_eq!(chosen, ("latest".to_owned(), 3));
        let left: String = connection
            .query_row(
                "SELECT base_ref FROM worktree_meta WHERE path = '/elsewhere/unique'",
                [],
                |row| row.get(0),
            )
            .expect("metadata of the scanned repo survived");
        assert_eq!(left, "keep");
        let exclusion: String = connection
            .query_row(
                "SELECT path FROM linked_exclusions WHERE root_id = 'other'",
                [],
                |row| row.get(0),
            )
            .expect("the nested root retained its exclusion");
        assert_eq!(exclusion, "/other/excluded");
        let broken: u32 = connection
            .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
                row.get(0)
            })
            .expect("validate links");
        assert_eq!(broken, 0);
    }

    #[test]
    fn linked_folders_leave_the_database_and_their_worktrees_keep_their_base_ref() {
        // The version before the linked projection: a linked folder with a mirrored folder, a repo it
        // found (with a worktree), a repo the user put under the mirrored folder, and a plain repo.
        let last = MIGRATIONS
            .iter()
            .position(|sql| sql.contains("CREATE TABLE worktree_meta_next"))
            .expect("the linked projection migration");
        let mut connection = Connection::open_in_memory().expect("open");
        for (index, sql) in MIGRATIONS.iter().enumerate().take(last) {
            apply(&mut connection, index as u32 + 1, sql).expect("apply");
        }
        connection
            .execute_batch(
                "INSERT INTO folders (id, name, parent_id, collapsed, source_path, linked_root_id, missing, created_at)
                     VALUES ('root', 'Code', NULL, 0, '/code', 'root', 0, 1),
                            ('clients', 'clients', 'root', 0, '/code/clients', 'root', 0, 2),
                            ('mine', 'mine', 'clients', 0, NULL, NULL, 0, 3);
                 INSERT INTO repos (id, name, path, folder_id, linked_root_id, missing, created_at)
                     VALUES ('acme', 'acme', '/code/clients/acme', 'clients', 'root', 0, 4),
                            ('own', 'own', '/code/clients/own', 'clients', NULL, 0, 5),
                            ('plain', 'plain', '/work/plain', NULL, NULL, 0, 6);
                 INSERT INTO worktree_meta (repo_id, path, base_ref, created_at)
                     VALUES ('acme', '/code/clients/acme-worktrees/feat', 'develop', 7),
                            ('plain', '/work/plain-worktrees/x', 'main', 8);",
            )
            .expect("seed the previous version");

        migrate(&mut connection).expect("migrate");

        let text = |sql: &str| -> Vec<String> {
            let mut statement = connection.prepare(sql).expect("prepare");
            let rows = statement
                .query_map([], |row| row.get::<_, String>(0))
                .expect("query");
            rows.collect::<Result<_, _>>().expect("rows")
        };
        // Base refs are kept under the worktree path, even for the repo the scan used to find.
        assert_eq!(
            text(
                "SELECT base_ref FROM worktree_meta WHERE path = '/code/clients/acme-worktrees/feat'"
            ),
            ["develop"]
        );
        assert_eq!(
            text("SELECT base_ref FROM worktree_meta WHERE path = '/work/plain-worktrees/x'"),
            ["main"]
        );
        // The common repo is untouched; the repo the scan found has no row any more.
        assert_eq!(
            text("SELECT path || ' ' || IFNULL(folder_id, 'top') FROM repos WHERE id = 'plain'"),
            ["/work/plain top"]
        );
        assert!(text("SELECT id FROM repos WHERE id = 'acme'").is_empty());
        // The user's own repo and folder move up to the linked folder, which keeps its path.
        assert_eq!(
            text("SELECT folder_id FROM repos WHERE id = 'own'"),
            ["root"]
        );
        assert_eq!(
            text("SELECT parent_id FROM folders WHERE id = 'mine'"),
            ["root"]
        );
        assert_eq!(
            text("SELECT source_path FROM folders WHERE id = 'root'"),
            ["/code"]
        );
        assert!(text("SELECT id FROM folders WHERE id = 'clients'").is_empty());
        // The columns the scan used are gone.
        assert!(
            text("SELECT name FROM pragma_table_info('repos') WHERE name IN ('linked_root_id', 'missing')")
                .is_empty()
        );
        assert!(
            text("SELECT name FROM pragma_table_info('folders') WHERE name IN ('linked_root_id', 'missing')")
                .is_empty()
        );
        assert!(
            text("SELECT name FROM pragma_table_info('worktree_meta') WHERE name = 'repo_id'")
                .is_empty()
        );
    }
}

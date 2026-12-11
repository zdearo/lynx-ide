//! Durable, intentionally payload-free activity from observed bot executions.

use std::cell::RefCell;
use std::fs::OpenOptions;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use specta::Type;
use uuid::Uuid;

use super::{bot_folder::BotError, claude_cli::ClaudeAnswer};

pub type ActivityNotify = Arc<dyn Fn(&str) + Send + Sync>;

const FILE: &str = "activity.sqlite3";
const STEPS_PER_RUN: u16 = 96;
const READ_RUNS: u32 = 40;
/// Runs kept per bot directory. The table is one row per run, updated in place.
const KEPT_RUNS: u32 = 200;
static PROCESS: OnceLock<String> = OnceLock::new();

thread_local! {
    static CURRENT: RefCell<Option<TraceWriter>> = const { RefCell::new(None) };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ActivityKind {
    Read,
    Search,
    Edit,
    Command,
    Worker,
    Review,
    Tool,
}

impl ActivityKind {
    pub fn tool(name: &str) -> Self {
        match name {
            "Read" | "WebFetch" | "lynx_note_read" | "lynx_worker_read" | "lynx_team_read"
            | "lynx_mcp_catalog" => Self::Read,
            "Glob" | "Grep" | "WebSearch" => Self::Search,
            "Edit" | "Write" | "MultiEdit" | "lynx_note_write" | "lynx_note_edit" => Self::Edit,
            "Bash" | "Shell" | "lynx_run" | "lynx_command_run" => Self::Command,
            "lynx_member_add"
            | "lynx_worker_start"
            | "lynx_worker_replace"
            | "lynx_assign"
            | "lynx_ask"
            | "lynx_member_ask" => Self::Worker,
            "lynx_report" | "lynx_check" | "lynx_request_access" | "lynx_worker_land" => {
                Self::Review
            }
            _ => Self::Tool,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ActivityOutcome {
    Running,
    Finished,
    Failed,
    Stopped,
    Interrupted,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ActivityStep {
    pub id: u16,
    pub kind: ActivityKind,
    pub state: ActivityOutcome,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ActivityRun {
    pub id: String,
    pub reply_id: String,
    pub author: String,
    pub started_at_ms: f64,
    pub finished_at_ms: Option<f64>,
    pub state: ActivityOutcome,
    pub steps: Vec<ActivityStep>,
    pub omitted: u16,
}

#[derive(Clone, Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ActivitySnapshot {
    pub revision: u32,
    pub runs: Vec<ActivityRun>,
    pub removed_replies: Vec<String>,
}

#[derive(Clone)]
struct TraceWriter {
    // One connection for the whole run: each tool step used to reopen the file and rerun the DDL.
    connection: Arc<Mutex<Connection>>,
    thread: String,
    id: String,
    notify: Option<ActivityNotify>,
}

pub struct TurnTrace {
    writer: Option<TraceWriter>,
}

type ReadResult<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

fn as_bot_error(error: Box<dyn std::error::Error + Send + Sync>) -> BotError {
    std::io::Error::other(error).into()
}

fn process_id() -> &'static str {
    PROCESS.get_or_init(|| Uuid::new_v4().to_string())
}

fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
        * 1000.0
}

fn open(dir: &Path) -> ReadResult<Connection> {
    let path = dir.join(FILE);
    let mut options = OpenOptions::new();
    options.create(true).truncate(false).read(true).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&path)?;
    let db = Connection::open(path)?;
    db.busy_timeout(Duration::from_secs(2))?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS activity_runs (
            id TEXT PRIMARY KEY,
            reply TEXT NOT NULL,
            owner TEXT NOT NULL,
            sequence INTEGER NOT NULL,
            body TEXT NOT NULL
         );
         CREATE INDEX IF NOT EXISTS activity_by_reply ON activity_runs(reply, sequence);
         CREATE INDEX IF NOT EXISTS activity_by_sequence ON activity_runs(sequence);
         CREATE TABLE IF NOT EXISTS activity_clock (slot INTEGER PRIMARY KEY, value INTEGER NOT NULL);
         INSERT OR IGNORE INTO activity_clock VALUES (1, (SELECT COALESCE(MAX(sequence), 0) FROM activity_runs));",
    )?;
    Ok(db)
}

fn current_revision(db: &Connection) -> rusqlite::Result<u32> {
    db.query_row(
        "SELECT value FROM activity_clock WHERE slot = 1",
        [],
        |row| row.get(0),
    )
}

fn next_revision(db: &Connection) -> rusqlite::Result<u32> {
    db.query_row(
        "UPDATE activity_clock SET value = value + 1 WHERE slot = 1 RETURNING value",
        [],
        |row| row.get(0),
    )
}

pub fn snapshot(
    dir: &Path,
    after: Option<u32>,
    replies: &[String],
) -> Result<ActivitySnapshot, BotError> {
    let read = || -> ReadResult<ActivitySnapshot> {
        if !dir.join(FILE).try_exists()? {
            return Ok(ActivitySnapshot {
                revision: 0,
                runs: vec![],
                removed_replies: vec![],
            });
        }
        let mut db = open(dir)?;
        let tx = db.transaction()?;
        let revision = current_revision(&tx)?;
        let mut seen = std::collections::HashSet::new();
        let mut runs = Vec::new();
        let mut removed_replies = Vec::new();
        let mut seen_replies = std::collections::HashSet::new();
        let mut take = |owner: String, body: String, reply: String| -> ReadResult<()> {
            if !seen_replies.insert(reply.clone()) {
                return Ok(());
            }
            if body.is_empty() {
                removed_replies.push(reply);
                return Ok(());
            }
            let mut run: ActivityRun = serde_json::from_str(&body)?;
            if seen.insert(run.id.clone()) {
                if run.state == ActivityOutcome::Running && owner != process_id() {
                    run.state = ActivityOutcome::Interrupted;
                    for step in &mut run.steps {
                        if step.state == ActivityOutcome::Running {
                            step.state = ActivityOutcome::Interrupted;
                        }
                    }
                }
                runs.push(run);
            }
            Ok(())
        };
        {
            let mut list = tx.prepare(
                "SELECT owner, body, reply FROM activity_runs WHERE sequence > ?1
                 ORDER BY sequence DESC LIMIT ?2",
            )?;
            let mut rows = list.query(params![after.unwrap_or(0), READ_RUNS])?;
            while let Some(row) = rows.next()? {
                take(row.get(0)?, row.get(1)?, row.get(2)?)?;
            }
            let mut per_reply = tx.prepare(
                "SELECT owner, body, reply FROM activity_runs WHERE reply = ?1 ORDER BY sequence DESC LIMIT 1",
            )?;
            for reply in replies.iter().take(100) {
                let mut rows = per_reply.query([reply])?;
                if let Some(row) = rows.next()? {
                    take(row.get(0)?, row.get(1)?, row.get(2)?)?;
                }
            }
        }
        Ok(ActivitySnapshot {
            revision,
            runs,
            removed_replies,
        })
    };
    read().map_err(as_bot_error)
}

impl TurnTrace {
    pub fn begin(
        dir: &Path,
        thread: String,
        author: &str,
        reply_id: String,
        confidential: bool,
        notify: Option<ActivityNotify>,
    ) -> Self {
        if confidential {
            return Self { writer: None };
        }
        let id = Uuid::new_v4().to_string();
        let run = ActivityRun {
            id: id.clone(),
            reply_id,
            author: author.to_owned(),
            started_at_ms: now(),
            finished_at_ms: None,
            state: ActivityOutcome::Running,
            steps: vec![],
            omitted: 0,
        };
        let insert = |db: &mut Connection| -> ReadResult<()> {
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let seq = next_revision(&tx)?;
            tx.execute(
                "INSERT INTO activity_runs(id, reply, owner, sequence, body) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![&run.id, &run.reply_id, process_id(), seq, serde_json::to_string(&run)?],
            )?;
            // Runs that fell out of the kept window are gone for good; per-reply reads stay bounded.
            tx.execute(
                "DELETE FROM activity_runs WHERE id NOT IN
                 (SELECT id FROM activity_runs ORDER BY sequence DESC LIMIT ?1)",
                [KEPT_RUNS],
            )?;
            tx.commit()?;
            Ok(())
        };
        let mut db = match open(dir) {
            Ok(db) => db,
            Err(error) => {
                log::warn!("could not record bot activity: {error}");
                return Self { writer: None };
            }
        };
        if let Err(error) = insert(&mut db) {
            log::warn!("could not record bot activity: {error}");
            return Self { writer: None };
        }
        let writer = TraceWriter {
            connection: Arc::new(Mutex::new(db)),
            id,
            thread,
            notify,
        };
        writer.changed();
        Self {
            writer: Some(writer),
        }
    }

    /// The provider parsers execute on the calling thread, including simultaneous independent chats.
    pub fn observe<T>(&self, run: impl FnOnce() -> T) -> T {
        struct Restore(Option<TraceWriter>);
        impl Drop for Restore {
            fn drop(&mut self) {
                CURRENT.with(|current| current.replace(self.0.take()));
            }
        }
        let _restore = Restore(CURRENT.with(|current| current.replace(self.writer.clone())));
        run()
    }

    pub fn finish(mut self, reply: &ClaudeAnswer) {
        if let Some(writer) = self.writer.take() {
            writer.finish(if reply.stopped {
                ActivityOutcome::Stopped
            } else if reply.ok {
                ActivityOutcome::Finished
            } else {
                ActivityOutcome::Failed
            });
        }
    }
}

impl Drop for TurnTrace {
    fn drop(&mut self) {
        if let Some(writer) = self.writer.take() {
            writer.finish(ActivityOutcome::Interrupted);
        }
    }
}

impl TraceWriter {
    fn changed(&self) {
        if let Some(notify) = &self.notify {
            notify(&self.thread);
        }
    }

    fn change<T>(&self, edit: impl FnOnce(&mut ActivityRun) -> T) -> Option<T> {
        let change = || -> ReadResult<T> {
            // The run's own connection, locked: a step is a transaction, not a reopen.
            let mut db = self
                .connection
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let body: String = tx.query_row(
                "SELECT body FROM activity_runs WHERE id = ?1 AND owner = ?2",
                params![&self.id, process_id()],
                |row| row.get(0),
            )?;
            let mut run: ActivityRun = serde_json::from_str(&body)?;
            let value = edit(&mut run);
            let seq = next_revision(&tx)?;
            tx.execute(
                "UPDATE activity_runs SET body = ?1, sequence = ?2 WHERE id = ?3",
                params![serde_json::to_string(&run)?, seq, &self.id],
            )?;
            tx.commit()?;
            Ok(value)
        };
        match change() {
            Ok(value) => {
                self.changed();
                Some(value)
            }
            Err(error) => {
                log::warn!("could not update bot activity: {error}");
                None
            }
        }
    }

    fn finish(&self, outcome: ActivityOutcome) {
        self.change(|run| {
            run.state = outcome;
            run.finished_at_ms = Some(now());
            for step in &mut run.steps {
                if step.state == ActivityOutcome::Running {
                    step.state = ActivityOutcome::Interrupted;
                }
            }
        });
    }
}

/// The provider doesn't have to expose arguments, prompts, or outputs to report a lifecycle.
pub fn tool_started(name: &str) -> Option<u16> {
    let writer = CURRENT.with(|current| current.borrow().clone())?;
    writer
        .change(|run| {
            if run.steps.len() >= usize::from(STEPS_PER_RUN) {
                run.omitted = run.omitted.saturating_add(1);
                return None;
            }
            let id = u16::try_from(run.steps.len()).ok()?;
            run.steps.push(ActivityStep {
                id,
                kind: ActivityKind::tool(name),
                state: ActivityOutcome::Running,
            });
            Some(id)
        })
        .flatten()
}

pub fn tool_finished(id: Option<u16>, ok: bool) {
    if let (Some(id), Some(writer)) = (id, CURRENT.with(|current| current.borrow().clone())) {
        writer.change(|run| {
            if let Some(step) = run.steps.get_mut(usize::from(id)) {
                step.state = if ok {
                    ActivityOutcome::Finished
                } else {
                    ActivityOutcome::Failed
                };
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_real_tool_outcome_is_recoverable_by_reply_and_exposes_no_arguments() {
        let temp = tempfile::tempdir().unwrap();
        let trace = TurnTrace::begin(
            temp.path(),
            "bot:x:y".into(),
            "x",
            "a-reply".into(),
            false,
            None,
        );
        trace.observe(|| {
            tool_finished(tool_started("Read"), true);
            tool_finished(tool_started("identifier-containing-private-data"), false);
        });
        trace.finish(&ClaudeAnswer {
            ok: true,
            text: "secret".into(),
            stopped: false,
        });
        let loaded = snapshot(temp.path(), None, &[]).unwrap();
        assert_eq!(loaded.runs[0].state, ActivityOutcome::Finished);
        assert_eq!(loaded.runs[0].steps[0].kind, ActivityKind::Read);
        assert_eq!(loaded.runs[0].steps[1].state, ActivityOutcome::Failed);
        let json = serde_json::to_string(&loaded).unwrap();
        assert!(!json.contains("secret") && !json.contains("identifier-containing"));
        assert!(
            snapshot(temp.path(), Some(loaded.revision), &[])
                .unwrap()
                .runs
                .is_empty()
        );
        assert_eq!(
            snapshot(temp.path(), Some(loaded.revision), &["a-reply".into()])
                .unwrap()
                .runs
                .len(),
            1
        );
    }

    #[test]
    fn a_confidential_turn_has_no_trace_and_a_dropped_turn_never_reports_success() {
        let temp = tempfile::tempdir().unwrap();
        TurnTrace::begin(temp.path(), "key".into(), "x", "private".into(), true, None)
            .observe(|| assert!(tool_started("Read").is_none()));
        assert!(!temp.path().join(FILE).exists());
        let trace = TurnTrace::begin(temp.path(), "key".into(), "x", "reply".into(), false, None);
        trace.observe(|| {
            tool_started("Read");
        });
        drop(trace);
        let loaded = snapshot(temp.path(), None, &[]).unwrap();
        assert_eq!(loaded.runs[0].state, ActivityOutcome::Interrupted);
        assert_eq!(loaded.runs[0].steps[0].state, ActivityOutcome::Interrupted);
    }
}

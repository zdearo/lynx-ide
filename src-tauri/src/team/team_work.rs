//! A read model for the bot's work. Assignment identity is independent of the member and terminal,
//! both of which the orchestrator can reuse. Reports come from Team and are never consumed here.

use rusqlite::{Connection, params};

use crate::persistence::DatabaseError;
use crate::unix_secs::UnixSecs;

use super::team_model::{DispatchState, MessageKind, TaskState};

const REPORT_LIMIT: i32 = 5;
const REPORT_CHARS: usize = 800;
const HISTORY_LIMIT: u32 = 100;

pub(crate) struct TeamWork {
    pub id: String,
    pub member_id: String,
    pub role: String,
    pub task: String,
    pub acceptance: String,
    pub team_worktree: String,
    pub execution_worktree: String,
    pub session_id: Option<String>,
    pub origin: Option<String>,
    pub task_state: Option<TaskState>,
    pub dispatch_state: Option<DispatchState>,
    pub archived: bool,
    pub waiting: bool,
    pub depends_on: Vec<String>,
    pub reports: Vec<WorkReport>,
}

pub(crate) struct WorkReport {
    pub id: String,
    pub kind: MessageKind,
    pub body: String,
    pub created_at: UnixSecs,
    pub has_changes: bool,
    pub current_attempt: bool,
}

pub(super) fn set_initial_origin(
    connection: &Connection,
    member_id: &str,
    origin: &str,
) -> Result<(), DatabaseError> {
    connection.execute(
        "UPDATE team_members SET notify_session = ?2 WHERE id = ?1",
        params![member_id, origin],
    )?;
    Ok(())
}

pub(super) fn archive_assignment(
    connection: &Connection,
    member_id: &str,
) -> Result<(), DatabaseError> {
    connection.execute(
        "INSERT INTO team_work_history
            (id, member_id, owner_id, origin, role, task, acceptance, team_worktree, execution_worktree, task_state)
         SELECT COALESCE(w.work_item_id, w.id), w.id, p.id, w.notify_session, w.role, w.task,
                w.acceptance, w.worktree,
                CASE WHEN w.task_state = 'pending' THEN w.worktree ELSE COALESCE(w.execution_worktree, w.worktree) END,
                w.task_state
         FROM team_members w JOIN team_members p ON p.id = w.parent_id
         WHERE w.id = ?1 AND p.kind = 'bot' AND w.task_state IS NOT NULL AND w.task <> ''",
        [member_id],
    )?;
    Ok(())
}

/// A terminal closed by the user dismisses its holder, taking the Team messages with it. Keep
/// only bounded previews already stamped with each archived assignment's own exact origin.
pub(super) fn preserve_dismissed_work(
    connection: &Connection,
    member_id: &str,
) -> Result<(), DatabaseError> {
    archive_assignment(connection, member_id)?;
    connection.execute(
        "INSERT OR IGNORE INTO team_work_archived_reports (assignment_id, id, kind, body, created_at, source_order)
         SELECT h.id, m.id, m.kind, substr(m.body, 1, ?2), m.created_at, m.rowid
         FROM team_work_history h JOIN team_messages m ON m.id IN (
             SELECT r.id FROM team_messages r
             WHERE r.work_item_id = h.id AND r.report_origin = h.origin
               AND r.kind IN ('done', 'failed', 'noReport', 'needsYou')
             ORDER BY r.created_at DESC, r.rowid DESC LIMIT ?3
         )
         WHERE h.member_id = ?1",
        params![member_id, REPORT_CHARS as i64 * 2, REPORT_LIMIT],
    )?;
    Ok(())
}

pub(super) fn rotate_assignment(
    connection: &Connection,
    member_id: &str,
    id: &str,
    origin: Option<&str>,
) -> Result<(), DatabaseError> {
    connection.execute(
        "UPDATE team_members SET work_item_id = ?2, notify_session = ?3 WHERE id = ?1",
        params![member_id, id, origin],
    )?;
    Ok(())
}

fn report_preview(body: &str) -> String {
    let mut chars = body
        .chars()
        .filter(|ch| !ch.is_control() || matches!(*ch, '\n' | '\t'));
    let mut preview: String = chars.by_ref().take(REPORT_CHARS).collect();
    if chars.next().is_some() {
        preview.push('…');
    }
    preview
}

pub(super) fn rows(
    connection: &Connection,
    bot: &str,
    origin: Option<&str>,
) -> Result<Vec<TeamWork>, DatabaseError> {
    let mut current = connection.prepare(
        "SELECT COALESCE(w.work_item_id, w.id), w.id, w.role, w.task, w.acceptance, w.worktree,
                CASE WHEN w.task_state = 'pending' THEN w.worktree ELSE COALESCE(w.execution_worktree, w.worktree) END,
                w.session_id, w.notify_session,
                w.task_state, w.dispatch_state, 0
         FROM team_members w JOIN team_members p ON p.id = w.parent_id
         WHERE p.kind = 'bot' AND p.bot_id = ?1
           AND w.task_state IS NOT NULL AND w.task <> ''
           AND (?2 IS NULL OR w.notify_session = ?2)
         ORDER BY w.rowid DESC",
    )?;
    let mut history = connection.prepare(
        "SELECT h.id, h.member_id, h.role, h.task, h.acceptance, h.team_worktree, h.execution_worktree,
                NULL, h.origin, h.task_state, NULL, 1
         FROM team_work_history h JOIN team_members p ON p.id = h.owner_id
         WHERE p.kind = 'bot' AND p.bot_id = ?1 AND (?2 IS NULL OR h.origin = ?2)
         ORDER BY h.rowid DESC LIMIT ?3",
    )?;
    let decode = |row: &rusqlite::Row<'_>| {
        Ok(TeamWork {
            id: row.get(0)?,
            member_id: row.get(1)?,
            role: row.get(2)?,
            task: row.get(3)?,
            acceptance: row.get(4)?,
            team_worktree: row.get(5)?,
            execution_worktree: row.get(6)?,
            session_id: row.get(7)?,
            origin: row.get(8)?,
            task_state: TaskState::parse(&row.get::<_, String>(9)?),
            dispatch_state: row
                .get::<_, Option<String>>(10)?
                .as_deref()
                .and_then(DispatchState::parse),
            archived: row.get(11)?,
            waiting: false,
            depends_on: Vec::new(),
            reports: Vec::new(),
        })
    };
    let mut work = current
        .query_map(params![bot, origin], decode)?
        .chain(history.query_map(params![bot, origin, HISTORY_LIMIT], decode)?)
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut dependencies = connection.prepare(
        "SELECT d.depends_on, COALESCE(p.task_state = 'done', 0)
         FROM team_dependencies d JOIN team_members p ON p.id = d.depends_on
         WHERE d.member_id = ?1 ORDER BY d.rowid",
    )?;
    let mut reports = connection.prepare(
        "SELECT m.id, m.kind, substr(m.body, 1, ?4), m.created_at,
                EXISTS(SELECT 1 FROM team_turn_changes c WHERE c.message_id = m.id),
                COALESCE(m.report_session = ?3, 0)
         FROM team_messages m
         WHERE m.work_item_id = ?1 AND m.report_origin = ?2
           AND m.kind IN ('done', 'failed', 'noReport', 'needsYou')
         ORDER BY m.created_at DESC, m.rowid DESC LIMIT ?5",
    )?;
    let mut archived_reports = connection.prepare(
        "SELECT id, kind, body, created_at, 0, 0 FROM team_work_archived_reports
         WHERE assignment_id = ?1 ORDER BY created_at DESC, source_order DESC",
    )?;
    for item in &mut work {
        if !item.archived {
            for dep in dependencies.query_map([&item.member_id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?))
            })? {
                let (id, done) = dep?;
                item.depends_on.push(id);
                item.waiting |= !done;
            }
        }
        // No inferred origin and no private exchanges. A report with unstamped legacy provenance
        // cannot be safely assigned to a particular conversation or generation.
        if let Some(origin) = item.origin.as_ref().filter(|origin| {
            origin
                .parse::<crate::bots::conversation_key::SessionKey>()
                .is_ok_and(|key| key.bot() == bot)
        }) {
            let decode_report = |row: &rusqlite::Row<'_>| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, bool>(4)?,
                    row.get::<_, bool>(5)?,
                ))
            };
            let mut saved = reports
                .query_map(
                    params![
                        item.id,
                        origin,
                        item.session_id,
                        REPORT_CHARS as i64 * 2,
                        REPORT_LIMIT
                    ],
                    decode_report,
                )?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            if item.archived && saved.is_empty() {
                // A dismissed holder's original report/diff is gone; only its preview survives.
                saved = archived_reports
                    .query_map([&item.id], decode_report)?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
            }
            for (id, kind, body, created_at, has_changes, current_attempt) in saved {
                if let Some(kind) = MessageKind::parse(&kind) {
                    item.reports.push(WorkReport {
                        id,
                        kind,
                        body: report_preview(&body),
                        created_at: UnixSecs::new(
                            u32::try_from(created_at.max(0)).unwrap_or(u32::MAX),
                        ),
                        has_changes,
                        current_attempt,
                    });
                }
            }
        } else {
            item.origin = None;
        }
    }
    Ok(work)
}

pub(super) fn is_current_report(connection: &Connection, id: &str) -> Result<bool, DatabaseError> {
    Ok(connection.query_row(
        "SELECT EXISTS (
             SELECT 1 FROM team_messages m JOIN team_members t ON t.id = m.member_id
             WHERE m.id = ?1
               AND ((m.work_item_id = COALESCE(t.work_item_id, t.id)
                     AND m.report_session = t.session_id)
                    OR (m.work_item_id IS NULL AND t.work_item_id IS NULL))
         )",
        [id],
        |row| row.get(0),
    )?)
}

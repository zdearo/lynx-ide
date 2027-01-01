//! Bot Work only projects authoritative Team facts. The absence of a terminal is not evidence of failure.

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::agents::activity::AgentStatus;
use crate::storage::{Database, DatabaseError};
use crate::team::team_model::{DispatchState, MessageKind, TaskState};
use crate::team::team_work::TeamWork;
use crate::unix_secs::UnixSecs;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkSessionState {
    Connected(Option<AgentStatus>),
    Disconnected,
    Ended,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum BotWorkStatus {
    Queued,
    Waiting,
    Working,
    NeedsYou,
    TurnEnded,
    Done,
    Failed,
    Stopped,
    Disconnected,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BotWorkReport {
    pub id: String,
    pub kind: String,
    pub body: String,
    pub created_at: UnixSecs,
    /// A captured Team change record is available by this report id. No inferred file or test status.
    pub has_changes: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BotWorkItem {
    /// Stable for a task through retries. A member and its terminal can be reused for another task.
    pub id: String,
    pub member_id: String,
    pub role: String,
    pub task: String,
    pub acceptance: String,
    pub team_worktree: String,
    pub execution_worktree: String,
    /// A current terminal that can be opened, never a historical assignment's reused terminal.
    pub session_id: Option<String>,
    pub origin: Option<String>,
    pub status: BotWorkStatus,
    pub depends_on: Vec<String>,
    pub reports: Vec<BotWorkReport>,
    /// The agent and model of the member's latest worker conversation, filled by who reads the chats.
    pub agent: Option<String>,
    pub model: Option<String>,
}

/// Fills the agent and model each member's latest worker conversation had.
pub fn with_launch(items: &mut [BotWorkItem], database: &Database) -> Result<(), DatabaseError> {
    for item in items {
        if let Some((agent, model)) = database.chat_member_launch(&item.member_id)? {
            item.agent = Some(agent);
            item.model = model;
        }
    }
    Ok(())
}

pub(super) fn project(work: TeamWork, session: WorkSessionState) -> BotWorkItem {
    let status = match work.task_state {
        Some(TaskState::Done) => BotWorkStatus::Done,
        Some(TaskState::Failed) => BotWorkStatus::Failed,
        Some(TaskState::Cancelled) => BotWorkStatus::Stopped,
        _ if work.archived
            || work.dispatch_state == Some(DispatchState::Stopped)
                && work.task_state == Some(TaskState::Running) =>
        {
            BotWorkStatus::Stopped
        }
        Some(TaskState::Pending) if work.waiting => BotWorkStatus::Waiting,
        Some(TaskState::Pending) => BotWorkStatus::Queued,
        Some(TaskState::Running) => match session {
            WorkSessionState::Disconnected => BotWorkStatus::Disconnected,
            WorkSessionState::Ended => BotWorkStatus::Stopped,
            WorkSessionState::Connected(Some(AgentStatus::Working)) => BotWorkStatus::Working,
            WorkSessionState::Connected(Some(AgentStatus::NeedsYou)) => BotWorkStatus::NeedsYou,
            // A reused terminal can still display its previous task's Done hook. The scoped
            // NoReport record proves a turn ended for this assignment and attempt.
            WorkSessionState::Connected(_)
                if work
                    .reports
                    .iter()
                    .find(|report| report.current_attempt)
                    .is_some_and(|report| report.kind == MessageKind::NoReport) =>
            {
                BotWorkStatus::TurnEnded
            }
            _ => BotWorkStatus::Unknown,
        },
        None => BotWorkStatus::Unknown,
    };
    let can_open = !work.archived
        && work.dispatch_state == Some(DispatchState::Running)
        && work.task_state != Some(TaskState::Pending)
        && matches!(
            session,
            WorkSessionState::Connected(_) | WorkSessionState::Disconnected
        );
    BotWorkItem {
        id: work.id,
        member_id: work.member_id,
        role: work.role,
        task: work.task,
        acceptance: work.acceptance,
        team_worktree: work.team_worktree,
        execution_worktree: work.execution_worktree,
        session_id: work.session_id.filter(|_| can_open),
        origin: work.origin,
        status,
        depends_on: work.depends_on,
        agent: None,
        model: None,
        reports: work
            .reports
            .into_iter()
            .map(|report| BotWorkReport {
                id: report.id,
                kind: report.kind.as_str().to_owned(),
                body: report.body,
                created_at: report.created_at,
                has_changes: report.has_changes,
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remote_work() -> TeamWork {
        TeamWork {
            id: "remote-assignment".into(),
            member_id: "remote-member".into(),
            role: "Reviewer".into(),
            task: "Review".into(),
            acceptance: "Summarize findings".into(),
            team_worktree: "/repo".into(),
            execution_worktree: "lynx-ssh://host/checkout".into(),
            session_id: Some("remote-attempt".into()),
            origin: Some("bot:docs:thread".into()),
            task_state: Some(TaskState::Running),
            dispatch_state: Some(DispatchState::Running),
            archived: false,
            waiting: false,
            depends_on: Vec::new(),
            reports: Vec::new(),
        }
    }

    #[test]
    fn remote_transport_loss_is_not_a_task_failure_or_missing_inventory() {
        let disconnected = project(remote_work(), WorkSessionState::Disconnected);
        assert_eq!(disconnected.status, BotWorkStatus::Disconnected);
        assert_eq!(disconnected.session_id.as_deref(), Some("remote-attempt"));
        assert_eq!(disconnected.execution_worktree, "lynx-ssh://host/checkout");
        let unknown = project(remote_work(), WorkSessionState::Unknown);
        assert_eq!(unknown.status, BotWorkStatus::Unknown);
        assert!(unknown.session_id.is_none());
        let ended = project(remote_work(), WorkSessionState::Ended);
        assert_eq!(ended.status, BotWorkStatus::Stopped);
        assert!(ended.session_id.is_none());
        let mut already_done = remote_work();
        already_done.task_state = Some(TaskState::Done);
        assert_eq!(
            project(already_done, WorkSessionState::Disconnected).status,
            BotWorkStatus::Done,
        );
    }
}

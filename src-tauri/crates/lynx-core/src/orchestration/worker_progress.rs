//! What a bot's thread shows about the workers its turn started. The task is the team's: its state and its reports
//! say what was done. The terminal says only whether the worker waits for a person or has finished its turn, so a
//! finished turn is never shown as a finished task.

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::agents::activity::AgentStatus;
use crate::team::team_model::{MessageKind, TaskState};

/// What a worker shows in the thread that started it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ProgressState {
    /// Its task waits for the tasks it depends on.
    Waiting,
    Running,
    /// The worker waits for an answer that only a person can give, in its terminal.
    NeedsYou,
    /// The worker's turn ended and it sent no report. It may still have work, so the task is not finished.
    TurnEnded,
    Done,
    Failed,
    /// Cancelled, or its process ended while the task still ran.
    Stopped,
}

/// One worker of the thread, with the state it shows. Its output and its reports are not part of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WorkerProgress {
    pub member_id: String,
    pub role: String,
    pub state: ProgressState,
}

/// What the progress is read from, for one worker: its task, whether its process runs, the status its terminal
/// reports, and the newest report it sent (done, failed, no report or needs you).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkerFacts {
    pub task: TaskState,
    pub process_running: bool,
    pub agent: Option<AgentStatus>,
    pub last_report: Option<MessageKind>,
}

/// The state a worker shows. The task's own result comes first; a running task is read from its terminal.
pub fn progress_of(facts: WorkerFacts) -> ProgressState {
    match facts.task {
        TaskState::Pending => ProgressState::Waiting,
        TaskState::Done => ProgressState::Done,
        TaskState::Failed => ProgressState::Failed,
        TaskState::Cancelled => ProgressState::Stopped,
        TaskState::Running if !facts.process_running => ProgressState::Stopped,
        TaskState::Running if facts.agent == Some(AgentStatus::NeedsYou) => ProgressState::NeedsYou,
        TaskState::Running
            if facts.agent == Some(AgentStatus::Done)
                && facts.last_report == Some(MessageKind::NoReport) =>
        {
            ProgressState::TurnEnded
        }
        TaskState::Running => ProgressState::Running,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(
        task: TaskState,
        process_running: bool,
        agent: Option<AgentStatus>,
        last_report: Option<MessageKind>,
    ) -> WorkerFacts {
        WorkerFacts {
            task,
            process_running,
            agent,
            last_report,
        }
    }

    #[test]
    fn a_task_that_waits_for_others_shows_waiting_whatever_its_terminal_says() {
        assert_eq!(
            progress_of(facts(TaskState::Pending, false, None, None)),
            ProgressState::Waiting
        );
        assert_eq!(
            progress_of(facts(
                TaskState::Pending,
                true,
                Some(AgentStatus::Working),
                None
            )),
            ProgressState::Waiting
        );
    }

    #[test]
    fn a_finished_task_is_done_or_failed_even_when_the_terminal_is_idle() {
        assert_eq!(
            progress_of(facts(
                TaskState::Done,
                true,
                Some(AgentStatus::Done),
                Some(MessageKind::Done)
            )),
            ProgressState::Done
        );
        assert_eq!(
            progress_of(facts(
                TaskState::Failed,
                false,
                None,
                Some(MessageKind::NoReport)
            )),
            ProgressState::Failed
        );
        assert_eq!(
            progress_of(facts(TaskState::Cancelled, false, None, None)),
            ProgressState::Stopped
        );
    }

    #[test]
    fn a_running_task_shows_running_while_its_worker_works() {
        assert_eq!(
            progress_of(facts(
                TaskState::Running,
                true,
                Some(AgentStatus::Working),
                None
            )),
            ProgressState::Running
        );
        assert_eq!(
            progress_of(facts(TaskState::Running, true, None, None)),
            ProgressState::Running
        );
    }

    #[test]
    fn a_worker_that_waits_for_a_person_shows_needs_you() {
        assert_eq!(
            progress_of(facts(
                TaskState::Running,
                true,
                Some(AgentStatus::NeedsYou),
                Some(MessageKind::NeedsYou)
            )),
            ProgressState::NeedsYou
        );
    }

    #[test]
    fn a_finished_turn_without_a_report_shows_turn_ended_and_the_task_is_not_done() {
        assert_eq!(
            progress_of(facts(
                TaskState::Running,
                true,
                Some(AgentStatus::Done),
                Some(MessageKind::NoReport)
            )),
            ProgressState::TurnEnded
        );
    }

    #[test]
    fn a_turn_that_ended_before_its_report_is_only_running() {
        assert_eq!(
            progress_of(facts(
                TaskState::Running,
                true,
                Some(AgentStatus::Done),
                None
            )),
            ProgressState::Running
        );
    }

    #[test]
    fn a_worker_that_resumed_after_a_turn_without_report_is_running_again() {
        assert_eq!(
            progress_of(facts(
                TaskState::Running,
                true,
                Some(AgentStatus::Working),
                Some(MessageKind::NoReport)
            )),
            ProgressState::Running
        );
    }

    #[test]
    fn a_task_whose_process_ended_while_it_ran_is_stopped() {
        assert_eq!(
            progress_of(facts(
                TaskState::Running,
                false,
                Some(AgentStatus::Done),
                Some(MessageKind::NoReport)
            )),
            ProgressState::Stopped
        );
    }

    #[test]
    fn a_state_keeps_its_name_on_the_wire() {
        assert_eq!(
            serde_json::to_string(&ProgressState::TurnEnded).expect("json"),
            "\"turnEnded\""
        );
    }
}

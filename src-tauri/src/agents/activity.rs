//! What an agent session is doing, from the signals its harness gives: hooks, and the foreground job.
//! Output and terminal titles are never read for status: without a signal the status is `Unknown`.

use serde::{Deserialize, Serialize};
use specta::Type;

/// What the user sees for an agent session. `Done` means it finished and nobody has looked yet.
/// `Unknown` means no authoritative signal has arrived (no hook, and its job is not in the foreground).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum AgentStatus {
    Working,
    NeedsYou,
    Done,
    Idle,
    Unknown,
}

/// A hook event, already translated from the harness's own event names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookEvent {
    /// The harness started a session the user can type into.
    Started,
    /// A turn is running: a prompt was submitted or a tool ran.
    Working,
    /// The harness waits for an answer or an approval.
    NeedsYou,
    /// The turn ended.
    Finished,
    /// The harness session ended. The monitor turns the session back into a shell; the rules
    /// keep no status for it.
    Ended,
}

/// Turns the authoritative signals of one session into its status.
#[derive(Debug)]
pub struct AgentActivity {
    status: AgentStatus,
}

impl Default for AgentActivity {
    fn default() -> Self {
        Self {
            status: AgentStatus::Unknown,
        }
    }
}

impl AgentActivity {
    pub fn on_hook(&mut self, event: HookEvent) -> Option<AgentStatus> {
        match event {
            HookEvent::Started => self.change(AgentStatus::Idle),
            HookEvent::Working => self.change(AgentStatus::Working),
            HookEvent::NeedsYou => self.change(AgentStatus::NeedsYou),
            HookEvent::Finished => match self.status {
                AgentStatus::Working | AgentStatus::NeedsYou => self.change(AgentStatus::Done),
                AgentStatus::Unknown => self.change(AgentStatus::Idle),
                AgentStatus::Done | AgentStatus::Idle => None,
            },
            HookEvent::Ended => None,
        }
    }

    /// The agent's job was seen in the foreground. That proves it runs, not what it does, so it
    /// only lifts `Unknown`; a hook that already spoke is not overridden.
    pub fn on_foreground_agent(&mut self) -> Option<AgentStatus> {
        if self.status == AgentStatus::Unknown {
            self.change(AgentStatus::Idle)
        } else {
            None
        }
    }

    /// The user looked at the session, so a finished turn is no longer news.
    pub fn mark_seen(&mut self) -> Option<AgentStatus> {
        if self.status == AgentStatus::Done {
            self.change(AgentStatus::Idle)
        } else {
            None
        }
    }

    fn change(&mut self, next: AgentStatus) -> Option<AgentStatus> {
        if self.status == next {
            return None;
        }
        self.status = next;
        Some(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_with_no_signal_is_unknown() {
        assert_eq!(AgentActivity::default().status, AgentStatus::Unknown);
    }

    #[test]
    fn hooks_drive_working_and_finished_turns() {
        let mut activity = AgentActivity::default();
        assert_eq!(
            activity.on_hook(HookEvent::Working),
            Some(AgentStatus::Working)
        );
        assert_eq!(
            activity.on_hook(HookEvent::Finished),
            Some(AgentStatus::Done)
        );
    }

    #[test]
    fn a_finished_hook_on_a_session_with_no_turn_is_idle_then_nothing() {
        let mut activity = AgentActivity::default();
        assert_eq!(
            activity.on_hook(HookEvent::Finished),
            Some(AgentStatus::Idle)
        );
        assert_eq!(activity.on_hook(HookEvent::Finished), None);
    }

    #[test]
    fn a_permission_request_needs_you_until_the_tool_resumes() {
        let mut activity = AgentActivity::default();
        activity.on_hook(HookEvent::Working);
        assert_eq!(
            activity.on_hook(HookEvent::NeedsYou),
            Some(AgentStatus::NeedsYou)
        );
        assert_eq!(
            activity.on_hook(HookEvent::Working),
            Some(AgentStatus::Working)
        );
    }

    #[test]
    fn a_question_repeated_by_its_hook_is_one_status_change() {
        let mut activity = AgentActivity::default();
        let changes = [
            activity.on_hook(HookEvent::NeedsYou),
            activity.on_hook(HookEvent::NeedsYou),
        ];
        assert_eq!(changes, [Some(AgentStatus::NeedsYou), None]);
    }

    #[test]
    fn the_foreground_lifts_unknown_to_idle_and_never_overrides_a_hook() {
        let mut activity = AgentActivity::default();
        assert_eq!(activity.on_foreground_agent(), Some(AgentStatus::Idle));
        assert_eq!(activity.on_foreground_agent(), None);
        activity.on_hook(HookEvent::Working);
        assert_eq!(activity.on_foreground_agent(), None);
        assert_eq!(activity.status, AgentStatus::Working);
    }

    #[test]
    fn mark_seen_clears_done_and_nothing_else() {
        let mut activity = AgentActivity::default();
        activity.on_hook(HookEvent::Working);
        assert_eq!(activity.mark_seen(), None);
        activity.on_hook(HookEvent::Finished);
        assert_eq!(activity.mark_seen(), Some(AgentStatus::Idle));
        assert_eq!(activity.status, AgentStatus::Idle);
    }
}

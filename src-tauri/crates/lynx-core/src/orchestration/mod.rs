//! Orchestration: an orchestrator in the team starts workers for the tasks of its members. Each worker is the
//! member it was started for, so the team holds the work; this module holds the rules and the tools that act on it.

use crate::agents::activity::AgentStatus;

pub mod bot_work;
pub mod dependency_results;
pub mod member_queries;
pub mod reports;
pub mod service;
pub mod tools;
pub mod worker_progress;

// The in-memory host the app's own tests build on.
#[cfg(any(test, feature = "test-support"))]
#[cfg_attr(not(test), allow(dead_code, unused_imports))]
pub mod service_tests;

/// Whether a question may be typed into a session now: its agent is idle or done, and the person has no draft.
pub fn free_to_type(status: Option<AgentStatus>, draft: bool) -> bool {
    !draft && matches!(status, Some(AgentStatus::Idle | AgentStatus::Done))
}

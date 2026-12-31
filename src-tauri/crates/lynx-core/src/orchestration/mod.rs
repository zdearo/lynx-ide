//! Orchestration: an orchestrator in the team starts workers for the tasks of its members. Each worker is the
//! member it was started for, so the team holds the work; this module holds the rules and the tools that act on it.

use serde::{Deserialize, Serialize};
use specta::Type;

pub mod bot_work;
pub mod dependency_results;
pub mod member_queries;
pub mod reports;
pub mod service;
pub mod tools;
pub mod worker_progress;

#[cfg(any(test, feature = "test-support"))]
#[cfg_attr(not(test), allow(dead_code, unused_imports))]
pub mod service_tests;

/// How hard an agent thinks. Each agent's launch line maps it to its own flag; agents without one ignore it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum AgentEffort {
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

/// Orchestration: a coordinator agent starts workers for its tasks. Off until the user turns it on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct OrchestrationConfig {
    pub enabled: bool,
}

/// Placement requested for one delegation. A host and checkout are never matched by display name.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectTarget {
    pub project_id: String,
    pub worktree: Option<String>,
    pub host_id: Option<String>,
}

/// How an SSH worktree is named on the desktop.
pub const WORKTREE_PREFIX: &str = "lynx-ssh://";

/// The id of an SSH worktree key, or None for a local path.
pub fn worktree_id_for_key(key: &str) -> Result<Option<&str>, String> {
    if !key.starts_with("lynx-ssh:") {
        return Ok(None);
    }
    key.strip_prefix(WORKTREE_PREFIX)
        .filter(|id| uuid::Uuid::parse_str(id).is_ok_and(|parsed| parsed.to_string() == *id))
        .map(Some)
        .ok_or_else(|| "The SSH worktree identifier is invalid".to_owned())
}

const MAX_ARGS: usize = 40;
const MAX_ARG: usize = 4096;

pub fn validate_argv(argv: &[String]) -> Result<(), String> {
    let program = argv.first().map(String::as_str).unwrap_or_default();
    if program.is_empty()
        || program.starts_with('-')
        || argv.len() > MAX_ARGS
        || argv
            .iter()
            .any(|arg| arg.len() > MAX_ARG || arg.chars().any(char::is_control))
    {
        return Err(
            "Supply an executable and up to 39 literal arguments without control characters."
                .into(),
        );
    }
    Ok(())
}

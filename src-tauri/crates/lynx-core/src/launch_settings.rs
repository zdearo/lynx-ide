//! The settings that decide how an agent is started and coordinated, shared with a host.

use serde::{Deserialize, Serialize};
use specta::Type;

/// How every agent starts, in a new terminal or a new conversation: `Manual` keeps its permission
/// prompts, and `Yolo` adds each agent's own flag that skips them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum LaunchMode {
    Manual,
    #[default]
    Yolo,
}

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

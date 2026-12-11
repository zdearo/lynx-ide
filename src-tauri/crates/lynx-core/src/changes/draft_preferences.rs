use serde::{Deserialize, Serialize};
use specta::Type;

/// Which agent CLI writes a commit message. `Auto` takes the first one installed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum CommitMessageAgent {
    #[default]
    Auto,
    Claude,
    Codex,
    Opencode,
}

/// The style part of a commit message instruction. Lynx's output rules always follow it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum CommitMessageStyle {
    #[default]
    Conventional,
    Plain,
    Custom,
}

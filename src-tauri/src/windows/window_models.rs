use serde::{Deserialize, Serialize};
use specta::Type;
use tauri_specta::Event;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Type,
)]
#[serde(rename_all = "lowercase")]
pub enum WindowClaimKind {
    Workspace,
    Project,
    Worktree,
    Terminal,
    Bot,
}

impl WindowClaimKind {
    pub const ALL: [Self; 5] = [
        Self::Workspace,
        Self::Project,
        Self::Worktree,
        Self::Terminal,
        Self::Bot,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Workspace => "workspace",
            Self::Project => "project",
            Self::Worktree => "worktree",
            Self::Terminal => "terminal",
            Self::Bot => "bot",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == value)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Type)]
pub struct WindowClaim {
    pub kind: WindowClaimKind,
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct WindowInfo {
    pub label: String,
    pub number: u32,
    pub claims: Vec<WindowClaim>,
}

/// Both the command result and the `lynx-windows-changed` event payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, Event)]
#[tauri_specta(event_name = "lynx-windows-changed")]
#[specta(skip_attr = "tauri_specta")]
#[serde(rename_all = "camelCase")]
pub struct WindowSnapshot {
    pub label: String,
    pub windows: Vec<WindowInfo>,
}

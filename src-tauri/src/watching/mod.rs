//! Watches the worktrees selected by each window, so the interface reads files again as agents
//! write them.

pub mod watch_commands;
mod watch_state;
pub mod worktree_events;

pub use lynx_core::watching::worktree_watcher::{ChangeSink, WorktreeWatcher};

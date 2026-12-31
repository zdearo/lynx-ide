//! The chat layout's side of the app: one agent conversation per worktree, over a protocol.

pub mod chat_commands;
pub mod chat_history;
pub mod chat_models;
pub use lynx_core::chat::chat_sessions;
pub mod chat_tools;
pub mod remote_chats;
pub mod worker_runs;

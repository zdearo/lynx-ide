//! The chat layout's side of the app: one agent conversation per worktree, over a protocol.

pub mod chat_commands;
pub mod chat_models;
pub mod chat_tools;
pub mod remote_chats;
pub mod triggered_chat;
pub mod worker_runs;
pub use lynx_core::chat::{chat_history, chat_queue, chat_sessions};

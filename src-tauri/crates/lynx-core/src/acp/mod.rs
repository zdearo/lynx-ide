//! Chat sessions with agents that speak the Agent Client Protocol.

mod chat_session;
pub mod opencode_environment;

pub use chat_session::{
    ChatError, ChatEvent, ChatSession, FileChange, PermissionChoice, ToolActivity,
};

#[cfg(test)]
mod chat_session_tests;

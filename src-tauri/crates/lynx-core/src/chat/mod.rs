//! Chat sessions with agents over a protocol: ACP, or the agent's own.

mod chat_session;
pub mod claude_session;
pub mod opencode_environment;

pub use chat_session::{
    ChatError, ChatEvent, ChatSession, FileChange, PermissionChoice, ToolActivity,
};
pub use claude_session::ClaudeSession;

#[cfg(test)]
mod chat_session_tests;

//! Chat sessions with agents over a protocol: ACP, or the agent's own.

#[cfg(feature = "storage")]
pub mod chat_dispatch;
#[cfg(feature = "storage")]
pub mod chat_history;
#[cfg(feature = "storage")]
pub mod chat_queue;
mod chat_session;
pub mod chat_sessions;
pub mod claude_session;
pub mod codex_session;
pub mod conversation_key;
pub mod opencode_environment;
pub mod restricted;

pub use chat_session::{
    ChatError, ChatEvent, ChatMode, ChatSession, ContextCategory, ContextUsage, FileChange,
    PermissionChoice, Prompt, PromptImage, Question, QuestionOption, ToolActivity,
};
pub use claude_session::ClaudeSession;
pub use codex_session::CodexSession;

#[cfg(test)]
mod chat_session_tests;
#[cfg(feature = "storage")]
pub mod worker_runs;

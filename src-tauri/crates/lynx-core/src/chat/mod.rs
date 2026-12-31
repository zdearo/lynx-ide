//! Chat sessions with agents over a protocol: ACP, or the agent's own.

mod chat_session;
pub mod claude_session;
pub mod codex_session;
pub mod opencode_environment;

pub use chat_session::{
    ChatError, ChatEvent, ChatMode, ChatSession, ContextCategory, ContextUsage, FileChange,
    PermissionChoice, Prompt, PromptImage, Question, QuestionOption, ToolActivity,
};
pub use claude_session::ClaudeSession;
pub use codex_session::CodexSession;

#[cfg(test)]
mod chat_session_tests;

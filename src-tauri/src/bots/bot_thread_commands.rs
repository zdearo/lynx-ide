//! The commands that branch a bot's conversation into a new thread. The work sits in `bot_branch`; this file only
//! resolves the bot's folder, reads the protection of the thread, and turns each refusal into a kind the screen
//! can name. A protection that cannot be read refuses the copy: nothing is copied on a guess.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Serialize;
use specta::Type;
use tauri::State;

use super::bot_artifact::ArtifactError;
use super::bot_artifact_flow::FlowError;
use super::bot_branch::{self, BranchError};
use super::bot_chat::BotChat;
use super::bot_folder::{BotError, BotFolder, BotsRoot};
use super::bot_thread::ThreadSummary;

/// What went wrong, as a stable kind the screen branches on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ConversationErrorKind {
    /// The conversation or its origin holds protected content, or its protection cannot be read.
    Confidential,
    NotAReply,
    Stopped,
    MessageNotFound,
    InvalidRequest,
    /// The request id was already used for another branch.
    RequestReused,
    UnknownBot,
    UnknownThread,
    /// The bot is answering, or a revision of this artifact is being written.
    Busy,
    /// The artifact changed since it was read: reload it.
    Conflict,
    NoDraft,
    DraftChanged,
    DraftExists,
    UnknownVersion,
    NoVersion,
    InvalidName,
    TooLarge,
    InvalidComment,
    TooManyComments,
    /// The engine did not write a revision. Nothing changed.
    Engine,
    EmptyRevision,
    Other,
}

/// A refusal of a thread or artifact command: its kind, and a message for the log, not for the screen.
#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ConversationError {
    pub kind: ConversationErrorKind,
    pub message: String,
}

impl ConversationError {
    pub fn new(kind: ConversationErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

fn bot_kind(error: &BotError) -> ConversationErrorKind {
    match error {
        BotError::UnknownBot => ConversationErrorKind::UnknownBot,
        BotError::UnknownThread => ConversationErrorKind::UnknownThread,
        BotError::Busy => ConversationErrorKind::Busy,
        _ => ConversationErrorKind::Other,
    }
}

fn artifact_kind(error: &ArtifactError) -> ConversationErrorKind {
    match error {
        ArtifactError::InvalidName => ConversationErrorKind::InvalidName,
        ArtifactError::TooLarge => ConversationErrorKind::TooLarge,
        ArtifactError::InvalidComment => ConversationErrorKind::InvalidComment,
        ArtifactError::TooManyComments => ConversationErrorKind::TooManyComments,
        ArtifactError::Conflict { .. } => ConversationErrorKind::Conflict,
        ArtifactError::NoDraft => ConversationErrorKind::NoDraft,
        ArtifactError::DraftChanged { .. } => ConversationErrorKind::DraftChanged,
        ArtifactError::DraftExists { .. } => ConversationErrorKind::DraftExists,
        ArtifactError::UnknownVersion(_) => ConversationErrorKind::UnknownVersion,
        ArtifactError::NoVersion => ConversationErrorKind::NoVersion,
        ArtifactError::Io(_) | ArtifactError::Json(_) => ConversationErrorKind::Other,
    }
}

impl From<BotError> for ConversationError {
    fn from(error: BotError) -> Self {
        Self::new(bot_kind(&error), error.to_string())
    }
}

impl From<BranchError> for ConversationError {
    fn from(error: BranchError) -> Self {
        let kind = match &error {
            BranchError::MessageNotFound | BranchError::AmbiguousMessage => {
                ConversationErrorKind::MessageNotFound
            }
            BranchError::NotBranchable => ConversationErrorKind::NotAReply,
            BranchError::Confidential => ConversationErrorKind::Confidential,
            BranchError::InvalidRequest => ConversationErrorKind::InvalidRequest,
            BranchError::RequestReused => ConversationErrorKind::RequestReused,
            BranchError::Bot(inner) => bot_kind(inner),
            BranchError::Origin(_) | BranchError::Io(_) => ConversationErrorKind::Other,
        };
        Self::new(kind, error.to_string())
    }
}

impl From<ArtifactError> for ConversationError {
    fn from(error: ArtifactError) -> Self {
        Self::new(artifact_kind(&error), error.to_string())
    }
}

impl From<FlowError> for ConversationError {
    fn from(error: FlowError) -> Self {
        let kind = match &error {
            FlowError::Confidential => ConversationErrorKind::Confidential,
            FlowError::NotAReply => ConversationErrorKind::NotAReply,
            FlowError::Stopped => ConversationErrorKind::Stopped,
            FlowError::MessageNotFound => ConversationErrorKind::MessageNotFound,
            FlowError::NoVersion => ConversationErrorKind::NoVersion,
            FlowError::Busy => ConversationErrorKind::Busy,
            FlowError::Engine(_) => ConversationErrorKind::Engine,
            FlowError::EmptyRevision => ConversationErrorKind::EmptyRevision,
            FlowError::Artifact(inner) => artifact_kind(inner),
            FlowError::Bot(inner) => bot_kind(inner),
        };
        Self::new(kind, error.to_string())
    }
}

/// The bot's folder, if the bot exists.
pub fn bot_dir(root: &BotsRoot, id: &str) -> Result<PathBuf, ConversationError> {
    Ok(BotFolder::existing(&root.0, id)?.dir().to_path_buf())
}

/// Whether a thread holds protected content. Fails closed: a protection that cannot be read is a refusal, and an
/// unknown thread is reported as such.
pub fn thread_protected(chat: &BotChat, id: &str, thread: &str) -> Result<bool, ConversationError> {
    chat.thread_is_confidential(id, thread).map_err(|error| match error {
        BotError::UnknownThread => ConversationError::from(error),
        other => ConversationError::new(
            ConversationErrorKind::Confidential,
            format!("the protection of this thread cannot be read: {other}"),
        ),
    })
}

/// Runs blocking work and keeps its own error type, since the shared runner only takes the app's.
pub async fn blocking<T, F>(task: F) -> Result<T, ConversationError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, ConversationError> + Send + 'static,
{
    match tauri::async_runtime::spawn_blocking(task).await {
        Ok(result) => result,
        Err(error) => Err(ConversationError::new(
            ConversationErrorKind::Other,
            format!("background task failed: {error}"),
        )),
    }
}

/// Starts a new thread from a message of `thread`, with the history up to it. `request` is the id the screen
/// keeps for this branch: asked again with it, the same thread comes back and nothing is copied twice.
#[tauri::command]
#[specta::specta]
pub async fn bots_thread_branch(
    root: State<'_, Arc<BotsRoot>>,
    chat: State<'_, Arc<BotChat>>,
    id: String,
    thread: String,
    message: String,
    request: String,
) -> Result<ThreadSummary, ConversationError> {
    let root = Arc::clone(root.inner());
    let chat = Arc::clone(chat.inner());
    blocking(move || {
        let dir = bot_dir(&root, &id)?;
        let protected = thread_protected(&chat, &id, &thread)?;
        Ok(bot_branch::branch(
            &dir, &thread, &message, protected, &request,
        )?)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_protection_that_cannot_be_read_is_a_refusal_not_an_open_thread() {
        let refusal = ConversationError::from(BotError::Io(std::io::Error::other("disco")));
        assert_eq!(refusal.kind, ConversationErrorKind::Other);
        let branch = ConversationError::from(BranchError::Confidential);
        assert_eq!(branch.kind, ConversationErrorKind::Confidential);
    }

    #[test]
    fn a_thread_or_bot_that_is_missing_keeps_its_own_kind() {
        assert_eq!(
            ConversationError::from(BranchError::Bot(BotError::UnknownThread)).kind,
            ConversationErrorKind::UnknownThread
        );
        assert_eq!(
            ConversationError::from(BotError::UnknownBot).kind,
            ConversationErrorKind::UnknownBot
        );
    }

    #[test]
    fn a_revision_refusal_names_the_state_the_screen_must_reload() {
        assert_eq!(
            ConversationError::from(ArtifactError::Conflict { current: Some(2) }).kind,
            ConversationErrorKind::Conflict
        );
        assert_eq!(
            ConversationError::from(FlowError::Artifact(ArtifactError::DraftExists {
                id: "d".to_owned()
            }))
            .kind,
            ConversationErrorKind::DraftExists
        );
    }
}

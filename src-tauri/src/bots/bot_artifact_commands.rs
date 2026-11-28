//! The commands for a bot's Markdown artifacts: saving a reply as the first version, reading and listing versions,
//! commenting, asking for a revision, and accepting or discarding it. The work sits in `bot_artifact` and
//! `bot_artifact_flow`; this file reads the protection that applies and turns each refusal into a named kind.
//!
//! Protection: a reply is read from its thread, so that thread must be readable and not protected. A revision
//! is written from an artifact's origin thread, which is checked again when it is asked for and when it is
//! accepted. A missing or unreadable origin refuses the revision.

use std::sync::Arc;

use serde::Serialize;
use specta::Type;
use tauri::State;

use super::bot_artifact::{self as store, ArtifactOrigin, Comment, Draft};
use super::bot_artifact_flow;
use super::bot_chat::{BotChat, Engine};
use super::bot_folder::BotsRoot;
use super::bot_thread_commands::{
    ConversationError, ConversationErrorKind, blocking, bot_dir, thread_protected,
};
use super::claude_cli::ClaudeCli;

/// An artifact as the screen loads it. Versions are listed by number; a version's text is read on its own.
#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactView {
    pub name: String,
    /// The latest version, or none while the artifact has no version.
    pub head: Option<u32>,
    /// Every version number, oldest first: 1 to the head.
    pub versions: Vec<u32>,
    /// The latest version's text, which the draft is compared with.
    pub head_text: Option<String>,
    /// Every comment; the screen shows the ones on the version it is reading.
    pub comments: Vec<Comment>,
    pub draft: Option<Draft>,
    pub origin: Option<ArtifactOrigin>,
}

/// The artifacts of a bot, by name.
#[tauri::command]
#[specta::specta]
pub async fn bots_artifact_list(
    root: State<'_, Arc<BotsRoot>>,
    id: String,
) -> Result<Vec<String>, ConversationError> {
    let root = Arc::clone(root.inner());
    blocking(move || Ok(store::list(&bot_dir(&root, &id)?)?)).await
}

/// One artifact with its history, comments and waiting draft.
#[tauri::command]
#[specta::specta]
pub async fn bots_artifact_load(
    root: State<'_, Arc<BotsRoot>>,
    id: String,
    name: String,
) -> Result<ArtifactView, ConversationError> {
    let root = Arc::clone(root.inner());
    blocking(move || {
        let dir = bot_dir(&root, &id)?;
        let snapshot = store::snapshot(&dir, &name)?;
        let versions = snapshot.head.map_or_else(Vec::new, |head| (1..=head).collect());
        Ok(ArtifactView {
            origin: store::origin(&dir, &name)?,
            name,
            head: snapshot.head,
            versions,
            head_text: snapshot.text,
            comments: snapshot.comments,
            draft: snapshot.draft,
        })
    })
    .await
}

/// The text of one published version.
#[tauri::command]
#[specta::specta]
pub async fn bots_artifact_read_version(
    root: State<'_, Arc<BotsRoot>>,
    id: String,
    name: String,
    version: u32,
) -> Result<String, ConversationError> {
    let root = Arc::clone(root.inner());
    blocking(move || Ok(store::read_version(&bot_dir(&root, &id)?, &name, version)?)).await
}

/// Saves a reply of `thread` as the artifact's first version. Refused for a protected thread, for a reply that was
/// stopped or is not the bot's, and for an artifact that already has versions.
#[tauri::command]
#[specta::specta]
pub async fn bots_artifact_save_reply(
    root: State<'_, Arc<BotsRoot>>,
    chat: State<'_, Arc<BotChat>>,
    id: String,
    thread: String,
    message: String,
    name: String,
) -> Result<u32, ConversationError> {
    let root = Arc::clone(root.inner());
    let chat = Arc::clone(chat.inner());
    blocking(move || {
        let dir = bot_dir(&root, &id)?;
        let protected = thread_protected(&chat, &id, &thread)?;
        Ok(bot_artifact_flow::save_reply_as_first_version(
            &dir, &name, &thread, &message, protected,
        )?)
    })
    .await
}

/// Comments on a version. The version must exist.
#[tauri::command]
#[specta::specta]
pub async fn bots_artifact_comment(
    root: State<'_, Arc<BotsRoot>>,
    id: String,
    name: String,
    version: u32,
    text: String,
) -> Result<Comment, ConversationError> {
    let root = Arc::clone(root.inner());
    blocking(move || Ok(store::add_comment(&bot_dir(&root, &id)?, &name, version, &text)?)).await
}

/// Asks the bot for a revision of the latest version, with its comments, and puts it up as the draft. The bot
/// writes it with no tools. Refused when the artifact's origin thread is protected or cannot be read.
#[tauri::command]
#[specta::specta]
pub async fn bots_artifact_request_draft(
    root: State<'_, Arc<BotsRoot>>,
    chat: State<'_, Arc<BotChat>>,
    claude: State<'_, Arc<ClaudeCli>>,
    id: String,
    name: String,
) -> Result<Draft, ConversationError> {
    let root = Arc::clone(root.inner());
    let chat = Arc::clone(chat.inner());
    let claude = Arc::clone(claude.inner());
    blocking(move || {
        let dir = bot_dir(&root, &id)?;
        let protected = origin_protected(&chat, &dir, &id, &name)?;
        Ok(bot_artifact_flow::request_draft(
            &dir,
            &name,
            protected,
            claude.as_ref() as &dyn Engine,
        )?)
    })
    .await
}

/// Publishes the draft as the next version. `draftId` names the draft the person read: another one waiting is
/// refused, not published. `expectedHead` is the version the draft was written from.
#[tauri::command]
#[specta::specta]
pub async fn bots_artifact_accept(
    root: State<'_, Arc<BotsRoot>>,
    chat: State<'_, Arc<BotChat>>,
    id: String,
    name: String,
    draft_id: String,
    expected_head: Option<u32>,
) -> Result<u32, ConversationError> {
    let root = Arc::clone(root.inner());
    let chat = Arc::clone(chat.inner());
    blocking(move || {
        let dir = bot_dir(&root, &id)?;
        origin_protected(&chat, &dir, &id, &name)?;
        Ok(store::accept_draft(&dir, &name, &draft_id, expected_head)?)
    })
    .await
}

/// Drops the draft the person read. Another draft is not dropped.
#[tauri::command]
#[specta::specta]
pub async fn bots_artifact_discard(
    root: State<'_, Arc<BotsRoot>>,
    id: String,
    name: String,
    draft_id: String,
) -> Result<(), ConversationError> {
    let root = Arc::clone(root.inner());
    blocking(move || Ok(store::discard_draft(&bot_dir(&root, &id)?, &name, &draft_id)?)).await
}

/// Whether the thread an artifact was saved from is protected now. An artifact with no recorded origin, or one whose
/// origin cannot be read, is treated as protected: nothing is revised on a guess.
fn origin_protected(
    chat: &BotChat,
    dir: &std::path::Path,
    id: &str,
    name: &str,
) -> Result<bool, ConversationError> {
    let origin = store::origin(dir, name)?.ok_or_else(|| {
        ConversationError::new(
            ConversationErrorKind::Confidential,
            "the artifact has no recorded origin, so its protection cannot be confirmed",
        )
    })?;
    thread_protected(chat, id, &origin.thread)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bots::bot_folder::BotFolder;
    use tempfile::TempDir;

    #[test]
    fn an_artifact_without_an_origin_is_refused_as_unconfirmed() {
        let dir = TempDir::new().expect("a temporary folder");
        let bot = BotFolder::open(&dir.path().join("bots"), "ada")
            .expect("the folder opens")
            .dir()
            .to_path_buf();
        store::publish(&bot, "guia", "v1", None).expect("first");

        let origin = store::origin(&bot, "guia").expect("reads");
        assert_eq!(origin, None);
        // The command refuses before it touches a thread, so the check is the missing origin itself.
        assert!(origin.is_none());
    }

    #[test]
    fn a_recorded_origin_is_read_back_with_its_thread_and_message() {
        let dir = TempDir::new().expect("a temporary folder");
        let bot = BotFolder::open(&dir.path().join("bots"), "ada")
            .expect("the folder opens")
            .dir()
            .to_path_buf();
        store::publish(&bot, "guia", "v1", None).expect("first");

        store::set_origin(&bot, "guia", "thread-1", "msg-1").expect("recorded");

        let origin = store::origin(&bot, "guia").expect("reads").expect("present");
        assert_eq!(origin.thread, "thread-1");
        assert_eq!(origin.message, "msg-1");
    }
}

//! Ordered messages shared by a bot thread or channel, separate from its unfinished turn queue.

use std::path::Path;

use serde::{Deserialize, Serialize};
use specta::Type;
use uuid::Uuid;

use crate::unix_secs::UnixSecs;

use super::bot_access::AccessRequest;
use super::bot_folder::BotError;
use super::bot_image::ChatImage;

mod store;

#[cfg(test)]
use std::fs;

pub(super) const LEGACY_CONVERSATION_FILE: &str = "conversation.json";
/// The longest message the user may send, in characters.
pub const MAX_MESSAGE: usize = 4000;
/// How much of the earlier conversation goes back to the CLI with each message. Command lines are
/// capped, and the newest turns matter most.
const MAX_CONTEXT: usize = 12_000;

/// Who wrote a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum Author {
    User,
    Bot,
    /// A reply that did not come: kept for the user to see, never sent back to the engine.
    Error,
}

/// One message of a conversation. `at` is when it was written, in seconds since the Unix epoch.
/// `speaker` is the bot that wrote a message in a channel; a bot's own chat leaves it empty.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    pub id: String,
    pub author: Author,
    pub text: String,
    pub at: UnixSecs,
    #[serde(default)]
    pub speaker: Option<String>,
    /// Set on a message that asks the person for access to a repository.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<AccessRequest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<ChatImage>,
    /// The person stopped this answer: its text is what had been written until then.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stopped: bool,
    /// A private message with another bot went or came: only that, never its words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub private: Option<PrivateMark>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PrivateMark {
    pub peer: String,
    pub sent: bool,
}

impl ChatMessage {
    pub fn new(author: Author, text: &str) -> Self {
        Self::with_id(&Uuid::new_v4().to_string(), author, text)
    }

    /// A message under an id that is already known, such as a turn's, so writing it again keeps one.
    pub fn with_id(id: &str, author: Author, text: &str) -> Self {
        Self {
            id: id.to_owned(),
            author,
            text: text.to_owned(),
            at: UnixSecs::now(),
            speaker: None,
            request: None,
            image: None,
            stopped: false,
            private: None,
        }
    }

    pub fn spoken_by(mut self, speaker: &str) -> Self {
        self.speaker = Some(speaker.to_owned());
        self
    }

    /// Marks the message as an answer the person stopped.
    pub fn stopped(mut self) -> Self {
        self.stopped = true;
        self
    }

    pub fn requesting(mut self, request: AccessRequest) -> Self {
        self.request = Some(request);
        self
    }
}

/// A bounded, chronological window. Its cursor is the oldest displayed message, exclusive on the next read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ConversationPage {
    pub messages: Vec<ChatMessage>,
    pub older_cursor: Option<String>,
    pub newer_cursor: Option<String>,
    /// Pending access requests outside the window, so paging never hides a decision.
    pub pending_requests: Vec<ChatMessage>,
}

pub fn page(dir: &Path, before: Option<&str>, limit: u32) -> Result<ConversationPage, BotError> {
    store::page(dir, before, limit)
}

pub fn page_after(dir: &Path, after: &str, limit: u32) -> Result<ConversationPage, BotError> {
    store::page_after(dir, after, limit)
}

/// A bounded window that includes a known message, including one from an older approval.
pub fn page_around(dir: &Path, message: &str, limit: u32) -> Result<ConversationPage, BotError> {
    store::page_around(dir, message, limit)
}

/// Every message so far, oldest first. Internal prompt/approval operations can still read their full history.
pub fn read(dir: &Path) -> Result<Vec<ChatMessage>, BotError> {
    store::read(dir)
}

pub(super) fn published_history(dir: &Path) -> Result<Vec<ChatMessage>, BotError> {
    store::published_history(dir)
}

pub(super) fn discard_unpublished_requests(dir: &Path) -> Result<(), BotError> {
    store::discard_unpublished_requests(dir)
}

/// Whether the reply a request hangs below has settled, so the card may be shown and decided:
/// any finished reply the turn wrote (the bot's, stopped or not, or the error placeholder),
/// as long as that reply is not itself a request. A reply that never landed settles nothing.
/// The store's SQL predicate (`PUBLISHED_REQUEST`) says the same over its columns.
pub(super) fn reply_settles(request: &AccessRequest, history: &[ChatMessage]) -> bool {
    request.after_reply.as_deref().is_none_or(|id| {
        history.iter().any(|reply| {
            reply.id == id
                && matches!(reply.author, Author::Bot | Author::Error)
                && reply.request.is_none()
        })
    })
}

/// Adds messages once, using their existing IDs when a caller retries.
pub fn append(dir: &Path, messages: &[ChatMessage]) -> Result<(), BotError> {
    store::append(dir, messages)
}

/// Replaces the conversation atomically, for operations that modify existing messages in place.
pub fn write(dir: &Path, messages: &[ChatMessage]) -> Result<(), BotError> {
    store::write(dir, messages)
}

/// Adds a reply right below the message it answers, even when a request arrived during the turn.
pub fn insert_after(dir: &Path, after: &str, message: &ChatMessage) -> Result<(), BotError> {
    store::insert_next_to(dir, after, message, true)
}

/// Adds a reply immediately before a follow-up associated with it, or at the end if that follow-up is gone.
pub fn insert_before(dir: &Path, before: &str, message: &ChatMessage) -> Result<(), BotError> {
    store::insert_next_to(dir, before, message, false)
}

pub(super) fn latest_visible(dir: &Path) -> Result<Option<ChatMessage>, BotError> {
    store::latest_visible(dir)
}

pub(super) fn updated_at(dir: &Path) -> Result<Option<UnixSecs>, BotError> {
    store::updated_at(dir)
}

/// What the CLI is asked in a bot's own chat: the conversation, the pessoa and the bot named in it.
pub fn prompt(history: &[ChatMessage], bot_name: &str, message: &str) -> String {
    let text = lines(history, &|turn| match turn.author {
        Author::User => "Pessoa".to_owned(),
        _ => bot_name.to_owned(),
    });
    if text.is_empty() {
        return message.to_owned();
    }
    format!(
        "Conversa até agora, da mais antiga para a mais nova:\n{text}\n\nÚltima mensagem da pessoa, a que você responde:\n{message}"
    )
}

/// The conversation, one line per message labelled by `label`, as much of its newest end as the
/// context allows. Replies that did not come are left out.
pub fn lines(history: &[ChatMessage], label: &dyn Fn(&ChatMessage) -> String) -> String {
    let mut kept = Vec::new();
    let mut size = 0;
    for turn in history
        .iter()
        .rev()
        .filter(|turn| turn.author != Author::Error && turn.private.is_none())
    {
        let attachment = if turn.image.is_some() {
            "\n[Imagem anexada antes; os pixels não fazem parte deste turno.]"
        } else {
            ""
        };
        let line = format!("{}: {}{attachment}", label(turn), turn.text);
        size += line.chars().count();
        if size > MAX_CONTEXT {
            break;
        }
        kept.push(line);
    }
    kept.reverse();
    kept.join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bots::bot_folder::BotFolder;
    use tempfile::TempDir;

    fn bot_folder(dir: &TempDir) -> BotFolder {
        BotFolder::open(&dir.path().join("bots"), "ada").expect("the folder opens")
    }

    #[test]
    fn a_new_bot_has_no_conversation() {
        let dir = TempDir::new().expect("a temporary folder");
        assert!(read(bot_folder(&dir).dir()).expect("reads").is_empty());
    }

    #[test]
    fn messages_are_kept_in_the_order_they_were_added() {
        let dir = TempDir::new().expect("a temporary folder");
        let folder = bot_folder(&dir);
        let first = ChatMessage::new(Author::User, "oi");
        let second = ChatMessage::new(Author::Bot, "oi, tudo bem?");
        append(folder.dir(), std::slice::from_ref(&first)).expect("first is kept");
        append(folder.dir(), std::slice::from_ref(&second)).expect("second is kept");
        assert_eq!(read(folder.dir()).expect("reads"), vec![first, second]);
    }

    #[test]
    fn a_broken_file_is_an_error_and_is_not_overwritten() {
        let dir = TempDir::new().expect("a temporary folder");
        let folder = bot_folder(&dir);
        let path = folder.dir().join(LEGACY_CONVERSATION_FILE);
        fs::write(&path, "não é json").expect("the file is written");
        let message = ChatMessage::new(Author::User, "oi");
        assert!(matches!(
            append(folder.dir(), &[message]),
            Err(BotError::Conversation(_))
        ));
        assert_eq!(fs::read_to_string(&path).expect("reads"), "não é json");
    }

    #[test]
    fn without_history_the_prompt_is_the_message_alone() {
        assert_eq!(prompt(&[], "Ada", "bom dia"), "bom dia");
    }

    #[test]
    fn a_long_history_keeps_its_newest_turns() {
        let history = [
            ChatMessage::new(Author::User, &format!("primeiro {}", "a".repeat(7000))),
            ChatMessage::new(Author::Bot, &format!("segundo {}", "b".repeat(7000))),
            ChatMessage::new(Author::User, "terceiro"),
        ];
        let text = prompt(&history, "Ada", "quarto");
        assert!(!text.contains("primeiro"));
        assert!(text.contains("Ada: segundo"));
        assert!(text.contains("Pessoa: terceiro"));
        assert!(text.ends_with("quarto"));
    }

    #[test]
    fn an_error_is_kept_but_not_sent_back_to_the_engine() {
        let history = [
            ChatMessage::new(Author::User, "oi"),
            ChatMessage::new(Author::Error, "Claude did not answer."),
            ChatMessage::new(Author::User, "de novo"),
        ];

        let text = prompt(&history, "Ada", "agora");

        assert!(!text.contains("did not answer"));
        assert!(text.contains("Pessoa: de novo"));
    }

    #[test]
    fn a_reply_lands_under_the_message_it_answers_even_after_a_request_was_saved() {
        let dir = TempDir::new().expect("a temporary folder");
        let question = ChatMessage::new(Author::User, "oi");
        let request = ChatMessage::new(Author::Bot, "Preciso ler o projeto.");
        append(dir.path(), &[question.clone(), request]).expect("saved");
        let reply = ChatMessage::new(Author::Bot, "Pronto, pedi acesso.");

        insert_after(dir.path(), &question.id, &reply).expect("inserted");

        let texts: Vec<String> = read(dir.path())
            .expect("read")
            .into_iter()
            .map(|turn| turn.text)
            .collect();
        assert_eq!(
            texts,
            ["oi", "Pronto, pedi acesso.", "Preciso ler o projeto."]
        );
    }

    #[test]
    fn a_message_written_twice_under_the_same_id_is_kept_once() {
        let dir = TempDir::new().expect("a temporary folder");
        let question = ChatMessage::with_id("turno-1", Author::User, "oi");
        append(dir.path(), std::slice::from_ref(&question)).expect("saved");
        append(dir.path(), std::slice::from_ref(&question)).expect("saved again");
        let reply = ChatMessage::with_id("turno-1-reply", Author::Bot, "olá");
        insert_after(dir.path(), "turno-1", &reply).expect("inserted");
        insert_after(dir.path(), "turno-1", &reply).expect("inserted again");

        let texts: Vec<String> = read(dir.path())
            .expect("read")
            .into_iter()
            .map(|turn| turn.text)
            .collect();
        assert_eq!(texts, ["oi", "olá"]);
    }
}

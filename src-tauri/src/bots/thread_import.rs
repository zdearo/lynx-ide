//! Copies a bot's thread into the chat's history, the first time the chat core needs it. The thread's
//! own files are only read.

use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use lynx_core::chat::{ChatMode, PromptImage};
use serde_json::json;

use super::bot_conversation::{self, Author, ChatMessage};
use super::bot_folder::{BotError, BotFolder};
use super::bot_turn::{self, TurnState};
use super::confidential_ledger::{self, Ledger};
use super::conversation_key::trigger_thread_id;
use super::{bot_image, bot_thread};
use crate::chat::chat_queue::Outgoing;
use crate::chat::chat_sessions::{ChatAgent, ChatChoice};
use crate::persistence::{ChatPart, DatabaseError, ImportedChat, ImportedMessage};

/// Shown below a message whose answer was never finished.
const INTERRUPTED: &str = "The answer to this message was interrupted.";

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error(transparent)]
    Bot(#[from] BotError),
    #[error(transparent)]
    Database(#[from] DatabaseError),
}

/// Imports the thread in `thread_dir` as the conversation `bot:<bot>:<thread>`. Does nothing when it
/// is already there; true when it was copied now.
pub fn import(
    database: &crate::persistence::Database,
    thread_dir: &Path,
    bot: &str,
    thread: &str,
) -> Result<bool, ImportError> {
    let id = bot_thread::key_of(bot, thread);
    // An automated thread stays on the engine of triggers, apart from the bot's live conversation.
    if trigger_thread_id(thread) || database.chat_exists(&id)? {
        return Ok(false);
    }
    let messages = bot_conversation::read(thread_dir)?;
    let turns = bot_turn::read(thread_dir)?;
    if messages.is_empty() && turns.is_empty() {
        return Ok(false);
    }
    let ledger = confidential_ledger::read(thread_dir)?;
    let bot_dir = thread_dir
        .ancestors()
        .nth(2)
        .ok_or(BotError::UnknownThread)?;
    let summary = bot_thread::list(bot_dir)?
        .into_iter()
        .find(|summary| summary.id == thread)
        .ok_or(BotError::UnknownThread)?;
    let private = |turn: &str| {
        ledger.is_marked(turn) || ledger.plan_of(turn).is_some_and(|plan| plan.confidential)
    };
    let agent = match bot_dir
        .parent()
        .and_then(|bots| BotFolder::existing(bots, bot).ok())
        .and_then(|folder| folder.settings().ok())
        .map(|settings| settings.provider)
        .as_deref()
    {
        Some("chatgpt") => ChatAgent::Codex,
        Some("opencode") => ChatAgent::Opencode,
        _ => ChatAgent::Claude,
    };
    let worktree = bot_dir.display().to_string();
    let mut queued = Vec::new();
    let mut cut_short = Vec::new();
    for turn in &turns {
        // A private message is never sent by itself: it waits for the person like a cut answer.
        if turn.state == TurnState::Queued && !private(&turn.question.id) {
            queued.push(Outgoing {
                worktree: worktree.clone(),
                agent,
                choice: ChatChoice {
                    mode: Some(ChatMode::All),
                    ..ChatChoice::default()
                },
                text: turn.question.text.clone(),
                images: picture(thread_dir, &turn.question).into_iter().collect(),
                to: None,
                origin: None,
            });
        } else {
            cut_short.push(&turn.question);
        }
    }
    let mut history = Vec::new();
    for message in &messages {
        history.push(imported(thread_dir, message, &ledger));
        if cut_short.iter().any(|question| question.id == message.id) {
            history.push(interrupted(message));
        }
    }
    for question in cut_short {
        if !messages.iter().any(|message| message.id == question.id) {
            history.push(imported(thread_dir, question, &ledger));
            history.push(interrupted(question));
        }
    }
    database.import_chat(&ImportedChat {
        id,
        worktree,
        title: summary.title,
        started_at: summary.created_at.get(),
        messages: history,
        queued,
    })?;
    Ok(true)
}

fn picture(thread_dir: &Path, message: &ChatMessage) -> Option<PromptImage> {
    // A picture that cannot be read leaves the words.
    let bytes = bot_image::read_bytes(thread_dir, &message.image.as_ref()?.id).ok()?;
    Some(PromptImage {
        mime: "image/png".to_owned(),
        data: STANDARD.encode(bytes),
    })
}

fn interrupted(question: &ChatMessage) -> ImportedMessage {
    ImportedMessage {
        key: format!("{}-interrupted", question.id),
        at: i64::from(question.at.get()) * 1000,
        user: None,
        parts: vec![ChatPart::Error {
            text: INTERRUPTED.to_owned(),
        }],
        private: false,
    }
}

fn imported(thread_dir: &Path, message: &ChatMessage, ledger: &Ledger) -> ImportedMessage {
    let at = i64::from(message.at.get()) * 1000;
    let text = message.text.clone();
    let private = ledger.is_marked(&message.id);
    let answer = match message.author {
        Author::User => {
            let mut said = json!({ "kind": "user", "text": text });
            if let Some(image) = picture(thread_dir, message) {
                said["images"] = json!([image]);
            }
            return ImportedMessage {
                key: message.id.clone(),
                at,
                user: Some(said),
                parts: Vec::new(),
                private,
            };
        }
        // shortcut: an old access card keeps only its words; under autonomy there is nothing to decide.
        Author::Bot => ChatPart::Assistant { text },
        Author::Error => ChatPart::Error { text },
    };
    ImportedMessage {
        key: message.id.clone(),
        at,
        user: None,
        parts: vec![answer],
        private,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;
    use crate::persistence::AppDatabase;

    #[test]
    fn a_thread_is_copied_once_and_left_as_it_was() {
        let folder = tempfile::tempdir().expect("folder");
        let bot_dir = folder.path().join("ada");
        std::fs::create_dir_all(&bot_dir).expect("bot");
        let thread = bot_thread::create(&bot_dir).expect("thread").id;
        let dir = bot_thread::dir(&bot_dir, &thread).expect("dir");
        for (author, text) in [
            (Author::User, "Fix it"),
            (Author::Bot, "Done."),
            (Author::Error, "No answer"),
        ] {
            bot_conversation::append(&dir, &[ChatMessage::new(author, text)]).expect("append");
        }
        let database = AppDatabase::open(&folder.path().join("app.db")).expect("database");
        let id = bot_thread::key_of("ada", &thread);

        assert!(import(&database, &dir, "ada", &thread).expect("import"));
        assert!(!import(&database, &dir, "ada", &thread).expect("again"));

        let page = database.chat_page(&id, None).expect("page");
        let items: Vec<Value> = serde_json::from_str(&page.items).expect("items");
        let said: Vec<_> = items
            .iter()
            .filter(|item| item["kind"] != "turn")
            .map(|item| (item["kind"].clone(), item["text"].clone()))
            .collect();
        assert_eq!(
            said,
            [
                (json!("user"), json!("Fix it")),
                (json!("assistant"), json!("Done.")),
                (json!("error"), json!("No answer")),
            ]
        );
        // Not in the agents' list until the screen knows how to show a bot's conversation.
        assert!(database.list_chats().expect("list").is_empty());
        assert_eq!(bot_conversation::read(&dir).expect("original").len(), 3);
    }

    #[test]
    fn waiting_and_cut_turns_and_private_words_keep_their_meaning() {
        let folder = tempfile::tempdir().expect("folder");
        let bot_dir = folder.path().join("ada");
        std::fs::create_dir_all(&bot_dir).expect("bot");
        let thread = bot_thread::create(&bot_dir).expect("thread").id;
        let dir = bot_thread::dir(&bot_dir, &thread).expect("dir");
        let secret = ChatMessage::new(Author::User, "the secret");
        let cut = ChatMessage::new(Author::User, "cut short");
        bot_conversation::append(&dir, &[secret.clone(), cut.clone()]).expect("append");
        let mut ledger = Ledger::default();
        ledger.mark(&secret.id);
        confidential_ledger::write(&dir, &ledger).expect("ledger");
        bot_turn::write(
            &dir,
            &[
                bot_turn::TurnRecord {
                    question: cut,
                    state: TurnState::Interrupted,
                },
                bot_turn::TurnRecord {
                    question: ChatMessage::new(Author::User, "still waiting"),
                    state: TurnState::Queued,
                },
            ],
        )
        .expect("turns");
        let database = AppDatabase::open(&folder.path().join("app.db")).expect("database");
        let id = bot_thread::key_of("ada", &thread);

        assert!(import(&database, &dir, "ada", &thread).expect("import"));

        let queued = database.queued_chat_messages().expect("queue");
        assert_eq!(queued[&id].len(), 1);
        assert_eq!(queued[&id][0].text, "still waiting");
        assert_eq!(
            database.chat_said(&id).expect("said"),
            [("user".to_owned(), "cut short".to_owned())]
        );
        let items = database.chat_page(&id, None).expect("page").items;
        assert!(items.contains("the secret") && items.contains(INTERRUPTED));
        let next = json!([{ "kind": "user", "text": "new" }]);
        let mut all: Vec<serde_json::Value> = serde_json::from_str(&items).expect("items");
        all.extend(next.as_array().expect("array").clone());
        let recap = crate::chat::chat_history::recap(&json!(all).to_string()).expect("recap");
        assert!(recap.contains("cut short") && !recap.contains("the secret"));
    }
}

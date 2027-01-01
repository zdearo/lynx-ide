//! The desktop's side of a channel: the core's `ChannelDesk` over this app's states, and the copy of
//! a channel's old conversation into the chat's history.

use std::sync::Arc;

use lynx_core::chat::chat_queue::Outgoing;
use tauri::{AppHandle, Manager};

pub use lynx_core::bots::channel_turns::{ChannelDesk, ChannelRuns, channel_of, conversation_of};

use super::bot_conversation::{self, Author, ChatMessage};
use super::bot_folder::BotError;
use super::bot_private::PrivateMessages;
use super::bot_private_app::AppPrivate;
use super::channel_chat::ChannelChat;
use super::conversation_key::SessionKey;
use super::host_bridge::AppRemoteMembers;
use crate::chat::chat_commands;
use crate::chat::chat_history::ChatHistory;
use crate::persistence::{ChatPart, ImportedChat, ImportedMessage};

pub fn desk(app: &AppHandle) -> ChannelDesk {
    ChannelDesk {
        chat: Arc::clone(&app.state::<Arc<ChannelChat>>()),
        runs: Arc::clone(&app.state::<Arc<ChannelRuns>>()),
        dispatch: chat_commands::dispatcher(app),
        remote: Some(Arc::new(AppRemoteMembers(app.clone()))),
    }
}

/// What a member's session says goes to its channel.
pub fn relay(app: &AppHandle, key: &SessionKey, event: lynx_core::chat::ChatEvent) {
    desk(app).relay(key, event);
}

/// Copies the channel's old conversation into the chat's history, the first time it is needed. The
/// channel's own files are only read.
pub fn import(app: &AppHandle, id: &str) -> Result<(), BotError> {
    let history = app.state::<Arc<ChatHistory>>();
    let (dir, settings) = app.state::<Arc<ChannelChat>>().folder(id)?;
    copy(history.database(), &dir, &settings.name, id)
        .map_err(|error| BotError::Io(std::io::Error::other(error.to_string())))
}

fn copy(
    database: &crate::persistence::Database,
    dir: &std::path::Path,
    name: &str,
    id: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let conversation = conversation_of(id);
    if database.chat_exists(&conversation)? {
        return Ok(());
    }
    let messages = bot_conversation::read(dir)?;
    let Some(first) = messages.first() else {
        return Ok(());
    };
    Ok(database.import_chat(&ImportedChat {
        id: conversation,
        worktree: dir.display().to_string(),
        title: name.to_owned(),
        started_at: first.at.get(),
        messages: messages.iter().map(imported).collect(),
        queued: Vec::new(),
    })?)
}

fn imported(message: &ChatMessage) -> ImportedMessage {
    let text = message.text.clone();
    let (user, parts) = match message.author {
        Author::User => (
            Some(serde_json::json!({ "kind": "user", "text": text })),
            Vec::new(),
        ),
        Author::Bot => (
            None,
            message
                .speaker
                .clone()
                .map(|bot| ChatPart::Speaker { bot })
                .into_iter()
                .chain([ChatPart::Assistant { text }])
                .collect(),
        ),
        Author::Error => (None, vec![ChatPart::Error { text }]),
    };
    ImportedMessage {
        key: message.id.clone(),
        at: i64::from(message.at.get()) * 1000,
        user,
        parts,
        private: false,
    }
}

/// Queues what woke a member of a channel, to be answered there. False when the channel is gone or
/// the bot left it, so the note has to go somewhere else.
pub fn report(app: &AppHandle, bot: &str, id: &str, note: &str) -> Result<bool, String> {
    let Ok((_, settings)) = app.state::<Arc<ChannelChat>>().folder(id) else {
        return Ok(false);
    };
    if !settings.members.iter().any(|member| member == bot) {
        return Ok(false);
    }
    import(app, id).map_err(|error| error.to_string())?;
    desk(app)
        .report(bot, id, note)
        .map_err(|error| error.to_string())
}

/// Answers one queued message of a channel.
pub fn run(app: &AppHandle, id: &str, message: Outgoing) {
    let handle = app.clone();
    desk(app).run(id, message, move |to, origin, said| {
        handle.state::<Arc<PrivateMessages>>().answered(
            &AppPrivate(handle.clone()),
            to,
            origin,
            said,
        );
    });
}

/// The person stops a channel: who is writing, and who was waiting.
pub fn stop(app: &AppHandle, id: &str) -> Result<(), lynx_core::chat::ChatError> {
    desk(app).stop(id)
}

/// Ends a channel member's session and forgets what was waiting for it.
pub fn drop_session(app: &AppHandle, session: &str) {
    desk(app).drop_session(session);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::chat_history::{self, ChatHistory};
    use crate::persistence::{AppDatabase, NewChatMessage};
    use lynx_core::chat::ChatEvent;

    #[test]
    fn an_old_channel_is_copied_once_and_left_as_it_was() {
        let folder = tempfile::tempdir().expect("folder");
        let dir = folder.path().join("dev");
        std::fs::create_dir_all(&dir).expect("channel");
        bot_conversation::append(
            &dir,
            &[
                ChatMessage::new(Author::User, "hi"),
                ChatMessage::new(Author::Bot, "hello").spoken_by("ada"),
                ChatMessage::new(Author::Error, "no answer"),
            ],
        )
        .expect("append");
        let database = AppDatabase::open(&folder.path().join("app.db")).expect("database");

        copy(&database, &dir, "Dev", "dev").expect("copy");
        copy(&database, &dir, "Dev", "dev").expect("again");

        let page = database.chat_page("channel:dev", None).expect("page");
        let items: Vec<serde_json::Value> = serde_json::from_str(&page.items).expect("items");
        let kinds: Vec<_> = items
            .iter()
            .filter_map(|item| item["kind"].as_str())
            .filter(|kind| *kind != "turn")
            .collect();
        assert_eq!(kinds, ["user", "speaker", "assistant", "error"]);
        assert!(database.list_chats().expect("list").is_empty());
        assert_eq!(bot_conversation::read(&dir).expect("original").len(), 3);
    }

    #[test]
    fn a_channel_reads_who_said_what_and_leaves_reports_out() {
        let folder = tempfile::tempdir().expect("folder");
        let history = ChatHistory::new(
            crate::persistence::Database::open(&folder.path().join("app.db")).expect("database"),
        );
        let send = |text: &str| {
            history
                .sent(&NewChatMessage {
                    chat: "channel:dev",
                    worktree: "/c",
                    agent: "claude",
                    model: None,
                    effort: None,
                    mode: None,
                    text,
                    images: &[],
                    at: 0,
                })
                .expect("sent");
        };
        let say = |event: ChatEvent| history.record("channel:dev", &event).expect("record");
        let text = |text: &str| ChatEvent::Message {
            text: text.to_owned(),
        };
        let speaker = |bot: &str| ChatEvent::Speaker {
            bot: bot.to_owned(),
        };
        send("question");
        say(speaker("ada"));
        say(text("one"));
        say(ChatEvent::Tool(Default::default()));
        say(text("two"));
        say(speaker("bento"));
        say(ChatEvent::Error {
            text: "failed".to_owned(),
        });
        say(ChatEvent::TurnEnded {
            stop_reason: "end_turn".to_owned(),
        });
        send("report");
        history
            .database()
            .address_last_message("channel:dev", "ada")
            .expect("address");

        let said = history
            .database()
            .channel_said("channel:dev")
            .expect("said");

        assert_eq!(
            said,
            [
                (None, "question".to_owned()),
                (Some("ada".to_owned()), "one\n\ntwo".to_owned()),
            ]
        );
    }

    #[test]
    fn a_worker_started_by_a_member_shows_in_its_channel() {
        assert_eq!(chat_history::shown_in("bot:ada:ch-dev"), "channel:dev");
        assert_eq!(chat_history::shown_in("bot:ada:thread"), "bot:ada:thread");
    }
}

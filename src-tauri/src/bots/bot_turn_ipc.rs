//! What the screen hears about a bot's turns, and the connection that sends it out. The commands that
//! ask for turns are in `bots_commands`; a reply's pieces stream as `BotReplyDelta`, as they always have.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::AppHandle;
use tauri_specta::Event;

use super::bot_chat::BotChat;
use super::bots_events::BotReplyDelta;

/// A bot's turns changed: one was queued, started, answered, cancelled, or interrupted. The screen reads
/// the turns and the conversation again. `thread` is the chat's key, `bot:<id>:<thread>`.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct BotTurnsChanged {
    pub thread: String,
}

/// Sends the turn changes and the pieces of wake replies to the screen. Connected once, at startup.
pub fn connect(app: &AppHandle, chat: &BotChat) {
    let changed = app.clone();
    chat.attach_turns_changed(Arc::new(move |thread: &str| {
        let _ = BotTurnsChanged {
            thread: thread.to_owned(),
        }
        .emit(&changed);
    }));
    let streamed = app.clone();
    chat.attach_stream(Arc::new(move |thread: &str, author: &str, piece: &str| {
        let _ = BotReplyDelta {
            thread: thread.to_owned(),
            author: author.to_owned(),
            text: piece.to_owned(),
        }
        .emit(&streamed);
    }));
}

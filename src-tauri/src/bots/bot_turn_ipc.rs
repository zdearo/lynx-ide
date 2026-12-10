//! What the screen hears about a bot's turns, and the connection that sends it out. The commands that
//! ask for turns are in `bots_commands`; a reply's pieces stream as `BotReplyDelta`, as they always have.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::AppHandle;
use tauri_specta::Event;

use super::bots_events::BotReplyDelta;
use super::{bot_activity::ActivityNotify, bot_chat::BotChat};

/// A bot's turns changed: one was queued, started, answered, cancelled, or interrupted. The screen reads
/// the turns and the conversation again. `thread` is the chat's key, `bot:<id>:<thread>`.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct BotTurnsChanged {
    pub thread: String,
}

/// A durable activity snapshot changed. This event is only an invalidation.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct BotActivityChanged {
    pub thread: String,
}

pub fn activity_notify(app: &AppHandle) -> ActivityNotify {
    let app = app.clone();
    Arc::new(move |thread: &str| {
        let _ = BotActivityChanged {
            thread: thread.to_owned(),
        }
        .emit(&app);
    })
}

/// Sends the turn changes and the pieces of wake replies to the screen. Connected once, at startup.
pub fn connect(app: &AppHandle, chat: &BotChat) {
    chat.attach_activity(activity_notify(app));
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

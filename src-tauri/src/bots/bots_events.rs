use serde::{Deserialize, Serialize};
use specta::Type;
use tauri_specta::Event;

use super::bot_conversation::ChatMessage;
use super::chatgpt_login::ChatGptStatus;

/// What happened to a host's conversation can no longer be replayed: the screen reads it again.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct RemoteChatReset {
    pub session: String,
}

/// Bots or channels were made or changed without the screen asking: it lists them again.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct BotsChanged {}

/// The background commands of one bot changed.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct BotCommandsChanged {
    pub bot: String,
}

/// A bot's connection state or deliveries changed. The UI reads the snapshot through IPC.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct BotConnectionsChanged {
    pub bot: String,
}

/// The ChatGPT sign-in changed: an attempt started, ended, or a sign-out finished.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct ChatGptAuthChanged {
    pub status: ChatGptStatus,
}

/// A piece of a reply, as its engine writes it. `thread` is the chat it belongs to (`bot:<id>` for a
/// bot's own chat, `channel:<id>` for a channel) and `author` the bot writing it.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct BotReplyDelta {
    pub thread: String,
    pub author: String,
    pub text: String,
}

/// A private conversation between bots reached its limit, or may go on again.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct BotPrivateChanged {}

/// A message was saved to a channel's conversation, so the chat shows it as soon as it is written.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessageAdded {
    pub thread: String,
    pub message: ChatMessage,
}

//! What the app does with a private message between bots (`bot_private`).

use std::sync::Arc;

use lynx_core::bots::channel::DESK;
use lynx_core::chat::{ChatEvent, ChatMode, Prompt};
use tauri::{AppHandle, Manager};
use tauri_specta::Event;

use super::bot_chat::BotChat;
use super::bot_folder::{self, BotSummary, BotsRoot};
use super::bot_private::{PrivateHost, PrivateMessages};
use super::bot_thread;
use super::bots_events::{BotPrivateChanged, ChatMessageAdded};
use super::channel_chat::ChannelChat;
use super::channel_turns;
use super::conversation_key::SessionKey;
use super::{host_bots, host_bridge};
use crate::chat::chat_commands::{self, ChatSessionEvent};
use crate::chat::chat_history::ChatHistory;
use crate::chat::chat_queue::Outgoing;
use crate::chat::chat_sessions::{ChatAgent, ChatChoice};
use crate::persistence::ChatPart;

pub struct AppPrivate(pub AppHandle);

impl AppPrivate {
    /// Queues `text` in the pair's conversation, for `to` to answer.
    pub fn queue(
        &self,
        pair: &str,
        to: &str,
        origin: &SessionKey,
        text: &str,
    ) -> Result<(), String> {
        let (dir, _) = self
            .0
            .state::<Arc<ChannelChat>>()
            .folder(pair)
            .map_err(|error| error.to_string())?;
        let Prompt { text, images } = Prompt::from(text.to_owned());
        let message = Outgoing {
            worktree: dir.display().to_string(),
            agent: ChatAgent::Claude,
            choice: ChatChoice {
                mode: Some(ChatMode::All),
                ..ChatChoice::default()
            },
            text,
            images,
            to: Some(to.to_owned()),
            origin: Some(origin.to_string()),
        };
        chat_commands::enqueue(&self.0, &channel_turns::conversation_of(pair), &message)
            .map_err(|error| error.to_string())
    }

    fn keep_mark(&self, owner: &SessionKey, peer: &str, sent: bool) -> Result<(), String> {
        let app = &self.0;
        let text = |error: &dyn std::fmt::Display| error.to_string();
        let chat = app.state::<Arc<BotChat>>();
        let history = app.state::<Arc<ChatHistory>>();
        let bot = owner.bot().to_owned();
        // A host's bot keeps its own conversations, but for its part in a channel of this computer.
        let desk;
        let mut owner = owner;
        if host_bots::split(&bot).is_some() {
            let SessionKey::Channel { id, .. } = owner else {
                host_bridge::mark(app, owner, peer, sent);
                return Ok(());
            };
            let Some(id) = host_bridge::desk_channel(app, &bot, id) else {
                host_bridge::mark(app, owner, peer, sent);
                return Ok(());
            };
            desk = SessionKey::Channel {
                bot: bot.clone(),
                id: id.to_owned(),
            };
            owner = &desk;
        }
        let (conversation, worktree) = match owner {
            SessionKey::Channel { id, .. } => {
                channel_turns::import(app, id).map_err(|e| text(&e))?;
                let (dir, _) = app
                    .state::<Arc<ChannelChat>>()
                    .folder(id)
                    .map_err(|e| text(&e))?;
                (channel_turns::conversation_of(id), dir)
            }
            SessionKey::Thread { thread, .. } if chat.in_core(owner) => {
                chat.import_thread(history.database(), &bot, thread)
                    .map_err(|e| text(&e))?;
                let dir = bot_folder::folder_of(&app.state::<Arc<BotsRoot>>().0, &bot)
                    .map_err(|e| text(&e))?;
                (bot_thread::key_of(&bot, thread), dir)
            }
            // The older engine keeps its own conversation.
            SessionKey::Thread { thread, .. } => {
                let message = chat
                    .mark_private(&bot, thread, peer, sent)
                    .map_err(|e| text(&e))?;
                return ChatMessageAdded {
                    thread: bot_thread::key_of(&bot, thread),
                    message,
                }
                .emit(app)
                .map_err(|e| text(&e));
            }
        };
        let peer = peer.to_owned();
        let part = ChatPart::Private {
            bot: bot.clone(),
            peer: peer.clone(),
            sent,
        };
        history
            .mark(&conversation, &worktree.display().to_string(), part)
            .map_err(|e| text(&e))?;
        ChatSessionEvent {
            session: conversation,
            event: ChatEvent::Private { bot, peer, sent },
        }
        .emit(app)
        .map_err(|e| text(&e))
    }
}

impl PrivateHost for AppPrivate {
    fn mark(&self, owner: &SessionKey, peer: &str, sent: bool) {
        if let Err(error) = self.keep_mark(owner, peer, sent) {
            log::error!("could not mark a private message: {error}");
        }
    }

    fn post(&self, pair: &str, to: &str, origin: &SessionKey, text: &str) -> Result<(), String> {
        if host_bridge::hold(&self.0, pair, to, origin, text)? {
            return Ok(());
        }
        self.queue(pair, to, origin, text)
    }

    fn deliver(&self, origin: &SessionKey, note: &str) {
        if host_bots::split(origin.bot()).is_some() {
            if let SessionKey::Channel { bot, id } = origin
                && let Some(id) = host_bridge::desk_channel(&self.0, bot, id)
                && matches!(channel_turns::report(&self.0, bot, id, note), Ok(true))
            {
                return;
            }
            // The channel of a desktop the bot left is not on its host to hear it.
            let label = match origin {
                SessionKey::Channel { id, .. } if id.starts_with(DESK) => "main".to_owned(),
                origin => origin.label(),
            };
            host_bridge::deliver(&self.0, origin.bot(), &label, note);
            return;
        }
        if let SessionKey::Channel { bot, id } = origin {
            match channel_turns::report(&self.0, bot, id, note) {
                Ok(true) => return,
                Ok(false) => {}
                Err(error) => log::error!("could not answer a bot in its channel: {error}"),
            }
        }
        let chat = Arc::clone(&*self.0.state::<Arc<BotChat>>());
        chat.wake(origin, note);
        BotChat::kick(chat, origin.clone());
    }

    fn peers(&self) -> Vec<BotSummary> {
        host_bots::summaries(&self.0)
    }

    fn main_of(&self, bot: &str) -> Result<SessionKey, String> {
        if host_bots::split(bot).is_some() {
            return Ok(SessionKey::thread(bot, "main"));
        }
        let root = self.0.state::<Arc<BotsRoot>>();
        let dir = bot_folder::folder_of(&root.0, bot).map_err(|error| error.to_string())?;
        let thread = bot_thread::main_of(&dir).map_err(|error| error.to_string())?;
        Ok(SessionKey::thread(bot, &thread))
    }

    fn changed(&self) {
        if let Err(error) = (BotPrivateChanged {}).emit(&self.0) {
            log::error!("could not tell about a private conversation: {error}");
        }
    }
}

/// The person said something to these bots, so their private conversations may go on.
pub fn person_spoke(app: &AppHandle, bots: &[&str]) {
    if app.state::<Arc<PrivateMessages>>().person_spoke(bots) {
        AppPrivate(app.clone()).changed();
    }
}

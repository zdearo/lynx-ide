//! Channels of this host's bots: the core's `ChannelChat` and `ChannelDesk` over the daemon's chat
//! loop, with the router and Jev this host can reach.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use lynx_core::bots::channel::{self, ChannelSummary, DESK};
use lynx_core::bots::channel_chat::{ChannelChat, ChannelRouter, ClaudeAnswer};
use lynx_core::bots::channel_turns::{ChannelDesk, ChannelRuns, channel_of, conversation_of};
use lynx_core::bots::jev_decider::JevDecider;
use lynx_core::bots::{bot_folder, jev_key};
use lynx_core::changes::commit_message_draft::ask_agent_without_tools;
use lynx_core::chat::chat_history::shown_in;
use lynx_core::chat::chat_queue::Outgoing;
use lynx_core::chat::chat_sessions::{ChatAgent, ChatChoice};
use lynx_core::chat::conversation_key::SessionKey;
use lynx_core::chat::{ChatEvent, ChatMode};
use serde_json::{Value, json};

use super::memory_capture::{ask_claude, other_engine};
use super::{Daemon, Response, failure, workers};
use crate::bot_rpc::{ChannelRequest, HostChannel};

const JEV_KEY: &str = "jev.key";

/// Asks the engine of the bot whose folder the question runs in; a channel's own folder is Claude's.
struct HostRouter {
    bots: PathBuf,
    home: PathBuf,
    path: Option<String>,
}

impl ChannelRouter for HostRouter {
    fn ask_in(&self, dir: &Path, instructions: &str, message: &str) -> ClaudeAnswer {
        let settings = dir
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|_| dir.parent() == Some(self.bots.as_path()))
            .and_then(|bot| bot_folder::BotFolder::existing(&self.bots, bot).ok())
            .and_then(|folder| folder.settings().ok());
        let other =
            settings.and_then(|settings| Some((other_engine(&settings.provider)?, settings.model)));
        let answer = match other {
            Some((agent, model)) => {
                let prompt = format!("{instructions}\n\n{message}");
                ask_agent_without_tools(dir, agent, model.as_deref(), &prompt)
                    .map_err(|error| error.to_string())
            }
            None => ask_claude(&self.home, self.path.as_deref(), dir, instructions, message)
                .ok_or_else(|| "Claude did not answer on this host.".to_owned()),
        };
        match answer {
            Ok(text) => ClaudeAnswer {
                ok: true,
                text: text.trim().to_owned(),
                stopped: false,
            },
            Err(text) => ClaudeAnswer {
                ok: false,
                text,
                stopped: false,
            },
        }
    }
}

pub(super) struct Channels {
    pub(super) dir: PathBuf,
    key: PathBuf,
    pub(super) chat: Arc<ChannelChat>,
    pub(super) runs: Arc<ChannelRuns>,
}

impl Channels {
    pub(super) fn new(dir: &Path, home: PathBuf, path: Option<String>) -> Self {
        let bots = dir.join("bots");
        let channels = dir.join("channels");
        let key = dir.join(JEV_KEY);
        let router = Arc::new(HostRouter {
            bots: bots.clone(),
            home,
            path,
        });
        let chat = Arc::new(ChannelChat::new(bots, channels.clone(), router));
        // The desktop leaves the key here only while the person has Jev on.
        chat.attach_decider(Arc::new(JevDecider::new(key.clone(), Arc::new(|| true))));
        Self {
            dir: channels,
            key,
            chat,
            runs: Arc::default(),
        }
    }
}

impl Daemon {
    pub(super) fn desk(&self) -> ChannelDesk {
        ChannelDesk {
            chat: self.channels.chat.clone(),
            runs: self.channels.runs.clone(),
            dispatch: self.chat.clone(),
            remote: None,
        }
    }

    /// What a member's session says shows in its channel. False for any other session.
    pub(super) fn channel_event(&self, session: &str, event: &ChatEvent) -> bool {
        let Ok(key @ SessionKey::Channel { .. }) = session.parse::<SessionKey>() else {
            return false;
        };
        // The desktop keeps that channel: the events are logged as the session's own.
        if matches!(&key, SessionKey::Channel { id, .. } if id.starts_with(DESK)) {
            return false;
        }
        let _relay = self
            .relay
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.desk().relay(&key, event.clone());
        true
    }

    /// Answers a queued message of a channel. Gives back the message of any other conversation.
    pub(super) fn channel_take(
        self: &Arc<Self>,
        session: &str,
        message: Outgoing,
    ) -> Option<Outgoing> {
        let Some(id) = channel_of(session) else {
            return Some(message);
        };
        let daemon = self.clone();
        self.desk().run(id, message, move |to, origin, said| {
            daemon.private_answered(to, origin, said);
        });
        None
    }

    /// Hands `note` to whoever waits for it in `session`: a channel member is woken in its channel,
    /// or in its own conversation when it is no longer there.
    pub(super) fn hand_to(&self, session: &str, note: &str) -> Result<(), String> {
        let thread;
        let mut session = session;
        if let Ok(SessionKey::Channel { bot, id }) = session.parse::<SessionKey>() {
            if id.starts_with(DESK) {
                return self.bridge_queue(session, "report", json!({ "text": note }));
            }
            let woken = self.desk().report(&bot, &id, note);
            if woken.map_err(|error| error.to_string())? {
                return Ok(());
            }
            thread = SessionKey::thread(&bot, super::MAIN_THREAD).to_string();
            session = &thread;
        }
        self.chat
            .submit_report(session, note, ChatMode::All)
            .map_err(|error| error.to_string())
    }

    /// Whether the member of a channel is the one writing there now.
    pub(super) fn speaking(&self, id: &str, session: &str) -> bool {
        self.channels.runs.speaker(id).as_deref() == Some(session)
    }

    pub(super) fn drop_member(&self, session: &str) {
        self.desk().drop_session(session);
    }

    /// Where an answer to a card of `session` goes: in a channel, to the member that asked.
    pub(super) fn asked(
        &self,
        session: &str,
        card: u32,
    ) -> Result<(String, u32), crate::rpc::RpcFailure> {
        let Some(id) = channel_of(session) else {
            return Ok((session.to_owned(), card));
        };
        self.channels
            .runs
            .take_ask(id, card)
            .ok_or_else(|| failure("That is not waiting any more."))
    }

    /// A conversation the desktop may read: a bot's thread or a channel of this host.
    pub(super) fn conversation(&self, session: &str) -> Result<(), crate::rpc::RpcFailure> {
        match channel_of(session) {
            Some(id) => self.channels.chat.folder(id).map(drop).map_err(failure),
            None => super::workers::bot_of(self, session).map(drop),
        }
    }

    /// Queues what the person wrote in a channel. Words only, as on the desktop.
    pub(super) fn send_to_channel(&self, id: &str, text: String, plan: bool) -> Response {
        let (dir, settings) = self.channels.chat.folder(id).map_err(failure)?;
        if channel::pair_members(id).is_some() {
            return Err(failure("Only the bots write in a private conversation."));
        }
        let members: Vec<&str> = settings.members.iter().map(String::as_str).collect();
        self.private.person_spoke(&members);
        let message = Outgoing {
            worktree: dir.display().to_string(),
            agent: ChatAgent::Claude,
            choice: ChatChoice {
                model: None,
                effort: None,
                mode: Some(if plan { ChatMode::Plan } else { ChatMode::All }),
            },
            text,
            images: Vec::new(),
            to: None,
            origin: None,
        };
        self.chat
            .enqueue(&conversation_of(id), &message)
            .map_err(failure)?;
        Ok(Value::Null)
    }

    /// Stops who is writing in a channel, who waits to, and who the members put to work.
    pub(super) fn stop_channel(&self, id: &str) -> Response {
        let (_, settings) = self.channels.chat.folder(id).map_err(failure)?;
        self.desk().stop(id).map_err(failure)?;
        for bot in &settings.members {
            let member = SessionKey::Channel {
                bot: bot.clone(),
                id: id.to_owned(),
            };
            workers::stop(self, &member.to_string())?;
        }
        Ok(Value::Null)
    }

    /// Whether `bot` sits in a channel of this host.
    pub(super) fn in_a_channel(&self, bot: &str) -> Result<bool, crate::rpc::RpcFailure> {
        let channels = self.channels.chat.list().map_err(failure)?;
        Ok(channels
            .iter()
            .any(|channel| channel.members.iter().any(|member| member == bot)))
    }

    /// The sessions of a channel's members, including of bots that had already left.
    fn member_sessions(&self, id: &str) -> Result<Vec<String>, crate::rpc::RpcFailure> {
        let database = self.chat.history.database();
        let mut sessions = database.chats_starting_with("bot:").map_err(failure)?;
        sessions.retain(|session| shown_in(session) == conversation_of(id));
        Ok(sessions)
    }

    fn listed(&self, channel: ChannelSummary) -> HostChannel {
        let room = conversation_of(&channel.id);
        let asking = !self.log.waiting(&room).is_empty()
            || channel
                .members
                .iter()
                .any(|bot| self.waiting(bot).contains(&room));
        HostChannel {
            waiting: asking,
            channel,
        }
    }

    pub(super) fn channel_request(&self, request: ChannelRequest) -> Response {
        let chat = &self.channels.chat;
        let value = match request {
            ChannelRequest::List => {
                let channels: Vec<HostChannel> = chat
                    .list()
                    .map_err(failure)?
                    .into_iter()
                    .map(|channel| self.listed(channel))
                    .collect();
                serde_json::to_value(channels)
            }
            ChannelRequest::Create { channel } => {
                std::fs::create_dir_all(&self.channels.dir).map_err(failure)?;
                serde_json::to_value(chat.create(channel).map_err(failure)?)
            }
            ChannelRequest::UpdateMembers { id, members } => {
                let before = chat.folder(&id).map_err(failure)?.1.members;
                let updated = chat.update_members(&id, members).map_err(failure)?;
                // A member that left takes its session with it; back again, it is told everything.
                for gone in before.iter().filter(|bot| !updated.members.contains(bot)) {
                    let member = SessionKey::Channel {
                        bot: gone.clone(),
                        id: id.clone(),
                    };
                    self.forget(&member.to_string())?;
                }
                serde_json::to_value(updated)
            }
            ChannelRequest::Delete { id } => {
                let room = conversation_of(&id);
                if self.channels.runs.writing(&id) || self.log.answering(&room) {
                    return Err(failure(bot_folder::BotError::ChannelBusy));
                }
                chat.delete(&id).map_err(failure)?;
                for member in self.member_sessions(&id)? {
                    self.forget(&member)?;
                }
                self.forget(&room)?;
                Ok(Value::Null)
            }
            ChannelRequest::Jev { key } => {
                match key {
                    Some(key) => jev_key::save(&self.channels.key, &key).map_err(failure)?,
                    None => jev_key::clear(&self.channels.key).map_err(failure)?,
                }
                Ok(json!(null))
            }
        };
        value.map_err(failure)
    }
}

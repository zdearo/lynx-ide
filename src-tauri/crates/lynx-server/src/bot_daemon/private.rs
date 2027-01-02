//! Private messages between two bots of this host: the core's `PrivateMessages` over the daemon's
//! chat loop. Each pair talks in a channel nobody lists, as on the desktop.

use std::sync::{Arc, PoisonError};

use lynx_core::bots::bot_folder::BotSummary;
use lynx_core::bots::bot_private::{LIST_BOTS, PrivateHost};
use lynx_core::bots::channel::{self, pair_members};
use lynx_core::bots::channel_turns::conversation_of;
use lynx_core::chat::chat_queue::Outgoing;
use lynx_core::chat::chat_sessions::{ChatAgent, ChatChoice};
use lynx_core::chat::conversation_key::SessionKey;
use lynx_core::chat::{ChatEvent, ChatMode};
use lynx_core::storage::ChatPart;
use serde_json::Value;

use super::{Daemon, MAIN_THREAD};
use crate::bot_rpc::HostPrivate;

pub(super) struct Pairs(pub(super) Arc<Daemon>);

impl Pairs {
    pub(super) fn keep_mark(
        &self,
        owner: &SessionKey,
        peer: &str,
        sent: bool,
    ) -> Result<(), String> {
        let daemon = &self.0;
        let bot = owner.bot().to_owned();
        let (conversation, dir) = match owner {
            SessionKey::Channel { id, .. } => {
                let (dir, _) = daemon
                    .channels
                    .chat
                    .folder(id)
                    .map_err(|error| error.to_string())?;
                (conversation_of(id), dir)
            }
            SessionKey::Thread { .. } => (owner.to_string(), daemon.bots.join(&bot)),
        };
        let peer = peer.to_owned();
        let part = ChatPart::Private {
            bot: bot.clone(),
            peer: peer.clone(),
            sent,
        };
        let _relay = daemon.relay.lock().unwrap_or_else(PoisonError::into_inner);
        daemon
            .chat
            .history
            .mark(&conversation, &dir.display().to_string(), part)
            .map_err(|error| error.to_string())?;
        daemon
            .chat
            .host
            .event(&conversation, &ChatEvent::Private { bot, peer, sent });
        Ok(())
    }
}

impl PrivateHost for Pairs {
    fn mark(&self, owner: &SessionKey, peer: &str, sent: bool) {
        if let Err(error) = self.keep_mark(owner, peer, sent) {
            eprintln!("could not mark a private message: {error}");
        }
    }

    fn post(&self, pair: &str, to: &str, origin: &SessionKey, text: &str) -> Result<(), String> {
        let (dir, _) = self
            .0
            .channels
            .chat
            .folder(pair)
            .map_err(|error| error.to_string())?;
        let message = Outgoing {
            worktree: dir.display().to_string(),
            agent: ChatAgent::Claude,
            choice: ChatChoice {
                mode: Some(ChatMode::All),
                ..ChatChoice::default()
            },
            text: text.to_owned(),
            images: Vec::new(),
            to: Some(to.to_owned()),
            origin: Some(origin.to_string()),
        };
        self.0
            .chat
            .enqueue(&conversation_of(pair), &message)
            .map_err(|error| error.to_string())
    }

    fn deliver(&self, origin: &SessionKey, note: &str) {
        if let Err(error) = self.0.hand_to(&origin.to_string(), note) {
            eprintln!("could not answer a bot: {error}");
        }
    }

    /// The desktop asks again when it reads the mark.
    fn changed(&self) {}

    fn main_of(&self, bot: &str) -> Result<SessionKey, String> {
        self.0.folder(bot).map_err(|error| error.message)?;
        Ok(SessionKey::thread(bot, MAIN_THREAD))
    }

    fn peers(&self) -> Vec<BotSummary> {
        self.0
            .peers()
            .into_iter()
            .map(|peer| BotSummary {
                id: peer.id,
                name: peer.name,
                color: String::new(),
                face: None,
                provider: String::new(),
                model: None,
                team: None,
                builtin: false,
            })
            .collect()
    }

    /// The desktop keeps the conversation with a bot of another machine.
    fn forward(&self, from: &SessionKey, peer: &str, text: &str) -> Option<Result<(), String>> {
        peer.contains('@').then(|| {
            self.0.bridge_queue(
                &from.to_string(),
                "message",
                serde_json::json!({ "to": peer, "text": text }),
            )
        })
    }
}

impl Daemon {
    /// `bot_list_bots` and `bot_message`.
    pub(super) fn private_tool(
        self: &Arc<Self>,
        from: &SessionKey,
        tool: &str,
        arguments: &Value,
    ) -> Result<String, String> {
        let pairs = Pairs(self.clone());
        if tool == LIST_BOTS {
            return self.private.bots(&pairs, from);
        }
        let field = |name: &str| {
            arguments
                .get(name)
                .and_then(Value::as_str)
                .ok_or_else(|| format!("Informe o campo {name}."))
        };
        self.private
            .send(&pairs, from, field("to")?, field("message")?)
    }

    /// What the member of a private conversation answered goes back to who wrote.
    pub(super) fn private_answered(
        self: &Arc<Self>,
        to: &str,
        origin: &SessionKey,
        answer: Option<&lynx_core::bots::channel_chat::ClaudeAnswer>,
    ) {
        self.private
            .answered(&Pairs(self.clone()), to, origin, answer);
    }

    /// The pairs stopped at the limit and those with a card of a member to answer.
    pub(super) fn private_state(&self) -> HostPrivate {
        let mut waiting = channel::pairs(&self.channels.dir);
        waiting.retain(|pair| !self.log.waiting(&conversation_of(pair)).is_empty());
        HostPrivate {
            stopped: self.private.stopped(),
            waiting,
        }
    }

    /// Refuses deleting a bot while one of its private conversations is being written.
    pub(super) fn pairs_to_delete(&self, bot: &str) -> Result<Vec<String>, crate::rpc::RpcFailure> {
        let pairs = self.private.pairs_of(&[bot]);
        let busy = pairs.iter().any(|pair| {
            pair_members(pair).is_some()
                && (self.channels.runs.writing(pair) || self.log.answering(&conversation_of(pair)))
        });
        if busy {
            return Err(super::failure(
                "The bot is answering: delete it once its reply is written.",
            ));
        }
        Ok(pairs)
    }
}

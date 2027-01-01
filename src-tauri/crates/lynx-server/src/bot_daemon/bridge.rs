//! The host's side of the bridge to other machines. What its bots ask of the desktop waits in
//! `bridge.json` until it is done, so it is not lost with the desktop away.

use std::sync::{Arc, PoisonError};

use lynx_core::bots::channel::DESK;
use lynx_core::bots::channel_chat::Briefing;
use lynx_core::chat::ChatMode;
use lynx_core::chat::conversation_key::SessionKey;
use lynx_core::private_file;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::private::Pairs;
use super::{Daemon, MAIN_THREAD, Response, failure, workers};
use crate::bot_rpc::{BridgeItem, BridgeRequest, HostPeer};

const FILE: &str = "bridge.json";
const MAX_ITEMS: usize = 100;
/// How many delivered ids are remembered, so one sent again is not said twice.
const KEPT: usize = 200;

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Bridge {
    items: Vec<BridgeItem>,
    delivered: Vec<String>,
}

impl Daemon {
    fn bridge(&self) -> Bridge {
        std::fs::read(self.dir.join(FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    /// Changes the bridge's file, one change at a time.
    fn edit_bridge<T>(&self, edit: impl FnOnce(&mut Bridge) -> T) -> Result<T, String> {
        let _guard = self.bridging.lock().unwrap_or_else(PoisonError::into_inner);
        let mut bridge = self.bridge();
        let done = edit(&mut bridge);
        let bytes = serde_json::to_vec(&bridge).map_err(|error| error.to_string())?;
        private_file::write(&self.dir.join(FILE), &bytes).map_err(|error| error.to_string())?;
        Ok(done)
    }

    /// Leaves something for the desktop, which takes it now or when it comes back.
    pub(super) fn bridge_queue(
        &self,
        session: &str,
        kind: &str,
        payload: Value,
    ) -> Result<(), String> {
        let item = BridgeItem {
            id: uuid::Uuid::new_v4().simple().to_string(),
            session: session.to_owned(),
            kind: kind.to_owned(),
            payload,
        };
        let kept = self.edit_bridge(|bridge| {
            let room = bridge.items.len() < MAX_ITEMS;
            if room {
                bridge.items.push(item);
            }
            room
        })?;
        if !kept {
            return Err(
                "Há mensagens demais esperando o computador da pessoa. Tente depois.".to_owned(),
            );
        }
        self.log.bridge(session);
        Ok(())
    }

    pub(super) fn peers(&self) -> Vec<HostPeer> {
        let setup = self.setup.lock().unwrap_or_else(PoisonError::into_inner);
        setup.peers.clone()
    }

    /// Hands `note` to a conversation, unless its bot is gone. A member of a desktop's channel hears
    /// it in its own conversation: the channel is not here.
    fn bridge_note(&self, session: &str, note: &str) -> Result<(), String> {
        let Ok(key) = session.parse::<SessionKey>() else {
            return Ok(());
        };
        if self.folder(key.bot()).is_err() {
            return Ok(());
        }
        match &key {
            SessionKey::Channel { bot, id } if id.starts_with(DESK) => {
                self.hand_to(&SessionKey::thread(bot, MAIN_THREAD).to_string(), note)
            }
            _ => self.hand_to(session, note),
        }
    }

    /// Whether `id` was already delivered; remembers it when not.
    fn delivered(&self, id: &str) -> Result<bool, String> {
        self.edit_bridge(|bridge| {
            let seen = bridge.delivered.iter().any(|one| one == id);
            if !seen {
                bridge.delivered.push(id.to_owned());
                let extra = bridge.delivered.len().saturating_sub(KEPT);
                bridge.delivered.drain(..extra);
            }
            seen
        })
    }

    pub(super) fn bridge_request(self: &Arc<Self>, request: BridgeRequest) -> Response {
        match request {
            BridgeRequest::Take => {
                return serde_json::to_value(self.bridge().items).map_err(failure);
            }
            BridgeRequest::Done { id, note } => {
                let item = self.bridge().items.into_iter().find(|item| item.id == id);
                if let Some(item) = item {
                    if let Some(note) = note {
                        self.bridge_note(&item.session, &note).map_err(failure)?;
                    }
                    self.edit_bridge(|bridge| bridge.items.retain(|item| item.id != id))
                        .map_err(failure)?;
                }
            }
            BridgeRequest::Deliver { id, session, note } => {
                if !self.delivered(&id).map_err(failure)? {
                    self.bridge_note(&session, &note).map_err(failure)?;
                }
            }
            BridgeRequest::Mark {
                id,
                session,
                peer,
                sent,
            } => {
                if !self.delivered(&id).map_err(failure)?
                    && let Ok(key) = session.parse::<SessionKey>()
                    && self.folder(key.bot()).is_ok()
                {
                    Pairs(self.clone())
                        .keep_mark(&key, &peer, sent)
                        .map_err(failure)?;
                }
            }
            BridgeRequest::Peers { peers } => {
                let mut setup = self
                    .setup
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone();
                setup.peers = peers;
                workers::keep_setup(self, setup).map_err(failure)?;
            }
            BridgeRequest::Turn {
                bot,
                channel,
                whole,
                fresh,
                plan,
            } => {
                let (session, id) = member(&bot, &channel)?;
                self.folder(&bot)?;
                let mode = if plan { ChatMode::Plan } else { ChatMode::All };
                self.desk()
                    .send(&id, &session, &Briefing { whole, fresh }, Some(mode))
                    .map_err(failure)?;
            }
            BridgeRequest::Leave { bot, channel } => {
                let (session, _) = member(&bot, &channel)?;
                self.forget(&session)?;
            }
        }
        Ok(json!(null))
    }
}

/// The session of a bot in a desktop's channel, and the channel's id here.
fn member(bot: &str, channel: &str) -> Result<(String, String), crate::rpc::RpcFailure> {
    let id = format!("{DESK}{channel}");
    let session = SessionKey::Channel {
        bot: bot.to_owned(),
        id: id.clone(),
    }
    .to_string();
    // It names files of the session, so it stays a plain name.
    if channel.len() > 200
        || channel.contains(['/', '\\'])
        || session.parse::<SessionKey>().is_err()
    {
        return Err(failure("That is not a channel."));
    }
    Ok((session, id))
}

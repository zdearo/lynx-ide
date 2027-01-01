//! Channels whose bots all live on one SSH host: the host keeps and runs them, and this computer
//! passes on what the person does. On screen one is `<channel>@<host>`, with members
//! `<bot>@<host>`; its conversation goes the way a host bot's does (`host_bots.rs`).
//!
//! shortcut: a channel takes bots of one machine only; the bridge between machines lifts that.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use lynx_core::chat::ChatEvent;
use lynx_core::private_file;
use lynx_server::bot_rpc::{BotRequest, ChannelRequest, HostChannel};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, Manager};

use super::bot_folder::BotsRoot;
use super::channel::{ChannelSummary, NewChannel};
use super::{host_bots, jev_key};
use crate::config::config_store::ConfigStore;
use crate::error::AppError;
use crate::remote::RemoteState;

const ONE_MACHINE: &str = "A channel takes bots of one machine only, for now";

#[derive(Clone, Serialize, Deserialize)]
struct Known {
    host: String,
    /// As the host names it and its members.
    channel: ChannelSummary,
}

/// The channels the hosts said they have, so the list needs no connection.
pub struct HostChannels {
    file: PathBuf,
    known: Mutex<Vec<Known>>,
}

impl HostChannels {
    pub fn new(file: PathBuf) -> Self {
        let known = std::fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            file,
            known: Mutex::new(known),
        }
    }

    fn known(&self) -> MutexGuard<'_, Vec<Known>> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Replaces what is known of `host` for which `stale` holds, with `fresh`.
    fn keep(
        &self,
        host: &str,
        stale: impl Fn(&str) -> bool,
        fresh: impl IntoIterator<Item = ChannelSummary>,
    ) -> Result<(), AppError> {
        let mut known = self.known();
        known.retain(|known| known.host != host || !stale(&known.channel.id));
        known.extend(fresh.into_iter().map(|channel| Known {
            host: host.to_owned(),
            channel,
        }));
        let failed = |error: String| AppError::TaskFailed(error);
        let bytes =
            serde_json::to_vec_pretty(&*known).map_err(|error| failed(error.to_string()))?;
        private_file::write(&self.file, &bytes).map_err(|error| failed(error.to_string()))
    }
}

/// The channel and the host of a `<channel>@<host>` id; none for a channel of this machine.
pub fn split(channel: &str) -> Option<(&str, &str)> {
    channel.split_once('@')
}

fn listed(host: &str, channel: ChannelSummary) -> ChannelSummary {
    ChannelSummary {
        id: format!("{}@{host}", channel.id),
        name: channel.name,
        members: channel
            .members
            .iter()
            .map(|bot| format!("{bot}@{host}"))
            .collect(),
    }
}

/// The host of every member and their names there; none when they are all of this machine.
fn on_one_host(members: &[String]) -> Result<Option<(String, Vec<String>)>, AppError> {
    let Some(host) = members.iter().find_map(|id| host_bots::split(id)) else {
        return Ok(None);
    };
    let host = host.1.to_owned();
    let names = members
        .iter()
        .map(|id| match host_bots::split(id) {
            Some((bot, other)) if other == host => Ok(bot.to_owned()),
            _ => Err(AppError::ChangeRefused(ONE_MACHINE)),
        })
        .collect::<Result<_, _>>()?;
    Ok(Some((host, names)))
}

fn call<T: serde::de::DeserializeOwned>(
    app: &AppHandle,
    host: &str,
    request: ChannelRequest,
) -> Result<T, AppError> {
    app.state::<Arc<RemoteState>>()
        .bot_call(host, BotRequest::Channel { request })
        .map_err(AppError::TaskFailed)
}

/// The channels of the hosts still registered, without asking them.
pub fn summaries(app: &AppHandle) -> Vec<ChannelSummary> {
    let remote = app.state::<Arc<RemoteState>>();
    let known = app.state::<Arc<HostChannels>>().known().clone();
    known
        .into_iter()
        .filter(|known| remote.host_label(&known.host).is_some())
        .map(|known| listed(&known.host, known.channel))
        .collect()
}

/// Reads which channels `host` has and returns the conversations waiting for the person.
pub fn refresh(app: &AppHandle, host: &str) -> Result<Vec<String>, AppError> {
    let channels: Vec<HostChannel> = call(app, host, ChannelRequest::List)?;
    let waiting = channels
        .iter()
        .filter(|found| found.waiting)
        .map(|found| format!("channel:{}@{host}", found.channel.id))
        .collect();
    let store = app.state::<Arc<HostChannels>>();
    store.keep(
        host,
        |_| true,
        channels.into_iter().map(|found| found.channel),
    )?;
    Ok(waiting)
}

/// Makes the channel on its members' host; none when they are bots of this computer.
pub fn create(app: &AppHandle, channel: &NewChannel) -> Result<Option<ChannelSummary>, AppError> {
    let Some((host, members)) = on_one_host(&channel.members)? else {
        return Ok(None);
    };
    let request = ChannelRequest::Create {
        channel: NewChannel {
            name: channel.name.clone(),
            members,
        },
    };
    let made: ChannelSummary = call(app, &host, request)?;
    let store = app.state::<Arc<HostChannels>>();
    store.keep(&host, |id| id == made.id, [made.clone()])?;
    Ok(Some(listed(&host, made)))
}

pub fn update_members(
    app: &AppHandle,
    host: &str,
    id: &str,
    members: &[String],
) -> Result<ChannelSummary, AppError> {
    let members = match on_one_host(members)? {
        Some((other, members)) if other == host => members,
        None if members.is_empty() => Vec::new(),
        _ => return Err(AppError::ChangeRefused(ONE_MACHINE)),
    };
    let request = ChannelRequest::UpdateMembers {
        id: id.to_owned(),
        members,
    };
    let updated: ChannelSummary = call(app, host, request)?;
    let store = app.state::<Arc<HostChannels>>();
    store.keep(host, |known| known == id, [updated.clone()])?;
    Ok(listed(host, updated))
}

pub fn delete(app: &AppHandle, host: &str, id: &str) -> Result<(), AppError> {
    let _: Value = call(app, host, ChannelRequest::Delete { id: id.to_owned() })?;
    host_bots::unfollow(app, host, &format!("channel:{id}"));
    app.state::<Arc<HostChannels>>()
        .keep(host, |known| known == id, None)
}

/// Leaves the Jev key on the host ahead of a message, or takes it away with Jev off.
pub fn before_send(app: &AppHandle, host: &str, session: &str) -> Result<(), AppError> {
    if !session.starts_with("channel:") {
        return Ok(());
    }
    let enabled = app
        .state::<Arc<ConfigStore>>()
        .config()
        .bots
        .decider
        .enabled;
    let file = app.state::<Arc<BotsRoot>>().0.join("jev.key");
    let key = enabled.then(|| jev_key::read(&file)).flatten();
    let _: Value = call(app, host, ChannelRequest::Jev { key })?;
    Ok(())
}

/// A host's members, as the screen names them.
pub fn shown_event(host: &str, event: ChatEvent) -> ChatEvent {
    match event {
        ChatEvent::Speaker { bot } => ChatEvent::Speaker {
            bot: format!("{bot}@{host}"),
        },
        ChatEvent::Private { bot, peer, sent } => ChatEvent::Private {
            bot: format!("{bot}@{host}"),
            peer: format!("{peer}@{host}"),
            sent,
        },
        event => event,
    }
}

/// The saved lines that name a speaker, as the screen names it.
pub fn shown_items(host: &str, items: String) -> String {
    let Ok(mut parsed) = serde_json::from_str::<Vec<Value>>(&items) else {
        return items;
    };
    let mut changed = false;
    for item in &mut parsed {
        if item["kind"] != "speaker" && item["kind"] != "private" {
            continue;
        }
        for field in ["bot", "peer"] {
            if let Some(bot) = item[field].as_str() {
                item[field] = format!("{bot}@{host}").into();
                changed = true;
            }
        }
    }
    if !changed {
        return items;
    }
    serde_json::to_string(&parsed).unwrap_or(items)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_channel_takes_bots_of_that_host_only() {
        let ids = |ids: &[&str]| ids.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>();
        assert!(
            on_one_host(&ids(&["ada", "bento"]))
                .expect("local")
                .is_none()
        );
        let (host, names) = on_one_host(&ids(&["ada@h", "bento@h"]))
            .expect("one host")
            .expect("on a host");
        assert_eq!((host.as_str(), names), ("h", ids(&["ada", "bento"])));
        assert!(on_one_host(&ids(&["ada@h", "bento"])).is_err());
        assert!(on_one_host(&ids(&["ada@h", "bento@i"])).is_err());
    }

    #[test]
    fn a_hosts_speakers_are_named_apart() {
        let items = r#"[{"kind":"speaker","bot":"ada"},{"kind":"assistant","text":"hi"}]"#;
        let shown = shown_items("h", items.to_owned());
        assert!(shown.contains(r#""bot":"ada@h""#), "{shown}");
        let mark = r#"[{"kind":"private","bot":"ada","peer":"bento","sent":true}]"#;
        let shown = shown_items("h", mark.to_owned());
        assert!(shown.contains(r#""peer":"bento@h""#), "{shown}");
    }
}

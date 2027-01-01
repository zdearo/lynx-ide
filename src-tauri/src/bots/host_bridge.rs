//! The desktop's side of the bridge between machines. It takes what the bots of a host asked for,
//! does it here, and hands back what came of it. It also runs on their host the members of a channel
//! kept here. A host is not trusted: which one it is comes from the connection, never from what it
//! says, and it speaks only for the bots it is known to have.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use lynx_core::bots::channel::DESK;
use lynx_core::bots::channel_chat::{Briefing, Members};
use lynx_core::bots::channel_turns::RemoteMembers;
use lynx_core::chat::chat_queue::QueuedMessage;
use lynx_core::chat::restricted;
use lynx_core::chat::{ChatEvent, ChatMode};
use lynx_core::private_file;
use lynx_core::storage::PRIVATE_NOTE;
use lynx_server::bot_rpc::{BotRequest, BridgeItem, BridgeRequest, HostPeer, HostSetup};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, Manager};
use uuid::Uuid;

use super::bot_catalog::BotCatalog;
use super::bot_folder::{self, BotDetail, BotsRoot};
use super::bot_private::{PrivateHost, PrivateMessages};
use super::bot_private_app::{self, AppPrivate};
use super::channel_chat::ChannelChat;
use super::channel_turns;
use super::conversation_key::SessionKey;
use super::host_bots;
use super::host_channels;
use super::host_projects::{self, HostGrants};
use super::host_projects_app::{self, AppDesktop};
use crate::chat::chat_commands::{self, ChatSessionEvent};
use crate::config::config_store::ConfigStore;
use crate::remote::RemoteState;

const REREAD: Duration = Duration::from_secs(60);
/// How often a host something waits for is tried again.
const RETRY_HELD: Duration = Duration::from_secs(10);
const MAIN_THREAD: &str = "main";
/// A bot of this computer, as a host names it.
const DESKTOP: &str = "@desktop";
const MAX_REPORT: usize = 40_000;
/// Private messages that may wait for hosts to come back.
const MAX_HELD: usize = 100;
/// How many items done are remembered, so one the host still had is not done again.
const KEPT: usize = 500;

#[derive(Clone, Serialize, Deserialize)]
struct Done {
    host: String,
    id: String,
    note: Option<String>,
}

/// What waits for a host that was out of reach: a private message, what the person wrote to a
/// bot there, or a turn of one of its bots in a channel of this computer.
#[derive(Clone, Serialize, Deserialize)]
struct Held {
    host: String,
    #[serde(flatten)]
    what: What,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(untagged)]
enum What {
    Private {
        pair: String,
        to: String,
        origin: String,
        text: String,
    },
    Request {
        id: u32,
        /// The conversation it waits in, as the screen names it.
        shown: String,
        preview: String,
        request: Box<BotRequest>,
    },
}

/// Marks the ids of what waits here among those of a conversation's own queue.
const HELD_ID: u32 = 1 << 31;

/// Something this computer still has to tell a host.
#[derive(Clone, Serialize, Deserialize)]
struct Post {
    host: String,
    request: BridgeRequest,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    done: Vec<Done>,
    outbox: Vec<Post>,
    held: Vec<Held>,
    cards: Vec<Card>,
}

/// Where a worker of this computer began in its host conversation: the start, by the host's clock,
/// of the turn that was its latest then.
#[derive(Clone, Serialize, Deserialize)]
struct Card {
    session: String,
    at: i64,
}

pub struct HostBridge {
    file: PathBuf,
    state: Mutex<State>,
    /// One drain or flush at a time, so nothing is done or said twice.
    working: Mutex<()>,
}

impl HostBridge {
    pub fn new(file: PathBuf) -> Self {
        let state = std::fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            file,
            state: Mutex::new(state),
            working: Mutex::default(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn hold(&self, held: Held) -> Result<(), String> {
        let mut room = false;
        self.edit(|state| {
            room = state.held.len() < MAX_HELD;
            if room {
                state.held.push(held);
            }
        });
        room.then_some(())
            .ok_or_else(|| "Há mensagens demais esperando esse computador voltar.".to_owned())
    }

    /// Where the card of the worker `session` goes; the first time it was taken up stays.
    pub fn card(&self, session: &str) -> Option<i64> {
        let state = self.state();
        let card = state.cards.iter().find(|card| card.session == session);
        card.map(|card| card.at)
    }

    pub fn keep_card(&self, session: &str, at: i64) {
        if self.card(session).is_some() {
            return;
        }
        self.edit(|state| {
            state.cards.push(Card {
                session: session.to_owned(),
                at,
            });
            let extra = state.cards.len().saturating_sub(KEPT);
            state.cards.drain(..extra);
        });
    }

    /// Holds a request for `host` that waits in the conversation `shown`.
    fn keep(
        &self,
        host: &str,
        shown: &str,
        preview: &str,
        request: BotRequest,
    ) -> Result<(), String> {
        let last = self
            .state()
            .held
            .iter()
            .filter_map(|held| match held.what {
                What::Request { id, .. } => Some(id),
                What::Private { .. } => None,
            })
            .max();
        self.hold(Held {
            host: host.to_owned(),
            what: What::Request {
                id: last.map_or(HELD_ID, |id| id.wrapping_add(1) | HELD_ID),
                shown: shown.to_owned(),
                preview: preview.to_owned(),
                request: Box::new(request),
            },
        })
    }

    /// What waits in the conversation `shown`, as its queue lists it.
    pub fn waiting(&self, shown: &str) -> Vec<QueuedMessage> {
        let state = self.state();
        state
            .held
            .iter()
            .filter_map(|held| match &held.what {
                What::Request {
                    id,
                    shown: at,
                    preview,
                    request,
                } if at == shown => Some(QueuedMessage {
                    id: *id,
                    text: preview.clone(),
                    images: match request.as_ref() {
                        BotRequest::Send { images, .. } => images.clone(),
                        _ => Vec::new(),
                    },
                    held: true,
                }),
                _ => None,
            })
            .collect()
    }

    /// Gives up the requests `which` picks; returns the conversations they waited in.
    fn drop_requests(
        &self,
        which: impl Fn(u32, &str, &BotRequest) -> bool,
    ) -> Vec<(String, String, Box<BotRequest>)> {
        let mut dropped = Vec::new();
        self.edit(|state| {
            state.held.retain(|held| match &held.what {
                What::Request {
                    id, shown, request, ..
                } if which(*id, shown, request) => {
                    dropped.push((held.host.clone(), shown.clone(), request.clone()));
                    false
                }
                _ => true,
            });
        });
        dropped
    }

    fn waiting_hosts(&self) -> Vec<String> {
        let state = self.state();
        state.held.iter().map(|held| held.host.clone()).collect()
    }

    /// Hands what is held for `host` to `send`, in order. One it refuses goes to `failed`, unless
    /// the host stopped answering: that one and what follows keep waiting.
    fn release(
        &self,
        host: &str,
        mut send: impl FnMut(&Held) -> Result<(), String>,
        mut reachable: impl FnMut() -> bool,
        mut failed: impl FnMut(&Held, String),
    ) {
        loop {
            let next = self.state().held.iter().position(|held| held.host == host);
            let Some(at) = next else {
                return;
            };
            let mut taken = None;
            self.edit(|state| taken = Some(state.held.remove(at)));
            let Some(held) = taken else {
                return;
            };
            if let Err(error) = send(&held) {
                if !reachable() {
                    self.edit(|state| state.held.insert(at.min(state.held.len()), held));
                    return;
                }
                failed(&held, error);
            }
        }
    }

    /// The oldest thing to tell `host`, and where it sits in the outbox.
    fn next_post(&self, host: &str) -> Option<(usize, BridgeRequest)> {
        let state = self.state();
        let mut posts = state.outbox.iter().enumerate();
        posts
            .find(|(_, post)| post.host == host)
            .map(|(at, post)| (at, post.request.clone()))
    }

    fn edit(&self, edit: impl FnOnce(&mut State)) {
        let mut state = self.state();
        edit(&mut state);
        let saved = serde_json::to_vec(&*state)
            .map_err(|error| error.to_string())
            .and_then(|bytes| {
                private_file::write(&self.file, &bytes).map_err(|error| error.to_string())
            });
        if let Err(error) = saved {
            log::error!("could not save the bridge between machines: {error}");
        }
    }
}

/// `<bot>@<host>` for a bot a host named, as the screen names it.
pub fn shown_bot(host: &str, bot: &str) -> String {
    match bot.strip_suffix(DESKTOP) {
        Some(local) => local.to_owned(),
        None if bot.contains('@') => bot.to_owned(),
        None => format!("{bot}@{host}"),
    }
}

/// `bot`, as `host` names it.
fn host_name(host: &str, bot: &str) -> String {
    match host_bots::split(bot) {
        Some((name, other)) if other == host => name.to_owned(),
        Some(_) => bot.to_owned(),
        None => format!("{bot}{DESKTOP}"),
    }
}

/// The label a host knows a session of its bot by: a desktop's channel is `ch-desk.<id>` there.
fn host_label(key: &SessionKey) -> String {
    match key {
        SessionKey::Channel { id, .. } => format!("ch-{DESK}{id}"),
        SessionKey::Thread { thread, .. } => thread.clone(),
    }
}

/// The host and its name for the session of a member of a channel kept here; none for a bot of
/// this computer.
pub fn member_route(session: &str) -> Option<(String, String)> {
    let key = session.parse::<SessionKey>().ok()?;
    let SessionKey::Channel { bot, .. } = &key else {
        return None;
    };
    let (bot, host) = host_bots::split(bot)?;
    Some((host.to_owned(), format!("bot:{bot}:{}", host_label(&key))))
}

/// The bots `host` does not have, which its bots may write to.
pub fn peers(app: &AppHandle, host: &str) -> Vec<HostPeer> {
    let local = bot_folder::list(&app.state::<Arc<BotsRoot>>().0).unwrap_or_default();
    let local = local
        .into_iter()
        .filter(|bot| !bot.builtin)
        .map(|bot| HostPeer {
            id: format!("{}{DESKTOP}", bot.id),
            name: bot.name,
        });
    let elsewhere = host_bots::summaries(app)
        .into_iter()
        .filter(|bot| host_bots::split(&bot.id).is_some_and(|(_, other)| other != host))
        .map(|bot| HostPeer {
            id: bot.id,
            name: bot.name,
        });
    local.chain(elsewhere).collect()
}

/// The bots of `host` that were granted a connected account here.
pub fn accounts(app: &AppHandle, host: &str) -> Vec<String> {
    let catalog = app.state::<Arc<BotCatalog>>();
    host_bots::summaries(app)
        .into_iter()
        .filter(|bot| catalog.has_grants(&bot.id))
        .filter_map(|bot| {
            let (name, on) = host_bots::split(&bot.id)?;
            (on == host).then(|| name.to_owned())
        })
        .collect()
}

fn call<T: serde::de::DeserializeOwned>(
    app: &AppHandle,
    host: &str,
    request: BridgeRequest,
) -> Result<T, String> {
    host_bots::call(app, host, BotRequest::Bridge { request }).map_err(|error| error.to_string())
}

/// One request to a host and what it answered.
type Call<'a> = dyn FnMut(BridgeRequest) -> Result<Value, String> + 'a;

/// Keeps `request` for `host` until it gets there.
fn post(app: &AppHandle, host: &str, request: impl FnOnce(String) -> BridgeRequest) {
    let request = request(Uuid::new_v4().simple().to_string());
    app.state::<Arc<HostBridge>>().edit(|state| {
        state.outbox.push(Post {
            host: host.to_owned(),
            request,
        });
    });
    // Off the caller's thread, which may be the one reading that host.
    let (app, host) = (app.clone(), host.to_owned());
    std::thread::spawn(move || flush(&app, &host));
}

fn flush(app: &AppHandle, host: &str) {
    let bridge = Arc::clone(&app.state::<Arc<HostBridge>>());
    let _working = bridge
        .working
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    send_outbox(&bridge, host, &mut |request| call(app, host, request));
}

/// Keeps a private message for `to` when its host cannot be reached; false to send it now.
pub fn hold(
    app: &AppHandle,
    pair: &str,
    to: &str,
    origin: &SessionKey,
    text: &str,
) -> Result<bool, String> {
    let Some((_, host)) = host_bots::split(to) else {
        return Ok(false);
    };
    if !must_wait(app, host) {
        return Ok(false);
    }
    app.state::<Arc<HostBridge>>().hold(Held {
        host: host.to_owned(),
        what: What::Private {
            pair: pair.to_owned(),
            to: to.to_owned(),
            origin: origin.to_string(),
            text: text.to_owned(),
        },
    })?;
    Ok(true)
}

/// Whether what goes to `host` now has to be held instead.
fn must_wait(app: &AppHandle, host: &str) -> bool {
    // Behind what already waits, so the order stays.
    let waiting = app
        .state::<Arc<HostBridge>>()
        .waiting_hosts()
        .iter()
        .any(|held| held == host);
    waiting || !reaches(app, host)
}

/// Reading what waits there changes nothing, and tells whether the host answers.
fn reaches(app: &AppHandle, host: &str) -> bool {
    call::<Value>(app, host, BridgeRequest::Take).is_ok()
}

/// Holds what the person wrote to a conversation of `host`, named `shown`, when the host cannot
/// be reached; gives it back to send it now.
pub fn hold_message(
    app: &AppHandle,
    host: &str,
    shown: &str,
    request: BotRequest,
) -> Result<Option<BotRequest>, String> {
    if !must_wait(app, host) {
        return Ok(Some(request));
    }
    let preview = match &request {
        BotRequest::Send { text, .. } => text.clone(),
        _ => String::new(),
    };
    app.state::<Arc<HostBridge>>()
        .keep(host, shown, &preview, request)?;
    announce(app, shown);
    Ok(None)
}

/// Says again what waits in the conversation `shown`.
fn announce(app: &AppHandle, shown: &str) {
    if host_bots::route(shown).is_some() {
        host_bots::emit_queue(app, shown, Vec::new(), None);
    } else {
        chat_commands::announce_queue(app, shown);
    }
}

/// The person gave up on a message that waited for its machine.
pub fn unhold(app: &AppHandle, shown: &str, message: u32) -> bool {
    let bridge = app.state::<Arc<HostBridge>>();
    let dropped = bridge.drop_requests(|id, at, _| id == message && at == shown);
    let turns = dropped
        .iter()
        .filter_map(|(host, _, request)| turn_member(host, request));
    end_turns(app, turns.collect());
    announce(app, shown);
    !dropped.is_empty()
}

/// The member a held channel turn is for, as this computer names it.
fn turn_member(host: &str, request: &BotRequest) -> Option<SessionKey> {
    let BotRequest::Bridge {
        request: BridgeRequest::Turn { bot, channel, .. },
    } = request
    else {
        return None;
    };
    Some(SessionKey::Channel {
        bot: format!("{bot}@{host}"),
        id: channel.clone(),
    })
}

/// The channel is not left waiting for a turn nobody will take.
fn end_turns(app: &AppHandle, members: Vec<SessionKey>) {
    if members.is_empty() {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        for key in members {
            let stop_reason = "cancelled".to_owned();
            channel_turns::relay(&app, &key, ChatEvent::TurnEnded { stop_reason });
        }
    });
}

fn release(app: &AppHandle, bridge: &HostBridge, host: &str) {
    let host_private = AppPrivate(app.clone());
    let key = |origin: &str| origin.parse::<SessionKey>().map_err(|_| "origem");
    bridge.release(
        host,
        |held| match &held.what {
            What::Private {
                pair,
                to,
                origin,
                text,
            } => host_private.queue(pair, to, &key(origin)?, text),
            What::Request { shown, request, .. } => {
                // The row goes before the host says what it took.
                announce(app, shown);
                send_held(app, host, shown, request.as_ref().clone())
            }
        },
        || reaches(app, host),
        |held, error| match &held.what {
            What::Private { origin, .. } => {
                if let Ok(origin) = key(origin) {
                    let note = format!("{PRIVATE_NOTE}: sua mensagem não foi entregue. {error}");
                    host_private.deliver(&origin, &note);
                }
            }
            What::Request { shown, request, .. } => {
                let failed = ChatEvent::Failed { message: error };
                match turn_member(host, request) {
                    Some(member) => channel_turns::relay(app, &member, failed),
                    None => host_bots::emit(
                        app,
                        ChatSessionEvent {
                            session: shown.clone(),
                            event: failed,
                        },
                    ),
                }
            }
        },
    );
}

/// Sends what was held, as it would have gone then.
fn send_held(
    app: &AppHandle,
    host: &str,
    shown: &str,
    mut request: BotRequest,
) -> Result<(), String> {
    match &mut request {
        BotRequest::Send { session, setup, .. } => {
            // The projects and the accounts of now, not of when it was written.
            *setup = host_setup(app, host)?;
            let session = session.clone();
            send_message(app, host, &session, request)
        }
        BotRequest::Bridge {
            request: BridgeRequest::Turn { bot, channel, .. },
        } => {
            let (bot, channel) = (bot.clone(), channel.clone());
            send_turn(app, host, &bot, &channel, request)
        }
        _ => Err(format!("nothing holds that request of {shown}")),
    }
}

/// What a host is told along with a message.
pub fn host_setup(app: &AppHandle, host: &str) -> Result<HostSetup, String> {
    Ok(HostSetup {
        orchestration: app
            .state::<Arc<ConfigStore>>()
            .config()
            .orchestration
            .enabled,
        projects: app.state::<Arc<RemoteState>>().projects_on(host)?,
        peers: peers(app, host),
        desktop_projects: host_projects_app::projects(app),
        desktop_accounts: accounts(app, host),
    })
}

/// Sends what the person wrote to the conversation `session` of `host`.
pub fn send_message(
    app: &AppHandle,
    host: &str,
    session: &str,
    request: BotRequest,
) -> Result<(), String> {
    host_channels::before_send(app, host, session).map_err(|error| error.to_string())?;
    if let Some(bot) = lynx_core::chat::conversation_key::bot_of_session(session) {
        bot_private_app::person_spoke(app, &[&format!("{bot}@{host}")]);
    }
    host_bots::act(app, host, session, request).map_err(|error| error.to_string())?;
    // What the person says lets a pair that hit its limit talk again.
    host_bots::private_changed(app);
    Ok(())
}

fn send_turn(
    app: &AppHandle,
    host: &str,
    bot: &str,
    channel: &str,
    request: BotRequest,
) -> Result<(), String> {
    // What its workers do is logged under the channel, followed along with the member.
    let session = format!("bot:{bot}:ch-{DESK}{channel}");
    let follow = [session, format!("channel:{DESK}{channel}")];
    host_bots::act_following(app, host, &follow, request).map_err(|error| error.to_string())
}

/// In order, stopping at the first the host does not take.
fn send_outbox(bridge: &HostBridge, host: &str, call: &mut Call) {
    // Posts are only appended while this runs, so the place of the one sent does not move.
    while let Some((at, request)) = bridge.next_post(host) {
        if let Err(error) = call(request) {
            log::info!("could not reach a host's bots: {error}");
            return;
        }
        bridge.edit(|state| {
            state.outbox.remove(at);
        });
    }
}

/// Hands `note` to a conversation of `bot` on its host.
pub fn deliver(app: &AppHandle, bot: &str, label: &str, note: &str) {
    let Some((name, host)) = host_bots::split(bot) else {
        return;
    };
    let session = format!("bot:{name}:{label}");
    let note = note.to_owned();
    post(app, host, |id| BridgeRequest::Deliver { id, session, note });
}

/// Shows a PNG of a project of this computer in a conversation of a host's bot.
pub fn image(app: &AppHandle, caller: &SessionKey, name: &str, data: String) {
    let Some((bot, host)) = host_bots::split(caller.bot()) else {
        return;
    };
    let session = format!("bot:{bot}:{}", caller.label());
    let name = name.to_owned();
    post(app, host, |id| BridgeRequest::Image {
        id,
        session,
        name,
        data,
    });
}

/// Hands `note` to `session`, named as its host names it (`asker` made it).
pub fn answer(app: &AppHandle, session: &SessionKey, note: &str) {
    deliver(app, session.bot(), &session.label(), note);
}

/// The channel of this computer a session of a host's bot speaks in, when it is still a member.
pub fn desk_channel<'a>(app: &AppHandle, bot: &str, channel: &'a str) -> Option<&'a str> {
    let id = channel.strip_prefix(DESK)?;
    let (_, settings) = app.state::<Arc<ChannelChat>>().folder(id).ok()?;
    settings
        .members
        .iter()
        .any(|member| member == bot)
        .then_some(id)
}

/// Shows in a conversation of a host's bot that a private message went or came.
pub fn mark(app: &AppHandle, owner: &SessionKey, peer: &str, sent: bool) {
    let Some((name, host)) = host_bots::split(owner.bot()) else {
        return;
    };
    let session = format!("bot:{name}:{}", owner.label());
    let peer = host_name(host, peer);
    post(app, host, |id| BridgeRequest::Mark {
        id,
        session,
        peer,
        sent,
    });
}

/// A member of a channel of this computer left it, or the channel is gone.
pub fn leave(app: &AppHandle, bot: &str, channel: &str) {
    let Some((bot, host)) = host_bots::split(bot) else {
        return;
    };
    let (bot, channel) = (bot.to_owned(), channel.to_owned());
    // A turn still waiting there is not taken any more.
    app.state::<Arc<HostBridge>>()
        .drop_requests(|_, _, request| {
            matches!(
                request,
                BotRequest::Bridge { request: BridgeRequest::Turn { bot: b, channel: c, .. } }
                    if *b == bot && *c == channel
            )
        });
    post(app, host, |_| BridgeRequest::Leave { bot, channel });
}

/// Does what waits on `host` and tells it what it still has to hear.
pub fn drain(app: &AppHandle, host: &str) {
    let bridge = Arc::clone(&app.state::<Arc<HostBridge>>());
    let _working = bridge
        .working
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let reach = &mut |request| call(app, host, request);
    if take(&bridge, host, reach, |item| perform(app, host, item)) {
        release(app, &bridge, host);
    }
}

/// Does what waits on `host`, answers it and tells it the rest. False when it stopped answering.
fn take(
    bridge: &HostBridge,
    host: &str,
    call: &mut Call,
    mut perform: impl FnMut(&BridgeItem) -> Option<Option<String>>,
) -> bool {
    let taken = call(BridgeRequest::Take).and_then(|items| {
        serde_json::from_value::<Vec<BridgeItem>>(items).map_err(|error| error.to_string())
    });
    let items = match taken {
        Ok(items) => items,
        Err(error) => {
            log::info!("could not read what a host's bots ask: {error}");
            return false;
        }
    };
    for item in items {
        let found = bridge
            .state()
            .done
            .iter()
            .find(|done| done.host == host && done.id == item.id)
            .map(|done| done.note.clone());
        let note = match found {
            Some(note) => note,
            None => {
                let Some(note) = perform(&item) else {
                    continue;
                };
                bridge.edit(|state| {
                    state.done.push(Done {
                        host: host.to_owned(),
                        id: item.id.clone(),
                        note: note.clone(),
                    });
                    let extra = state.done.len().saturating_sub(KEPT);
                    state.done.drain(..extra);
                });
                note
            }
        };
        let request = BridgeRequest::Done { id: item.id, note };
        if let Err(error) = call(request) {
            log::info!("could not answer a host's bots: {error}");
            return false;
        }
    }
    send_outbox(bridge, host, call);
    true
}

/// Who `session` says asked, as the screen names it; none unless `host` is known to have that bot.
fn asker(session: &str, host: &str, known: impl Fn(&str) -> bool) -> Option<SessionKey> {
    let key = session.parse::<SessionKey>().ok()?;
    let bot = format!("{}@{host}", key.bot());
    (!key.bot().contains('@') && known(&bot)).then(|| SessionKey::of(&bot, &key.label()))
}

/// One item of a host. The outer none leaves it there; the inner one is what to tell who asked.
fn perform(app: &AppHandle, host: &str, item: &BridgeItem) -> Option<Option<String>> {
    let known = host_bots::summaries(app);
    let Some(origin) = asker(&item.session, host, |bot| {
        known.iter().any(|known| known.id == bot)
    }) else {
        log::warn!("a host asked in the name of a bot it does not have");
        return Some(None);
    };
    // The one thing a run asks for: to list the conversation it started there.
    if item.kind == "triggered" {
        return adopt_triggered(app, host, &item.payload).then_some(None);
    }
    if origin.is_trigger_thread() {
        return Some(None);
    }
    let field = |name: &str| item.payload.get(name).and_then(Value::as_str);
    match item.kind.as_str() {
        "access" | "task" | "worker" | "image" | "command" | "commands" | "stop" => {
            Some(host_projects::perform(
                &AppDesktop(app.clone()),
                &app.state::<Arc<HostGrants>>(),
                &origin,
                &item.kind,
                &item.payload,
            ))
        }
        "message" => {
            let (Some(to), Some(text)) = (field("to"), field("text")) else {
                return Some(None);
            };
            let to = to.strip_suffix(DESKTOP).unwrap_or(to);
            let sent = app.state::<Arc<PrivateMessages>>().send(
                &AppPrivate(app.clone()),
                &origin,
                to,
                text,
            );
            Some(
                sent.err()
                    .map(|error| format!("{PRIVATE_NOTE}: sua mensagem não foi entregue. {error}")),
            )
        }
        "report" => {
            let text: String = field("text")?.chars().take(MAX_REPORT).collect();
            let SessionKey::Channel { bot, id } = &origin else {
                return Some(None);
            };
            let reported =
                desk_channel(app, bot, id).map(|id| channel_turns::report(app, bot, id, &text));
            if !matches!(reported, Some(Ok(true))) {
                deliver(app, bot, MAIN_THREAD, &text);
            }
            Some(None)
        }
        // A newer desktop may know it.
        _ => None,
    }
}

/// The conversation a host's triggered run started to change code: listed and followed here as
/// any other of that project, under the rules its id carries on the host. False leaves it to be
/// tried again.
fn adopt_triggered(app: &AppHandle, host: &str, payload: &Value) -> bool {
    let field = |name: &str| payload.get(name).and_then(Value::as_str);
    let (Some(session), Some(path)) = (field("session"), field("worktree")) else {
        return true;
    };
    // Only a restricted id: anything else could name a conversation of this computer.
    if !triggered_id(session) {
        log::warn!("a host named a triggered conversation that is not one");
        return true;
    }
    let adopted = app
        .state::<Arc<RemoteState>>()
        .register_worktree(host, path.to_owned())
        .and_then(|worktree| chat_commands::follow_triggered(app, session, &worktree));
    if let Err(error) = &adopted {
        log::info!("could not list a host's triggered conversation: {error}");
    }
    adopted.is_ok()
}

fn triggered_id(session: &str) -> bool {
    session
        .strip_prefix(restricted::PREFIX)
        .is_some_and(|id| Uuid::parse_str(id).is_ok())
}

/// Hosts are read again from time to time: nothing tells of what a quiet conversation left.
pub fn watch(app: AppHandle) {
    std::thread::spawn(move || {
        let mut waited = Duration::ZERO;
        loop {
            std::thread::sleep(RETRY_HELD);
            waited += RETRY_HELD;
            let mut hosts = app.state::<Arc<HostBridge>>().waiting_hosts();
            if waited >= REREAD {
                waited = Duration::ZERO;
                // Also says again who has accounts here, which may have changed.
                hosts.extend(host_bots::connected_with_bots(&app));
            }
            hosts.sort();
            hosts.dedup();
            sync(&app, &hosts);
        }
    });
}

/// Tells each host who it may write to, then does what waits on it.
pub fn sync(app: &AppHandle, hosts: &[String]) {
    for host in hosts {
        let request = BridgeRequest::Peers {
            peers: peers(app, host),
            projects: host_projects_app::projects(app),
            accounts: accounts(app, host),
        };
        match call::<Value>(app, host, request) {
            Ok(_) => drain(app, host),
            Err(error) => log::info!("could not reach a host's bots: {error}"),
        }
    }
}

/// The bots a channel of this computer can name: its own and those of the hosts.
pub struct AppMembers(pub AppHandle);

impl Members for AppMembers {
    fn detail(&self, id: &str) -> Option<BotDetail> {
        let Some((bot, host)) = host_bots::split(id) else {
            return bot_folder::detail(&self.0.state::<Arc<BotsRoot>>().0, id).ok();
        };
        let known = host_bots::summaries(&self.0)
            .into_iter()
            .find(|known| known.id == id)?;
        // With its host out of reach it is still a member, and its turn says why it failed.
        host_bots::detail(&self.0, host, bot).ok().or_else(|| {
            Some(BotDetail {
                id: known.id,
                name: known.name,
                title: None,
                color: known.color,
                face: known.face,
                provider: known.provider,
                model: known.model,
                instructions: String::new(),
                folder: String::new(),
                team: known.team,
            })
        })
    }

    fn has(&self, id: &str) -> bool {
        match host_bots::split(id) {
            Some(_) => host_bots::summaries(&self.0)
                .iter()
                .any(|known| known.id == id),
            None => bot_folder::BotFolder::existing(&self.0.state::<Arc<BotsRoot>>().0, id).is_ok(),
        }
    }
}

/// Runs the turns of the members that live on a host.
pub struct AppRemoteMembers(pub AppHandle);

impl RemoteMembers for AppRemoteMembers {
    fn send(
        &self,
        channel: &str,
        bot: &str,
        briefing: &Briefing,
        mode: Option<ChatMode>,
    ) -> Result<(), String> {
        let (name, host) = host_bots::split(bot).ok_or("Unknown bot")?;
        let request = BotRequest::Bridge {
            request: BridgeRequest::Turn {
                bot: name.to_owned(),
                channel: channel.to_owned(),
                whole: briefing.whole.clone(),
                fresh: briefing.fresh.clone(),
                plan: mode == Some(ChatMode::Plan),
            },
        };
        let app = &self.0;
        if !must_wait(app, host) {
            return send_turn(app, host, name, channel, request);
        }
        // The channel waits for this member until its machine answers, or the person gives up.
        let shown = channel_turns::conversation_of(channel);
        let label = host_bots::summaries(app)
            .into_iter()
            .find(|known| known.id == bot)
            .map_or_else(|| bot.to_owned(), |known| known.name);
        app.state::<Arc<HostBridge>>()
            .keep(host, &shown, &label, request)?;
        announce(app, &shown);
        Ok(())
    }

    fn cancel(&self, key: &SessionKey) {
        let Some((host, session)) = member_route(&key.to_string()) else {
            return;
        };
        // One that still waits for its machine is only given up.
        let bridge = self.0.state::<Arc<HostBridge>>();
        let held = bridge.drop_requests(|_, _, request| {
            turn_member(&host, request).is_some_and(|member| &member == key)
        });
        if !held.is_empty() {
            for (_, shown, _) in &held {
                announce(&self.0, shown);
            }
            end_turns(&self.0, vec![key.clone()]);
            return;
        }
        let app = self.0.clone();
        let key = key.clone();
        std::thread::spawn(move || {
            let request = BotRequest::Cancel {
                session: session.clone(),
            };
            if let Err(error) = host_bots::act(&app, &host, &session, request) {
                log::info!("could not stop a host's bot: {error}");
                // The channel is not left waiting for a machine out of reach.
                channel_turns::relay(
                    &app,
                    &key,
                    ChatEvent::TurnEnded {
                        stop_reason: "cancelled".to_owned(),
                    },
                );
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::OnceLock;

    use lynx_core::bots::channel::NewChannel;
    use lynx_core::bots::channel_chat::{ChannelRouter, ClaudeAnswer};
    use lynx_core::bots::channel_turns::{ChannelDesk, ChannelRuns, conversation_of};
    use lynx_core::chat::chat_dispatch::{ChatDispatch, ChatHost, PromptText};
    use lynx_core::chat::chat_history::ChatHistory;
    use lynx_core::chat::chat_queue::{ChatQueue, Outgoing, QueuedMessage};
    use lynx_core::chat::chat_sessions::{ChatAgent, ChatChoice, ChatSessions};
    use lynx_core::chat::worker_runs::{WorkerRuns, WorkerStarted};
    use lynx_core::storage::Database;

    use super::super::host_workers;
    use super::*;

    /// A host, as the bridge reaches it: what waits on it and what it was told.
    #[test]
    fn what_a_host_asks_is_done_once_and_what_it_must_hear_arrives_in_order() {
        let dir = tempfile::tempdir().expect("temp dir");
        let bridge = HostBridge::new(dir.path().join("host-bridge.json"));
        bridge.edit(|state| {
            state.outbox.push(Post {
                host: "h".to_owned(),
                request: BridgeRequest::Deliver {
                    id: "d1".to_owned(),
                    session: "bot:ada:main".to_owned(),
                    note: "report".to_owned(),
                },
            });
        });
        let item = serde_json::json!([
            { "id": "i1", "session": "bot:ada:main", "kind": "task", "payload": {} }
        ]);
        let mut said = Vec::new();
        let mut done = 0;
        // The answer gets lost the first time: the host still has the item.
        for reachable in [false, true] {
            let answered = take(
                &bridge,
                "h",
                &mut |request| match request {
                    BridgeRequest::Take => Ok(item.clone()),
                    BridgeRequest::Done { note, .. } if reachable => {
                        said.push(note.expect("note"));
                        Ok(Value::Null)
                    }
                    BridgeRequest::Deliver { note, .. } if reachable => {
                        said.push(note);
                        Ok(Value::Null)
                    }
                    _ => Err("out of reach".to_owned()),
                },
                |_| {
                    done += 1;
                    Some(Some("started".to_owned()))
                },
            );
            assert_eq!(answered, reachable);
        }
        assert_eq!(done, 1);
        assert_eq!(said, ["started", "report"]);
        assert!(bridge.next_post("h").is_none());
    }

    struct Quiet;

    impl ChatHost for Quiet {
        fn event(&self, _: &str, _: &ChatEvent) {}
        fn queue(&self, _: &str, _: Vec<QueuedMessage>, _: Option<PromptText>) {}
        fn divert(&self, _: &str, event: ChatEvent) -> Option<ChatEvent> {
            Some(event)
        }
        fn take(&self, _: &str, message: Outgoing) -> Option<Outgoing> {
            Some(message)
        }
        fn worker_started(&self, _: WorkerStarted) {}
        fn report(&self, _: &str, _: bool, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn worker_ended(&self, _: &str) -> Result<(), String> {
            Ok(())
        }
    }

    struct NoRouter;

    impl ChannelRouter for NoRouter {
        fn ask_in(&self, _: &std::path::Path, _: &str, _: &str) -> ClaudeAnswer {
            unreachable!("one member, no router")
        }
    }

    struct Roster;

    impl Members for Roster {
        fn detail(&self, id: &str) -> Option<BotDetail> {
            self.has(id).then(|| BotDetail {
                id: id.to_owned(),
                name: "Ada".to_owned(),
                title: None,
                color: String::new(),
                face: None,
                provider: "claude".to_owned(),
                model: None,
                instructions: String::new(),
                folder: String::new(),
                team: None,
            })
        }
        fn has(&self, id: &str) -> bool {
            id == "ada@h"
        }
    }

    /// Answers a member's turn the way what the host logs comes back, with a worker on the way.
    struct Host {
        desk: Arc<OnceLock<ChannelDesk>>,
    }

    impl RemoteMembers for Host {
        fn send(
            &self,
            channel: &str,
            bot: &str,
            _: &Briefing,
            _: Option<ChatMode>,
        ) -> Result<(), String> {
            let desk = self.desk.get().ok_or("no desk")?.clone();
            let session = SessionKey::of(bot, &format!("ch-{channel}"));
            std::thread::spawn(move || {
                // Let the turn be waited for before it answers.
                std::thread::sleep(Duration::from_millis(50));
                let started = WorkerStarted {
                    parent: session.to_string(),
                    session: "worker-1@h".to_owned(),
                    member: "m1".to_owned(),
                    role: "worker".to_owned(),
                    agent: "claude".to_owned(),
                    worktree: "/srv/site".to_owned(),
                    model: None,
                    text: "fix it".to_owned(),
                    at: 1.0,
                };
                desk.relay(&session, ChatEvent::TurnStarted);
                let text = "done".to_owned();
                desk.relay(&session, ChatEvent::Message { text });
                host_workers::keep(&desk.dispatch.history, &started).expect("card");
                let stop_reason = "end_turn".to_owned();
                desk.relay(&session, ChatEvent::TurnEnded { stop_reason });
            });
            Ok(())
        }
        fn cancel(&self, _: &SessionKey) {}
    }

    #[test]
    fn a_hosts_member_takes_its_turn_in_a_channel_kept_here_and_its_card_stays() {
        let dir = tempfile::tempdir().expect("temp dir");
        let chat = Arc::new(
            ChannelChat::new(
                dir.path().join("bots"),
                dir.path().join("channels"),
                Arc::new(NoRouter),
            )
            .with_members(Arc::new(Roster)),
        );
        let channel = chat
            .create(NewChannel {
                name: "Team".to_owned(),
                members: vec!["ada@h".to_owned()],
            })
            .expect("channel");
        let database = Database::open(&dir.path().join("app.db")).expect("database");
        let history = Arc::new(ChatHistory::new(database));
        let cell = Arc::new(OnceLock::new());
        let desk = ChannelDesk {
            chat,
            runs: Arc::new(ChannelRuns::default()),
            dispatch: ChatDispatch {
                history: Arc::clone(&history),
                sessions: Arc::new(ChatSessions::new(dir.path().to_path_buf(), |_, _| {})),
                queue: Arc::new(ChatQueue::default()),
                runs: Arc::new(WorkerRuns::default()),
                host: Arc::new(Quiet),
            },
            remote: Some(Arc::new(Host { desk: cell.clone() })),
        };
        assert!(cell.set(desk.clone()).is_ok());
        let conversation = conversation_of(&channel.id);
        let message = Outgoing {
            worktree: dir.path().display().to_string(),
            agent: ChatAgent::Claude,
            choice: ChatChoice::default(),
            text: "hello".to_owned(),
            images: Vec::new(),
            to: None,
            origin: None,
        };
        desk.dispatch
            .enqueue(&conversation, &message)
            .expect("queued");
        desk.run(&channel.id, message, |_, _, _| {});
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while desk.runs.writing(&channel.id) {
            assert!(std::time::Instant::now() < deadline, "the turn never ended");
            std::thread::sleep(Duration::from_millis(20));
        }
        history.flush(&conversation).expect("flush");
        // Read again, as the screen does.
        let page = history.page(&conversation, None).expect("page");
        assert!(page.items.contains("done"), "{}", page.items);
        assert!(page.items.contains("worker-1@h"), "{}", page.items);
        assert_eq!(
            history.workers("bot:ada@h:ch-team").expect("workers").len(),
            1
        );
    }

    #[test]
    fn what_a_host_still_has_to_hear_is_kept_and_read_in_order() {
        let dir = tempfile::tempdir().expect("temp dir");
        let file = dir.path().join("host-bridge.json");
        let bridge = HostBridge::new(file.clone());
        bridge.edit(|state| {
            for (host, channel) in [("i", "a"), ("h", "b"), ("h", "c")] {
                state.outbox.push(Post {
                    host: host.to_owned(),
                    request: BridgeRequest::Leave {
                        bot: "ada".to_owned(),
                        channel: channel.to_owned(),
                    },
                });
            }
        });
        let again = HostBridge::new(file);
        let (at, request) = again.next_post("h").expect("kept");
        assert_eq!(at, 1);
        assert!(matches!(request, BridgeRequest::Leave { channel, .. } if channel == "b"));
        assert!(again.next_post("j").is_none());
    }

    #[test]
    fn a_host_names_only_restricted_conversations() {
        assert!(triggered_id(&format!("triggered-{}", Uuid::new_v4())));
        for session in ["triggered-x", "bot:ada:main", &Uuid::new_v4().to_string()] {
            assert!(!triggered_id(session), "{session}");
        }
    }

    #[test]
    fn a_message_for_a_host_out_of_reach_waits_and_is_sent_once() {
        let dir = tempfile::tempdir().expect("temp dir");
        let file = dir.path().join("host-bridge.json");
        let bridge = HostBridge::new(file.clone());
        for (host, text) in [("h", "one"), ("i", "other"), ("h", "two")] {
            let held = Held {
                host: host.to_owned(),
                what: What::Private {
                    pair: "dm.ada.bento+h".to_owned(),
                    to: format!("bento@{host}"),
                    origin: "bot:ada:main".to_owned(),
                    text: text.to_owned(),
                },
            };
            bridge.hold(held).expect("room");
        }
        // The app closed meanwhile.
        let again = HostBridge::new(file);
        let mut sent = Vec::new();
        let mut refused = Vec::new();
        let text = |held: &Held| match &held.what {
            What::Private { text, .. } => text.clone(),
            What::Request { .. } => panic!("only private messages here"),
        };
        again.release(
            "h",
            |held| {
                sent.push(text(held));
                (text(held) == "one")
                    .then_some(())
                    .ok_or_else(|| "gone".to_owned())
            },
            || true,
            |held, error| refused.push((text(held), error)),
        );
        assert_eq!(sent, ["one", "two"]);
        assert_eq!(refused, [("two".to_owned(), "gone".to_owned())]);
        again.release("h", |_| panic!("sent again"), || true, |_, _| {});
        assert_eq!(again.state().held.len(), 1);
    }

    #[test]
    fn what_the_person_wrote_waits_for_its_host_and_shows_in_its_conversation() {
        let dir = tempfile::tempdir().expect("temp dir");
        let file = dir.path().join("host-bridge.json");
        let bridge = HostBridge::new(file.clone());
        for text in ["one", "two"] {
            let request = BotRequest::Send {
                session: "bot:ada:main".to_owned(),
                text: text.to_owned(),
                images: Vec::new(),
                plan: false,
                capture: false,
                setup: HostSetup::default(),
            };
            bridge
                .keep("h", "bot:ada@h:main", text, request)
                .expect("room");
        }
        // The app closed meanwhile.
        let again = HostBridge::new(file);
        let waiting = again.waiting("bot:ada@h:main");
        let texts: Vec<_> = waiting
            .iter()
            .map(|message| message.text.as_str())
            .collect();
        assert_eq!(texts, ["one", "two"]);
        assert!(waiting.iter().all(|message| message.held));
        assert_ne!(waiting[0].id, waiting[1].id);
        // The host stops answering as it is sent: both keep waiting, in order.
        again.release(
            "h",
            |_| Err("lost".to_owned()),
            || false,
            |_, _| panic!("given up"),
        );
        assert_eq!(again.waiting("bot:ada@h:main"), waiting);
        let first = waiting[0].id;
        again.drop_requests(|id, _, _| id == first);
        assert_eq!(again.waiting("bot:ada@h:main"), waiting[1..]);
    }

    #[test]
    fn a_host_speaks_only_for_its_own_bots() {
        let known = |bot: &str| bot == "ada@h";
        let key = asker("bot:ada:main", "h", known).expect("its bot");
        assert_eq!(key.to_string(), "bot:ada@h:main");
        for session in ["bot:bento:main", "bot:ada@h:main", "bot:ada@i:main", "ada"] {
            assert!(asker(session, "h", known).is_none(), "{session}");
        }
        // The same session said by another host is another bot.
        assert!(asker("bot:ada:main", "i", known).is_none());
    }

    #[test]
    fn a_bot_is_named_the_same_on_both_sides() {
        for bot in ["ada", "bento@h", "leo@i"] {
            assert_eq!(shown_bot("h", &host_name("h", bot)), bot);
        }
        assert_eq!(
            member_route("bot:ada@h:ch-team"),
            Some(("h".to_owned(), "bot:ada:ch-desk.team".to_owned()))
        );
        assert!(member_route("bot:ada:ch-team").is_none());
    }
}

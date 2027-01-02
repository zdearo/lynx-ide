//! Bots that live on an SSH host. The app keeps which ones it knows, passes on what the person
//! does, and follows the host's event log for the conversations it has read. On screen a host's bot
//! is `<bot>@<host>`, so its conversation is `bot:<bot>@<host>:<thread>`.

use super::bot_catalog::BotCatalog;
use lynx_core::bots::bot_connections::ConnectionKind;
use lynx_core::bots::bot_github_review::PreparedGitHubReview;
use lynx_core::bots::bot_home::{self, BotHomeFailure, BotHomeFailureKind};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use lynx_core::bots::bot_connections::{ConnectionAction, ConnectionUpdate};
use lynx_core::bots::bot_memory::MemoryView;
use lynx_core::bots::bot_move::MoveRequest;
use lynx_core::bots::bot_triggers::{BotTriggerView, HeldTrigger, TriggerRequest};
use lynx_core::chat::{ChatEvent, worker_runs};
use lynx_core::private_file;
use lynx_server::bot_rpc::{
    BotChange, BotRequest, Cursor, HostBot, HostEvents, HostHistory, HostPreview, HostPrivate,
    HostThread, HostUpdate, ManageRequest,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, Manager};
use tauri_specta::Event;
use uuid::Uuid;

use super::bot_folder::{BotDetail, BotSummary, NewBot};
use super::bot_thread::{self, BotMessagePreview, ThreadSummary};
use super::bots_events::{BotPrivateChanged, RemoteChatReset};
use super::channel_turns;
use super::conversation_key::SessionKey;
use super::host_bridge;
use super::host_channels;
use super::host_projects::HostGrants;
use super::host_projects_app;
use super::host_workers;
use crate::chat::chat_commands::{ChatQueueEvent, ChatSessionEvent};
use crate::chat::chat_history::ChatHistory;
use crate::error::{AppError, IpcError};
use crate::persistence::{ChatActivity, ChatPage};
use crate::process::blocking_task::run_blocking;
use crate::remote::RemoteState;
use crate::unix_secs::UnixSecs;

/// The conversation every bot starts with.
const THREAD: &str = "main";
const WAIT_MS: u32 = 15_000;
const RETRY: Duration = Duration::from_secs(3);

/// The bot and the host of a `<bot>@<host>` id; none for a bot of this machine.
pub fn split(bot: &str) -> Option<(&str, &str)> {
    bot.split_once('@')
}

/// The host and its own name for a conversation of the screen; none for one of this machine.
/// A host's worker is `worker-<id>@<host>` on screen.
pub fn route(session: &str) -> Option<(String, String)> {
    if session.starts_with(worker_runs::PREFIX) {
        let (worker, host) = split(session)?;
        return Some((host.to_owned(), worker.to_owned()));
    }
    if let Some(channel) = session.strip_prefix("channel:") {
        let (id, host) = host_channels::split(channel)?;
        return Some((host.to_owned(), format!("channel:{id}")));
    }
    let (id, thread) = session.strip_prefix("bot:")?.split_once(':')?;
    let (bot, host) = split(id)?;
    Some((host.to_owned(), format!("bot:{bot}:{thread}")))
}

pub(super) fn shown(host: &str, session: &str) -> String {
    // A channel this computer keeps, with a member on that host.
    if let Some(id) = session.strip_prefix("channel:desk.") {
        return format!("channel:{id}");
    }
    if let Some((_, id)) = session.split_once(":ch-desk.") {
        return format!("channel:{id}");
    }
    if session.starts_with(worker_runs::PREFIX) || session.starts_with("channel:") {
        return format!("{session}@{host}");
    }
    match session
        .strip_prefix("bot:")
        .and_then(|rest| rest.split_once(':'))
    {
        Some((bot, thread)) => format!("bot:{bot}@{host}:{thread}"),
        None => session.to_owned(),
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Known {
    host: String,
    bot: BotSummary,
    /// What the host said last, for the list before any conversation is open.
    #[serde(default)]
    latest: Option<HostPreview>,
    /// Its conversations that waited for the person when last asked.
    #[serde(default)]
    waiting: Vec<String>,
}

struct Follow {
    epoch: Uuid,
    /// Per conversation of the host, the last event the screen has.
    after: HashMap<String, u64>,
}

/// A review a host's bot proposed, kept where the account is: by card id, with whose it is.
type Reviews = HashMap<String, (String, PreparedGitHubReview)>;

pub struct HostBots {
    file: PathBuf,
    /// Held while the reviews file is changed.
    reviews: Mutex<()>,
    known: Mutex<Vec<Known>>,
    /// Of the hosts being followed, each with its thread.
    follows: Mutex<HashMap<String, Follow>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl HostBots {
    pub fn new(file: PathBuf) -> Self {
        let known = std::fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            file,
            reviews: Mutex::default(),
            known: Mutex::new(known),
            follows: Mutex::default(),
        }
    }

    fn reviews_file(&self) -> PathBuf {
        self.file.with_file_name("host-reviews.json")
    }

    fn reviews(&self) -> Reviews {
        std::fs::read(self.reviews_file())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    fn edit_reviews<T>(&self, edit: impl FnOnce(&mut Reviews) -> T) -> Result<T, String> {
        let _guard = lock(&self.reviews);
        let mut reviews = self.reviews();
        let done = edit(&mut reviews);
        let bytes = serde_json::to_vec(&reviews).map_err(|error| error.to_string())?;
        private_file::write(&self.reviews_file(), &bytes).map_err(|error| error.to_string())?;
        Ok(done)
    }

    /// Keeps the review `bot` (`<bot>@<host>`) proposed, and returns its card's id.
    pub fn keep_review(&self, bot: &str, review: &PreparedGitHubReview) -> Result<String, String> {
        let id = Uuid::new_v4().simple().to_string();
        self.edit_reviews(|reviews| {
            reviews.insert(id.clone(), (bot.to_owned(), review.clone()));
        })?;
        Ok(id)
    }

    pub fn review(&self, bot: &str, ask: &str) -> Option<PreparedGitHubReview> {
        let (owner, review) = self.reviews().remove(ask)?;
        (owner == bot).then_some(review)
    }

    /// Consumed before posting, so one card never posts twice.
    pub fn take_review(
        &self,
        bot: &str,
        ask: &str,
    ) -> Result<Option<PreparedGitHubReview>, String> {
        self.edit_reviews(|reviews| {
            let mine = reviews.get(ask).is_some_and(|(owner, _)| owner == bot);
            mine.then(|| reviews.remove(ask))
                .flatten()
                .map(|(_, review)| review)
        })
    }

    fn save(&self, known: &[Known]) -> Result<(), AppError> {
        let bytes = serde_json::to_vec_pretty(known)
            .map_err(|error| AppError::TaskFailed(error.to_string()))?;
        private_file::write(&self.file, &bytes)
            .map_err(|error| AppError::TaskFailed(error.to_string()))
    }
}

pub(crate) fn call<T: serde::de::DeserializeOwned>(
    app: &AppHandle,
    host: &str,
    request: BotRequest,
) -> Result<T, AppError> {
    app.state::<Arc<RemoteState>>()
        .bot_call(host, request)
        .map_err(AppError::TaskFailed)
}

/// A command of the Files view, answered with the host's own typed refusal.
pub fn home<T: serde::de::DeserializeOwned>(
    app: &AppHandle,
    host: &str,
    bot: &str,
    request: ManageRequest,
) -> Result<T, BotHomeFailure> {
    let request = BotRequest::Manage {
        id: bot.to_owned(),
        request,
    };
    call::<Result<T, BotHomeFailure>>(app, host, request)
        .map_err(|_| bot_home::error(BotHomeFailureKind::Other))?
}

/// Asks the host who `<bot>@<host>` is, so this computer's accounts can be granted to it.
pub fn identify(
    app: &AppHandle,
    catalog: &BotCatalog,
    id: &str,
    create: bool,
) -> Result<(), AppError> {
    let (bot, host) =
        split(id).ok_or_else(|| AppError::TaskFailed("Not a bot of a host.".to_owned()))?;
    let request = BotRequest::Manage {
        id: bot.to_owned(),
        request: ManageRequest::Identity { create },
    };
    catalog.remember_host_bot(id, call(app, host, request)?);
    Ok(())
}

/// A host's bot's webhooks. Its host holds no accounts: a repository granted on this computer
/// goes there by name, and no webhook is shared between its bots.
pub fn host_connections(
    app: &AppHandle,
    catalog: &BotCatalog,
    (bot, host): (&str, &str),
    id: &str,
    mut request: ConnectionAction,
) -> Result<ConnectionUpdate, AppError> {
    match &mut request {
        ConnectionAction::ReusableGitHubEvents { .. } => {
            return Ok(ConnectionUpdate {
                connections: Vec::new(),
                signing_secret: None,
            });
        }
        ConnectionAction::Create {
            kind: ConnectionKind::GithubEvents,
            repo,
            repository_id,
            ..
        } if repo.is_empty() => {
            identify(app, catalog, id, false)?;
            *repo = catalog
                .repository_name(id, repository_id)
                .map_err(AppError::TaskFailed)?;
        }
        _ => {}
    }
    connections(app, host, bot, request)
}

/// Answers a command about `<bot>@<host>` on its host; None for a bot of this computer.
pub async fn managed<T>(
    app: &AppHandle,
    id: &str,
    request: impl FnOnce() -> ManageRequest,
) -> Option<Result<T, IpcError>>
where
    T: serde::de::DeserializeOwned + Send + 'static,
{
    let (bot, host) = split(id)?;
    let (app, host) = (app.clone(), host.to_owned());
    let request = BotRequest::Manage {
        id: bot.to_owned(),
        request: request(),
    };
    Some(run_blocking(move || call(&app, &host, request)).await)
}

/// As the list shows it: its machine where a bot of this one shows its team.
fn listed(host: &str, label: String, bot: BotSummary) -> BotSummary {
    BotSummary {
        id: format!("{}@{host}", bot.id),
        team: Some(label),
        ..bot
    }
}

/// The bots of the hosts still registered, without asking them.
pub fn summaries(app: &AppHandle) -> Vec<BotSummary> {
    let remote = app.state::<Arc<RemoteState>>();
    let known = lock(&app.state::<Arc<HostBots>>().known).clone();
    known
        .into_iter()
        .filter_map(|known| {
            let label = remote.host_label(&known.host)?;
            Some(listed(&known.host, label, known.bot))
        })
        .collect()
}

pub fn create(app: &AppHandle, host: &str, bot: NewBot) -> Result<BotSummary, AppError> {
    let label = app
        .state::<Arc<RemoteState>>()
        .host_label(host)
        .ok_or(AppError::ChangeRefused("That SSH host is not registered"))?;
    let made: BotSummary = call(app, host, BotRequest::Create { bot })?;
    let store = app.state::<Arc<HostBots>>();
    let mut known = lock(&store.known);
    known.push(Known {
        host: host.to_owned(),
        bot: made.clone(),
        latest: None,
        waiting: Vec::new(),
    });
    store.save(&known)?;
    Ok(listed(host, label, made))
}

pub fn delete(app: &AppHandle, host: &str, bot: &str) -> Result<(), AppError> {
    let _: Value = call(app, host, BotRequest::Delete { id: bot.to_owned() })?;
    let store = app.state::<Arc<HostBots>>();
    if let Some(follow) = lock(&store.follows).get_mut(host) {
        let prefix = format!("bot:{bot}:");
        follow
            .after
            .retain(|session, _| !session.starts_with(&prefix));
    }
    let mut known = lock(&store.known);
    known.retain(|known| known.host != host || known.bot.id != bot);
    store.save(&known)?;
    drop(known);
    host_projects_app::forget(app, &format!("{bot}@{host}"));
    Ok(())
}

/// The sidebar line of each host's bot, as of the last time its host was asked.
pub fn previews(app: &AppHandle) -> Vec<BotMessagePreview> {
    let known = lock(&app.state::<Arc<HostBots>>().known).clone();
    // What they asked of this computer.
    let asked = app.state::<Arc<HostGrants>>().waiting();
    known
        .into_iter()
        .filter_map(|known| {
            let id = format!("{}@{}", known.bot.id, known.host);
            let here: Vec<&String> = asked
                .iter()
                .filter(|(bot, _)| *bot == id)
                .map(|(_, session)| session)
                .collect();
            // A bot that asked has spoken, so there is always a line to hang the request on.
            let latest = known.latest?;
            let chat = ChatActivity {
                id: shown(&known.host, &latest.session),
                title: String::new(),
                at: latest.at,
                last: Some((latest.kind, latest.text)),
            };
            let mut preview = bot_thread::latest_preview(None, &id, &[chat])?;
            preview.pending = known
                .waiting
                .iter()
                .chain(here)
                .map(|session| shown(&known.host, session))
                .collect();
            Some(preview)
        })
        .collect()
}

pub fn detail(app: &AppHandle, host: &str, bot: &str) -> Result<BotDetail, AppError> {
    let mut detail: BotDetail = call(app, host, BotRequest::Detail { id: bot.to_owned() })?;
    detail.id = format!("{bot}@{host}");
    Ok(detail)
}

pub fn edit(
    app: &AppHandle,
    host: &str,
    bot: &str,
    change: BotChange,
) -> Result<BotDetail, AppError> {
    let request = BotRequest::Edit {
        id: bot.to_owned(),
        change,
    };
    let mut detail: BotDetail = call(app, host, request)?;
    let store = app.state::<Arc<HostBots>>();
    let mut known = lock(&store.known);
    if let Some(known) = known
        .iter_mut()
        .find(|known| known.host == host && known.bot.id == bot)
    {
        known.bot.name.clone_from(&detail.name);
        known.bot.color.clone_from(&detail.color);
        known.bot.face.clone_from(&detail.face);
        known.bot.model.clone_from(&detail.model);
    }
    store.save(&known)?;
    detail.id = format!("{bot}@{host}");
    Ok(detail)
}

pub fn memory(app: &AppHandle, host: &str, bot: &str) -> Result<MemoryView, AppError> {
    call(app, host, BotRequest::Memory { id: bot.to_owned() })
}

pub fn save_memory(
    app: &AppHandle,
    host: &str,
    bot: &str,
    text: String,
) -> Result<MemoryView, AppError> {
    let request = BotRequest::SaveMemory {
        id: bot.to_owned(),
        text,
    };
    call(app, host, request)
}

fn thread_of(thread: HostThread) -> ThreadSummary {
    let at = UnixSecs::from_system_time(
        std::time::UNIX_EPOCH + Duration::from_millis(thread.at.max(0).unsigned_abs()),
    );
    ThreadSummary {
        main: thread.id == THREAD,
        id: thread.id,
        title: thread.title,
        created_at: at,
        updated_at: at,
    }
}

/// The bot's conversations. With its host out of reach, the main one, so it can still be opened.
pub fn threads(app: &AppHandle, host: &str, bot: &str) -> Vec<ThreadSummary> {
    let request = BotRequest::Threads { id: bot.to_owned() };
    let threads: Vec<HostThread> = call(app, host, request).unwrap_or_else(|error| {
        log::info!("could not read a host's conversations: {error}");
        vec![HostThread {
            id: THREAD.to_owned(),
            title: String::new(),
            at: 0,
        }]
    });
    threads.into_iter().map(thread_of).collect()
}

pub fn create_thread(app: &AppHandle, host: &str, bot: &str) -> Result<ThreadSummary, AppError> {
    let request = BotRequest::CreateThread { id: bot.to_owned() };
    call(app, host, request).map(thread_of)
}

pub fn rename_thread(
    app: &AppHandle,
    host: &str,
    bot: &str,
    thread: &str,
    title: String,
) -> Result<ThreadSummary, AppError> {
    let request = BotRequest::RenameThread {
        session: format!("bot:{bot}:{thread}"),
        title,
    };
    call(app, host, request).map(thread_of)
}

pub fn delete_thread(app: &AppHandle, host: &str, bot: &str, thread: &str) -> Result<(), AppError> {
    let session = format!("bot:{bot}:{thread}");
    let request = BotRequest::DeleteThread {
        session: session.clone(),
    };
    let _: Value = call(app, host, request)?;
    unfollow(app, host, &session);
    Ok(())
}

/// Stops reading a conversation that is gone.
pub fn unfollow(app: &AppHandle, host: &str, session: &str) {
    if let Some(follow) = lock(&app.state::<Arc<HostBots>>().follows).get_mut(host) {
        follow.after.remove(session);
    }
}

/// Reads again which bots each known or connected host has, so one made on another computer shows
/// up, and says which conversations wait for the person.
/// A host that cannot be reached keeps what was known.
pub fn sync(app: &AppHandle) -> Result<Vec<String>, AppError> {
    let store = app.state::<Arc<HostBots>>();
    let mut hosts: Vec<String> = lock(&store.known)
        .iter()
        .map(|known| known.host.clone())
        .collect();
    hosts.extend(app.state::<Arc<RemoteState>>().connected_hosts());
    hosts.sort();
    hosts.dedup();
    let mut waiting = Vec::new();
    for host in hosts {
        match refresh(app, &host) {
            Ok(open) => waiting.extend(open),
            Err(error) => log::info!("could not read a host's bots: {error}"),
        }
        match host_channels::refresh(app, &host) {
            Ok(open) => waiting.extend(open),
            Err(error) => log::info!("could not read a host's channels: {error}"),
        }
    }
    let with_bots: Vec<String> = {
        let known = lock(&store.known);
        let mut hosts: Vec<String> = known.iter().map(|known| known.host.clone()).collect();
        hosts.sort();
        hosts.dedup();
        hosts
    };
    host_bridge::sync(app, &with_bots);
    private_changed(app);
    Ok(waiting)
}

/// Reads which bots `host` has and returns its conversations waiting for the person.
pub fn refresh(app: &AppHandle, host: &str) -> Result<Vec<String>, AppError> {
    let bots: Vec<HostBot> = call(app, host, BotRequest::List)?;
    let store = app.state::<Arc<HostBots>>();
    let mut known = lock(&store.known);
    known.retain(|known| known.host != host);
    let mut waiting = Vec::new();
    let mut workers = Vec::new();
    for HostBot {
        bot,
        waiting: open,
        asking_workers,
        latest,
    } in bots
    {
        // After their conversations, which is what makes the screen know them.
        waiting.extend(open.iter().map(|session| shown(host, session)));
        workers.extend(asking_workers.iter().map(|session| shown(host, session)));
        known.push(Known {
            host: host.to_owned(),
            bot,
            latest,
            waiting: open,
        });
    }
    store.save(&known)?;
    let has_bots = known.iter().any(|known| known.host == host);
    drop(known);
    if has_bots {
        match private_state(app, host) {
            Ok(state) => waiting.extend(state.waiting.iter().map(|pair| pair_shown(host, pair))),
            Err(error) => log::info!("could not read a host's private conversations: {error}"),
        }
    }
    waiting.extend(workers);
    Ok(waiting)
}

fn private_state(app: &AppHandle, host: &str) -> Result<HostPrivate, AppError> {
    call(app, host, BotRequest::Private)
}

fn pair_shown(host: &str, pair: &str) -> String {
    shown(host, &format!("channel:{pair}"))
}

/// The pairs of host bots stopped at their limit, as the screen names them; only of the hosts
/// already connected, so no connection is opened for this.
pub fn private_stopped(app: &AppHandle) -> Vec<String> {
    connected_with_bots(app)
        .into_iter()
        .flat_map(|host| match private_state(app, &host) {
            Ok(state) => state
                .stopped
                .iter()
                .map(|pair| format!("{pair}@{host}"))
                .collect(),
            Err(error) => {
                log::info!("could not read a host's private conversations: {error}");
                Vec::new()
            }
        })
        .collect()
}

/// Says the private conversations that wait for the person may have changed.
pub fn private_changed(app: &AppHandle) {
    if let Err(error) = (BotPrivateChanged {}).emit(app) {
        log::error!("could not tell about a private conversation: {error}");
    }
}

pub fn connected_with_bots(app: &AppHandle) -> Vec<String> {
    let store = app.state::<Arc<HostBots>>();
    let with_bots: Vec<String> = lock(&store.known)
        .iter()
        .map(|known| known.host.clone())
        .collect();
    let mut hosts = app.state::<Arc<RemoteState>>().connected_hosts();
    hosts.retain(|host| with_bots.contains(host));
    hosts
}

/// The triggers of a host's bot; its daemon keeps and runs them.
pub fn triggers(
    app: &AppHandle,
    host: &str,
    bot: &str,
    request: TriggerRequest,
) -> Result<BotTriggerView, AppError> {
    let request = BotRequest::Triggers {
        id: bot.to_owned(),
        request,
    };
    call(app, host, request)
}

pub fn connections(
    app: &AppHandle,
    host: &str,
    bot: &str,
    request: ConnectionAction,
) -> Result<ConnectionUpdate, AppError> {
    let request = BotRequest::Connections {
        id: bot.to_owned(),
        request,
    };
    call(app, host, request)
}

/// What waits for the person on the hosts already connected; no connection is opened for this.
pub fn held_triggers(app: &AppHandle) -> Vec<HeldTrigger> {
    let mut held = Vec::new();
    for host in connected_with_bots(app) {
        match call::<Vec<HeldTrigger>>(app, &host, BotRequest::HeldTriggers) {
            Ok(found) => held.extend(found.into_iter().map(|item| HeldTrigger {
                bot: format!("{}@{host}", item.bot),
                ..item
            })),
            Err(error) => log::info!("could not read a host's triggers: {error}"),
        }
    }
    held
}

/// One step of a move on this host.
pub fn move_step(app: &AppHandle, host: &str, request: MoveRequest) -> Result<Value, String> {
    app.state::<Arc<RemoteState>>()
        .bot_call(host, BotRequest::Move { request })
}

/// Drops a bot that left `host` from what is listed, without asking the host again.
pub fn forget_moved(app: &AppHandle, host: &str, bot: &str) -> Result<(), AppError> {
    let store = app.state::<Arc<HostBots>>();
    if let Some(follow) = lock(&store.follows).get_mut(host) {
        let prefix = format!("bot:{bot}:");
        follow
            .after
            .retain(|session, _| !session.starts_with(&prefix));
    }
    let mut known = lock(&store.known);
    known.retain(|known| known.host != host || known.bot.id != bot);
    store.save(&known)?;
    drop(known);
    host_projects_app::forget(app, &format!("{bot}@{host}"));
    Ok(())
}

/// The page of a conversation. The newest one also brings what is not saved yet, and from then on
/// the app follows it.
pub fn history(
    app: &AppHandle,
    host: &str,
    session: &str,
    before: Option<u32>,
) -> Result<ChatPage, AppError> {
    let request = BotRequest::History {
        session: session.to_owned(),
        before,
    };
    let mut history: HostHistory = match call(app, host, request) {
        Ok(history) => history,
        Err(error) => {
            // Out of reach, what waits for it still shows.
            emit_queue(app, &shown(host, session), Vec::new(), None);
            return Err(error);
        }
    };
    host_workers::show(app, host, &mut history)?;
    history.page.items = host_channels::shown_items(host, history.page.items);
    let name = shown(host, session);
    let bridge = app.state::<Arc<host_bridge::HostBridge>>();
    let local = app.state::<Arc<ChatHistory>>().workers(&name)?;
    let local = local
        .into_iter()
        .map(|worker| {
            let began = bridge.card(&worker);
            (worker, began)
        })
        .collect();
    history.page.items = host_workers::with_local(&history.page.items, local, before.is_none())
        .map_err(|error| AppError::TaskFailed(error.to_string()))?;
    if before.is_none() {
        emit_queue(app, &name, history.queue, None);
        for event in history.pending {
            emit(
                app,
                ChatSessionEvent {
                    session: name.clone(),
                    event,
                },
            );
        }
        // A worker's events come with its conversation's.
        if !session.starts_with(worker_runs::PREFIX) {
            follow(app, host, session, history.cursor);
        }
    }
    Ok(history.page)
}

/// Sends a request that changes a conversation, following it first so no answer is missed.
pub fn act(
    app: &AppHandle,
    host: &str,
    session: &str,
    request: BotRequest,
) -> Result<(), AppError> {
    act_following(app, host, &[session.to_owned()], request)
}

/// `act` for a request whose answer shows in more than one of the host's conversations.
pub fn act_following(
    app: &AppHandle,
    host: &str,
    sessions: &[String],
    request: BotRequest,
) -> Result<(), AppError> {
    let missing: Vec<&String> = {
        let store = app.state::<Arc<HostBots>>();
        let follows = lock(&store.follows);
        let followed = follows.get(host);
        sessions
            .iter()
            .filter(|session| !followed.is_some_and(|follow| follow.after.contains_key(*session)))
            .collect()
    };
    if !missing.is_empty() {
        let now: HostEvents = call(
            app,
            host,
            BotRequest::Events {
                epoch: None,
                after: 0,
                wait_ms: 0,
            },
        )?;
        for session in missing {
            follow(app, host, session, now.cursor);
        }
    }
    let _: Value = call(app, host, request)?;
    Ok(())
}

pub(crate) fn emit(app: &AppHandle, event: ChatSessionEvent) {
    if let Err(error) = event.emit(app) {
        log::error!("could not send a chat event: {error}");
    }
}

/// The host's queue of a conversation, with what still waits here for it.
pub(crate) fn emit_queue(
    app: &AppHandle,
    session: &str,
    mut queue: Vec<lynx_core::chat::chat_queue::QueuedMessage>,
    sent: Option<lynx_core::chat::chat_dispatch::PromptText>,
) {
    queue.extend(app.state::<Arc<host_bridge::HostBridge>>().waiting(session));
    let event = ChatQueueEvent {
        session: session.to_owned(),
        queue,
        sent,
    };
    if let Err(error) = event.emit(app) {
        log::error!("could not send the chat queue: {error}");
    }
}

/// The screen reads these conversations again: what happened to them can no longer be replayed.
fn forget(app: &AppHandle, host: &str, sessions: impl IntoIterator<Item = String>) {
    for session in sessions {
        if let Some((key, channel)) = desk_member(host, &session) {
            let lost = ChatEvent::Failed {
                message: "The connection to this bot's machine was lost.".to_owned(),
            };
            log::info!("lost a member of the channel {channel}");
            channel_turns::relay(app, &key, lost);
            continue;
        }
        let session = shown(host, &session);
        if let Err(error) = (RemoteChatReset { session }).emit(app) {
            log::error!("could not ask for a conversation to be read again: {error}");
        }
    }
}

/// The member of a channel of this computer a host's session is, and that channel's id.
fn desk_member(host: &str, session: &str) -> Option<(SessionKey, String)> {
    let (bot, id) = session.strip_prefix("bot:")?.split_once(":ch-desk.")?;
    let key = SessionKey::Channel {
        bot: format!("{bot}@{host}"),
        id: id.to_owned(),
    };
    Some((key, id.to_owned()))
}

fn follow(app: &AppHandle, host: &str, session: &str, cursor: Cursor) {
    let store = app.state::<Arc<HostBots>>();
    let mut follows = lock(&store.follows);
    let starting = !follows.contains_key(host);
    let follow = follows.entry(host.to_owned()).or_insert_with(|| Follow {
        epoch: cursor.epoch,
        after: HashMap::new(),
    });
    // The daemon started again since the others were read.
    let stale: Vec<String> = if follow.epoch == cursor.epoch {
        Vec::new()
    } else {
        follow.epoch = cursor.epoch;
        follow.after.drain().map(|(session, _)| session).collect()
    };
    follow.after.insert(session.to_owned(), cursor.seq);
    drop(follows);
    forget(
        app,
        host,
        stale.into_iter().filter(|other| other != session),
    );
    if starting {
        let (app, host) = (app.clone(), host.to_owned());
        std::thread::spawn(move || poll(&app, &host));
    }
}

/// Follows one host until none of its conversations is followed. After a dropped connection it asks
/// from the same point, so nothing is lost or said twice.
fn poll(app: &AppHandle, host: &str) {
    let store = Arc::clone(&app.state::<Arc<HostBots>>());
    loop {
        let (epoch, after, asked) = {
            let mut follows = lock(&store.follows);
            let Some(follow) = follows.get(host) else {
                return;
            };
            let Some(after) = follow.after.values().min().copied() else {
                follows.remove(host);
                return;
            };
            let asked: Vec<String> = follow.after.keys().cloned().collect();
            (follow.epoch, after, asked)
        };
        let request = BotRequest::Events {
            epoch: Some(epoch),
            after,
            wait_ms: WAIT_MS,
        };
        let events: HostEvents = match call(app, host, request) {
            Ok(events) => events,
            Err(error) => {
                log::info!("lost a host's bots: {error}");
                if app.state::<Arc<RemoteState>>().host_label(host).is_none() {
                    lock(&store.follows).remove(host);
                    return;
                }
                std::thread::sleep(RETRY);
                continue;
            }
        };
        let mut follows = lock(&store.follows);
        let Some(follow) = follows.get_mut(host) else {
            return;
        };
        if follow.epoch != epoch {
            continue;
        }
        if events.reset {
            let stale: Vec<String> = follow.after.drain().map(|(session, _)| session).collect();
            follows.remove(host);
            drop(follows);
            forget(app, host, stale);
            return;
        }
        let work_changed = host_workers::changes_work(&events.items);
        let mut marked = false;
        let mut bridged = false;
        // Heard after the lock is let go: a channel may send its next turn to this host.
        let mut members = Vec::new();
        for item in events.items {
            if matches!(item.update, HostUpdate::Bridge) {
                bridged = true;
                continue;
            }
            // A worker opened on its own is followed itself, besides its conversation.
            let seen = follow.after.get(&item.session).or_else(|| {
                let parent = item.parent.as_ref()?;
                follow.after.get(parent)
            });
            if seen.is_none_or(|seen| item.seq <= *seen) {
                continue;
            }
            if let Some((key, _)) = desk_member(host, &item.session) {
                // Who speaks and what went in private are for this computer to say.
                if let HostUpdate::Event { event } = item.update
                    && !matches!(event, ChatEvent::Speaker { .. } | ChatEvent::Private { .. })
                {
                    members.push((key, event));
                }
                continue;
            }
            let session = shown(host, &item.session);
            match item.update {
                HostUpdate::Bridge => {}
                HostUpdate::Event { event } => {
                    marked |= matches!(event, ChatEvent::Private { .. });
                    let event = host_channels::shown_event(host, event);
                    emit(app, ChatSessionEvent { session, event });
                }
                HostUpdate::Queue { queue, sent } => emit_queue(app, &session, queue, sent),
                HostUpdate::Worker { started } => host_workers::started(app, host, *started),
            }
        }
        for session in asked {
            if let Some(seen) = follow.after.get_mut(&session) {
                *seen = (*seen).max(events.cursor.seq);
            }
        }
        drop(follows);
        for (key, event) in members {
            channel_turns::relay(app, &key, event);
        }
        if bridged {
            let (app, host) = (app.clone(), host.to_owned());
            std::thread::spawn(move || host_bridge::drain(&app, &host));
        }
        if marked {
            private_changed(app);
        }
        if work_changed {
            host_workers::announce(app);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hosts_conversation_is_named_apart_from_this_machines() {
        let (host, session) = route("bot:ada@h-1:main").expect("routed");
        assert_eq!((host.as_str(), session.as_str()), ("h-1", "bot:ada:main"));
        assert_eq!(shown(&host, &session), "bot:ada@h-1:main");
        assert!(route("bot:ada:main").is_none());
        assert!(route("channel:dev").is_none());
        assert_eq!(shown("h-1", "worker-7"), "worker-7@h-1");
        assert_eq!(
            route("worker-7@h-1"),
            Some(("h-1".to_owned(), "worker-7".to_owned()))
        );
        assert!(route("worker-7").is_none());
        let (host, session) = route("channel:dev@h-1").expect("routed");
        assert_eq!(shown(&host, &session), "channel:dev@h-1");
    }
}

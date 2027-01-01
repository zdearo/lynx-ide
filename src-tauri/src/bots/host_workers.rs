//! The workers of a host's bot, drawn as this computer's are: on screen their conversation is
//! `worker-<id>@<host>` and the one that started them `bot:<bot>@<host>:<thread>`.

use lynx_core::chat::ChatMode;
use lynx_core::chat::worker_runs::{self, WorkerStarted};
use lynx_core::orchestration::bot_work::BotWorkItem;
use lynx_server::bot_rpc::{BotRequest, HostEvent, HostHistory, HostUpdate};
use serde_json::Value;
use std::sync::Arc;
use tauri::{AppHandle, Manager};
use tauri_specta::Event;

use super::bots_events::RemoteChatWorkers;
use super::host_bots::{call, route, shown};
use crate::chat::chat_history::ChatHistory;
use crate::chat::worker_runs::ChatWorkerStarted;
use crate::error::AppError;
use crate::persistence::DatabaseError;
use crate::team::team_events::TeamChanged;
use lynx_core::storage::NewChatMessage;

/// The cards of a page name the workers as the screen does.
fn cards(host: &str, items: &str) -> Result<String, serde_json::Error> {
    let mut items: Vec<Value> = serde_json::from_str(items)?;
    for item in items.iter_mut().filter(|item| item["kind"] == "worker") {
        if let Some(session) = item["session"].as_str() {
            item["session"] = shown(host, session).into();
        }
    }
    serde_json::to_string(&items)
}

/// Renames the workers of a page just read and tells the screen who they are.
pub fn show(app: &AppHandle, host: &str, history: &mut HostHistory) -> Result<(), AppError> {
    history.page.items = cards(host, &history.page.items)
        .map_err(|error| AppError::TaskFailed(error.to_string()))?;
    let mut workers = std::mem::take(&mut history.workers);
    if workers.is_empty() {
        return Ok(());
    }
    for worker in &mut workers {
        worker.id = shown(host, &worker.id);
        worker.parent = worker.parent.as_deref().map(|parent| shown(host, parent));
    }
    if let Err(error) = (RemoteChatWorkers { workers }).emit(app) {
        log::error!("could not show a host's workers: {error}");
    }
    Ok(())
}

pub fn started(app: &AppHandle, host: &str, mut started: WorkerStarted) {
    started.session = shown(host, &started.session);
    let member = started
        .parent
        .strip_prefix("bot:")
        .and_then(|rest| rest.split_once(":ch-desk."));
    if let Some((bot, channel)) = member {
        // A channel kept here: its history keeps the card, as it does a local member's.
        started.parent = format!("bot:{bot}@{host}:ch-{channel}");
        if let Err(error) = keep(&app.state::<Arc<ChatHistory>>(), &started) {
            log::error!("could not keep a worker's card: {error}");
        }
    } else {
        started.parent = shown(host, &started.parent);
    }
    if let Err(error) = ChatWorkerStarted(started).emit(app) {
        log::error!("could not show a worker: {error}");
    }
}

pub(super) fn keep(history: &ChatHistory, started: &WorkerStarted) -> Result<(), DatabaseError> {
    if history.contains(&started.session) {
        return Ok(());
    }
    history.sent(&NewChatMessage {
        chat: &started.session,
        worktree: &started.worktree,
        agent: &started.agent,
        model: started.model.as_deref(),
        effort: None,
        mode: Some(ChatMode::All),
        text: &started.text,
        images: &[],
        at: started.at as i64,
    })?;
    history.worker_started(
        &started.parent,
        &started.session,
        &started.member,
        &started.role,
    )
}

/// The host's history of a conversation has no card for the workers its bot has on this computer.
/// shortcut: they come after the newest page, not where they began.
pub fn with_local(items: &str, workers: Vec<String>) -> Result<String, serde_json::Error> {
    let mut items: Vec<Value> = serde_json::from_str(items)?;
    for session in workers.into_iter().filter(|id| !id.contains('@')) {
        items.push(serde_json::json!({ "kind": "worker", "session": session }));
    }
    serde_json::to_string(&items)
}

/// Whether these events may have changed a bot's Work view. Streaming text does not.
pub fn changes_work(items: &[HostEvent]) -> bool {
    use lynx_core::chat::ChatEvent;
    items.iter().any(|item| match &item.update {
        HostUpdate::Worker { .. } => true,
        HostUpdate::Event {
            event: ChatEvent::Message { .. } | ChatEvent::Thought { .. },
        } => false,
        HostUpdate::Event {
            event: ChatEvent::Background { .. },
        } => true,
        _ => item.session.starts_with(worker_runs::PREFIX),
    })
}

/// The screen reads the Work views again.
pub fn announce(app: &AppHandle) {
    if let Err(error) = (TeamChanged {}).emit(app) {
        log::error!("could not say the team changed: {error}");
    }
}

pub fn stop(app: &AppHandle, host: &str, session: &str, member: String) -> Result<(), AppError> {
    let request = BotRequest::StopWorker {
        session: session.to_owned(),
        member,
    };
    let _: Value = call(app, host, request)?;
    announce(app);
    Ok(())
}

pub fn work(
    app: &AppHandle,
    host: &str,
    bot: &str,
    origin: Option<&str>,
) -> Result<Vec<BotWorkItem>, AppError> {
    let origin = origin
        .map(|origin| match route(origin) {
            Some((named, session)) if named == host => Ok(session),
            _ => Err(AppError::ChangeRefused("Unknown bot work origin")),
        })
        .transpose()?;
    let request = BotRequest::Work {
        id: bot.to_owned(),
        origin,
    };
    let mut work: Vec<BotWorkItem> = call(app, host, request)?;
    for item in &mut work {
        item.session_id = item.session_id.as_deref().map(|id| shown(host, id));
        item.origin = item.origin.as_deref().map(|origin| shown(host, origin));
    }
    Ok(work)
}

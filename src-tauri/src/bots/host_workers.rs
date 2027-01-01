//! The workers of a host's bot, drawn as this computer's are: on screen their conversation is
//! `worker-<id>@<host>` and the one that started them `bot:<bot>@<host>:<thread>`.

use lynx_core::chat::worker_runs::{self, WorkerStarted};
use lynx_core::orchestration::bot_work::BotWorkItem;
use lynx_server::bot_rpc::{BotRequest, HostEvent, HostHistory, HostUpdate};
use serde_json::Value;
use tauri::AppHandle;
use tauri_specta::Event;

use super::bots_events::RemoteChatWorkers;
use super::host_bots::{call, route, shown};
use crate::chat::worker_runs::ChatWorkerStarted;
use crate::error::AppError;
use crate::team::team_events::TeamChanged;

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
    started.parent = shown(host, &started.parent);
    started.session = shown(host, &started.session);
    if let Err(error) = ChatWorkerStarted(started).emit(app) {
        log::error!("could not show a worker: {error}");
    }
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

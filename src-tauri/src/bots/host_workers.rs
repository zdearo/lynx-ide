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
use super::host_bridge::HostBridge;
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

/// The host's history of a conversation has no card for the workers its bot has on this computer:
/// each goes at the end of the turn it began in. One with no known turn ends the newest page.
pub fn with_local(
    items: &str,
    workers: Vec<(String, Option<i64>)>,
    newest: bool,
) -> Result<String, serde_json::Error> {
    let mut items: Vec<Value> = serde_json::from_str(items)?;
    for (session, began) in workers.into_iter().filter(|(id, _)| !id.contains('@')) {
        let at = match began {
            Some(began) => {
                let turn = items.iter().position(|item| {
                    item["kind"] == "turn" && item["startedAt"].as_i64() == Some(began)
                });
                // Of another page.
                let Some(turn) = turn else { continue };
                let after = items[turn + 1..]
                    .iter()
                    .position(|item| item["kind"] == "user" || item["kind"] == "turn");
                after.map_or(items.len(), |after| turn + 1 + after)
            }
            None if newest => items.len(),
            None => continue,
        };
        items.insert(
            at,
            serde_json::json!({ "kind": "worker", "session": session }),
        );
    }
    serde_json::to_string(&items)
}

/// Notes the turn a worker of this computer began in, for its card to be put back there.
pub fn anchor(app: &AppHandle, parent: &str, session: &str) {
    let Some((host, conversation)) = route(parent) else {
        return;
    };
    let (app, session) = (app.clone(), session.to_owned());
    std::thread::spawn(move || {
        let request = BotRequest::History {
            session: conversation,
            before: None,
        };
        let history: Result<HostHistory, _> = call(&app, &host, request);
        match history.map(|history| latest_turn(&history.page.items)) {
            Ok(Some(at)) => app.state::<Arc<HostBridge>>().keep_card(&session, at),
            Ok(None) => {}
            Err(error) => log::info!("could not place a worker's card: {error}"),
        }
    });
}

fn latest_turn(items: &str) -> Option<i64> {
    let items: Vec<Value> = serde_json::from_str(items).ok()?;
    let turn = items.iter().rev().find(|item| item["kind"] == "turn")?;
    turn["startedAt"].as_i64()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_local_workers_card_goes_back_to_the_turn_it_began_in() {
        let page = r#"[{"kind":"user"},{"kind":"turn","startedAt":1},{"kind":"assistant"},
            {"kind":"user"},{"kind":"turn","startedAt":2}]"#;
        let workers = || {
            vec![
                ("worker-a".to_owned(), Some(1)),
                ("worker-old".to_owned(), Some(0)),
                ("worker-b".to_owned(), None),
                ("worker-host@h".to_owned(), Some(1)),
            ]
        };
        let cards = |newest| {
            let items = with_local(page, workers(), newest).expect("items");
            let items: Vec<Value> = serde_json::from_str(&items).expect("json");
            items
                .iter()
                .enumerate()
                .filter(|(_, item)| item["kind"] == "worker")
                .map(|(at, item)| (at, item["session"].as_str().expect("id").to_owned()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            cards(true),
            [(3, "worker-a".to_owned()), (6, "worker-b".to_owned())]
        );
        assert_eq!(cards(false), [(3, "worker-a".to_owned())]);
        assert_eq!(latest_turn(page), Some(2));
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

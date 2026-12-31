//! IPC of the chat layout. The frontend names a worktree; Git has to have reported it.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
#[cfg(target_os = "linux")]
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use lynx_core::chat::{ChatError, ChatEvent, ChatMode, Prompt, PromptImage};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tauri_specta::Event;

use super::chat_history::{self, ChatHistory};
use super::chat_models;
use super::chat_sessions::{ChatAgent, ChatChoice, ChatSessions};
use super::remote_chats::RemoteChats;
use super::worker_runs::{self, WorkerRuns};
use crate::bots::model_catalog::ModelOption;
use crate::config::ConfigStore;
use crate::error::{AppError, IpcError};
use crate::orchestration::service::Orchestration;
use crate::persistence::{ChatRecord, NewChatMessage};
use crate::process::blocking_task::run_blocking;
use crate::remote::server_connection::Endpoint;
use crate::workspace::workspace_service::WorkspaceService;
use crate::workspace::worktree_target::WorktreeTarget;
use lynx_server::protocol::{ChatAction, ChatRecord as HostRecord};

#[tauri::command]
#[specta::specta]
pub async fn chat_list(history: State<'_, Arc<ChatHistory>>) -> Result<Vec<ChatRecord>, IpcError> {
    let history = Arc::clone(&history);
    run_blocking(move || Ok::<_, AppError>(history.list()?)).await
}

/// Something the agent of a conversation said or asked.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct ChatSessionEvent {
    pub session: String,
    pub event: ChatEvent,
}

/// What the workers of a conversation reported. The screen sends it on as the next message.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct ChatReport {
    pub session: String,
    pub text: String,
}

/// Keeps what an agent said, then tells the screen.
pub fn relay(app: &AppHandle, session: &str, event: ChatEvent) {
    let history = app.state::<Arc<ChatHistory>>();
    if let Err(error) = history.record(session, &event) {
        log::error!("could not save a chat event: {error}");
    }
    // Not on other events: the agent may still be starting, with the conversation locked.
    if matches!(event, ChatEvent::TurnEnded { .. }) {
        keep_agent_session(&history, &app.state::<Arc<ChatSessions>>(), session);
    }
    let sent = ChatSessionEvent {
        session: session.to_owned(),
        event,
    };
    if let Err(error) = sent.emit(app) {
        log::error!("could not send a chat event: {error}");
    }
    if session.starts_with(worker_runs::PREFIX) {
        keep_agent_session(&history, &app.state::<Arc<ChatSessions>>(), session);
        worker_runs::observe(app, session, &sent.event);
    }
}

/// One record of a conversation that runs on a host.
pub fn relay_remote(app: &AppHandle, session: &str, record: HostRecord) {
    let history = app.state::<Arc<ChatHistory>>();
    let seq = record.seq;
    let save = |busy: bool| {
        if let Err(error) = history.set_position(session, seq, busy) {
            log::error!("could not save a chat's position: {error}");
        }
    };
    if let Some(worker) = record.started {
        let Ok(Some((worktree, _))) = history.position(session) else {
            return;
        };
        let started = worker_runs::ChatWorkerStarted {
            parent: session.to_owned(),
            session: worker.session,
            member: worker.member,
            role: worker.role,
            agent: worker.agent,
            worktree,
            model: worker.model,
            text: worker.text,
            at: 0.0,
        };
        if let Err(error) = worker_runs::record_start(app, started, worker.effort.as_deref()) {
            log::error!("could not keep a worker of a host: {error}");
        }
        return save(true);
    }
    if let Some(text) = record.report {
        // shortcut: lost if the screen is not listening yet, as with a local chat's report.
        let report = ChatReport {
            session: session.to_owned(),
            text,
        };
        if let Err(error) = report.emit_to(app, "main") {
            log::error!("could not hand reports to a chat: {error}");
        }
        return save(true);
    }
    let target = record.worker.as_deref().unwrap_or(session);
    if let Some(id) = &record.agent_session
        && let Err(error) = history.keep_agent_session(target, id)
    {
        log::error!("could not save the agent's session: {error}");
    }
    let Some(event) = record.event else {
        return;
    };
    // Streaming text is not a place to resume from: its start is only in memory until the block ends.
    let position = match &event {
        ChatEvent::Message { .. } | ChatEvent::Thought { .. } => None,
        ChatEvent::TurnEnded { .. } | ChatEvent::Failed { .. } | ChatEvent::Closed => {
            // A worker that ends still has its report to hand to the conversation.
            Some(record.worker.is_some())
        }
        _ => Some(true),
    };
    relay(app, target, event);
    if let Some(busy) = position {
        save(busy);
    }
}

/// Where a conversation runs when it is on an SSH host: the connection and the folder there.
fn on_host(app: &AppHandle, worktree: &str) -> Result<Option<(Arc<Endpoint>, String)>, AppError> {
    if !WorktreeTarget::is_ssh_key(worktree) {
        return Ok(None);
    }
    match WorktreeTarget::for_app(app, worktree).map_err(AppError::TaskFailed)? {
        WorktreeTarget::Remote(_, workspace, endpoint) => {
            Ok(Some((endpoint, workspace.checkout.path.clone())))
        }
        WorktreeTarget::Local(_) => Err(AppError::WorktreeNotFound(worktree.to_owned())),
    }
}

/// Sends `action` to the host of a saved conversation; false when it runs on this computer.
fn forward(app: &AppHandle, session: &str, action: ChatAction) -> Result<bool, AppError> {
    let history = app.state::<Arc<ChatHistory>>();
    // A worker on a host lives in the process of the conversation that started it.
    let parent = history.parent(session)?;
    let owner = parent.as_deref().unwrap_or(session);
    let Some((worktree, seq)) = history.position(owner)? else {
        return Ok(false);
    };
    let Some((endpoint, _)) = on_host(app, &worktree)? else {
        return Ok(false);
    };
    let target = parent.is_some().then(|| session.to_owned());
    app.state::<Arc<RemoteChats>>()
        .command(owner, &endpoint, seq, target, action);
    Ok(true)
}

/// Takes up the turns that were running on hosts when the app last closed.
pub fn resume_remote(app: &AppHandle) {
    let busy = match app.state::<Arc<ChatHistory>>().busy_remote() {
        Ok(busy) => busy,
        Err(error) => return log::error!("could not read the remote chats: {error}"),
    };
    for (session, worktree, seq) in busy {
        match on_host(app, &worktree) {
            Ok(Some((endpoint, _))) => {
                app.state::<Arc<RemoteChats>>()
                    .watch(&session, &endpoint, seq);
            }
            Ok(None) => {}
            Err(error) => log::info!("a remote chat is not reachable: {error}"),
        }
    }
}

/// The id the agent resumes the conversation by, once it has one.
fn keep_agent_session(history: &ChatHistory, sessions: &ChatSessions, session: &str) {
    let Some(id) = sessions.agent_session(session) else {
        return;
    };
    if let Err(error) = history.keep_agent_session(session, &id) {
        log::error!("could not save the agent's session: {error}");
    }
}

#[tauri::command]
#[specta::specta]
#[allow(clippy::too_many_arguments)]
pub async fn chat_send(
    app: AppHandle,
    session: String,
    worktree: String,
    agent: ChatAgent,
    choice: ChatChoice,
    text: String,
    images: Vec<PromptImage>,
    workspace: State<'_, WorkspaceService>,
    sessions: State<'_, Arc<ChatSessions>>,
    history: State<'_, Arc<ChatHistory>>,
) -> Result<(), IpcError> {
    check_images(&images)?;
    if WorktreeTarget::is_ssh_key(&worktree) {
        let (history, app) = (Arc::clone(&history), app.clone());
        return run_blocking(move || {
            let (endpoint, path) = on_host(&app, &worktree)?
                .ok_or_else(|| AppError::WorktreeNotFound(worktree.clone()))?;
            history.sent(&NewChatMessage {
                chat: &session,
                worktree: &worktree,
                agent: agent.name(),
                model: choice.model.as_deref(),
                effort: choice.effort.as_deref(),
                mode: choice.mode,
                text: &text,
                images: &images,
                at: chat_history::now(),
            })?;
            let seq = history.position(&session)?.map_or(0, |(_, seq)| seq);
            history.set_position(&session, seq, true)?;
            let orchestration = app.state::<ConfigStore>().config().orchestration.enabled;
            let resume = history.agent_session(&session)?;
            app.state::<Arc<RemoteChats>>().command(
                &session,
                &endpoint,
                seq,
                None,
                ChatAction::Send {
                    worktree: path,
                    agent,
                    orchestration,
                    text: without_plan_command(text, choice.mode),
                    choice,
                    resume,
                    images,
                },
            );
            Ok::<_, AppError>(())
        })
        .await;
    }
    workspace.resolve_worktree(&worktree)?;
    let (sessions, history) = (Arc::clone(&sessions), Arc::clone(&history));
    run_blocking(move || {
        history.sent(&NewChatMessage {
            chat: &session,
            worktree: &worktree,
            agent: agent.name(),
            model: choice.model.as_deref(),
            effort: choice.effort.as_deref(),
            mode: choice.mode,
            text: &text,
            images: &images,
            at: chat_history::now(),
        })?;
        let resume = history.agent_session(&session)?;
        let prompt = Prompt {
            text: without_plan_command(text, choice.mode),
            images,
        };
        if let Err(error) = sessions.send(
            &session,
            &worktree,
            agent,
            choice,
            resume.as_deref(),
            prompt,
        ) {
            history.record(
                &session,
                &ChatEvent::Failed {
                    message: error.to_string(),
                },
            )?;
            return Err(error.into());
        }
        keep_agent_session(&history, &sessions, &session);
        Ok::<_, AppError>(())
    })
    .await
}

/// `/plan` picks the mode; the agent gets only what follows, not a command of its own.
fn without_plan_command(text: String, mode: Option<ChatMode>) -> String {
    match text.strip_prefix("/plan") {
        Some(rest) if mode == Some(ChatMode::Plan) => rest.trim_start().to_owned(),
        _ => text,
    }
}

const MAX_IMAGES: usize = 4;
/// Base64 characters of one image, about 5 MB of it.
/// What the screen sends goes on to the agent's API, so it is checked here.
fn check_images(images: &[PromptImage]) -> Result<(), AppError> {
    let fine = |image: &PromptImage| PromptImage::accepted(&image.mime, &image.data).is_some();
    if images.len() <= MAX_IMAGES && images.iter().all(fine) {
        Ok(())
    } else {
        Err(AppError::Chat(ChatError::Images.into()))
    }
}

/// What the person picked to send along.
#[derive(Debug, Default, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatAttachments {
    pub images: Vec<PromptImage>,
    /// Paths the agent reads itself, relative to the worktree when inside it.
    pub files: Vec<String>,
}

/// Opens the system's file picker: an image goes to the agent, any other file is named to it.
#[tauri::command]
#[specta::specta]
pub async fn chat_pick_attachments(
    app: AppHandle,
    worktree: String,
) -> Result<ChatAttachments, IpcError> {
    run_blocking(move || {
        let picked = app
            .dialog()
            .file()
            .blocking_pick_files()
            .unwrap_or_default();
        let mut found = attachments(
            Path::new(&worktree),
            picked.into_iter().filter_map(|file| file.into_path().ok()),
        );
        if WorktreeTarget::is_ssh_key(&worktree) {
            upload(&app, &worktree, &mut found.files)?;
        }
        Ok::<_, AppError>(found)
    })
    .await
}

fn attachments(worktree: &Path, picked: impl Iterator<Item = PathBuf>) -> ChatAttachments {
    let mut found = ChatAttachments::default();
    for path in picked {
        match image_of(&path).filter(|_| found.images.len() < MAX_IMAGES) {
            Some(image) => found.images.push(image),
            None => {
                let shown = path.strip_prefix(worktree).unwrap_or(&path);
                found.files.push(shown.to_string_lossy().into_owned());
            }
        }
    }
    found
}

/// Puts the picked files on the host, where the agent can read them.
// shortcut: text only, up to the prompt file's limit, and the name is lost; upload bytes if
// people attach other files to remote chats.
fn upload(app: &AppHandle, worktree: &str, files: &mut [String]) -> Result<(), AppError> {
    let target = WorktreeTarget::for_app(app, worktree).map_err(AppError::TaskFailed)?;
    for file in files {
        let text = fs::read_to_string(&*file).map_err(|error| {
            AppError::TaskFailed(format!("could not read an attachment: {error}"))
        })?;
        *file = target.prepare_agent_prompt(&text)?;
    }
    Ok(())
}

fn image_of(path: &Path) -> Option<PromptImage> {
    let mime = match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        _ => return None,
    };
    let size = fs::metadata(path).ok()?.len();
    let bytes = (size <= 5_000_000).then(|| fs::read(path).ok()).flatten()?;
    PromptImage::accepted(mime, &STANDARD.encode(bytes))
}

/// The clipboard's image, for where the webview's paste event does not carry one (WebKitGTK).
#[tauri::command]
#[specta::specta]
pub async fn chat_clipboard_image(app: AppHandle) -> Result<Option<PromptImage>, IpcError> {
    run_blocking(move || Ok::<_, AppError>(clipboard_image(&app))).await
}

#[cfg(target_os = "linux")]
fn clipboard_image(app: &AppHandle) -> Option<PromptImage> {
    let (sent, received) = std::sync::mpsc::channel();
    // GTK is read on its own thread.
    app.run_on_main_thread(move || {
        let clipboard = gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD);
        let png = clipboard
            .wait_for_image()
            .and_then(|image| image.save_to_bufferv("png", &[]).ok());
        let _ = sent.send(png);
    })
    .ok()?;
    let png = received.recv_timeout(Duration::from_secs(5)).ok()??;
    PromptImage::accepted("image/png", &STANDARD.encode(png))
}

#[cfg(not(target_os = "linux"))]
fn clipboard_image(_app: &AppHandle) -> Option<PromptImage> {
    None
}

/// Empty when the agent's CLI cannot say, so the chat keeps the agent's own model.
#[tauri::command]
#[specta::specta]
pub async fn chat_models(
    app: AppHandle,
    agent: ChatAgent,
    worktree: Option<String>,
) -> Result<Vec<ModelOption>, IpcError> {
    run_blocking(move || {
        let listed = match worktree.filter(|path| WorktreeTarget::is_ssh_key(path)) {
            // What an SSH worktree's host offers, not what this computer does.
            Some(path) => match WorktreeTarget::for_app(&app, &path) {
                Ok(WorktreeTarget::Remote(host, ..)) => chat_models::list_on(agent, &host.alias),
                Ok(WorktreeTarget::Local(_)) => Err("That is not an SSH worktree.".to_owned()),
                Err(error) => Err(error),
            },
            None => chat_models::list(agent),
        };
        Ok::<_, AppError>(listed.unwrap_or_else(|error| {
            log::info!("no model list for the chat: {error}");
            Vec::new()
        }))
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn chat_answer(
    app: AppHandle,
    session: String,
    permission: u32,
    choice: String,
    workers: State<'_, Arc<WorkerRuns>>,
    sessions: State<'_, Arc<ChatSessions>>,
) -> Result<(), IpcError> {
    let sessions = Arc::clone(&sessions);
    workers.resumed(&session);
    run_blocking(move || {
        let action = ChatAction::Answer {
            permission,
            choice: choice.clone(),
        };
        if forward(&app, &session, action)? {
            return Ok(());
        }
        sessions
            .answer(&session, permission, choice)
            .map_err(|error| AppError::Chat(error.into()))
    })
    .await
}

/// The person's picks for a question: for each of its parts, in the order asked.
#[tauri::command]
#[specta::specta]
pub async fn chat_reply(
    app: AppHandle,
    session: String,
    question: u32,
    answers: Vec<Vec<String>>,
    workers: State<'_, Arc<WorkerRuns>>,
    sessions: State<'_, Arc<ChatSessions>>,
) -> Result<(), IpcError> {
    let sessions = Arc::clone(&sessions);
    workers.resumed(&session);
    run_blocking(move || {
        let action = ChatAction::Reply {
            question,
            answers: answers.clone(),
        };
        if forward(&app, &session, action)? {
            return Ok(());
        }
        sessions
            .reply(&session, question, answers)
            .map_err(|error| AppError::Chat(error.into()))
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn chat_cancel(
    app: AppHandle,
    session: String,
    sessions: State<'_, Arc<ChatSessions>>,
) -> Result<(), IpcError> {
    let sessions = Arc::clone(&sessions);
    run_blocking(move || {
        if forward(&app, &session, ChatAction::Cancel)? {
            return Ok(());
        }
        sessions
            .cancel(&session)
            .map_err(|error| AppError::Chat(error.into()))
    })
    .await
}

/// The person stops a worker of a conversation.
#[tauri::command]
#[specta::specta]
pub async fn chat_worker_stop(
    session: String,
    member: String,
    orchestration: State<'_, Arc<Orchestration>>,
) -> Result<(), IpcError> {
    let orchestration = Arc::clone(&orchestration);
    run_blocking(move || {
        orchestration
            .stop_worker(&session, &member)
            .map_err(AppError::from)
    })
    .await
}

/// Ends the conversation and forgets it.
#[tauri::command]
#[specta::specta]
pub async fn chat_close(
    app: AppHandle,
    session: String,
    sessions: State<'_, Arc<ChatSessions>>,
    history: State<'_, Arc<ChatHistory>>,
) -> Result<(), IpcError> {
    let (sessions, history) = (Arc::clone(&sessions), Arc::clone(&history));
    let app = app.clone();
    run_blocking(move || {
        for worker in history.workers(&session)? {
            worker_runs::stop(&app, &worker);
        }
        // A host that no longer exists has nothing to close.
        if let Err(error) = forward(&app, &session, ChatAction::Close) {
            log::info!("could not close a chat on its host: {error}");
        }
        sessions.close(&session);
        Ok::<_, AppError>(history.delete(&session)?)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picked_image_is_sent_and_any_other_file_is_named_from_the_worktree() {
        let dir = tempfile::tempdir().expect("temp dir");
        let image = dir.path().join("a.PNG");
        fs::write(&image, [1u8, 2, 3]).expect("write");
        let found = attachments(
            dir.path(),
            [
                image,
                dir.path().join("src/a.rs"),
                PathBuf::from("/etc/hosts"),
            ]
            .into_iter(),
        );
        assert_eq!(found.images.len(), 1);
        assert_eq!(found.files, ["src/a.rs", "/etc/hosts"]);
    }

    #[test]
    fn plan_command_is_not_sent_to_the_agent() {
        let plan = Some(ChatMode::Plan);
        assert_eq!(without_plan_command("/plan fix it".into(), plan), "fix it");
        assert_eq!(without_plan_command("/plan x".into(), None), "/plan x");
    }
}

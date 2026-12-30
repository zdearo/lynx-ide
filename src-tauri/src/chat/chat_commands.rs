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
use super::worker_runs::{self, WorkerRuns};
use crate::bots::model_catalog::ModelOption;
use crate::error::{AppError, IpcError};
use crate::orchestration::service::Orchestration;
use crate::persistence::{ChatRecord, NewChatMessage};
use crate::process::blocking_task::run_blocking;
use crate::workspace::workspace_service::WorkspaceService;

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
    workspace.resolve_worktree(&worktree)?;
    check_images(&images)?;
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
        Ok::<_, AppError>(attachments(
            Path::new(&worktree),
            picked.into_iter().filter_map(|file| file.into_path().ok()),
        ))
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
pub async fn chat_models(agent: ChatAgent) -> Result<Vec<ModelOption>, IpcError> {
    run_blocking(move || {
        Ok::<_, AppError>(chat_models::list(agent).unwrap_or_else(|error| {
            log::info!("no model list for the chat: {error}");
            Vec::new()
        }))
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn chat_answer(
    session: String,
    permission: u32,
    choice: String,
    workers: State<'_, Arc<WorkerRuns>>,
    sessions: State<'_, Arc<ChatSessions>>,
) -> Result<(), IpcError> {
    let sessions = Arc::clone(&sessions);
    workers.resumed(&session);
    run_blocking(move || {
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
    session: String,
    question: u32,
    answers: Vec<Vec<String>>,
    workers: State<'_, Arc<WorkerRuns>>,
    sessions: State<'_, Arc<ChatSessions>>,
) -> Result<(), IpcError> {
    let sessions = Arc::clone(&sessions);
    workers.resumed(&session);
    run_blocking(move || {
        sessions
            .reply(&session, question, answers)
            .map_err(|error| AppError::Chat(error.into()))
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn chat_cancel(
    session: String,
    sessions: State<'_, Arc<ChatSessions>>,
) -> Result<(), IpcError> {
    let sessions = Arc::clone(&sessions);
    run_blocking(move || {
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

//! IPC of the chat layout. The frontend names a worktree; Git has to have reported it.

use std::sync::Arc;

use lynx_core::chat::{ChatError, ChatEvent, Prompt, PromptImage};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, State};
use tauri_specta::Event;

use super::chat_history::{self, ChatHistory};
use super::chat_models;
use super::chat_sessions::{ChatAgent, ChatChoice, ChatSessions};
use crate::bots::model_catalog::ModelOption;
use crate::error::{AppError, IpcError};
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
    let event = ChatSessionEvent {
        session: session.to_owned(),
        event,
    };
    if let Err(error) = event.emit(app) {
        log::error!("could not send a chat event: {error}");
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
        let prompt = Prompt { text, images };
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

const MAX_IMAGES: usize = 4;
/// Base64 characters of one image, about 5 MB of it.
const MAX_IMAGE: usize = 7_000_000;

/// What the screen sends goes on to the agent's API, so it is checked here.
fn check_images(images: &[PromptImage]) -> Result<(), AppError> {
    let fine = |image: &PromptImage| {
        matches!(
            image.mime.as_str(),
            "image/png" | "image/jpeg" | "image/webp" | "image/gif"
        ) && image.data.len() <= MAX_IMAGE
            && image
                .data
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"+/=".contains(&byte))
    };
    if images.len() <= MAX_IMAGES && images.iter().all(fine) {
        Ok(())
    } else {
        Err(AppError::Chat(ChatError::Images.into()))
    }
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
    sessions: State<'_, Arc<ChatSessions>>,
) -> Result<(), IpcError> {
    let sessions = Arc::clone(&sessions);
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
    sessions: State<'_, Arc<ChatSessions>>,
) -> Result<(), IpcError> {
    let sessions = Arc::clone(&sessions);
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

/// Ends the conversation and forgets it.
#[tauri::command]
#[specta::specta]
pub async fn chat_close(
    session: String,
    sessions: State<'_, Arc<ChatSessions>>,
    history: State<'_, Arc<ChatHistory>>,
) -> Result<(), IpcError> {
    let (sessions, history) = (Arc::clone(&sessions), Arc::clone(&history));
    run_blocking(move || {
        sessions.close(&session);
        Ok::<_, AppError>(history.delete(&session)?)
    })
    .await
}

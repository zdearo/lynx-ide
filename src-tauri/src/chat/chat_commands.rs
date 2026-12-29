//! IPC of the chat layout. The frontend names a worktree; Git has to have reported it.

use std::sync::Arc;

use lynx_core::chat::ChatEvent;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;
use tauri_specta::Event;

use super::chat_models;
use super::chat_sessions::{ChatAgent, ChatChoice, ChatSessions};
use crate::bots::model_catalog::ModelOption;
use crate::error::{AppError, IpcError};
use crate::persistence::{AppDatabase, ChatRecord};
use crate::process::blocking_task::run_blocking;
use crate::workspace::workspace_service::WorkspaceService;

/// The saved conversations, on their own connection to the app database.
pub struct ChatHistory(pub AppDatabase);

#[tauri::command]
#[specta::specta]
pub async fn chat_list(history: State<'_, Arc<ChatHistory>>) -> Result<Vec<ChatRecord>, IpcError> {
    let history = Arc::clone(&history);
    run_blocking(move || Ok::<_, AppError>(history.0.list_chats()?)).await
}

/// Saves what the screen shows, with the id the running agent resumes it by.
#[tauri::command]
#[specta::specta]
pub async fn chat_save(
    chat: ChatRecord,
    history: State<'_, Arc<ChatHistory>>,
    sessions: State<'_, Arc<ChatSessions>>,
) -> Result<(), IpcError> {
    let (history, sessions) = (Arc::clone(&history), Arc::clone(&sessions));
    run_blocking(move || {
        let agent_session = sessions.agent_session(&chat.id);
        Ok::<_, AppError>(history.0.save_chat(&chat, agent_session.as_deref())?)
    })
    .await
}

/// Something the agent of a conversation said or asked.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct ChatSessionEvent {
    pub session: String,
    pub event: ChatEvent,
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
    workspace: State<'_, WorkspaceService>,
    sessions: State<'_, Arc<ChatSessions>>,
    history: State<'_, Arc<ChatHistory>>,
) -> Result<(), IpcError> {
    workspace.resolve_worktree(&worktree)?;
    let (sessions, history) = (Arc::clone(&sessions), Arc::clone(&history));
    run_blocking(move || {
        let resume = history.0.chat_agent_session(&session)?;
        Ok(sessions.send(&session, &worktree, agent, choice, resume.as_deref(), text)?)
    })
    .await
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
        Ok::<_, AppError>(history.0.delete_chat(&session)?)
    })
    .await
}

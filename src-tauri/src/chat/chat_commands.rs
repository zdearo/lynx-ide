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
use crate::process::blocking_task::run_blocking;
use crate::workspace::workspace_service::WorkspaceService;

/// Something the agent of a worktree's conversation said or asked.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct ChatSessionEvent {
    pub worktree: String,
    pub event: ChatEvent,
}

#[tauri::command]
#[specta::specta]
pub async fn chat_send(
    worktree: String,
    agent: ChatAgent,
    choice: ChatChoice,
    text: String,
    workspace: State<'_, WorkspaceService>,
    sessions: State<'_, Arc<ChatSessions>>,
) -> Result<(), IpcError> {
    workspace.resolve_worktree(&worktree)?;
    let sessions = Arc::clone(&sessions);
    run_blocking(move || Ok(sessions.send(&worktree, agent, choice, text)?)).await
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
    worktree: String,
    permission: u32,
    choice: String,
    sessions: State<'_, Arc<ChatSessions>>,
) -> Result<(), IpcError> {
    let sessions = Arc::clone(&sessions);
    run_blocking(move || {
        sessions
            .answer(&worktree, permission, choice)
            .map_err(|error| AppError::Chat(error.into()))
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn chat_cancel(
    worktree: String,
    sessions: State<'_, Arc<ChatSessions>>,
) -> Result<(), IpcError> {
    let sessions = Arc::clone(&sessions);
    run_blocking(move || {
        sessions
            .cancel(&worktree)
            .map_err(|error| AppError::Chat(error.into()))
    })
    .await
}

/// Ends the conversation; the next message starts a new one.
#[tauri::command]
#[specta::specta]
pub async fn chat_close(
    worktree: String,
    sessions: State<'_, Arc<ChatSessions>>,
) -> Result<(), IpcError> {
    let sessions = Arc::clone(&sessions);
    run_blocking(move || {
        sessions.close(&worktree);
        Ok(())
    })
    .await
}

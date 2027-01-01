//! The window's side of a bot's webhook connections; the rules are in the core.

use std::sync::Arc;

pub use lynx_core::bots::bot_connections::*;
use lynx_core::bots::bot_folder::BotsRoot;
use tauri::{State, WebviewWindow};

use super::bot_triggers::BotTriggers;
use super::host_bots;
use crate::error::{AppError, IpcError};
use crate::process::blocking_task::run_blocking;

#[tauri::command]
#[specta::specta]
pub async fn bots_connections(
    app: tauri::AppHandle,
    window: WebviewWindow,
    service: State<'_, Arc<BotConnections>>,
    root: State<'_, Arc<BotsRoot>>,
    triggers: State<'_, Arc<BotTriggers>>,
    bot_id: String,
    request: ConnectionAction,
) -> Result<ConnectionUpdate, IpcError> {
    if !crate::windows::is_app_window(window.label()) {
        return Err(
            AppError::ChangeRefused("Open the bot in Lynx to manage its connections.").into(),
        );
    }
    let root = Arc::clone(root.inner());
    let service = Arc::clone(service.inner());
    let triggers = Arc::clone(triggers.inner());
    run_blocking(move || match host_bots::split(&bot_id) {
        Some((bot, host)) => host_bots::connections(&app, host, bot, request),
        None => Ok(manage(&service, &triggers, &root.0, &bot_id, request)?),
    })
    .await
}

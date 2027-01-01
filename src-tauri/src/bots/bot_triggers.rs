//! The window's side of a bot's triggers; the rules, the queue and the receiver are in the core.

use std::sync::Arc;

pub use lynx_core::bots::bot_triggers::*;
use tauri::{AppHandle, State, WebviewWindow};

use super::host_bots;
use crate::error::{AppError, IpcError};
use crate::process::blocking_task::run_blocking;

pub use lynx_core::bots::bot_skills::FolderSkills;

#[tauri::command]
#[specta::specta]
pub async fn bots_triggers(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, Arc<BotTriggers>>,
    bot_id: String,
    request: TriggerRequest,
) -> std::result::Result<BotTriggerView, IpcError> {
    if !crate::windows::is_app_window(window.label()) {
        return Err(AppError::ChangeRefused("Open the bot in Lynx to manage its triggers.").into());
    }
    let triggers = Arc::clone(&state);
    run_blocking(move || match host_bots::split(&bot_id) {
        Some((bot, host)) => host_bots::triggers(&app, host, bot, request),
        None => Ok(triggers.handle(&bot_id, request)?),
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn bots_held_triggers(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, Arc<BotTriggers>>,
) -> std::result::Result<Vec<HeldTrigger>, IpcError> {
    if !crate::windows::is_app_window(window.label()) {
        return Err(AppError::ChangeRefused("Open Lynx to see what is waiting.").into());
    }
    let triggers = Arc::clone(&state);
    run_blocking(move || {
        let mut held = triggers.held()?;
        held.extend(host_bots::held_triggers(&app));
        Ok::<_, AppError>(held)
    })
    .await
}

//! The window's side of a bot's triggers; the rules, the queue and the receiver are in the core.

use std::path::Path;
use std::sync::Arc;

pub use lynx_core::bots::bot_triggers::*;
use lynx_core::bots::trigger_refusal::Refused;
use tauri::{AppHandle, State, WebviewWindow};

use super::{bot_skills, host_bots};
use crate::error::{AppError, IpcError};
use crate::process::blocking_task::run_blocking;

/// The skills installed in a bot's folder, for the instructions that link them.
pub struct FolderSkills;

impl Skills for FolderSkills {
    fn names(&self, bot_dir: &Path) -> Vec<String> {
        bot_skills::list(bot_dir)
            .into_iter()
            .map(|skill| skill.name)
            .collect()
    }

    fn markdown(&self, bot_dir: &Path, name: &str) -> Result<String, Refused> {
        bot_skills::inspect(bot_dir, name)
            .map(|skill| skill.markdown)
            .map_err(|_| Refused("Every referenced skill must be enabled on this bot."))
    }
}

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

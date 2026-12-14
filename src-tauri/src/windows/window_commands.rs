use std::sync::Arc;

use tauri::{State, WebviewWindow};

use crate::error::{AppError, IpcError};

use super::window_error::WindowError;
use super::window_labels::is_app_window;
use super::window_models::{WindowClaim, WindowSnapshot};
use super::window_service::WindowService;

fn trusted_caller(window: &WebviewWindow) -> Result<String, IpcError> {
    let label = window.label().to_owned();
    if !is_app_window(&label) {
        return Err(AppError::Window(WindowError::UntrustedWindow(label)).into());
    }
    Ok(label)
}

#[tauri::command]
#[specta::specta]
pub fn window_snapshot(
    service: State<'_, Arc<WindowService>>,
    window: WebviewWindow,
) -> Result<WindowSnapshot, IpcError> {
    let caller = trusted_caller(&window)?;
    service
        .snapshot(&caller)
        .map_err(|error| AppError::Window(error).into())
}

#[tauri::command]
#[specta::specta]
pub async fn window_move(
    service: State<'_, Arc<WindowService>>,
    window: WebviewWindow,
    claim: WindowClaim,
    target_label: Option<String>,
) -> Result<WindowSnapshot, IpcError> {
    let caller = trusted_caller(&window)?;
    service
        .move_claim(&caller, claim, target_label)
        .map_err(|error| AppError::Window(error).into())
}

#[tauri::command]
#[specta::specta]
pub fn window_focus(
    service: State<'_, Arc<WindowService>>,
    window: WebviewWindow,
    label: String,
) -> Result<(), IpcError> {
    let caller = trusted_caller(&window)?;
    service
        .focus(&caller, &label)
        .map_err(|error| AppError::Window(error).into())
}

#[tauri::command]
#[specta::specta]
pub fn window_ready(
    service: State<'_, Arc<WindowService>>,
    window: WebviewWindow,
    label: String,
) -> Result<WindowSnapshot, IpcError> {
    let caller = trusted_caller(&window)?;
    service
        .ready(&caller, &label)
        .map_err(|error| AppError::Window(error).into())
}

#[tauri::command]
#[specta::specta]
pub fn window_release(
    service: State<'_, Arc<WindowService>>,
    window: WebviewWindow,
    label: String,
) -> Result<WindowSnapshot, IpcError> {
    let caller = trusted_caller(&window)?;
    service
        .release(&caller, &label)
        .map_err(|error| AppError::Window(error).into())
}

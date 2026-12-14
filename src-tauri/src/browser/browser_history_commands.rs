//! Tauri commands for persistent browser navigation history. History is addressed through a
//! logical instance id, never by exposing the opaque owner/profile key.

use std::sync::Arc;

use tauri::State;

use crate::error::{AppError, IpcError};

use super::{BrowserError, BrowserHistoryEntry, BrowserService};

#[tauri::command]
#[specta::specta]
pub async fn browser_history_list(
    service: State<'_, Arc<BrowserService>>,
    instance_id: String,
    query: String,
    limit: u32,
) -> Result<Vec<BrowserHistoryEntry>, IpcError> {
    service
        .history_list(&instance_id, &query, limit)
        .map_err(browser_error)
}

#[tauri::command]
#[specta::specta]
pub async fn browser_history_delete(
    service: State<'_, Arc<BrowserService>>,
    instance_id: String,
    url: String,
) -> Result<(), IpcError> {
    service
        .history_delete(&instance_id, &url)
        .map_err(browser_error)
}

#[tauri::command]
#[specta::specta]
pub async fn browser_history_clear(
    service: State<'_, Arc<BrowserService>>,
    instance_id: String,
) -> Result<(), IpcError> {
    service.history_clear(&instance_id).map_err(browser_error)
}

fn browser_error(error: BrowserError) -> IpcError {
    IpcError::from(AppError::from(error))
}

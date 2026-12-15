//! The person's explicit action of sharing a page with its agent: it lets the agent read the page
//! again after the person typed, navigated or took it over. Nothing in the browser does this for
//! them.

use std::sync::Arc;

use tauri::State;

use crate::error::{AppError, IpcError};

use super::browser_service::BrowserService;

/// The person shares the page with the agent, so it may read the page again. Only the person's own
/// action does this; nothing in the browser does it for them.
#[tauri::command]
#[specta::specta]
pub async fn browser_page_share(
    service: State<'_, Arc<BrowserService>>,
    page: u32,
) -> Result<(), IpcError> {
    service
        .share_page(page)
        .map_err(|error| IpcError::from(AppError::from(error)))
}

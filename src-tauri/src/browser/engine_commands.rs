use std::sync::Arc;

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, State};
use tauri_specta::Event;

use crate::error::{AppError, IpcError};
use crate::process::blocking_task::run_blocking;

use super::browser_error::BrowserError;
use super::browser_service::BrowserService;
use super::engine_files::EngineStatus;
use super::engine_installer::EngineProgress;
use super::page_owner::PageOwner;

/// Sent while the engine downloads and unpacks.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct BrowserEngineProgress {
    pub progress: EngineProgress,
}

#[tauri::command]
#[specta::specta]
pub async fn browser_engine_status(
    service: State<'_, Arc<BrowserService>>,
) -> Result<EngineStatus, IpcError> {
    let service = Arc::clone(&service);
    run_blocking(move || Ok(service.engine_status())).await
}

/// Downloads the engine and puts it in place, reporting progress as events. With `force`, an
/// engine of the same version is installed again.
#[tauri::command]
#[specta::specta]
pub async fn browser_engine_install(
    app: AppHandle,
    service: State<'_, Arc<BrowserService>>,
    force: bool,
) -> Result<EngineStatus, IpcError> {
    let service = Arc::clone(&service);
    run_blocking(move || {
        Ok(service.install_engine(force, &mut |progress| {
            // A failed emit means the window is closing; nobody is left to show it to.
            let _ = BrowserEngineProgress { progress }.emit(&app);
        })?)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn browser_engine_remove(
    service: State<'_, Arc<BrowserService>>,
) -> Result<EngineStatus, IpcError> {
    let service = Arc::clone(&service);
    run_blocking(move || service.remove_engine().map_err(AppError::from)).await
}

/// The engine of the machine a worktree is on, when that is not this computer.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HostEngine {
    pub host: String,
    pub status: EngineStatus,
}

/// Null for a worktree of this computer.
#[tauri::command]
#[specta::specta]
pub async fn browser_host_engine(
    service: State<'_, Arc<BrowserService>>,
    worktree_path: String,
) -> Result<Option<HostEngine>, IpcError> {
    let service = Arc::clone(&service);
    run_blocking(move || {
        let owner = PageOwner::Workspace { worktree_path };
        let Some((link, _)) = service.host_of(&owner)? else {
            return Ok(None);
        };
        let status = link.status().map_err(BrowserError::Remote)?;
        Ok::<_, AppError>(Some(HostEngine {
            host: link.name().to_owned(),
            status,
        }))
    })
    .await
}

/// Installs the engine on the host of a worktree; progress comes as `BrowserEngineProgress`.
#[tauri::command]
#[specta::specta]
pub async fn browser_host_engine_install(
    service: State<'_, Arc<BrowserService>>,
    worktree_path: String,
    force: bool,
) -> Result<HostEngine, IpcError> {
    let service = Arc::clone(&service);
    run_blocking(move || {
        let owner = PageOwner::Workspace { worktree_path };
        let (link, _) = service
            .host_of(&owner)?
            .ok_or_else(|| BrowserError::Remote("This project is on this computer.".to_owned()))?;
        let status = link.install(force).map_err(BrowserError::Remote)?;
        Ok::<_, AppError>(HostEngine {
            host: link.name().to_owned(),
            status,
        })
    })
    .await
}

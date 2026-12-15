use std::sync::Arc;

use tauri::{AppHandle, State, WebviewWindow};

use crate::changes::change_tracker::WorktreeChangesChanged;
use crate::error::IpcError;
use crate::process::blocking_task::run_blocking;
use crate::remote::RemoteState;
use crate::workspace::workspace_service::WorkspaceService;

pub use super::watch_state::WatchState;

/// Watches this worktree for this window, replacing only that window's previous selection.
/// `None` only stops. The changed files are read here too and sent to the window as they change.
#[tauri::command]
#[specta::specta]
pub async fn watch_worktree(
    app: AppHandle,
    window: WebviewWindow,
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    state: State<'_, WatchState>,
    worktree_path: Option<String>,
) -> Result<Option<WorktreeChangesChanged>, IpcError> {
    let workspace = workspace.inner().clone();
    let remote = Arc::clone(remote.inner());
    let state = state.inner().clone();
    state.hook_window_destroy(&window);
    let window_label = window.label().to_owned();
    run_blocking(move || state.watch(app, &workspace, &remote, &window_label, worktree_path)).await
}

/// Reads the changes of the worktree this window watches again now, after the window changed
/// something on disk. A new version goes out even when the list is the same: a diff on screen may
/// be stale. A worktree this window is not watching has nothing to read for, so it is a no-op.
#[tauri::command]
#[specta::specta]
pub async fn refresh_changes(
    window: WebviewWindow,
    state: State<'_, WatchState>,
    worktree_path: String,
) -> Result<(), IpcError> {
    let state = state.inner().clone();
    let window_label = window.label().to_owned();
    run_blocking(move || state.refresh(&window_label, &worktree_path)).await
}

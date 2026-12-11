use std::sync::Arc;

use tauri::{AppHandle, State};

use crate::changes::change_tracker::WorktreeChangesChanged;
use crate::error::IpcError;
use crate::process::blocking_task::run_blocking;
use crate::remote::RemoteState;
use crate::workspace::workspace_service::WorkspaceService;

pub use super::watch_state::WatchState;

/// Watches this worktree, and stops watching the previous one. `None` only stops. The changed
/// files are read here too and sent to the screen as they change.
#[tauri::command]
#[specta::specta]
pub async fn watch_worktree(
    app: AppHandle,
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    state: State<'_, WatchState>,
    worktree_path: Option<String>,
) -> Result<Option<WorktreeChangesChanged>, IpcError> {
    let workspace = workspace.inner().clone();
    let remote = Arc::clone(remote.inner());
    let state = state.inner().clone();
    run_blocking(move || state.watch(app, &workspace, remote, worktree_path)).await
}

/// Reads the changes of the worktree on screen again now, after the screen changed something on
/// disk. A new version goes out even when the list is the same: a diff on screen may be stale.
/// A worktree that is not on screen has nothing to read for, so it is a no-op.
#[tauri::command]
#[specta::specta]
pub async fn refresh_changes(
    state: State<'_, WatchState>,
    worktree_path: String,
) -> Result<(), IpcError> {
    let state = state.inner().clone();
    run_blocking(move || state.refresh(&worktree_path)).await
}

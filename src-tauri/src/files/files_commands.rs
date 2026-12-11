use std::sync::Arc;

use tauri::State;

use crate::error::IpcError;
use crate::process::blocking_task::run_blocking;
use crate::remote::RemoteState;
use crate::workspace::workspace_service::WorkspaceService;
use crate::workspace::worktree_target::WorktreeTarget;

use lynx_core::files::directory_listing::DirectoryListing;
use lynx_core::files::file_content::FileText;
use lynx_core::files::file_image::FileImage;
use lynx_core::files::file_navigation::FileMatch;

/// One folder of a worktree. `relative_path` is empty for the root and uses `/`.
#[tauri::command]
#[specta::specta]
pub async fn list_directory(
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    worktree_path: String,
    relative_path: String,
) -> Result<DirectoryListing, IpcError> {
    let workspace = workspace.inner().clone();
    let remote = Arc::clone(remote.inner());
    run_blocking(move || {
        WorktreeTarget::resolve(&workspace, &remote, &worktree_path)?.list_directory(relative_path)
    })
    .await
}

/// The text of one file, for the editor. Refuses what it cannot show as text.
#[tauri::command]
#[specta::specta]
pub async fn read_file(
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    worktree_path: String,
    relative_path: String,
) -> Result<FileText, IpcError> {
    let workspace = workspace.inner().clone();
    let remote = Arc::clone(remote.inner());
    run_blocking(move || {
        WorktreeTarget::resolve(&workspace, &remote, &worktree_path)?.read_file(relative_path)
    })
    .await
}

/// The bytes of one image, for the viewer.
#[tauri::command]
#[specta::specta]
pub async fn read_file_image(
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    worktree_path: String,
    relative_path: String,
) -> Result<FileImage, IpcError> {
    let workspace = workspace.inner().clone();
    let remote = Arc::clone(remote.inner());
    run_blocking(move || {
        WorktreeTarget::resolve(&workspace, &remote, &worktree_path)?.read_file_image(relative_path)
    })
    .await
}

/// Saves the editor's text. `expected_hash` is the hash from the read; a file that changed since is
/// refused, and `None` overwrites it.
#[tauri::command]
#[specta::specta]
pub async fn write_file(
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    worktree_path: String,
    relative_path: String,
    content: String,
    expected_hash: Option<String>,
) -> Result<FileText, IpcError> {
    let workspace = workspace.inner().clone();
    let remote = Arc::clone(remote.inner());
    run_blocking(move || {
        WorktreeTarget::resolve(&workspace, &remote, &worktree_path)?.write_file(
            relative_path,
            content,
            expected_hash,
        )
    })
    .await
}

/// Opens the folder that holds the item in the system file manager.
#[tauri::command]
#[specta::specta]
pub async fn reveal_in_file_manager(
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    worktree_path: String,
    relative_path: String,
) -> Result<(), IpcError> {
    let workspace = workspace.inner().clone();
    let remote = Arc::clone(remote.inner());
    run_blocking(move || {
        WorktreeTarget::resolve(&workspace, &remote, &worktree_path)?
            .reveal_in_file_manager(relative_path)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn search_worktree_files(
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    worktree_path: String,
    directory: String,
    query: String,
    include_ignored: bool,
    include_hidden: bool,
) -> Result<Vec<FileMatch>, IpcError> {
    let workspace = workspace.inner().clone();
    let remote = Arc::clone(remote.inner());
    run_blocking(move || {
        WorktreeTarget::resolve(&workspace, &remote, &worktree_path)?.search_worktree_files(
            directory,
            query,
            include_ignored,
            include_hidden,
        )
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn create_worktree_path(
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    worktree_path: String,
    directory: String,
    name: String,
    folder: bool,
) -> Result<String, IpcError> {
    let workspace = workspace.inner().clone();
    let remote = Arc::clone(remote.inner());
    run_blocking(move || {
        WorktreeTarget::resolve(&workspace, &remote, &worktree_path)?
            .create_worktree_path(directory, name, folder)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn rename_worktree_file(
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    worktree_path: String,
    relative_path: String,
    name: String,
) -> Result<String, IpcError> {
    let workspace = workspace.inner().clone();
    let remote = Arc::clone(remote.inner());
    run_blocking(move || {
        WorktreeTarget::resolve(&workspace, &remote, &worktree_path)?
            .rename_worktree_file(relative_path, name)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn delete_worktree_file(
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    worktree_path: String,
    relative_path: String,
) -> Result<(), IpcError> {
    let workspace = workspace.inner().clone();
    let remote = Arc::clone(remote.inner());
    run_blocking(move || {
        WorktreeTarget::resolve(&workspace, &remote, &worktree_path)?
            .delete_worktree_file(relative_path)
    })
    .await
}

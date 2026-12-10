use std::sync::Arc;

use serde_json::json;
use tauri::State;

use crate::error::{AppError, IpcError};
use crate::process::blocking_task::run_blocking;
use crate::remote::{RemoteState, project};
use crate::workspace::workspace_service::WorkspaceService;

use super::directory_listing::{DirectoryListing, list_directory as list};
use super::file_content::{FileText, read_text, write_text};
use super::file_image::{FileImage, read_image};
use super::file_navigation::{self, FileMatch};
use super::files_error::FilesError;
use super::path_inside_worktree::resolve_inside;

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
        if let Some((host, entry)) = remote
            .workspace_for_key(&worktree_path)
            .map_err(AppError::TaskFailed)?
        {
            return project::ui(
                &host.alias,
                &entry.checkout,
                "directory",
                json!({ "path": relative_path }),
            );
        }
        let root = workspace.resolve_worktree(&worktree_path)?;
        Ok(list(&root, &relative_path)?)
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
        if let Some((host, entry)) = remote
            .workspace_for_key(&worktree_path)
            .map_err(AppError::TaskFailed)?
        {
            return project::ui(
                &host.alias,
                &entry.checkout,
                "read",
                json!({ "path": relative_path }),
            );
        }
        let root = workspace.resolve_worktree(&worktree_path)?;
        Ok(read_text(&root, &relative_path)?)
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
        if let Some((host, entry)) = remote
            .workspace_for_key(&worktree_path)
            .map_err(AppError::TaskFailed)?
        {
            return project::ui(
                &host.alias,
                &entry.checkout,
                "image",
                json!({ "path": relative_path }),
            );
        }
        let root = workspace.resolve_worktree(&worktree_path)?;
        Ok(read_image(&root, &relative_path)?)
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
        if let Some((host, entry)) = remote
            .workspace_for_key(&worktree_path)
            .map_err(AppError::TaskFailed)?
        {
            return project::ui(
                &host.alias,
                &entry.checkout,
                "write",
                json!({ "path": relative_path, "content": content, "expectedHash": expected_hash }),
            );
        }
        let root = workspace.resolve_worktree(&worktree_path)?;
        Ok(write_text(
            &root,
            &relative_path,
            &content,
            expected_hash.as_deref(),
        )?)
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
        if remote
            .workspace_for_key(&worktree_path)
            .map_err(AppError::TaskFailed)?
            .is_some()
        {
            return Err(AppError::ChangeRefused(
                "This path is on the SSH host, not in the local file manager.",
            ));
        }
        let root = workspace.resolve_worktree(&worktree_path)?;
        let target = resolve_inside(&root, &relative_path)?;
        let folder = if target.is_dir() {
            target
        } else {
            target
                .parent()
                .map_or_else(|| root.clone(), std::path::Path::to_path_buf)
        };
        open::that(&folder).map_err(|source| {
            AppError::from(FilesError::Io {
                path: folder.display().to_string(),
                source,
            })
        })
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
        if let Some((host, entry)) = remote.workspace_for_key(&worktree_path).map_err(AppError::TaskFailed)? {
            return project::ui(&host.alias, &entry.checkout, "search", json!({ "directory": directory, "query": query, "includeIgnored": include_ignored, "includeHidden": include_hidden }));
        }
        let root = workspace.resolve_worktree(&worktree_path)?;
        Ok(file_navigation::search(
            &root,
            &directory,
            &query,
            include_ignored,
            include_hidden,
        )?)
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
        if let Some((host, entry)) = remote
            .workspace_for_key(&worktree_path)
            .map_err(AppError::TaskFailed)?
        {
            return project::ui(
                &host.alias,
                &entry.checkout,
                "create",
                json!({ "directory": directory, "name": name, "folder": folder }),
            );
        }
        let root = workspace.resolve_worktree(&worktree_path)?;
        Ok(file_navigation::create(&root, &directory, &name, folder)?)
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
        if let Some((host, entry)) = remote
            .workspace_for_key(&worktree_path)
            .map_err(AppError::TaskFailed)?
        {
            return project::ui(
                &host.alias,
                &entry.checkout,
                "rename",
                json!({ "path": relative_path, "name": name }),
            );
        }
        let root = workspace.resolve_worktree(&worktree_path)?;
        Ok(file_navigation::rename_file(&root, &relative_path, &name)?)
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
        if let Some((host, entry)) = remote
            .workspace_for_key(&worktree_path)
            .map_err(AppError::TaskFailed)?
        {
            return project::ui(
                &host.alias,
                &entry.checkout,
                "delete",
                json!({ "path": relative_path }),
            );
        }
        let root = workspace.resolve_worktree(&worktree_path)?;
        Ok(file_navigation::delete_file(&root, &relative_path)?)
    })
    .await
}

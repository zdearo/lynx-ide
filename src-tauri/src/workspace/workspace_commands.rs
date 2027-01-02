use std::sync::Arc;

use tauri::State;

use crate::error::{AppError, IpcError};
use crate::git::worktree_manager::RepoRefs;
use crate::process::blocking_task::run_blocking;
use crate::remote::{RemoteState, workspace_view::PROJECT_PREFIX};
use crate::terminal::terminal_manager::TerminalManager;

use super::linked_folders::LinkedFolderPreview;
use super::workspace_models::{Folder, RemoveWorktreeResult, Repo, WorktreeInfo};
use super::workspace_service::WorkspaceService;
use super::worktree_target::WorktreeTarget;

#[tauri::command]
#[specta::specta]
pub async fn list_repos(
    service: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
) -> Result<Vec<Repo>, IpcError> {
    let service = service.inner().clone();
    let remote = Arc::clone(remote.inner());
    run_blocking(move || {
        let mut local = service.list_repos()?;
        match remote.projects_view(&local) {
            Ok(view) => local.extend(view.repos),
            Err(error) => log::warn!("Could not list SSH projects: {error}"),
        }
        Ok(local)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn add_repo(
    service: State<'_, WorkspaceService>,
    path: String,
    folder_id: Option<String>,
) -> Result<Repo, IpcError> {
    let service = service.inner().clone();
    run_blocking(move || service.add_repo(&path, folder_id.as_deref())).await
}

#[tauri::command]
#[specta::specta]
pub async fn create_project(
    service: State<'_, WorkspaceService>,
    parent_path: String,
    name: String,
    folder_id: Option<String>,
) -> Result<Repo, IpcError> {
    let service = service.inner().clone();
    run_blocking(move || service.create_project(&parent_path, &name, folder_id.as_deref())).await
}

#[tauri::command]
#[specta::specta]
pub async fn clone_project(
    service: State<'_, WorkspaceService>,
    parent_path: String,
    url: String,
    folder_id: Option<String>,
) -> Result<Repo, IpcError> {
    let service = service.inner().clone();
    run_blocking(move || service.clone_project(&parent_path, &url, folder_id.as_deref())).await
}

#[tauri::command]
#[specta::specta]
pub async fn remove_repo(
    service: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    terminals: State<'_, TerminalManager>,
    repo_id: String,
) -> Result<(), IpcError> {
    let service = service.inner().clone();
    let remote = Arc::clone(remote.inner());
    let terminals = terminals.inner().clone();
    run_blocking(move || {
        if repo_id.starts_with(PROJECT_PREFIX) {
            let local = service.list_repos()?;
            remote
                .forget_project(&repo_id, &local, &terminals)
                .map_err(AppError::TaskFailed)?;
        } else {
            service.remove_repo(&repo_id)?;
        }
        use super::sidebar_icons::{self, SidebarIconKind};
        sidebar_icons::forget(&service, SidebarIconKind::Project, &repo_id);
        Ok(())
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn list_worktrees(
    service: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    repo_id: String,
) -> Result<Vec<WorktreeInfo>, IpcError> {
    let service = service.inner().clone();
    let remote = Arc::clone(remote.inner());
    run_blocking(move || {
        let imported = repo_id.starts_with(PROJECT_PREFIX);
        let mut trees = if imported {
            Vec::new()
        } else {
            service.list_worktrees(&repo_id)?
        };
        let local = service.list_repos()?;
        match remote.projects_view(&local) {
            Ok(mut view) => trees.extend(view.worktrees.remove(&repo_id).unwrap_or_default()),
            Err(error) if imported => return Err(AppError::TaskFailed(error)),
            Err(error) => log::warn!("Could not list SSH worktrees: {error}"),
        }
        Ok(trees)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn create_worktree(
    service: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    repo_id: String,
    name: String,
    base_ref: Option<String>,
) -> Result<WorktreeInfo, IpcError> {
    let service = service.inner().clone();
    let remote = Arc::clone(remote.inner());
    run_blocking(move || {
        WorktreeTarget::create_worktree(&service, &remote, repo_id, name, base_ref)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn remove_worktree(
    service: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    terminals: State<'_, TerminalManager>,
    repo_id: String,
    worktree_path: String,
    force: bool,
) -> Result<RemoveWorktreeResult, IpcError> {
    let service = service.inner().clone();
    let remote = Arc::clone(remote.inner());
    let terminals = terminals.inner().clone();
    run_blocking(move || {
        WorktreeTarget::remove_worktree(
            &service,
            &remote,
            &terminals,
            repo_id,
            worktree_path,
            force,
        )
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn repo_refs(
    service: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    repo_id: String,
) -> Result<RepoRefs, IpcError> {
    let service = service.inner().clone();
    let remote = Arc::clone(remote.inner());
    run_blocking(move || {
        if !repo_id.starts_with(PROJECT_PREFIX) {
            return service.repo_refs(&repo_id);
        }
        let local = service.list_repos()?;
        let view = remote.projects_view(&local).map_err(AppError::TaskFailed)?;
        let base = view
            .worktrees
            .get(&repo_id)
            .and_then(|items| items.first())
            .and_then(|item| item.branch.clone())
            .ok_or(AppError::ChangeRefused("Open a named remote branch first."))?;
        Ok(RepoRefs {
            default_base: base.clone(),
            refs: vec![base],
        })
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn list_folders(service: State<'_, WorkspaceService>) -> Result<Vec<Folder>, IpcError> {
    let service = service.inner().clone();
    run_blocking(move || service.list_folders()).await
}

#[tauri::command]
#[specta::specta]
pub async fn create_folder(
    service: State<'_, WorkspaceService>,
    name: String,
    parent_id: Option<String>,
    source_path: Option<String>,
) -> Result<Folder, IpcError> {
    let service = service.inner().clone();
    run_blocking(move || match source_path {
        Some(path) => service.link_folder(&name, parent_id.as_deref(), &path),
        None => service.create_folder(&name, parent_id.as_deref()),
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn preview_linked_folder(
    service: State<'_, WorkspaceService>,
    path: String,
) -> Result<LinkedFolderPreview, IpcError> {
    let service = service.inner().clone();
    run_blocking(move || service.preview_linked_folder(&path)).await
}

/// Reads a linked folder's directory again, past the short cache. True when what is on disk changed.
#[tauri::command]
#[specta::specta]
pub async fn rescan_linked_folder(
    service: State<'_, WorkspaceService>,
    folder_id: String,
) -> Result<bool, IpcError> {
    let service = service.inner().clone();
    run_blocking(move || service.rescan_linked_folder(&folder_id)).await
}

#[tauri::command]
#[specta::specta]
pub async fn unlink_folder(
    service: State<'_, WorkspaceService>,
    folder_id: String,
) -> Result<(), IpcError> {
    let service = service.inner().clone();
    run_blocking(move || service.unlink_folder(&folder_id)).await
}

#[tauri::command]
#[specta::specta]
pub async fn rename_folder(
    service: State<'_, WorkspaceService>,
    folder_id: String,
    name: String,
) -> Result<Folder, IpcError> {
    let service = service.inner().clone();
    run_blocking(move || service.rename_folder(&folder_id, &name)).await
}

#[tauri::command]
#[specta::specta]
pub async fn move_folder(
    service: State<'_, WorkspaceService>,
    folder_id: String,
    parent_id: Option<String>,
) -> Result<(), IpcError> {
    let service = service.inner().clone();
    run_blocking(move || service.move_folder(&folder_id, parent_id.as_deref())).await
}

#[tauri::command]
#[specta::specta]
pub async fn delete_folder(
    service: State<'_, WorkspaceService>,
    folder_id: String,
) -> Result<(), IpcError> {
    let service = service.inner().clone();
    run_blocking(move || {
        service.delete_folder(&folder_id)?;
        use super::sidebar_icons::{self, SidebarIconKind};
        sidebar_icons::forget(&service, SidebarIconKind::Workspace, &folder_id);
        Ok(())
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn set_folder_collapsed(
    service: State<'_, WorkspaceService>,
    folder_id: String,
    collapsed: bool,
) -> Result<(), IpcError> {
    let service = service.inner().clone();
    run_blocking(move || service.set_folder_collapsed(&folder_id, collapsed)).await
}

#[tauri::command]
#[specta::specta]
pub async fn move_repo(
    service: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    repo_id: String,
    folder_id: Option<String>,
) -> Result<(), IpcError> {
    let service = service.inner().clone();
    let remote = Arc::clone(remote.inner());
    run_blocking(move || {
        if repo_id.starts_with(PROJECT_PREFIX) {
            service.validate_project_destination(folder_id.as_deref())?;
            let local = service.list_repos()?;
            return remote
                .move_project(&repo_id, folder_id, &local)
                .map_err(AppError::TaskFailed);
        }
        service.move_repo(&repo_id, folder_id.as_deref())
    })
    .await
}

//! The repositories a bot may read, as Projects lists them: each registered repository, with the folder
//! of its main worktree and of every other worktree.

use std::path::PathBuf;
use std::sync::Arc;

use tauri::{AppHandle, Manager};

use crate::bots::bot_access::{RegisteredRepos, RepoRef};
use crate::remote::RemoteState;

use super::workspace_models::WorktreeInfo;
use super::workspace_service::WorkspaceService;

pub struct RegisteredWorkspaces(pub AppHandle);

impl RegisteredRepos for RegisteredWorkspaces {
    fn repos(&self) -> Vec<RepoRef> {
        let service = self.0.state::<WorkspaceService>();
        let mut repos = service.list_repos().unwrap_or_default();
        if let Some(state) = self.0.try_state::<Arc<RemoteState>>()
            && let Ok(remote) = state.projects_view(&repos)
        {
            repos.extend(remote.repos);
        }
        repos
            .into_iter()
            .map(|repo| RepoRef {
                id: repo.id,
                name: repo.name,
            })
            .collect()
    }

    fn project_worktrees(&self, repo_id: &str) -> Result<Vec<WorktreeInfo>, String> {
        let service = self.0.state::<WorkspaceService>();
        let local = service.list_repos().map_err(|error| error.to_string())?;
        let mut remote = self
            .0
            .try_state::<Arc<RemoteState>>()
            .map(|state| state.projects_view(&local))
            .transpose()?
            .unwrap_or_default();
        let mut worktrees = if local.iter().any(|repo| repo.id == repo_id) {
            service
                .list_worktrees(repo_id)
                .map_err(|error| error.to_string())?
        } else {
            vec![]
        };
        worktrees.extend(remote.worktrees.remove(repo_id).unwrap_or_default());
        Ok(worktrees)
    }

    fn team_worktrees(&self, repo_id: &str) -> Result<Vec<(String, bool)>, String> {
        Ok(self
            .project_worktrees(repo_id)?
            .into_iter()
            .map(|tree| (tree.path, tree.is_main))
            .collect())
    }

    fn folders_of(&self, repo_id: &str) -> Vec<PathBuf> {
        let service = self.0.state::<WorkspaceService>();
        service
            .list_worktrees(repo_id)
            .unwrap_or_default()
            .into_iter()
            .map(|worktree| PathBuf::from(worktree.path))
            .collect()
    }
}

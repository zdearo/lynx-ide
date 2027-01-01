//! The repositories a bot may read, as Projects lists them: each registered repository, with the folder
//! of its main worktree and of every other worktree.

use std::path::PathBuf;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use tauri::{AppHandle, Manager};

use crate::bots::bot_access::{RegisteredRepos, RepoRef};
use crate::remote::RemoteState;

use super::workspace_models::WorktreeInfo;
use super::workspace_service::WorkspaceService;
use super::worktree_target::WorktreeTarget;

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

    fn remote_png(
        &self,
        repo_id: &str,
        relative: &str,
        worktree: Option<&str>,
    ) -> Option<Result<Vec<u8>, String>> {
        let service = self.0.state::<WorkspaceService>();
        let remote = self.0.try_state::<Arc<RemoteState>>()?;
        let mut found = None;
        for tree in self.project_worktrees(repo_id).ok()? {
            let Ok(Some((_, entry))) = remote.workspace_for_key(&tree.path) else {
                continue;
            };
            let folder = entry.checkout.path.trim_end_matches('/').rsplit('/').next();
            if worktree.is_some_and(|name| Some(name) != folder) {
                continue;
            }
            // The host reads it by the same rules as its Files view.
            let Ok(image) = WorktreeTarget::resolve(&service, &remote, &tree.path)
                .and_then(|target| target.read_file_image(relative.to_owned()))
            else {
                continue;
            };
            if found.is_some() {
                return Some(Err(
                    "Esse PNG existe em mais de um worktree. Informe worktree.".into(),
                ));
            }
            found = Some(
                STANDARD
                    .decode(image.data)
                    .map_err(|_| "O host devolveu uma imagem inválida.".to_owned()),
            );
        }
        found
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

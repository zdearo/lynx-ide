use crate::error::AppError;
use crate::remote::{
    RemoteState,
    workspace_view::{self, PROJECT_PREFIX},
};
use crate::terminal::terminal_manager::TerminalManager;
use crate::workspace::workspace_models::{RemoveWorktreeResult, WorktreeInfo};

use super::{WorkspaceService, WorktreeTarget, rpc};
use lynx_server::rpc::Operation;

impl WorktreeTarget {
    pub(crate) fn create_worktree(
        service: &WorkspaceService,
        remote: &RemoteState,
        repo_id: String,
        name: String,
        base_ref: Option<String>,
    ) -> Result<WorktreeInfo, AppError> {
        if !repo_id.starts_with(PROJECT_PREFIX) {
            return service.create_worktree(&repo_id, &name, base_ref.as_deref());
        }
        let local = service.list_repos()?;
        let view = remote.projects_view(&local).map_err(AppError::TaskFailed)?;
        let main = view
            .worktrees
            .get(&repo_id)
            .and_then(|items| items.first())
            .ok_or_else(|| AppError::RepoNotFound(repo_id.clone()))?;
        let Self::Remote(host, source, endpoint) =
            Self::from_key(Some(remote), &main.path, "SSH worktrees are unavailable.")
                .map_err(AppError::TaskFailed)?
        else {
            return Err(AppError::WorktreeNotFound(main.path.clone()));
        };
        let branch = name.trim();
        if base_ref
            .as_deref()
            .is_some_and(|base| Some(base) != source.checkout.branch.as_deref())
        {
            return Err(AppError::ChangeRefused(
                "Choose the current branch of this remote project as the starting point.",
            ));
        }
        let (parent, _) = source
            .checkout
            .path
            .rsplit_once('/')
            .ok_or(AppError::ChangeRefused(
                "This SSH project has no usable parent folder.",
            ))?;
        let slug: String = branch
            .chars()
            .take(80)
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        let suffix = uuid::Uuid::new_v5(
            &uuid::Uuid::NAMESPACE_URL,
            format!("{repo_id}/{branch}").as_bytes(),
        )
        .simple()
        .to_string();
        let path = format!("{parent}/lynx-{slug}-{}", &suffix[..8]);
        let checkout = rpc(
            &endpoint,
            &source,
            Operation::CreateWorktree {
                path,
                branch: branch.to_owned(),
            },
        )?;
        let next = remote
            .remember_related(&host, checkout, *source)
            .map_err(AppError::TaskFailed)?;
        Ok(workspace_view::info(&next, &host, false))
    }

    pub(crate) fn remove_worktree(
        service: &WorkspaceService,
        remote: &RemoteState,
        terminals: &TerminalManager,
        repo_id: String,
        worktree_path: String,
        force: bool,
    ) -> Result<RemoveWorktreeResult, AppError> {
        if let Some(id) = Self::ssh_id(&worktree_path).map_err(AppError::TaskFailed)? {
            let local = service.list_repos()?;
            let view = remote.projects_view(&local).map_err(AppError::TaskFailed)?;
            let item = view
                .worktrees
                .get(&repo_id)
                .and_then(|items| items.iter().find(|item| item.path == worktree_path))
                .ok_or_else(|| AppError::WorktreeNotFound(worktree_path.clone()))?;
            if item.is_main {
                return Err(AppError::CannotRemoveMainWorktree);
            }
            // The host removes the worktree with the same rules as a local one; only
            // once that worked does the app forget its registration of the checkout.
            let Self::Remote(_, entry, endpoint) = Self::from_key(
                Some(remote),
                &worktree_path,
                "SSH worktrees are unavailable.",
            )
            .map_err(AppError::TaskFailed)?
            else {
                return Err(AppError::WorktreeNotFound(worktree_path.clone()));
            };
            let result: RemoveWorktreeResult = rpc(
                &endpoint,
                &entry,
                Operation::RemoveWorktree {
                    force,
                    merged_head: None,
                },
            )?;
            remote
                .forget_worktree_key(id, terminals)
                .map_err(AppError::TaskFailed)?;
            return Ok(result);
        }
        service.remove_worktree(&repo_id, &worktree_path, force)
    }
}

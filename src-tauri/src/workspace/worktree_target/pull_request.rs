use lynx_server::rpc::Operation;

use super::WorkspaceService;
use super::{WorktreeTarget, rpc};
use crate::error::AppError;
use crate::workspace::workspace_models::RemoveWorktreeResult;

use lynx_core::pull_request::github_remote::{CreateRemoteRequest, create_remote};
use lynx_core::pull_request::pull_request_actions::{
    MergeMethod, PullRequestAction, merge_methods, run_action,
};
use lynx_core::pull_request::pull_request_create::{
    CreatePullRequestRequest, CreatedPullRequest, PullRequestForm, create, form,
};
use lynx_core::pull_request::pull_request_discussion::{
    Discussion, add_comment, read as read_discussion, reply_to_thread, set_thread_resolved,
};
use lynx_core::pull_request::pull_request_draft::{DraftedPullRequest, draft};
use lynx_core::pull_request::pull_request_files::{PullRequestFilePage, read as read_files};
use lynx_core::pull_request::pull_request_logs::{CheckLog, read as read_check_log};
use lynx_core::pull_request::pull_request_lookup::{PullRequest, PullRequestState, lookup};

use lynx_core::changes::draft_preferences::CommitMessageAgent;

impl WorktreeTarget {
    pub(crate) fn get_pull_request(&self) -> Result<Option<PullRequest>, AppError> {
        match self {
            Self::Local(root) => lookup(root).map_err(AppError::from),
            Self::Remote(_, entry, endpoint) => rpc(endpoint, entry, Operation::Pr),
        }
    }

    pub(crate) fn clean_up_merged_worktree(
        &self,
        repo_id: String,
        workspace: &WorkspaceService,
        worktree_path: &str,
    ) -> Result<RemoveWorktreeResult, AppError> {
        match self {
            Self::Local(root) => {
                let pull_request = lookup(root)
                    .map_err(AppError::from)?
                    .filter(|pr| pr.state == PullRequestState::Merged && !pr.head_sha.is_empty())
                    .ok_or(AppError::ChangeRefused("the pull request is not merged"))?;
                workspace.remove_merged_worktree(&repo_id, worktree_path, &pull_request.head_sha)
            }
            Self::Remote(..) => Err(AppError::ChangeRefused(
                "Use Projects to forget this SSH worktree without deleting its files.",
            )),
        }
    }

    pub(crate) fn create_github_remote(
        &self,
        request: CreateRemoteRequest,
    ) -> Result<(), AppError> {
        match self {
            Self::Local(root) => create_remote(root, &request).map_err(AppError::from),
            Self::Remote(..) => Err(AppError::ChangeRefused(
                "Configure your repository’s GitHub origin on the SSH host first.",
            )),
        }
    }

    pub(crate) fn get_pull_request_form(&self) -> Result<PullRequestForm, AppError> {
        match self {
            Self::Local(root) => form(root).map_err(AppError::from),
            Self::Remote(_, entry, endpoint) => rpc(endpoint, entry, Operation::PrForm),
        }
    }

    pub(crate) fn draft_pull_request_text(
        &self,
        base: String,
        agent: CommitMessageAgent,
        style: &str,
    ) -> Result<DraftedPullRequest, AppError> {
        match self {
            Self::Local(root) => draft(root, agent, style, &base).map_err(AppError::from),
            Self::Remote(..) => Err(AppError::ChangeRefused(
                "Agent-generated pull request text is unavailable for SSH worktrees.",
            )),
        }
    }

    pub(crate) fn create_pull_request(
        &self,
        request: CreatePullRequestRequest,
    ) -> Result<CreatedPullRequest, AppError> {
        match self {
            Self::Local(root) => create(root, &request).map_err(AppError::from),
            Self::Remote(_, entry, endpoint) => {
                rpc(endpoint, entry, Operation::CreatePr { request })
            }
        }
    }

    pub(crate) fn get_merge_methods(&self) -> Result<Vec<MergeMethod>, AppError> {
        match self {
            Self::Local(root) => merge_methods(root).map_err(AppError::from),
            Self::Remote(_, entry, endpoint) => rpc(endpoint, entry, Operation::MergeMethods),
        }
    }

    pub(crate) fn run_pull_request_action(
        &self,
        number: u32,
        action: PullRequestAction,
        expected_head: Option<String>,
    ) -> Result<(), AppError> {
        match self {
            Self::Local(root) => run_action(root, number, &action).map_err(AppError::from),
            Self::Remote(_, entry, endpoint) => rpc(
                endpoint,
                entry,
                Operation::PrAction {
                    number,
                    action,
                    head: expected_head,
                },
            ),
        }
    }

    pub(crate) fn get_pull_request_files(
        &self,
        number: u32,
        head: String,
        page: u32,
    ) -> Result<PullRequestFilePage, AppError> {
        match self {
            Self::Local(root) => read_files(root, number, &head, page).map_err(AppError::from),
            Self::Remote(_, entry, endpoint) => {
                rpc(endpoint, entry, Operation::PrFiles { number, head, page })
            }
        }
    }

    pub(crate) fn get_pull_request_discussion(&self, number: u32) -> Result<Discussion, AppError> {
        match self {
            Self::Local(root) => read_discussion(root, number).map_err(AppError::from),
            Self::Remote(_, entry, endpoint) => {
                rpc(endpoint, entry, Operation::PrDiscussion { number })
            }
        }
    }

    pub(crate) fn comment_on_pull_request(
        &self,
        number: u32,
        body: String,
    ) -> Result<(), AppError> {
        match self {
            Self::Local(root) => add_comment(root, number, &body).map_err(AppError::from),
            Self::Remote(_, entry, endpoint) => {
                rpc(endpoint, entry, Operation::PrComment { number, body })
            }
        }
    }

    pub(crate) fn reply_to_review_thread(
        &self,
        thread_id: String,
        body: String,
    ) -> Result<(), AppError> {
        match self {
            Self::Local(root) => reply_to_thread(root, &thread_id, &body).map_err(AppError::from),
            Self::Remote(_, entry, endpoint) => rpc(
                endpoint,
                entry,
                Operation::Reply {
                    thread: thread_id,
                    body,
                },
            ),
        }
    }

    pub(crate) fn resolve_review_thread(
        &self,
        thread_id: String,
        resolved: bool,
    ) -> Result<(), AppError> {
        match self {
            Self::Local(root) => {
                set_thread_resolved(root, &thread_id, resolved).map_err(AppError::from)
            }
            Self::Remote(_, entry, endpoint) => rpc(
                endpoint,
                entry,
                Operation::Resolve {
                    thread: thread_id,
                    resolved,
                },
            ),
        }
    }

    pub(crate) fn get_check_log(
        &self,
        details_url: String,
        failed_only: bool,
    ) -> Result<CheckLog, AppError> {
        match self {
            Self::Local(root) => {
                read_check_log(root, &details_url, failed_only).map_err(AppError::from)
            }
            Self::Remote(_, entry, endpoint) => rpc(
                endpoint,
                entry,
                Operation::CheckLog {
                    details_url,
                    failed_only,
                },
            ),
        }
    }
}

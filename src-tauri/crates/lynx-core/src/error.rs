use crate::changes::commit_message_draft::DraftError;
use crate::files::files_error::FilesError;
use crate::git::GitError;
use crate::pull_request::github_remote::GitHubRemoteError;
use crate::pull_request::pull_request_create::CreatePullRequestError;
use crate::pull_request::pull_request_lookup::PullRequestError;

#[derive(Debug, thiserror::Error)]
pub enum WorktreeError {
    #[error(transparent)]
    Git(#[from] GitError),
    #[error(transparent)]
    Files(#[from] FilesError),
    #[error(transparent)]
    CommitDraft(#[from] DraftError),
    #[error(transparent)]
    PullRequest(#[from] PullRequestError),
    #[error(transparent)]
    GitHubRemote(#[from] GitHubRemoteError),
    #[error(transparent)]
    CreatePullRequest(#[from] CreatePullRequestError),
    #[error("{0}")]
    InvalidCommit(&'static str),
    #[error("{0}")]
    PushUnavailable(&'static str),
    #[error("{0}")]
    ChangeRefused(&'static str),
    #[error("background task failed: {0}")]
    TaskFailed(String),
}

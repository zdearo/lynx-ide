use lynx_core::watching::{self, ChangeSnapshot};
use serde_json::{Value, json};

use super::{WorktreeTarget, ssh_git, ssh_ui};
use crate::changes::LastCommitMessage;
use crate::error::AppError;
use crate::remote::RemoteState;

use lynx_core::changes::branch_sync::{
    BranchSync, PullKind, fetch, force_push_with_lease, pull, push, read as read_branch_sync,
};
use lynx_core::changes::change_discard::discard;
use lynx_core::changes::change_staging::{stage, stage_many, unstage};
use lynx_core::changes::commit_changes::{CommitMode, build_message, commit, last_message};
use lynx_core::changes::commit_history::{
    CommitEntry, CommitFile, list as list_history, list_files,
};
use lynx_core::changes::commit_message_draft::{DraftedMessage, draft_message};
use lynx_core::changes::file_diff::{DiffSource, FileDiff, read_diff};

use lynx_core::changes::draft_preferences::CommitMessageAgent;

impl WorktreeTarget {
    pub(crate) fn read_file_diff(
        &self,
        relative_path: String,
        original_path: Option<String>,
        source: DiffSource,
    ) -> Result<FileDiff, AppError> {
        match self {
            Self::Local(root) => read_diff(root, &relative_path, original_path.as_deref(), &source)
                .map_err(AppError::from),
            Self::Remote(host, entry) => ssh_ui(
                host,
                entry,
                "diff",
                json!({ "path": relative_path, "originalPath": original_path, "source": source }),
            ),
        }
    }

    pub(crate) fn stage_change(&self, relative_path: String) -> Result<(), AppError> {
        match self {
            Self::Local(root) => stage(root, &relative_path).map_err(AppError::from),
            Self::Remote(host, entry) => {
                ssh_ui(host, entry, "stage", json!({ "paths": [relative_path] }))
            }
        }
    }

    pub(crate) fn unstage_change(
        &self,
        relative_path: String,
        original_path: Option<String>,
    ) -> Result<(), AppError> {
        match self {
            Self::Local(root) => {
                unstage(root, &relative_path, original_path.as_deref()).map_err(AppError::from)
            }
            Self::Remote(host, entry) => {
                let paths = std::iter::once(relative_path)
                    .chain(original_path)
                    .collect::<Vec<_>>();
                ssh_ui(host, entry, "unstage", json!({ "paths": paths }))
            }
        }
    }

    pub(crate) fn commit_changes(
        &self,
        summary: String,
        description: String,
        amend: bool,
        allow_pushed: bool,
    ) -> Result<(), AppError> {
        match self {
            Self::Local(root) => {
                let mode = if amend {
                    CommitMode::Amend { allow_pushed }
                } else {
                    CommitMode::New
                };
                commit(root, &summary, &description, mode).map_err(AppError::from)
            }
            Self::Remote(host, entry) => {
                let message = build_message(&summary, &description)?;
                ssh_git(
                    host,
                    entry,
                    "commit",
                    json!({ "message": message, "amend": amend, "allowPushed": allow_pushed }),
                )
            }
        }
    }

    pub(crate) fn get_last_commit_message(&self) -> Result<LastCommitMessage, AppError> {
        match self {
            Self::Local(root) => {
                let (summary, description) = last_message(root)?;
                Ok(LastCommitMessage {
                    summary,
                    description,
                })
            }
            Self::Remote(host, entry) => ssh_git(host, entry, "lastMessage", json!({})),
        }
    }

    pub(crate) fn draft_commit_message(
        &self,
        agent: CommitMessageAgent,
        style: &str,
    ) -> Result<DraftedMessage, AppError> {
        match self {
            Self::Local(root) => draft_message(root, agent, style).map_err(AppError::from),
            Self::Remote(..) => Err(AppError::ChangeRefused(
                "Remote commit-message drafting is not available in Lynx yet.",
            )),
        }
    }

    pub(crate) fn stage_changes(&self, relative_paths: Vec<String>) -> Result<(), AppError> {
        match self {
            Self::Local(root) => stage_many(root, &relative_paths).map_err(AppError::from),
            Self::Remote(host, entry) => {
                ssh_ui(host, entry, "stage", json!({ "paths": relative_paths }))
            }
        }
    }

    pub(crate) fn get_branch_sync(&self) -> Result<BranchSync, AppError> {
        match self {
            Self::Local(root) => read_branch_sync(root).map_err(AppError::from),
            Self::Remote(host, entry) => ssh_git(host, entry, "branch", json!({})),
        }
    }

    pub(crate) fn push_branch(&self) -> Result<(), AppError> {
        match self {
            Self::Local(root) => push(root).map_err(AppError::from),
            Self::Remote(host, entry) => ssh_git(host, entry, "push", json!({})),
        }
    }

    pub(crate) fn list_commits(&self, limit: u32) -> Result<Vec<CommitEntry>, AppError> {
        match self {
            Self::Local(root) => list_history(root, limit).map_err(AppError::from),
            Self::Remote(host, entry) => ssh_ui(host, entry, "history", json!({ "limit": limit })),
        }
    }

    pub(crate) fn discard_changes(&self, relative_paths: Vec<String>) -> Result<(), AppError> {
        match self {
            Self::Local(root) => discard(root, &relative_paths).map_err(AppError::from),
            Self::Remote(..) => Err(AppError::ChangeRefused(
                "Discard through the terminal on the SSH host. Lynx did not alter these files.",
            )),
        }
    }

    pub(crate) fn list_commit_files(&self, hash: String) -> Result<Vec<CommitFile>, AppError> {
        match self {
            Self::Local(root) => list_files(root, &hash).map_err(AppError::from),
            Self::Remote(host, entry) => {
                ssh_ui(host, entry, "commitFiles", json!({ "hash": hash }))
            }
        }
    }

    pub(crate) fn fetch_remote(&self) -> Result<(), AppError> {
        match self {
            Self::Local(root) => fetch(root).map_err(AppError::from),
            Self::Remote(host, entry) => ssh_git(host, entry, "fetch", json!({})),
        }
    }

    pub(crate) fn pull_branch(&self, kind: PullKind) -> Result<(), AppError> {
        match self {
            Self::Local(root) => pull(root, kind).map_err(AppError::from),
            Self::Remote(host, entry) => ssh_git(host, entry, "pull", json!({ "kind": kind })),
        }
    }

    pub(crate) fn force_push_branch(&self) -> Result<(), AppError> {
        match self {
            Self::Local(root) => force_push_with_lease(root).map_err(AppError::from),
            Self::Remote(host, entry) => ssh_git(host, entry, "forcePush", json!({})),
        }
    }

    pub(crate) fn read_changes(&self) -> Result<ChangeSnapshot, AppError> {
        match self {
            Self::Local(root) => Ok(watching::read_changes(root)?),
            Self::Remote(host, entry) => {
                #[derive(serde::Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct Snapshot {
                    status: String,
                    head: Option<String>,
                    staged_counts: String,
                    unstaged_counts: String,
                }

                let snapshot: Snapshot = ssh_ui(host, entry, "status", Value::Null)?;
                Ok(watching::parse_changes(
                    &snapshot.status,
                    snapshot.head,
                    &snapshot.staged_counts,
                    &snapshot.unstaged_counts,
                ))
            }
        }
    }

    /// A poll checks the registration again so forgetting a host or checkout revokes the watch.
    pub(crate) fn poll_changes(
        remote: &RemoteState,
        key: &str,
    ) -> Result<ChangeSnapshot, AppError> {
        match Self::from_key(Some(remote), key, "SSH worktrees are unavailable.")
            .map_err(AppError::TaskFailed)?
        {
            target @ Self::Remote(..) => target.read_changes(),
            Self::Local(_) => Err(AppError::WorktreeNotFound(key.to_owned())),
        }
    }
}

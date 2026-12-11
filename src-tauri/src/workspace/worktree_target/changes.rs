use lynx_core::watching::{self, ChangeSnapshot};
use lynx_server::rpc::Operation;

use super::{WorktreeTarget, rpc};
use crate::changes::LastCommitMessage;
use crate::error::AppError;
use crate::remote::RemoteState;

use lynx_core::changes::branch_sync::{
    BranchSync, PullKind, fetch, force_push_with_lease, pull, push, read as read_branch_sync,
};
use lynx_core::changes::change_discard::discard;
use lynx_core::changes::change_staging::{stage, stage_many, unstage};
use lynx_core::changes::commit_changes::{CommitMode, commit, last_message};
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
            Self::Remote(_, entry, endpoint) => rpc(
                endpoint,
                entry,
                Operation::Diff {
                    path: relative_path,
                    original_path,
                    source,
                },
            ),
        }
    }

    pub(crate) fn stage_change(&self, relative_path: String) -> Result<(), AppError> {
        match self {
            Self::Local(root) => stage(root, &relative_path).map_err(AppError::from),
            Self::Remote(_, entry, endpoint) => rpc(
                endpoint,
                entry,
                Operation::Stage {
                    paths: vec![relative_path],
                },
            ),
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
            Self::Remote(_, entry, endpoint) => rpc(
                endpoint,
                entry,
                Operation::Unstage {
                    path: relative_path,
                    original_path,
                },
            ),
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
            Self::Remote(_, entry, endpoint) => rpc(
                endpoint,
                entry,
                Operation::Commit {
                    summary,
                    description,
                    amend,
                    allow_pushed,
                },
            ),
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
            Self::Remote(_, entry, endpoint) => rpc(endpoint, entry, Operation::LastMessage),
        }
    }

    pub(crate) fn draft_commit_message(
        &self,
        agent: CommitMessageAgent,
        style: &str,
    ) -> Result<DraftedMessage, AppError> {
        match self {
            Self::Local(root) => draft_message(root, agent, style).map_err(AppError::from),
            Self::Remote(_, entry, endpoint) => rpc(
                endpoint,
                entry,
                Operation::DraftCommit {
                    agent,
                    style: style.to_owned(),
                },
            ),
        }
    }

    pub(crate) fn stage_changes(&self, relative_paths: Vec<String>) -> Result<(), AppError> {
        match self {
            Self::Local(root) => stage_many(root, &relative_paths).map_err(AppError::from),
            Self::Remote(_, entry, endpoint) => rpc(
                endpoint,
                entry,
                Operation::Stage {
                    paths: relative_paths,
                },
            ),
        }
    }

    pub(crate) fn get_branch_sync(&self) -> Result<BranchSync, AppError> {
        match self {
            Self::Local(root) => read_branch_sync(root).map_err(AppError::from),
            Self::Remote(_, entry, endpoint) => rpc(endpoint, entry, Operation::Branch),
        }
    }

    pub(crate) fn push_branch(&self) -> Result<(), AppError> {
        match self {
            Self::Local(root) => push(root).map_err(AppError::from),
            Self::Remote(_, entry, endpoint) => rpc(endpoint, entry, Operation::Push),
        }
    }

    pub(crate) fn list_commits(&self, limit: u32) -> Result<Vec<CommitEntry>, AppError> {
        match self {
            Self::Local(root) => list_history(root, limit).map_err(AppError::from),
            Self::Remote(_, entry, endpoint) => rpc(endpoint, entry, Operation::History { limit }),
        }
    }

    pub(crate) fn discard_changes(&self, relative_paths: Vec<String>) -> Result<(), AppError> {
        match self {
            Self::Local(root) => discard(root, &relative_paths).map_err(AppError::from),
            Self::Remote(_, entry, endpoint) => rpc(
                endpoint,
                entry,
                Operation::Discard {
                    paths: relative_paths,
                },
            ),
        }
    }

    /// Saves a long prompt where this worktree's terminals can read it: a local temp file
    /// here, a file on the host for a remote worktree.
    pub(crate) fn prepare_agent_prompt(&self, prompt: &str) -> Result<String, AppError> {
        match self {
            Self::Local(_) => {
                let path = crate::agents::agent_prompt_file::write(prompt)?;
                Ok(path.to_string_lossy().into_owned())
            }
            Self::Remote(_, _, endpoint) => {
                let value: serde_json::Value = endpoint
                    .call(lynx_server::rpc::Request::PreparePrompt {
                        text: prompt.to_owned(),
                    })
                    .map_err(|error| {
                        let kind = match &error {
                            crate::remote::server_connection::ConnectionError::Rpc(failure) => {
                                match failure.kind {
                                    lynx_server::rpc::FailureKind::ChangeRefused => {
                                        crate::error::IpcErrorKind::ChangeRefused
                                    }
                                    _ => crate::error::IpcErrorKind::Internal,
                                }
                            }
                            _ => crate::error::IpcErrorKind::Internal,
                        };
                        AppError::RemoteWorktree {
                            kind,
                            message: error.to_string(),
                        }
                    })?;
                value
                    .get("path")
                    .and_then(|path| path.as_str())
                    .map(str::to_owned)
                    .ok_or_else(|| {
                        AppError::RemoteWorktree {
                            kind: crate::error::IpcErrorKind::Internal,
                            message: "The host did not return a prompt path".to_owned(),
                        }
                    })
            }
        }
    }

    pub(crate) fn list_commit_files(&self, hash: String) -> Result<Vec<CommitFile>, AppError> {
        match self {
            Self::Local(root) => list_files(root, &hash).map_err(AppError::from),
            Self::Remote(_, entry, endpoint) => {
                rpc(endpoint, entry, Operation::CommitFiles { hash })
            }
        }
    }

    pub(crate) fn fetch_remote(&self) -> Result<(), AppError> {
        match self {
            Self::Local(root) => fetch(root).map_err(AppError::from),
            Self::Remote(_, entry, endpoint) => rpc(endpoint, entry, Operation::Fetch),
        }
    }

    pub(crate) fn pull_branch(&self, kind: PullKind) -> Result<(), AppError> {
        match self {
            Self::Local(root) => pull(root, kind).map_err(AppError::from),
            Self::Remote(_, entry, endpoint) => rpc(endpoint, entry, Operation::Pull { kind }),
        }
    }

    pub(crate) fn force_push_branch(&self) -> Result<(), AppError> {
        match self {
            Self::Local(root) => force_push_with_lease(root).map_err(AppError::from),
            Self::Remote(_, entry, endpoint) => rpc(endpoint, entry, Operation::ForcePush),
        }
    }

    pub(crate) fn read_changes(&self) -> Result<ChangeSnapshot, AppError> {
        match self {
            Self::Local(root) => Ok(watching::read_changes(root)?),
            Self::Remote(_, entry, endpoint) => rpc(endpoint, entry, Operation::Status),
        }
    }

    /// Reads through a fresh resolution, so forgetting a host or checkout revokes the read:
    /// the watcher on the host stopped, and this is only the safety-net re-read.
    pub(crate) fn read_changes_for_key(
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

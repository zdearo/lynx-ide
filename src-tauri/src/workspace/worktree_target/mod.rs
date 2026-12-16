//! Resolves a worktree's UI key before choosing how to run an operation.

mod changes;
mod files;
mod projects;
mod pull_request;
mod roles;
mod worker;

use std::path::PathBuf;
use std::sync::Arc;

use lynx_server::rpc::{FailureKind, Operation, Request};
use tauri::{AppHandle, Manager};

use crate::error::AppError;
use crate::remote::{
    RemoteState, RemoteWorkspace,
    hosts::RemoteHost,
    server_connection::{ConnectionError, Endpoint},
    workspace_view::worktree_id_for_key,
};

use super::workspace_service::WorkspaceService;

pub(crate) enum WorktreeTarget {
    Local(PathBuf),
    Remote(RemoteHost, Box<RemoteWorkspace>, Arc<Endpoint>),
}

impl WorktreeTarget {
    /// The commands for worktree contents require a registered local worktree.
    pub(crate) fn resolve(
        workspace: &WorkspaceService,
        remote: &RemoteState,
        key: &str,
    ) -> Result<Self, AppError> {
        match Self::from_key(Some(remote), key, "SSH worktrees are unavailable.")
            .map_err(AppError::TaskFailed)?
        {
            Self::Local(_) => workspace.resolve_worktree(key).map(Self::Local),
            remote => Ok(remote),
        }
    }

    /// Callers that already have a local path keep it as provided.
    pub(crate) fn from_key(
        remote: Option<&RemoteState>,
        key: &str,
        unavailable: &str,
    ) -> Result<Self, String> {
        let registered = match remote {
            Some(remote) => remote
                .workspace_for_key(key)?
                .map(|(host, checkout)| {
                    remote
                        .endpoint(&host)
                        .map(|endpoint| (host, checkout, endpoint))
                })
                .transpose()?,
            None if Self::ssh_id(key)?.is_some() => return Err(unavailable.to_owned()),
            None => None,
        };
        Ok(match registered {
            Some((host, checkout, endpoint)) => Self::Remote(host, Box::new(checkout), endpoint),
            None => Self::Local(PathBuf::from(key)),
        })
    }

    pub(crate) fn for_app(app: &AppHandle, key: &str) -> Result<Self, String> {
        let remote = app.try_state::<Arc<RemoteState>>();
        Self::from_key(
            remote.as_deref().map(Arc::as_ref),
            key,
            "SSH worktrees are unavailable.",
        )
    }

    /// Recognize even a stale or malformed SSH key when handling an existing session.
    pub(crate) fn is_ssh_key(key: &str) -> bool {
        key.starts_with("lynx-ssh:")
    }

    /// Validate a key for operations that work on the registry itself.
    pub(crate) fn ssh_id(key: &str) -> Result<Option<&str>, String> {
        worktree_id_for_key(key)
    }
}

fn rpc<T: serde::de::DeserializeOwned>(
    endpoint: &Endpoint,
    checkout: &RemoteWorkspace,
    operation: Operation,
) -> Result<T, AppError> {
    use crate::error::IpcErrorKind as Ipc;
    endpoint
        .call(Request::Worktree {
            checkout: checkout.checkout.clone(),
            operation,
        })
        .map_err(|error| {
            let kind = match &error {
                ConnectionError::Rpc(failure) => match failure.kind {
                    FailureKind::Git => Ipc::Git,
                    FailureKind::ChangeRefused => Ipc::ChangeRefused,
                    FailureKind::InvalidCommit => Ipc::InvalidCommit,
                    FailureKind::PushUnavailable => Ipc::PushUnavailable,
                    FailureKind::GhNotInstalled => Ipc::GhNotInstalled,
                    FailureKind::GhNotLoggedIn => Ipc::GhNotLoggedIn,
                    FailureKind::GhNoRemote => Ipc::GhNoRemote,
                    FailureKind::GitHub => Ipc::GitHub,
                    FailureKind::PullRequest => Ipc::PullRequest,
                    FailureKind::InvalidPullRequest => Ipc::InvalidPullRequest,
                    FailureKind::PullRequestExists => Ipc::PullRequestExists,
                    FailureKind::NoDifference => Ipc::NoDifference,
                    FailureKind::InvalidPath => Ipc::InvalidPath,
                    FailureKind::PathNotFound => Ipc::PathNotFound,
                    FailureKind::NotADirectory => Ipc::NotADirectory,
                    FailureKind::NotAFile => Ipc::NotAFile,
                    FailureKind::FileTooLarge => Ipc::FileTooLarge,
                    FailureKind::BinaryFile => Ipc::BinaryFile,
                    FailureKind::FileChanged => Ipc::FileChanged,
                    FailureKind::FileSystem => Ipc::FileSystem,
                    FailureKind::WorktreeHasChanges => Ipc::WorktreeHasChanges,
                    FailureKind::CommitDraft => Ipc::CommitDraft,
                    FailureKind::Internal => Ipc::Internal,
                },
                _ => Ipc::Internal,
            };
            AppError::RemoteWorktree {
                kind,
                message: error.to_string(),
            }
        })
}

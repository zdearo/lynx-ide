//! Resolves a worktree's UI key before choosing how to run an operation.

mod changes;
mod files;
mod projects;
mod pull_request;
mod worker;

use std::path::PathBuf;
use std::sync::Arc;

use tauri::{AppHandle, Manager};

use crate::error::AppError;
use crate::remote::{
    RemoteState, RemoteWorkspace, hosts::RemoteHost, workspace_view::worktree_id_for_key,
};

use super::workspace_service::WorkspaceService;

pub(crate) enum WorktreeTarget {
    Local(PathBuf),
    Remote(RemoteHost, Box<RemoteWorkspace>),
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
            Some(remote) => remote.workspace_for_key(key)?,
            None if Self::ssh_id(key)?.is_some() => return Err(unavailable.to_owned()),
            None => None,
        };
        Ok(match registered {
            Some((host, checkout)) => Self::Remote(host, Box::new(checkout)),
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

fn ssh_ui<T: serde::de::DeserializeOwned>(
    host: &RemoteHost,
    checkout: &RemoteWorkspace,
    action: &'static str,
    args: serde_json::Value,
) -> Result<T, AppError> {
    crate::remote::project::ui(&host.alias, &checkout.checkout, action, args)
}

fn ssh_git<T: serde::de::DeserializeOwned>(
    host: &RemoteHost,
    checkout: &RemoteWorkspace,
    action: &'static str,
    args: serde_json::Value,
) -> Result<T, AppError> {
    crate::remote::project::git(&host.alias, &checkout.checkout, action, args)
}

//! GUI management. Tools cannot grant a node trust in instructions from a worktree.
use std::sync::Arc;

use lynx_core::agents::{role_profile::RoleProfile, startup_context};
use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, State};
use tauri_specta::Event;

use crate::error::{AppError, IpcError};
use crate::process::blocking_task::run_blocking;
use crate::remote::RemoteState;
use crate::workspace::{workspace_service::WorkspaceService, worktree_target::WorktreeTarget};

use super::{team_error::TeamError, team_events::TeamChanged, team_service::TeamService};

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RolePicker {
    profiles: Vec<String>,
    selected: Option<String>,
    approved_revision: Option<String>,
}

fn target(
    team: &TeamService,
    workspace: &WorkspaceService,
    remote: &RemoteState,
    id: &str,
) -> Result<WorktreeTarget, AppError> {
    let member = team.member(id)?;
    let harness = member.harness.ok_or(TeamError::BotRole)?;
    if !startup_context::supported(harness) {
        return Err(AppError::TaskFailed(
            "This agent does not support Lynx role profiles at startup.".to_owned(),
        ));
    }
    WorktreeTarget::resolve(workspace, remote, &member.worktree)
}

#[tauri::command]
#[specta::specta]
pub async fn team_role_profiles(
    team: State<'_, Arc<TeamService>>,
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    member: String,
) -> Result<RolePicker, IpcError> {
    let (team, workspace, remote) = (
        Arc::clone(&team),
        workspace.inner().clone(),
        Arc::clone(&remote),
    );
    run_blocking(move || {
        let target = target(&team, &workspace, &remote, &member)?;
        let approved = team.role_selection(&member)?;
        let (selected, approved_revision) = approved.unzip();
        Ok(RolePicker {
            profiles: target.role_profiles()?,
            selected,
            approved_revision,
        })
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn team_read_role_profile(
    team: State<'_, Arc<TeamService>>,
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    member: String,
    id: String,
) -> Result<RoleProfile, IpcError> {
    let (team, workspace, remote) = (
        Arc::clone(&team),
        workspace.inner().clone(),
        Arc::clone(&remote),
    );
    run_blocking(move || target(&team, &workspace, &remote, &member)?.role_profile(id)).await
}

#[tauri::command]
#[specta::specta]
pub async fn team_save_role_profile(
    team: State<'_, Arc<TeamService>>,
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    member: String,
    id: String,
    instructions: String,
    expected: Option<String>,
) -> Result<RoleProfile, IpcError> {
    let (team, workspace, remote) = (
        Arc::clone(&team),
        workspace.inner().clone(),
        Arc::clone(&remote),
    );
    run_blocking(move || {
        target(&team, &workspace, &remote, &member)?.save_role_profile(id, instructions, expected)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn team_use_role_profile(
    app: AppHandle,
    team: State<'_, Arc<TeamService>>,
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    member: String,
    id: Option<String>,
    revision: Option<String>,
) -> Result<(), IpcError> {
    let (team, workspace, remote) = (
        Arc::clone(&team),
        workspace.inner().clone(),
        Arc::clone(&remote),
    );
    run_blocking(move || {
        if id.is_some() != revision.is_some() {
            return Err(AppError::TaskFailed(
                "Select a role and approve its current revision.".to_owned(),
            ));
        }
        if let (Some(id), Some(revision)) = (id.as_deref(), revision.as_deref()) {
            let profile =
                target(&team, &workspace, &remote, &member)?.role_profile(id.to_owned())?;
            if profile.revision != revision {
                return Err(AppError::TaskFailed(
                    "The role changed. Review its current instructions before applying it."
                        .to_owned(),
                ));
            }
            team.set_role_profile(&member, Some((id, revision)))?;
        } else {
            team.set_role_profile(&member, None)?;
        }
        Ok(())
    })
    .await?;
    let _ = TeamChanged {}.emit(&app);
    Ok(())
}

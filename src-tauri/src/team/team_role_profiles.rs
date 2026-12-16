//! GUI management. Tools cannot grant a node trust in instructions from a worktree.
use std::sync::Arc;

use lynx_core::agents::startup_context;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, State};
use tauri_specta::Event;

use crate::error::{AppError, IpcError};
use crate::process::blocking_task::run_blocking;
use crate::remote::RemoteState;
use crate::workspace::{workspace_service::WorkspaceService, worktree_target::WorktreeTarget};

use super::{
    role_catalog::{RoleScope, RoleSummary, TeamRoleProfile, managed_id, new_catalog_profile},
    team_error::TeamError,
    team_events::TeamChanged,
    team_service::TeamService,
};

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RolePicker {
    profiles: Vec<RoleSummary>,
    selected: Option<String>,
    approved_revision: Option<String>,
    project_available: bool,
}

#[derive(Debug, Deserialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RoleEdit {
    Create {
        name: String,
        instructions: String,
        scope: RoleScope,
    },
    Update {
        id: String,
        name: String,
        instructions: String,
        expected: String,
    },
}

fn worktree(team: &TeamService, id: &str) -> Result<String, AppError> {
    let member = team.member(id)?;
    let harness = member.harness.ok_or(TeamError::BotRole)?;
    if !startup_context::supported(harness) {
        return Err(AppError::ChangeRefused(
            "This agent does not support Lynx role profiles at startup.",
        ));
    }
    Ok(member.worktree)
}

fn read_profile(
    workspace: &WorkspaceService,
    remote: &RemoteState,
    worktree: &str,
    id: String,
) -> Result<TeamRoleProfile, AppError> {
    if managed_id(&id) {
        let project = workspace.role_project_id(Some(remote), worktree)?;
        workspace
            .database()
            .catalog_role(project.as_deref(), &id)?
            .ok_or(AppError::ChangeRefused(
                "This role isn't available in this project.",
            ))
    } else {
        read_portable(workspace, remote, worktree, id)
    }
}

fn read_portable(
    workspace: &WorkspaceService,
    remote: &RemoteState,
    worktree: &str,
    id: String,
) -> Result<TeamRoleProfile, AppError> {
    Ok(WorktreeTarget::resolve(workspace, remote, worktree)?
        .role_profile(id)?
        .into())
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
        let worktree = worktree(&team, &member)?;
        let project = workspace.role_project_id(Some(&remote), &worktree)?;
        let mut profiles = workspace.database().catalog_roles(project.as_deref())?;
        // An old/offline SSH server may not list portable files. Catalog roles
        // don't depend on that RPC and should remain usable.
        if let Ok(portable) = WorktreeTarget::resolve(&workspace, &remote, &worktree)
            .and_then(|target| target.role_profiles())
        {
            profiles.extend(portable.into_iter().map(|id| RoleSummary {
                name: id.clone(),
                id,
                scope: RoleScope::Worktree,
            }));
        }
        let (selected, approved_revision) = team.role_selection(&member)?.unzip();
        Ok(RolePicker {
            profiles,
            selected,
            approved_revision,
            project_available: project.is_some(),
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
) -> Result<TeamRoleProfile, IpcError> {
    let (team, workspace, remote) = (
        Arc::clone(&team),
        workspace.inner().clone(),
        Arc::clone(&remote),
    );
    run_blocking(move || read_profile(&workspace, &remote, &worktree(&team, &member)?, id)).await
}

#[tauri::command]
#[specta::specta]
pub async fn team_save_role_profile(
    team: State<'_, Arc<TeamService>>,
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    member: String,
    edit: RoleEdit,
) -> Result<TeamRoleProfile, IpcError> {
    let (team, workspace, remote) = (
        Arc::clone(&team),
        workspace.inner().clone(),
        Arc::clone(&remote),
    );
    run_blocking(move || {
        let worktree = worktree(&team, &member)?;
        let project = workspace.role_project_id(Some(&remote), &worktree)?;
        let db = workspace.database();
        let (profile, expected) =
            match edit {
                RoleEdit::Create {
                    scope,
                    name,
                    instructions,
                } => (new_catalog_profile(None, scope, name, instructions)?, None),
                RoleEdit::Update {
                    id,
                    name,
                    instructions,
                    expected,
                } if managed_id(&id) => {
                    let current = db.catalog_role(project.as_deref(), &id)?.ok_or(
                        AppError::ChangeRefused("This role isn't available in this project."),
                    )?;
                    (
                        new_catalog_profile(Some(id), current.scope, name, instructions)?,
                        Some(expected),
                    )
                }
                RoleEdit::Update {
                    id,
                    instructions,
                    expected,
                    ..
                } => {
                    let profile = WorktreeTarget::resolve(&workspace, &remote, &worktree)?
                        .save_role_profile(id, instructions, Some(expected))?;
                    return Ok(profile.into());
                }
            };
        let project = match profile.scope {
            RoleScope::Global => None,
            RoleScope::Project => Some(project.as_deref().ok_or(AppError::ChangeRefused(
                "This worktree isn't linked to a project.",
            ))?),
            RoleScope::Worktree => {
                return Err(AppError::ChangeRefused(
                    "Choose Global or Project for a new role.",
                ));
            }
        };
        db.write_catalog_role(&profile, project, expected.as_deref())?;
        Ok(profile)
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
            return Err(AppError::ChangeRefused(
                "Select a role and approve its current revision.",
            ));
        }
        if let (Some(id), Some(revision)) = (id, revision) {
            let profile = read_profile(&workspace, &remote, &worktree(&team, &member)?, id)?;
            if profile.revision != revision {
                return Err(AppError::ChangeRefused(
                    "The role changed. Review its current instructions before applying it.",
                ));
            }
            team.set_role_profile(&member, Some((&profile.id, &revision)))?;
        } else {
            team.set_role_profile(&member, None)?;
        }
        Ok(())
    })
    .await?;
    let _ = TeamChanged {}.emit(&app);
    Ok(())
}

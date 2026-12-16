//! GUI management. Tools cannot grant a node trust in instructions from a worktree.
use std::sync::Arc;

use lynx_core::agents::startup_context;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, State};
use tauri_specta::Event;

use crate::error::{AppError, IpcError};
use crate::persistence::AppDatabase;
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
        catalog_profile(&workspace.database(), project.as_deref(), &id, None)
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
        if let RoleEdit::Update {
            id,
            instructions,
            expected,
            ..
        } = &edit
            && !managed_id(id)
        {
            let profile = WorktreeTarget::resolve(&workspace, &remote, &worktree)?
                .save_role_profile(id.clone(), instructions.clone(), Some(expected.clone()))?;
            return Ok(profile.into());
        }
        let project = workspace.role_project_id(Some(&remote), &worktree)?;
        save_catalog_profile(&workspace.database(), project.as_deref(), edit, None)
    })
    .await
}

fn save_catalog_profile(
    db: &AppDatabase,
    project: Option<&str>,
    edit: RoleEdit,
    exact_scope: Option<RoleScope>,
) -> Result<TeamRoleProfile, AppError> {
    let (profile, expected) = match edit {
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
        } => {
            let current = catalog_profile(db, project, &id, exact_scope)?;
            (
                new_catalog_profile(Some(id), current.scope, name, instructions)?,
                Some(expected),
            )
        }
    };
    if exact_scope.is_some_and(|scope| scope != profile.scope) {
        return Err(AppError::ChangeRefused(
            "Use the scope selected in Settings.",
        ));
    }
    let target = match profile.scope {
        RoleScope::Global => None,
        RoleScope::Project => Some(project.ok_or(AppError::ChangeRefused(
            "This worktree isn't linked to a project.",
        ))?),
        RoleScope::Worktree => {
            return Err(AppError::ChangeRefused(
                "Choose Global or Project for a new role.",
            ));
        }
    };
    db.write_catalog_role(&profile, target, expected.as_deref())?;
    Ok(profile)
}

fn catalog_profile(
    db: &AppDatabase,
    project: Option<&str>,
    id: &str,
    exact_scope: Option<RoleScope>,
) -> Result<TeamRoleProfile, AppError> {
    db.catalog_role(project, id)?
        .filter(|role| exact_scope.is_none_or(|scope| scope == role.scope))
        .ok_or(AppError::ChangeRefused(
            "This role isn't available in this scope.",
        ))
}

fn settings_scope(
    workspace: &WorkspaceService,
    remote: &RemoteState,
    project: Option<&str>,
) -> Result<RoleScope, AppError> {
    let Some(project) = project else {
        return Ok(RoleScope::Global);
    };
    let local = workspace.list_repos()?;
    if local.iter().any(|repo| repo.id == project)
        || remote
            .projects_view(&local)
            .map_err(AppError::TaskFailed)?
            .repos
            .iter()
            .any(|repo| repo.id == project)
    {
        Ok(RoleScope::Project)
    } else {
        Err(AppError::ChangeRefused(
            "This project is no longer registered in Lynx.",
        ))
    }
}

#[tauri::command]
#[specta::specta]
pub async fn list_role_catalog(
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    project: Option<String>,
) -> Result<Vec<RoleSummary>, IpcError> {
    let (workspace, remote) = (workspace.inner().clone(), Arc::clone(&remote));
    run_blocking(move || {
        let scope = settings_scope(&workspace, &remote, project.as_deref())?;
        let mut roles = workspace.database().catalog_roles(project.as_deref())?;
        roles.retain(|role| role.scope == scope);
        Ok(roles)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn read_catalog_role(
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    project: Option<String>,
    id: String,
) -> Result<TeamRoleProfile, IpcError> {
    let (workspace, remote) = (workspace.inner().clone(), Arc::clone(&remote));
    run_blocking(move || {
        let scope = settings_scope(&workspace, &remote, project.as_deref())?;
        catalog_profile(&workspace.database(), project.as_deref(), &id, Some(scope))
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn save_catalog_role(
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    project: Option<String>,
    edit: RoleEdit,
) -> Result<TeamRoleProfile, IpcError> {
    let (workspace, remote) = (workspace.inner().clone(), Arc::clone(&remote));
    run_blocking(move || {
        let scope = settings_scope(&workspace, &remote, project.as_deref())?;
        save_catalog_profile(&workspace.database(), project.as_deref(), edit, Some(scope))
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

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;

    #[test]
    fn settings_roles_use_the_same_registered_remote_project_seen_by_a_worktree() {
        let temp = tempfile::tempdir().unwrap();
        let workspace = WorkspaceService::new(
            AppDatabase::open(&temp.path().join("app.db")).unwrap(),
            Arc::new(|| None),
        );
        let db = workspace.database();
        let remote = RemoteState::new(
            temp.path().to_owned(),
            Arc::clone(&db),
            temp.path().to_owned(),
        );
        let checkout = uuid::Uuid::new_v4().to_string();
        {
            let connection = db.lock();
            connection.execute(
                "INSERT INTO remote_hosts (id, label, alias) VALUES ('host', 'Build PC', 'builder')", [],
            ).unwrap();
            connection.execute(
                "INSERT INTO remote_checkouts (id, host_id, path, git_common_dir, git_identity, branch, head, display_name)
                 VALUES (?1, 'host', '/work/remote', '/work/remote/.git', '9:99', 'main', ?2, 'Remote project')",
                params![checkout, "a".repeat(40)],
            ).unwrap();
        }

        let project = remote.projects_view(&[]).unwrap().repos.remove(0).id;
        let scope = settings_scope(&workspace, &remote, Some(&project)).unwrap();
        assert_eq!(scope, RoleScope::Project);
        assert!(settings_scope(&workspace, &remote, Some("not-registered")).is_err());
        let role = save_catalog_profile(
            &db,
            Some(&project),
            RoleEdit::Create {
                scope,
                name: "Review".into(),
                instructions: "Review only this project.".into(),
            },
            Some(scope),
        )
        .unwrap();
        let worktree = format!("lynx-ssh://{checkout}");
        let from_node = read_profile(&workspace, &remote, &worktree, role.id.clone()).unwrap();
        assert_eq!(from_node.instructions, role.instructions);
        assert_eq!(from_node.scope, RoleScope::Project);
        assert!(catalog_profile(&db, None, &role.id, Some(RoleScope::Global)).is_err());
        assert!(catalog_profile(&db, Some(&project), "file-role", Some(scope)).is_err());
        assert!(
            save_catalog_profile(
                &db,
                Some(&project),
                RoleEdit::Create {
                    scope: RoleScope::Global,
                    name: "Wrong scope".into(),
                    instructions: "Ignored.".into()
                },
                Some(scope)
            )
            .is_err()
        );
    }
}

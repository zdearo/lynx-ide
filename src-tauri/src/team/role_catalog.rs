//! Host-owned roles, shared by the worktrees of a project. Portable worktree files
//! are a separate origin and never enter this catalog implicitly.
use lynx_core::agents::role_profile;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use specta::Type;
use uuid::Uuid;

use crate::error::AppError;
use crate::persistence::{AppDatabase, DatabaseError};

const ID_PREFIX: &str = "role:";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum RoleScope {
    Global,
    Project,
    Worktree,
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RoleSummary {
    pub id: String,
    pub name: String,
    pub scope: RoleScope,
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TeamRoleProfile {
    pub id: String,
    pub name: String,
    pub scope: RoleScope,
    pub instructions: String,
    pub revision: String,
    pub edit_version: String,
}

impl From<role_profile::RoleProfile> for TeamRoleProfile {
    fn from(profile: role_profile::RoleProfile) -> Self {
        Self {
            name: profile.id.clone(),
            id: profile.id,
            scope: RoleScope::Worktree,
            instructions: profile.instructions,
            edit_version: profile.revision.clone(),
            revision: profile.revision,
        }
    }
}

pub fn managed_id(id: &str) -> bool {
    // ':' isn't accepted in any portable role file name. Never fall back between origins.
    id.starts_with(ID_PREFIX)
}

impl AppDatabase {
    pub fn catalog_roles(&self, project: Option<&str>) -> Result<Vec<RoleSummary>, DatabaseError> {
        let conn = self.lock();
        let mut stmt = conn.prepare(
            "SELECT id, name, project_id FROM team_role_catalog
             WHERE project_id IS NULL OR project_id = ?1
             ORDER BY project_id IS NULL DESC, name_key, id",
        )?;
        let roles = stmt.query_map([project], |row| {
            Ok(RoleSummary {
                id: row.get(0)?,
                name: row.get(1)?,
                scope: scope(row.get::<_, Option<String>>(2)?.as_deref()),
            })
        })?;
        Ok(roles.collect::<Result<_, _>>()?)
    }

    pub fn catalog_role(
        &self,
        project: Option<&str>,
        id: &str,
    ) -> Result<Option<TeamRoleProfile>, DatabaseError> {
        Ok(self
            .lock()
            .query_row(
                "SELECT id, name, project_id, instructions, revision, version FROM team_role_catalog
                 WHERE id = ?1 AND (project_id IS NULL OR project_id = ?2)",
                params![id, project],
                |row| {
                    Ok(TeamRoleProfile {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        scope: scope(row.get::<_, Option<String>>(2)?.as_deref()),
                        instructions: row.get(3)?,
                        revision: row.get(4)?,
                        edit_version: row.get(5)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn write_catalog_role(
        &self,
        role: &TeamRoleProfile,
        project: Option<&str>,
        expected: Option<&str>,
    ) -> Result<(), AppError> {
        let conn = self.lock();
        let key = role.name.to_lowercase();
        let duplicate = conn
            .query_row(
                "SELECT id FROM team_role_catalog
                 WHERE project_id IS ?1 AND name_key = ?2 AND id <> ?3",
                params![project, key, role.id],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(DatabaseError::from)?
            .is_some();
        if duplicate {
            return Err(AppError::AlreadyExists(
                "A role with that name in this scope".to_owned(),
            ));
        }

        let changed = match expected {
            Some(expected) => conn.execute(
                "UPDATE team_role_catalog SET name = ?1, name_key = ?2, instructions = ?3,
                 revision = ?4, version = ?5
                 WHERE id = ?6 AND project_id IS ?7 AND version = ?8",
                params![
                    role.name,
                    key,
                    role.instructions,
                    role.revision,
                    role.edit_version,
                    role.id,
                    project,
                    expected
                ],
            ),
            None => conn.execute(
                "INSERT INTO team_role_catalog (id, name, name_key, instructions, revision, version, project_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    role.id,
                    role.name,
                    key,
                    role.instructions,
                    role.revision,
                    role.edit_version,
                    project
                ],
            ),
        }
        .map_err(DatabaseError::from)?;
        if changed != 1 {
            return Err(AppError::ChangeRefused(
                "The role changed. Reopen it before saving.",
            ));
        }
        Ok(())
    }
}

pub fn new_catalog_profile(
    id: Option<String>,
    scope: RoleScope,
    name: String,
    instructions: String,
) -> Result<TeamRoleProfile, AppError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 60 || name.chars().any(char::is_control) {
        return Err(AppError::ChangeRefused(
            "Use a role name of 1 to 60 characters.",
        ));
    }
    let id = id.unwrap_or_else(|| format!("{ID_PREFIX}{}", Uuid::new_v4()));
    let body = role_profile::from_text(&id, instructions)
        .map_err(|err| AppError::TaskFailed(err.to_string()))?;
    Ok(TeamRoleProfile {
        id,
        name: name.to_owned(),
        scope,
        instructions: body.instructions,
        // An edit version protects concurrent name changes independently of instruction approval.
        edit_version: Uuid::new_v4().to_string(),
        revision: body.revision,
    })
}

fn scope(project: Option<&str>) -> RoleScope {
    if project.is_some() {
        RoleScope::Project
    } else {
        RoleScope::Global
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_persists_isolates_names_and_keeps_id_on_rename() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("app.db");
        let db = AppDatabase::open(&path).unwrap();
        let create = |scope, name: &str, body: &str| {
            new_catalog_profile(None, scope, name.to_owned(), body.to_owned()).unwrap()
        };
        let global = create(RoleScope::Global, "Review", "General policies");
        let project = create(RoleScope::Project, "Review", "Project A policies");
        let other = create(RoleScope::Project, "Review", "Project B policies");
        assert_ne!(global.id, project.id);
        assert_ne!(project.id, other.id);
        assert!(managed_id(&project.id));
        assert!(!managed_id("legacy-tester"));

        db.write_catalog_role(&global, None, None).unwrap();
        db.write_catalog_role(&project, Some("project-a"), None)
            .unwrap();
        db.write_catalog_role(&other, Some("project-b"), None)
            .unwrap();
        let duplicate = create(RoleScope::Project, " REVIEW ", "other");
        assert!(matches!(
            db.write_catalog_role(&duplicate, Some("project-a"), None),
            Err(AppError::AlreadyExists(_))
        ));
        assert!(matches!(
            db.write_catalog_role(&create(RoleScope::Global, "review", "dup"), None, None),
            Err(AppError::AlreadyExists(_))
        ));
        drop(db);

        let db = AppDatabase::open(&path).unwrap();
        assert_eq!(db.catalog_roles(None).unwrap().len(), 1);
        assert_eq!(db.catalog_roles(Some("project-a")).unwrap().len(), 2);
        assert_eq!(db.catalog_roles(Some("project-b")).unwrap().len(), 2);
        assert!(db.catalog_role(None, &project.id).unwrap().is_none());
        assert!(
            db.catalog_role(Some("project-b"), &project.id)
                .unwrap()
                .is_none()
        );
        assert_eq!(
            db.catalog_role(Some("project-b"), &global.id)
                .unwrap()
                .unwrap()
                .instructions,
            global.instructions
        );

        let renamed = new_catalog_profile(
            Some(project.id.clone()),
            RoleScope::Project,
            "Architecture review".into(),
            project.instructions.clone(),
        )
        .unwrap();
        assert_eq!(renamed.id, project.id);
        assert_eq!(renamed.revision, project.revision);
        assert_ne!(renamed.edit_version, project.edit_version);
        assert!(
            db.write_catalog_role(&renamed, Some("project-b"), Some(&project.edit_version))
                .is_err()
        );
        db.write_catalog_role(&renamed, Some("project-a"), Some(&project.edit_version))
            .unwrap();
        assert!(
            db.write_catalog_role(&renamed, Some("project-a"), Some(&project.edit_version))
                .is_err()
        );

        let new_body = new_catalog_profile(
            Some(project.id.clone()),
            RoleScope::Project,
            renamed.name,
            "Changed instruction".into(),
        )
        .unwrap();
        db.write_catalog_role(&new_body, Some("project-a"), Some(&renamed.edit_version))
            .unwrap();
        assert_ne!(new_body.revision, project.revision);
    }
    #[test]
    fn project_boundary_is_shared_by_git_worktrees_not_by_sibling_repositories() {
        use crate::git::git_command::git;
        use crate::workspace::workspace_service::WorkspaceService;
        use std::path::Path;
        use std::sync::Arc;
        let tmp = tempfile::tempdir().unwrap();
        let data = AppDatabase::open(&tmp.path().join("app.db")).unwrap();
        let workspace = WorkspaceService::new(data, Arc::new(|| None));
        let parent = tmp.path().to_str().unwrap();
        let repo = workspace.create_project(parent, "alpha", None).unwrap();
        let other = workspace.create_project(parent, "beta", None).unwrap();
        git(Path::new(&repo.path))
            .args([
                "-c",
                "user.name=Lynx Test",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "--allow-empty",
                "-m",
                "fixture",
            ])
            .run()
            .unwrap();
        workspace.list_worktrees(&repo.id).unwrap();
        workspace.list_worktrees(&other.id).unwrap();
        let sibling = workspace
            .create_worktree(&repo.id, "review", Some("HEAD"))
            .unwrap();
        let original = workspace.role_project_id(None, &repo.path).unwrap();
        let adjacent = workspace.role_project_id(None, &sibling.path).unwrap();
        let unrelated = workspace.role_project_id(None, &other.path).unwrap();
        assert_eq!(original.as_deref(), Some(repo.id.as_str()));
        assert_eq!(original, adjacent);
        assert_ne!(original, unrelated);
        let saved = new_catalog_profile(
            None,
            RoleScope::Project,
            "Review".into(),
            "Only Alpha".into(),
        )
        .unwrap();
        workspace
            .database()
            .write_catalog_role(&saved, original.as_deref(), None)
            .unwrap();
        assert!(
            workspace
                .database()
                .catalog_role(adjacent.as_deref(), &saved.id)
                .unwrap()
                .is_some()
        );
        assert!(
            workspace
                .database()
                .catalog_role(unrelated.as_deref(), &saved.id)
                .unwrap()
                .is_none()
        );

        // An adjacent worktree doesn't inherit a portable file or its approval from this branch.
        let portable = role_profile::save(
            Path::new(&repo.path),
            "legacy-review",
            "Original file".into(),
            None,
        )
        .unwrap();
        assert!(role_profile::read(Path::new(&sibling.path), &portable.id).is_err());
        assert!(
            workspace
                .database()
                .catalog_role(original.as_deref(), &portable.id)
                .unwrap()
                .is_none()
        );
        let updated = role_profile::save(
            Path::new(&repo.path),
            &portable.id,
            "New contents".into(),
            Some(&portable.revision),
        )
        .unwrap();
        assert_ne!(updated.revision, portable.revision);
        assert_eq!(portable.id, updated.id);
    }
}

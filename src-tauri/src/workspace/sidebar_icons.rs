//! Profile-local thumbnails. Never assign a file path or fetch an image from a remote host.

use std::collections::BTreeMap;
use std::io::Cursor;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use image::{ImageFormat, ImageReader, Limits};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use specta::Type;
use tauri::State;

use crate::error::{AppError, IpcError};
use crate::persistence::AppDatabase;
use crate::process::blocking_task::run_blocking;
use crate::remote::{RemoteState, workspace_view::PROJECT_PREFIX};

use super::workspace_service::WorkspaceService;

const SIDE: u32 = 96;
const MAX_PNG_BYTES: usize = 48 * 1024;
const MAX_BATCH: usize = 32;

#[derive(Clone, Copy, Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SidebarIconKind {
    Project,
    Host,
    Workspace,
}

impl SidebarIconKind {
    fn key(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Host => "host",
            Self::Workspace => "workspace",
        }
    }

    fn valid_id(self, id: &str) -> bool {
        let id = match self {
            Self::Project => id.strip_prefix(PROJECT_PREFIX).unwrap_or(id),
            Self::Host | Self::Workspace => id,
        };
        id.len() == 36 && uuid::Uuid::parse_str(id).is_ok()
    }
}

fn normalize(data: &str) -> Result<Vec<u8>, AppError> {
    const INVALID: AppError = AppError::ChangeRefused("Invalid square image");
    if data.len() > MAX_PNG_BYTES.div_ceil(3) * 4 {
        return Err(INVALID);
    }
    let bytes = STANDARD.decode(data).map_err(|_| INVALID)?;
    if bytes.len() > MAX_PNG_BYTES || !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err(INVALID);
    }
    let mut reader = ImageReader::with_format(Cursor::new(bytes), ImageFormat::Png);
    let mut limits = Limits::default();
    limits.max_image_width = Some(SIDE);
    limits.max_image_height = Some(SIDE);
    limits.max_alloc = Some(1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().map_err(|_| INVALID)?;
    if image.width() != SIDE || image.height() != SIDE {
        return Err(INVALID);
    }
    // Store only the pixels, not the source file or any caller-supplied metadata.
    let mut bytes = Cursor::new(Vec::new());
    image
        .into_rgba8()
        .write_to(&mut bytes, ImageFormat::Png)
        .map_err(|_| INVALID)?;
    Ok(bytes.into_inner())
}

fn read(
    db: &AppDatabase,
    kind: SidebarIconKind,
    ids: &[String],
) -> Result<BTreeMap<String, String>, AppError> {
    if ids.len() > MAX_BATCH || ids.iter().any(|id| !kind.valid_id(id)) {
        return Err(AppError::ChangeRefused("Invalid sidebar icon request"));
    }
    let db = db.lock();
    let mut statement = db
        .prepare_cached("SELECT png FROM sidebar_icons WHERE kind = ?1 AND target_id = ?2")
        .map_err(crate::persistence::DatabaseError::from)?;
    let mut out = BTreeMap::new();
    for id in ids {
        let png: Option<Vec<u8>> = statement
            .query_row(params![kind.key(), id], |row| row.get(0))
            .optional()
            .map_err(crate::persistence::DatabaseError::from)?;
        if let Some(png) = png {
            out.insert(id.clone(), STANDARD.encode(png));
        }
    }
    Ok(out)
}

fn save(
    db: &AppDatabase,
    kind: SidebarIconKind,
    id: &str,
    data: Option<&str>,
) -> Result<Option<String>, AppError> {
    if !kind.valid_id(id) {
        return Err(AppError::ChangeRefused("Invalid sidebar icon target"));
    }
    let Some(data) = data else {
        delete(db, kind, id)?;
        return Ok(None);
    };
    let png = normalize(data)?;
    db.lock()
        .execute(
            "INSERT INTO sidebar_icons (kind, target_id, png) VALUES (?1, ?2, ?3)
             ON CONFLICT (kind, target_id) DO UPDATE SET png = excluded.png",
            params![kind.key(), id, png],
        )
        .map_err(crate::persistence::DatabaseError::from)?;
    Ok(Some(STANDARD.encode(png)))
}

fn delete(db: &AppDatabase, kind: SidebarIconKind, id: &str) -> Result<(), AppError> {
    db.lock()
        .execute(
            "DELETE FROM sidebar_icons WHERE kind = ?1 AND target_id = ?2",
            params![kind.key(), id],
        )
        .map_err(crate::persistence::DatabaseError::from)?;
    Ok(())
}

pub(crate) fn forget(service: &WorkspaceService, kind: SidebarIconKind, id: &str) {
    if let Err(error) = delete(&service.database, kind, id) {
        log::warn!("Could not remove an unused sidebar icon: {error}");
    }
}

#[tauri::command]
#[specta::specta]
pub async fn sidebar_icons_get(
    service: State<'_, WorkspaceService>,
    kind: SidebarIconKind,
    ids: Vec<String>,
) -> Result<BTreeMap<String, String>, IpcError> {
    let db = Arc::clone(&service.database);
    run_blocking(move || read(&db, kind, &ids)).await
}

#[tauri::command]
#[specta::specta]
pub async fn sidebar_icon_save(
    service: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    kind: SidebarIconKind,
    id: String,
    data: Option<String>,
) -> Result<Option<String>, IpcError> {
    let service = service.inner().clone();
    let remote = Arc::clone(remote.inner());
    run_blocking(move || {
        if !kind.valid_id(&id) {
            return Err(AppError::ChangeRefused("Invalid sidebar icon target"));
        }
        match kind {
            SidebarIconKind::Project => {
                let repos = service.list_repos()?;
                let exists = if id.starts_with(PROJECT_PREFIX) {
                    remote
                        .projects_view(&repos)
                        .map_err(AppError::TaskFailed)?
                        .repos
                        .iter()
                        .any(|repo| repo.id == id)
                } else {
                    repos.iter().any(|repo| repo.id == id)
                };
                if !exists {
                    return Err(AppError::RepoNotFound(id));
                }
            }
            SidebarIconKind::Host if !remote.has_host(&id)? => {
                return Err(AppError::ChangeRefused("Remote host no longer exists"));
            }
            SidebarIconKind::Host => {}
            SidebarIconKind::Workspace => {
                if !service.list_folders()?.iter().any(|folder| folder.id == id) {
                    return Err(AppError::ChangeRefused("Workspace no longer exists"));
                }
            }
        }
        save(&service.database, kind, &id, data.as_deref())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32, color: u8) -> String {
        let mut bytes = Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(width, height, image::Rgba([color, 20, 30, 255]))
            .write_to(&mut bytes, ImageFormat::Png)
            .unwrap();
        STANDARD.encode(bytes.into_inner())
    }

    #[test]
    fn icons_survive_reopening_and_do_not_cross_targets() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.db");
        let id = uuid::Uuid::new_v4().to_string();
        let ids = [id.clone()];
        let project = SidebarIconKind::Project;
        let host = SidebarIconKind::Host;
        let db = AppDatabase::open(&path).unwrap();
        let project_png = save(&db, project, &id, Some(&png(SIDE, SIDE, 45))).unwrap();
        let host_png = save(&db, host, &id, Some(&png(SIDE, SIDE, 80))).unwrap();
        assert_ne!(project_png, host_png);
        drop(db);
        let db = AppDatabase::open(&path).unwrap();
        assert_eq!(read(&db, project, &ids).unwrap().remove(&id), project_png);
        assert_eq!(read(&db, host, &ids).unwrap().remove(&id), host_png);
        let replacement = save(&db, host, &id, Some(&png(SIDE, SIDE, 90))).unwrap();
        assert_ne!(replacement, host_png);
        assert_eq!(read(&db, host, &ids).unwrap().remove(&id), replacement);
        let workspace = SidebarIconKind::Workspace;
        let workspace_png = save(&db, workspace, &id, Some(&png(SIDE, SIDE, 120))).unwrap();
        assert_eq!(
            read(&db, workspace, &ids).unwrap().remove(&id),
            workspace_png
        );
        save(&db, project, &id, None).unwrap();
        assert!(read(&db, project, &ids).unwrap().is_empty());
        assert_eq!(read(&db, host, &ids).unwrap().remove(&id), replacement);
    }

    #[test]
    fn rejects_bad_uploads_and_routes_imported_projects_only_as_projects() {
        assert!(normalize("not png").is_err());
        assert!(normalize(&STANDARD.encode(vec![0; MAX_PNG_BYTES + 1])).is_err());
        assert!(normalize(&png(SIDE, SIDE - 1, 10)).is_err());
        assert!(normalize(&png(SIDE + 1, SIDE, 10)).is_err());
        let id = format!("{PROJECT_PREFIX}{}", uuid::Uuid::new_v4());
        assert!(SidebarIconKind::Project.valid_id(&id));
        assert!(!SidebarIconKind::Host.valid_id(&id));
        assert!(!SidebarIconKind::Project.valid_id("../../secrets"));
    }
}

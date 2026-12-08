use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError};
use std::time::{Duration, Instant};

use serde::Serialize;
use specta::Type;
use uuid::Uuid;

use crate::error::AppError;

use super::linked_folder_scan::{ScanTree, is_repository, scan};
use super::linked_projection::{
    ProjectInput, Projection, canonical_key, project, without_verbatim_prefix,
};
use super::workspace_models::Folder;
use super::workspace_service::{WorkspaceService, path_to_string, validate_folder_name};

/// A read of a linked directory is reused this long: one load reads the tree several times at once.
const SCAN_REUSE: Duration = Duration::from_secs(5);

#[derive(Debug, thiserror::Error)]
pub enum LinkedFolderError {
    #[error("{0} is a git repository; add it as a project instead")]
    IsRepository(String),
    #[error("{0} overlaps a folder that is already linked")]
    Overlaps(String),
    #[error("this comes from a linked folder on disk; unlink that folder to change it")]
    Managed,
    #[error("this folder is not linked to a folder on disk")]
    NotLinked,
    #[error(
        "the linked directory could not be read; reconnect it or restore access and try again: {0}"
    )]
    SourceUnavailable(String),
}

/// The last read of each linked directory. `tree` is `None` when the directory was gone.
pub(super) type ScanCache = HashMap<PathBuf, CachedScan>;

pub(super) struct CachedScan {
    read_at: Instant,
    tree: Option<Arc<ScanTree>>,
}

/// What linking a directory would bring in, shown before anything is created.
#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LinkedFolderPreview {
    /// Folders that would be made under the linked one.
    pub folders: u32,
    pub projects: u32,
    /// A limit cut the scan short, so there may be more.
    pub truncated: bool,
}

impl WorkspaceService {
    /// Counts what `path` holds without creating or changing anything.
    pub fn preview_linked_folder(&self, path: &str) -> Result<LinkedFolderPreview, AppError> {
        let root = self.validate_link_target(path)?;
        let tree = scan(&root);
        Ok(LinkedFolderPreview {
            folders: u32::try_from(tree.directories.len()).unwrap_or(u32::MAX),
            projects: u32::try_from(tree.repos.len()).unwrap_or(u32::MAX),
            truncated: tree.truncated,
        })
    }

    /// Stores a linked folder for `path`. Its folders and projects are read from disk when they are
    /// listed, so nothing else is written.
    pub fn link_folder(
        &self,
        name: &str,
        parent_id: Option<&str>,
        path: &str,
    ) -> Result<Folder, AppError> {
        let name = validate_folder_name(name)?;
        self.validate_group_parent(parent_id)?;
        let _sync = self
            .linked_sync
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let root_path = self.validate_link_target(path)?;

        let id = Uuid::new_v4().to_string();
        let folder = Folder {
            id: id.clone(),
            name,
            parent_id: parent_id.map(str::to_owned),
            collapsed: false,
            source_path: Some(path_to_string(&root_path)),
            linked_root_id: Some(id),
            missing: false,
        };
        self.database.insert_folder(&folder)?;
        Ok(folder)
    }

    /// Reads one linked directory from disk now, not from the cache. True when what is there changed
    /// since it was last read.
    pub fn rescan_linked_folder(&self, folder_id: &str) -> Result<bool, AppError> {
        let _sync = self
            .linked_sync
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let (_, path) = self.linked_root(folder_id)?;
        let previous = self.scans().remove(&path);
        let fresh = self.scan_of(&path, true);
        Ok(previous.is_some_and(|old| old.tree != fresh))
    }

    /// Makes the linked folder ordinary: what its disk holds is stored as it is now, and the folder
    /// stops reading the disk. Nothing on disk is touched.
    pub fn unlink_folder(&self, folder_id: &str) -> Result<(), AppError> {
        let _sync = self
            .linked_sync
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let (root, path) = self.linked_root(folder_id)?;
        let taken = self.taken_keys()?;
        // Listing may legitimately show no discoveries for an offline source, but
        // unlinking needs a fresh read before permanently dropping the link.
        let scan = self
            .scan_of(&path, true)
            .filter(|scan| !scan.read_errors)
            .ok_or_else(|| LinkedFolderError::SourceUnavailable(path_to_string(&path)))?;
        let found = self.project_scan(&root, &scan, &taken)?;
        if !self
            .database
            .unlink_folder(folder_id, &found.folders, &found.repos)?
        {
            return Err(LinkedFolderError::NotLinked.into());
        }
        self.scans().remove(&path);
        Ok(())
    }

    /// The folders and projects every linked folder shows, read from disk (through the short cache).
    pub(super) fn linked_items(&self) -> Result<Projection, AppError> {
        let taken = self.taken_keys()?;
        let mut items = Projection::default();
        for root in self
            .database
            .list_folders()?
            .iter()
            .filter(|folder| folder.is_linked_root())
        {
            let Some(path) = root.source_path.as_deref() else {
                continue;
            };
            let Some(scan) = self.scan_of(Path::new(path), false) else {
                continue;
            };
            let found = self.project_scan(root, &scan, &taken)?;
            items.folders.extend(found.folders);
            items.repos.extend(found.repos);
        }
        Ok(items)
    }

    /// A stored folder that is a linked folder, with the directory it mirrors.
    fn linked_root(&self, folder_id: &str) -> Result<(Folder, PathBuf), AppError> {
        let folder = self.find_folder(folder_id)?;
        match folder.source_path.clone() {
            Some(path) => Ok((folder, PathBuf::from(path))),
            None => Err(LinkedFolderError::NotLinked.into()),
        }
    }

    fn project_scan(
        &self,
        root: &Folder,
        scan: &ScanTree,
        taken: &HashSet<String>,
    ) -> Result<Projection, AppError> {
        let excluded = self.database.linked_exclusions(&root.id)?;
        Ok(project(&ProjectInput {
            root,
            scan,
            taken,
            excluded: &excluded,
        }))
    }

    /// Reads `path` now when `fresh`, or reuses a read made within `SCAN_REUSE`. `None` when the
    /// directory is not there.
    fn scan_of(&self, path: &Path, fresh: bool) -> Option<Arc<ScanTree>> {
        let mut scans = self.scans();
        if !fresh
            && let Some(cached) = scans.get(path)
            && cached.read_at.elapsed() < SCAN_REUSE
        {
            return cached.tree.clone();
        }
        let tree = path.is_dir().then(|| Arc::new(scan(path)));
        scans.insert(
            path.to_owned(),
            CachedScan {
                read_at: Instant::now(),
                tree: tree.clone(),
            },
        );
        tree
    }

    fn scans(&self) -> std::sync::MutexGuard<'_, ScanCache> {
        self.linked_scans
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The canonical path of every stored repo, so a linked folder never shows one twice.
    pub(super) fn taken_keys(&self) -> Result<HashSet<String>, AppError> {
        Ok(self
            .database
            .list_repos()?
            .iter()
            .map(|repo| canonical_key(Path::new(&repo.path)))
            .collect())
    }

    /// The canonical directory to mirror, or why it cannot be mirrored.
    fn validate_link_target(&self, path: &str) -> Result<PathBuf, AppError> {
        let given = Path::new(path);
        if !given.exists() {
            return Err(AppError::LocationNotFound(path.to_owned()));
        }
        if !given.is_dir() {
            return Err(AppError::LocationNotADirectory(path.to_owned()));
        }
        let root = fs::canonicalize(given)
            .map(without_verbatim_prefix)
            .map_err(|_| AppError::LocationNotFound(path.to_owned()))?;
        if is_repository(&root) || root.join(".git").exists() {
            return Err(LinkedFolderError::IsRepository(path_to_string(&root)).into());
        }

        for folder in self.database.list_folders()? {
            if !folder.is_linked_root() {
                continue;
            }
            let Some(linked) = folder.source_path.as_deref().map(Path::new) else {
                continue;
            };
            if root.starts_with(linked) || linked.starts_with(&root) {
                return Err(LinkedFolderError::Overlaps(path_to_string(&root)).into());
            }
        }
        Ok(root)
    }
}

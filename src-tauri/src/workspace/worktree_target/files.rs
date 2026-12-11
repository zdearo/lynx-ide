use lynx_server::rpc::Operation;

use super::{WorktreeTarget, rpc};
use crate::error::AppError;

use lynx_core::files::directory_listing::{DirectoryListing, list_directory as list};
use lynx_core::files::file_content::{FileText, read_text, write_text};
use lynx_core::files::file_image::{FileImage, read_image};
use lynx_core::files::file_navigation::{self, FileMatch};
use lynx_core::files::files_error::FilesError;
use lynx_core::files::path_inside_worktree::resolve_inside;

impl WorktreeTarget {
    pub(crate) fn list_directory(
        &self,
        relative_path: String,
    ) -> Result<DirectoryListing, AppError> {
        match self {
            Self::Local(root) => Ok(list(root, &relative_path)?),
            Self::Remote(_, entry, endpoint) => rpc(
                endpoint,
                entry,
                Operation::Directory {
                    path: relative_path,
                },
            ),
        }
    }

    pub(crate) fn read_file(&self, relative_path: String) -> Result<FileText, AppError> {
        match self {
            Self::Local(root) => Ok(read_text(root, &relative_path)?),
            Self::Remote(_, entry, endpoint) => rpc(
                endpoint,
                entry,
                Operation::Read {
                    path: relative_path,
                },
            ),
        }
    }

    pub(crate) fn read_file_image(&self, relative_path: String) -> Result<FileImage, AppError> {
        match self {
            Self::Local(root) => Ok(read_image(root, &relative_path)?),
            Self::Remote(_, entry, endpoint) => rpc(
                endpoint,
                entry,
                Operation::Image {
                    path: relative_path,
                },
            ),
        }
    }

    pub(crate) fn write_file(
        &self,
        relative_path: String,
        content: String,
        expected_hash: Option<String>,
    ) -> Result<FileText, AppError> {
        match self {
            Self::Local(root) => Ok(write_text(
                root,
                &relative_path,
                &content,
                expected_hash.as_deref(),
            )?),
            Self::Remote(_, entry, endpoint) => rpc(
                endpoint,
                entry,
                Operation::Write {
                    path: relative_path,
                    content,
                    expected_hash,
                },
            ),
        }
    }

    pub(crate) fn reveal_in_file_manager(&self, relative_path: String) -> Result<(), AppError> {
        match self {
            Self::Local(root) => {
                let target = resolve_inside(root, &relative_path)?;
                let folder = if target.is_dir() {
                    target
                } else {
                    target
                        .parent()
                        .map_or_else(|| root.clone(), std::path::Path::to_path_buf)
                };
                open::that(&folder).map_err(|source| {
                    AppError::from(FilesError::Io {
                        path: folder.display().to_string(),
                        source,
                    })
                })
            }
            Self::Remote(..) => Err(AppError::ChangeRefused(
                "This path is on the SSH host, not in the local file manager.",
            )),
        }
    }

    pub(crate) fn search_worktree_files(
        &self,
        directory: String,
        query: String,
        include_ignored: bool,
        include_hidden: bool,
    ) -> Result<Vec<FileMatch>, AppError> {
        match self {
            Self::Local(root) => Ok(file_navigation::search(
                root,
                &directory,
                &query,
                include_ignored,
                include_hidden,
            )?),
            Self::Remote(_, entry, endpoint) => rpc(
                endpoint,
                entry,
                Operation::Search {
                    directory,
                    query,
                    include_ignored,
                    include_hidden,
                },
            ),
        }
    }

    pub(crate) fn create_worktree_path(
        &self,
        directory: String,
        name: String,
        folder: bool,
    ) -> Result<String, AppError> {
        match self {
            Self::Local(root) => Ok(file_navigation::create(root, &directory, &name, folder)?),
            Self::Remote(_, entry, endpoint) => rpc(
                endpoint,
                entry,
                Operation::Create {
                    directory,
                    name,
                    folder,
                },
            ),
        }
    }

    pub(crate) fn rename_worktree_file(
        &self,
        relative_path: String,
        name: String,
    ) -> Result<String, AppError> {
        match self {
            Self::Local(root) => Ok(file_navigation::rename_file(root, &relative_path, &name)?),
            Self::Remote(_, entry, endpoint) => rpc(
                endpoint,
                entry,
                Operation::Rename {
                    path: relative_path,
                    name,
                },
            ),
        }
    }

    pub(crate) fn delete_worktree_file(&self, relative_path: String) -> Result<(), AppError> {
        match self {
            Self::Local(root) => Ok(file_navigation::delete_file(root, &relative_path)?),
            Self::Remote(_, entry, endpoint) => rpc(
                endpoint,
                entry,
                Operation::Delete {
                    path: relative_path,
                },
            ),
        }
    }
}

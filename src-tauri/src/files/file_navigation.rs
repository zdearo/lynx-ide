//! Worktree-scoped file search and safe creation from the Files panel.
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::git::git_command::git;

use super::files_error::FilesError;
use super::path_inside_worktree::resolve_inside;

const SEARCH_LIMIT: usize = 250;

#[derive(Debug, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FileMatch {
    pub path: String,
    pub ignored: bool,
}

fn file_error(path: &str, source: io::Error) -> FilesError {
    FilesError::Io {
        path: path.to_owned(),
        source,
    }
}

/// Git owns the ignore rules. Include tracked files even when a pattern would ignore them.
pub fn search(
    root: &Path,
    scope: &str,
    query: &str,
    include_ignored: bool,
    include_hidden: bool,
) -> Result<Vec<FileMatch>, FilesError> {
    if !resolve_inside(root, scope)?.is_dir() {
        return Err(FilesError::NotADirectory(scope.to_owned()));
    }
    let list = |args: &[&str]| {
        git(root)
            .args(args)
            .literal_paths()
            .args(["--", if scope.is_empty() { "." } else { scope }])
            .timeout(Duration::from_secs(4))
            .run()
            .map_err(|error| file_error(scope, io::Error::other(error)))
    };
    let visible = list(&[
        "ls-files",
        "-z",
        "--cached",
        "--others",
        "--exclude-standard",
    ])?;
    let ignored = include_ignored
        .then(|| {
            list(&[
                "ls-files",
                "-z",
                "--others",
                "--ignored",
                "--exclude-standard",
            ])
        })
        .transpose()?;
    let query = query.trim().to_lowercase();
    let mut paths = BTreeMap::new();
    for (output, ignored) in std::iter::once((visible.as_str(), false))
        .chain(ignored.as_deref().map(|output| (output, true)))
    {
        for path in output.split('\0').filter(|path| !path.is_empty()) {
            let candidate = path.trim_end_matches('/');
            if candidate.split('/').any(|part| {
                part.eq_ignore_ascii_case(".git") || (!include_hidden && part.starts_with('.'))
            }) || !candidate.to_lowercase().contains(&query)
                || !fs::symlink_metadata(root.join(candidate))
                    .is_ok_and(|metadata| metadata.is_file())
            {
                continue;
            }
            paths.entry(candidate).or_insert(ignored);
        }
    }
    Ok(paths
        .into_iter()
        .take(SEARCH_LIMIT)
        .map(|(path, ignored)| FileMatch {
            path: path.to_owned(),
            ignored,
        })
        .collect())
}

fn single_name(name: &str) -> bool {
    !name.is_empty()
        && !matches!(name, "." | "..")
        && !name.eq_ignore_ascii_case(".git")
        && !name.starts_with(' ')
        && !name.ends_with([' ', '.'])
        && !name
            .chars()
            .any(|c| c.is_control() || "/\\:<>|\"?*".contains(c))
        && !matches!(
            name.split('.')
                .next()
                .unwrap_or_default()
                .to_ascii_uppercase()
                .as_str(),
            "CON"
                | "PRN"
                | "AUX"
                | "NUL"
                | "COM1"
                | "COM2"
                | "COM3"
                | "COM4"
                | "COM5"
                | "COM6"
                | "COM7"
                | "COM8"
                | "COM9"
                | "LPT1"
                | "LPT2"
                | "LPT3"
                | "LPT4"
                | "LPT5"
                | "LPT6"
                | "LPT7"
                | "LPT8"
                | "LPT9"
        )
}

fn mutable_parent(root: &Path, directory: &str) -> Result<std::path::PathBuf, FilesError> {
    let parent = resolve_inside(root, directory)?;
    let canonical_root = resolve_inside(root, "")?;
    let relative = parent
        .strip_prefix(&canonical_root)
        .map_err(|_| FilesError::OutsideWorktree(directory.to_owned()))?;
    if relative.components().any(|part| {
        part.as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(".git")
    }) {
        return Err(FilesError::InvalidPath(directory.to_owned()));
    }
    if !parent.is_dir() {
        return Err(FilesError::NotADirectory(directory.to_owned()));
    }
    Ok(parent)
}

pub fn create(
    root: &Path,
    directory: &str,
    name: &str,
    folder: bool,
) -> Result<String, FilesError> {
    if !single_name(name)
        || directory
            .split('/')
            .any(|part| part.eq_ignore_ascii_case(".git"))
    {
        return Err(FilesError::InvalidPath(name.to_owned()));
    }
    let parent = mutable_parent(root, directory)?;
    let target = parent.join(name);
    if folder {
        fs::create_dir(target)
    } else {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(target)
            .map(drop)
    }
    .map_err(|source| file_error(name, source))?;
    Ok(if directory.is_empty() {
        name.to_owned()
    } else {
        format!("{directory}/{name}")
    })
}

/// Same-directory file rename that atomically refuses an existing destination.
pub fn rename_file(root: &Path, relative: &str, name: &str) -> Result<String, FilesError> {
    let (directory, old) = relative.rsplit_once('/').unwrap_or(("", relative));
    if !single_name(name)
        || !single_name(old)
        || directory
            .split('/')
            .any(|part| part.eq_ignore_ascii_case(".git"))
    {
        return Err(FilesError::InvalidPath(relative.to_owned()));
    }
    if old == name {
        return Ok(relative.to_owned());
    }
    let parent = mutable_parent(root, directory)?;
    let source = parent.join(old);
    let target = parent.join(name);
    let metadata = fs::symlink_metadata(&source).map_err(|error| file_error(relative, error))?;
    if !metadata.is_file() {
        return Err(FilesError::NotAFile(relative.to_owned()));
    }
    rename_noreplace(&source, &target).map_err(|error| file_error(relative, error))?;
    Ok(if directory.is_empty() {
        name.to_owned()
    } else {
        format!("{directory}/{name}")
    })
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn rename_noreplace(from: &Path, to: &Path) -> io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE).map_err(Into::into)
}

#[cfg(windows)]
fn rename_noreplace(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileW(existing: *const u16, new: *const u16) -> i32;
    }
    let wide = |path: &Path| {
        path.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect::<Vec<_>>()
    };
    let (from, to) = (wide(from), wide(to));
    // Both pointers are to live, NUL-terminated UTF-16 buffers. MoveFileW never replaces a destination.
    if unsafe { MoveFileW(from.as_ptr(), to.as_ptr()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn rename_noreplace(_from: &Path, _to: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Removes one regular worktree file. Directory and link removal are intentionally not exposed.
pub fn delete_file(root: &Path, relative: &str) -> Result<(), FilesError> {
    let (directory, name) = relative.rsplit_once('/').unwrap_or(("", relative));
    if !single_name(name)
        || directory
            .split('/')
            .any(|part| part.eq_ignore_ascii_case(".git"))
    {
        return Err(FilesError::InvalidPath(relative.to_owned()));
    }
    let target = mutable_parent(root, directory)?.join(name);
    let metadata = fs::symlink_metadata(&target).map_err(|error| file_error(relative, error))?;
    if !metadata.is_file() {
        return Err(FilesError::NotAFile(relative.to_owned()));
    }
    fs::remove_file(target).map_err(|error| file_error(relative, error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::test_repository::TestRepository;

    #[test]
    fn delete_is_non_recursive_and_never_touches_metadata() {
        let repo = TestRepository::new();
        fs::create_dir(repo.path.join("nested")).unwrap();
        fs::write(repo.path.join("nested/remove.txt"), "fixture").unwrap();
        fs::write(repo.path.join("nested/keep.txt"), "keep").unwrap();
        assert!(delete_file(&repo.path, "nested").is_err());
        assert!(delete_file(&repo.path, ".git/index").is_err());
        assert!(delete_file(&repo.path, "../outside").is_err());
        assert!(delete_file(&repo.path, "").is_err());
        delete_file(&repo.path, "nested/remove.txt").unwrap();
        assert!(!repo.path.join("nested/remove.txt").exists());
        assert!(repo.path.join("nested/keep.txt").is_file());
    }

    #[cfg(unix)]
    #[test]
    fn delete_refuses_links_to_files_and_the_git_directory() {
        let repo = TestRepository::new();
        fs::write(repo.path.join("keep.txt"), "keep").unwrap();
        std::os::unix::fs::symlink(repo.path.join("keep.txt"), repo.path.join("alias")).unwrap();
        std::os::unix::fs::symlink(repo.path.join(".git"), repo.path.join("metadata")).unwrap();
        assert!(delete_file(&repo.path, "alias").is_err());
        assert!(delete_file(&repo.path, "metadata/HEAD").is_err());
        assert!(repo.path.join("keep.txt").is_file());
        assert!(repo.path.join(".git/HEAD").is_file());
    }

    #[test]
    fn search_is_worktree_scoped_and_honors_tracked_ignored_and_hidden_files() {
        let r = TestRepository::new();
        fs::create_dir(r.path.join("app")).unwrap();
        r.commit_file("app/keep.log", "tracked", "add");
        r.commit_file(".gitignore", "*.log\n!keep.log\n", "ignore");
        r.commit_file("app/.private.php", "text", "add");
        fs::write(r.path.join("app/debug.log"), "ignored").unwrap();
        fs::write(r.path.join("app/Orders.php"), "open").unwrap();
        let paths = |scope, query, ignored, hidden| {
            search(&r.path, scope, query, ignored, hidden)
                .unwrap()
                .into_iter()
                .map(|f| (f.path, f.ignored))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            paths("app", "ORDERS", false, false),
            [("app/Orders.php".to_owned(), false)]
        );
        assert_eq!(
            paths("", ".log", false, false),
            [("app/keep.log".to_owned(), false)]
        );
        assert_eq!(paths("app", ".log", true, false).len(), 2);
        assert!(paths("", ".private", false, false).is_empty());
        assert_eq!(paths("", ".private", false, true).len(), 1);
        assert!(search(&r.path, "../", "", false, false).is_err());
    }

    #[test]
    fn rename_keeps_existing_file_and_refuses_symlinks() {
        let r = TestRepository::new();
        create(&r.path, "", "old", false).unwrap();
        fs::write(r.path.join("old"), "data").unwrap();
        fs::write(r.path.join("taken"), "existing").unwrap();
        assert!(rename_file(&r.path, "old", "taken").is_err());
        assert_eq!(
            fs::read_to_string(r.path.join("taken")).unwrap(),
            "existing"
        );
        assert_eq!(rename_file(&r.path, "old", "next").unwrap(), "next");
        assert!(!r.path.join("old").exists());
        assert_eq!(fs::read_to_string(r.path.join("next")).unwrap(), "data");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(r.path.join("next"), r.path.join("alias")).unwrap();
            assert!(rename_file(&r.path, "alias", "refused").is_err());
        }
    }

    #[test]
    fn create_refuses_existing_paths_and_git_metadata() {
        let r = TestRepository::new();
        create(&r.path, "", "nested", true).unwrap();
        assert_eq!(
            create(&r.path, "nested", "order.php", false).unwrap(),
            "nested/order.php"
        );
        fs::write(r.path.join("nested/order.php"), "kept").unwrap();
        assert!(create(&r.path, "nested", "order.php", false).is_err());
        assert_eq!(
            fs::read_to_string(r.path.join("nested/order.php")).unwrap(),
            "kept"
        );
        assert!(create(&r.path, "", "../escape", false).is_err());
        assert!(create(&r.path, ".git", "blocked", false).is_err());
    }
}

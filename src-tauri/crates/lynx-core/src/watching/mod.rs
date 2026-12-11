//! Reads the Git state used by the worktree watcher, and watches worktree folders.

pub mod change_summary;
pub mod watched_directories;
pub mod worktree_watcher;

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::changes::change_list::{ChangedFile, list_changes};
use crate::git::{GitError, git_command::git};

pub use worktree_watcher::{ChangeSink, WatchError, WorktreeWatcher};

pub type ChangeSnapshot = (Vec<ChangedFile>, Option<String>);

pub fn read_changes(root: &Path) -> Result<ChangeSnapshot, GitError> {
    Ok((list_changes(root)?, read_head(root)))
}

/// The commit HEAD points to; `None` before the first commit.
fn read_head(root: &Path) -> Option<String> {
    git(root)
        .args(["rev-parse", "-q", "--verify", "HEAD"])
        .run()
        .ok()
        .map(|head| head.trim().to_owned())
}

/// Files changed in a watched worktree, once a burst has settled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeChange {
    pub worktree_path: String,
    /// Folders whose contents changed, relative to the worktree (`""` is the root).
    pub directories: Vec<String>,
    /// Too many folders changed to list: read everything that is open again.
    pub everything: bool,
    /// Git's own state moved: the index or `HEAD` was written (a stage, a commit, a checkout).
    pub git: bool,
}

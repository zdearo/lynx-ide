//! Reads the Git state used by the worktree watcher.

use std::path::Path;

use crate::changes::change_list::{ChangedFile, list_changes};
use crate::git::{GitError, git_command::git};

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

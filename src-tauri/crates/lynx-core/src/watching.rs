//! Reads the Git state used by the worktree watcher.

use std::path::Path;

use crate::changes::change_list::{ChangedFile, list_changes, parse_status};
use crate::changes::line_counts::parse_numstat;
use crate::git::{GitError, git_command::git};

pub type ChangeSnapshot = (Vec<ChangedFile>, Option<String>);

pub fn read_changes(root: &Path) -> Result<ChangeSnapshot, GitError> {
    Ok((list_changes(root)?, read_head(root)))
}

/// Interpret the same Git output when collected by the SSH helper.
pub fn parse_changes(
    status: &str,
    head: Option<String>,
    staged_counts: &str,
    unstaged_counts: &str,
) -> ChangeSnapshot {
    let staged = parse_numstat(staged_counts);
    let unstaged = parse_numstat(unstaged_counts);
    let mut files = parse_status(status);
    for file in &mut files {
        file.staged_lines = staged.get(&file.path).copied();
        file.unstaged_lines = unstaged.get(&file.path).copied();
    }
    (files, head)
}

/// The commit HEAD points to; `None` before the first commit.
fn read_head(root: &Path) -> Option<String> {
    git(root)
        .args(["rev-parse", "-q", "--verify", "HEAD"])
        .run()
        .ok()
        .map(|head| head.trim().to_owned())
}

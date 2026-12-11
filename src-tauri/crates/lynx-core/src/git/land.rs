use std::path::Path;

use super::git_command::{GitError, git};

#[derive(Debug, thiserror::Error)]
pub enum LandError {
    #[error(transparent)]
    Git(#[from] GitError),
    #[error("{worktree} has uncommitted changes: they must be committed before landing")]
    Uncommitted { worktree: &'static str },
    #[error("the worker's worktree is not on a branch, so there is nothing to merge")]
    Detached,
    #[error("merging {branch} did not go cleanly and was undone: {source}")]
    Merge { branch: String, source: GitError },
}

/// Merges the worker branch into the team's worktree. Both worktrees must be clean.
pub fn land_branch(from: &Path, into: &Path) -> Result<String, LandError> {
    let ensure_clean = |path: &Path, worktree: &'static str| -> Result<(), LandError> {
        let status = git(path).args(["status", "--porcelain"]).run()?;
        if status.trim().is_empty() {
            Ok(())
        } else {
            Err(LandError::Uncommitted { worktree })
        }
    };
    ensure_clean(from, "the worker's worktree")?;
    ensure_clean(into, "the team's worktree")?;
    let branch = git(from)
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .run()?;
    let branch = branch.trim();
    if branch == "HEAD" {
        return Err(LandError::Detached);
    }
    match git(into)
        .args(["merge", "--no-ff", "--no-edit", branch])
        .run()
    {
        Ok(_) => Ok(format!("merged {branch}")),
        Err(source) => {
            let _ = git(into).args(["merge", "--abort"]).run();
            Err(LandError::Merge {
                branch: branch.to_owned(),
                source,
            })
        }
    }
}

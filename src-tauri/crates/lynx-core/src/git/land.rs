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
    land_branch_with(from, into, |path, args| git(path).args(args).run())
}

/// Uses the same merge procedure with the Git configuration chosen by the caller.
pub fn land_branch_with(
    from: &Path,
    into: &Path,
    run: impl Fn(&Path, &[&str]) -> Result<String, GitError>,
) -> Result<String, LandError> {
    let ensure_clean = |path: &Path, worktree: &'static str| {
        let status = run(path, &["status", "--porcelain"])?;
        if status.trim().is_empty() {
            Ok(())
        } else {
            Err(LandError::Uncommitted { worktree })
        }
    };
    ensure_clean(from, "the worker's worktree")?;
    ensure_clean(into, "the team's worktree")?;
    let branch = run(from, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    let branch = branch.trim();
    if branch == "HEAD" {
        return Err(LandError::Detached);
    }
    let head = run(from, &["rev-parse", "--verify", "HEAD"])?;
    match run(into, &["merge", "--no-ff", "--no-edit", "--", head.trim()]) {
        Ok(_) => Ok(format!("merged {branch}")),
        Err(source) => {
            let _ = run(into, &["merge", "--abort"]);
            Err(LandError::Merge {
                branch: branch.to_owned(),
                source,
            })
        }
    }
}

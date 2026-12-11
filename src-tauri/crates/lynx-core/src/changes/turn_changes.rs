//! What a worker's turn changed: the files whose state differs between the start and the end of the turn. Only digests
//! are kept, never content, and the index is never written: every read goes through the status with no optional locks.
//! A worktree shared with other people shows the changes seen during the turn, without saying who made them.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::path::Path;
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::files::file_content::hash_of;
use crate::files::path_inside_worktree::resolve_inside;
use crate::git::GitError;
use crate::git::git_command::git;

use super::change_list::{ChangeKind, ChangedFile, status_entries};

/// The most paths a summary tracks. A watched path is always read, so a change that ends is still seen.
pub const MAX_TRACKED_FILES: usize = 500;
/// The most committed paths a summary lists.
pub const MAX_COMMITTED_FILES: usize = 2_000;
/// Files up to this size are compared by content; larger ones by size and modified time, to keep the reads small.
pub const MAX_HASH_BYTES: u64 = 256 * 1024;

/// What a file's state is, beyond its status: a digest of its content, or the place it stands in when it has none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
enum Digest {
    Content(String),
    Metadata(u64, u128),
    Link(String),
    Missing,
    Unavailable,
}

/// One path's state in a snapshot: its index and working-tree change, where it came from, and what is on disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathState {
    staged: Option<ChangeKind>,
    unstaged: Option<ChangeKind>,
    original_path: Option<String>,
    digest: Digest,
}

/// The state of the worktree at one moment: its HEAD and the paths that differ from HEAD, with what is on disk for them.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TurnSnapshot {
    pub head: Option<String>,
    states: BTreeMap<String, PathState>,
    truncated: bool,
}

/// When the turn started and ended, and whether its worktree is shared with other people.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnWindow {
    pub started_at: i64,
    pub ended_at: i64,
    pub shared: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum TurnChangeKind {
    Added,
    Modified,
    /// Only the index changed: the file was staged during the turn.
    Staged,
    Deleted,
    /// Committed during the turn.
    Committed,
    /// It matches HEAD again without a commit, so the turn undid it.
    Reverted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TurnFile {
    /// Relative to the worktree, with `/`.
    pub path: String,
    /// Where a renamed file came from.
    pub original_path: Option<String>,
    pub kind: TurnChangeKind,
}

/// The files a turn changed, with its window. `truncated` says some files were not listed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TurnChanges {
    #[specta(type = f64)]
    pub started_at: i64,
    #[specta(type = f64)]
    pub ended_at: i64,
    pub shared: bool,
    pub truncated: bool,
    pub files: Vec<TurnFile>,
}

/// The state of `root` now. `watch` names the paths the turn had changed at its start: they are read even when the
/// status no longer lists them, so a change that ends (a commit, a revert, a deletion) is seen.
pub fn capture(root: &Path, watch: &BTreeSet<String>) -> Result<TurnSnapshot, GitError> {
    let head = head_of(root);
    let entries = status_entries(root)?;
    let listed: HashSet<&str> = entries.iter().map(|file| file.path.as_str()).collect();
    let mut states = BTreeMap::new();
    let mut truncated = false;
    for file in &entries {
        if states.len() >= MAX_TRACKED_FILES && !watch.contains(&file.path) {
            truncated = true;
            continue;
        }
        states.insert(file.path.clone(), state_of(root, file));
    }
    for path in watch {
        if listed.contains(path.as_str()) {
            continue;
        }
        if let Some(state) = unlisted_state(root, path) {
            states.insert(path.clone(), state);
        }
    }
    Ok(TurnSnapshot {
        head,
        states,
        truncated,
    })
}

/// The changes between `begin` and the worktree now: what the turn did, for the window it was given.
pub fn summarize(
    root: &Path,
    begin: &TurnSnapshot,
    window: TurnWindow,
) -> Result<TurnChanges, GitError> {
    let watch: BTreeSet<String> = begin.states.keys().cloned().collect();
    let end = capture(root, &watch)?;
    let (committed, committed_truncated) =
        committed_between(root, begin.head.as_deref(), end.head.as_deref())?;
    Ok(summarize_snapshots(
        begin,
        &end,
        window,
        &committed,
        committed_truncated,
    ))
}

impl TurnSnapshot {
    pub fn watched_paths(&self) -> impl Iterator<Item = &str> {
        self.states.keys().map(String::as_str)
    }
}

pub fn summarize_snapshots(
    begin: &TurnSnapshot,
    end: &TurnSnapshot,
    window: TurnWindow,
    committed: &[String],
    committed_truncated: bool,
) -> TurnChanges {
    TurnChanges {
        started_at: window.started_at,
        ended_at: window.ended_at,
        shared: window.shared,
        truncated: begin.truncated || end.truncated || committed_truncated,
        files: compare(begin, end, committed),
    }
}

/// The files that differ between two snapshots, given the paths committed in between. Sorted by path.
pub fn compare(before: &TurnSnapshot, after: &TurnSnapshot, committed: &[String]) -> Vec<TurnFile> {
    let committed: HashSet<&str> = committed.iter().map(String::as_str).collect();
    let paths: BTreeSet<&str> = before
        .states
        .keys()
        .chain(after.states.keys())
        .map(String::as_str)
        .chain(committed.iter().copied())
        .collect();
    paths
        .into_iter()
        .filter_map(|path| {
            let (b, a) = (before.states.get(path), after.states.get(path));
            let kind = kind_of_change(b, a, committed.contains(path))?;
            Some(TurnFile {
                path: path.to_owned(),
                original_path: a.and_then(|state| state.original_path.clone()),
                kind,
            })
        })
        .collect()
}

fn kind_of_change(
    before: Option<&PathState>,
    after: Option<&PathState>,
    committed: bool,
) -> Option<TurnChangeKind> {
    match (before, after) {
        (None, None) => committed.then_some(TurnChangeKind::Committed),
        (Some(_), None) => Some(if committed {
            TurnChangeKind::Committed
        } else {
            TurnChangeKind::Reverted
        }),
        (_, Some(after)) if after.digest == Digest::Missing => Some(TurnChangeKind::Deleted),
        (Some(before), Some(after)) if before == after => {
            committed.then_some(TurnChangeKind::Committed)
        }
        (Some(before), Some(after)) if before.digest == after.digest => {
            Some(if before.staged != after.staged {
                TurnChangeKind::Staged
            } else {
                TurnChangeKind::Modified
            })
        }
        (_, Some(after)) => Some(
            if after.unstaged == Some(ChangeKind::Untracked)
                || after.staged == Some(ChangeKind::Added)
            {
                TurnChangeKind::Added
            } else if after.unstaged.is_none() && after.staged.is_some() {
                TurnChangeKind::Staged
            } else {
                TurnChangeKind::Modified
            },
        ),
    }
}

/// The paths committed between two HEADs, and whether the list was cut. Without a first HEAD, every commit counts.
pub fn committed_between(
    root: &Path,
    before: Option<&str>,
    after: Option<&str>,
) -> Result<(Vec<String>, bool), GitError> {
    let Some(after) = after else {
        return Ok((Vec::new(), false));
    };
    if before == Some(after) {
        return Ok((Vec::new(), false));
    }
    let output = match before {
        Some(before) => git(root)
            .args(["diff", "--name-only", "--no-renames", "-z", before, after])
            .run()?,
        None => git(root)
            .args([
                "log",
                "--format=",
                "--name-only",
                "--no-renames",
                "-z",
                after,
            ])
            .run()?,
    };
    let paths: BTreeSet<String> = output
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
        .collect();
    let truncated = paths.len() > MAX_COMMITTED_FILES;
    Ok((
        paths.into_iter().take(MAX_COMMITTED_FILES).collect(),
        truncated,
    ))
}

fn head_of(root: &Path) -> Option<String> {
    git(root)
        .args(["rev-parse", "--verify", "-q", "HEAD"])
        .run()
        .ok()
        .map(|text| text.trim().to_owned())
        .filter(|head| !head.is_empty())
}

fn state_of(root: &Path, file: &ChangedFile) -> PathState {
    let deleted =
        file.staged == Some(ChangeKind::Deleted) || file.unstaged == Some(ChangeKind::Deleted);
    PathState {
        staged: file.staged,
        unstaged: file.unstaged,
        original_path: file.original_path.clone(),
        digest: if deleted {
            Digest::Missing
        } else {
            digest_of(root, &file.path)
        },
    }
}

/// A watched path the status does not list: clean if it is on disk, gone if it is not.
fn unlisted_state(root: &Path, path: &str) -> Option<PathState> {
    let on_disk = resolve_inside(root, path)
        .ok()
        .is_some_and(|full| fs::symlink_metadata(full).is_ok());
    (!on_disk).then_some(PathState {
        staged: None,
        unstaged: None,
        original_path: None,
        digest: Digest::Missing,
    })
}

/// The digest of a file as it is on disk. A symlink is read as its target and never followed, so nothing outside the
/// worktree is read; a directory on the way that leads outside is refused by `resolve_inside`.
fn digest_of(root: &Path, path: &str) -> Digest {
    if let Ok(link) = fs::symlink_metadata(root.join(path))
        && link.file_type().is_symlink()
    {
        return fs::read_link(root.join(path)).map_or(Digest::Unavailable, |target| {
            Digest::Link(target.to_string_lossy().into_owned())
        });
    }
    let Ok(full) = resolve_inside(root, path) else {
        return Digest::Unavailable;
    };
    let Ok(meta) = fs::symlink_metadata(&full) else {
        return Digest::Missing;
    };
    let modified = meta
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |elapsed| elapsed.as_nanos());
    if !meta.is_file() || meta.len() > MAX_HASH_BYTES {
        return Digest::Metadata(meta.len(), modified);
    }
    fs::read(&full).map_or(Digest::Unavailable, |bytes| {
        Digest::Content(hash_of(&bytes))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::test_repository::TestRepository;

    fn window() -> TurnWindow {
        TurnWindow {
            started_at: 1,
            ended_at: 2,
            shared: false,
        }
    }

    fn begin(repo: &TestRepository) -> TurnSnapshot {
        capture(&repo.path, &BTreeSet::new()).expect("the start is read")
    }

    fn changes(repo: &TestRepository, begin: &TurnSnapshot) -> Vec<(String, TurnChangeKind)> {
        summarize(&repo.path, begin, window())
            .expect("the end is read")
            .files
            .into_iter()
            .map(|file| (file.path, file.kind))
            .collect()
    }

    #[test]
    fn a_file_already_changed_that_stays_the_same_is_not_listed() {
        let repo = TestRepository::new();
        repo.commit_file("a.txt", "um\n", "base");
        std::fs::write(repo.path.join("a.txt"), "dois\n").expect("write");
        let begin = begin(&repo);

        assert!(changes(&repo, &begin).is_empty());
    }

    #[test]
    fn a_file_changed_again_during_the_turn_is_modified() {
        let repo = TestRepository::new();
        repo.commit_file("a.txt", "um\n", "base");
        std::fs::write(repo.path.join("a.txt"), "dois\n").expect("write");
        let begin = begin(&repo);
        std::fs::write(repo.path.join("a.txt"), "tres\n").expect("write");

        assert_eq!(
            changes(&repo, &begin),
            vec![("a.txt".to_owned(), TurnChangeKind::Modified)]
        );
    }

    #[test]
    fn a_new_file_is_added_and_a_removed_one_is_deleted() {
        let repo = TestRepository::new();
        repo.commit_file("velho.txt", "adeus\n", "base");
        let begin = begin(&repo);
        std::fs::write(repo.path.join("novo.txt"), "oi\n").expect("write");
        std::fs::remove_file(repo.path.join("velho.txt")).expect("remove");

        assert_eq!(
            changes(&repo, &begin),
            vec![
                ("novo.txt".to_owned(), TurnChangeKind::Added),
                ("velho.txt".to_owned(), TurnChangeKind::Deleted),
            ]
        );
    }

    #[test]
    fn a_file_made_and_removed_within_the_turn_leaves_no_trace() {
        let repo = TestRepository::new();
        repo.commit_file("base.txt", "x\n", "base");
        let begin = begin(&repo);
        std::fs::write(repo.path.join("temporario.txt"), "x\n").expect("write");
        std::fs::remove_file(repo.path.join("temporario.txt")).expect("remove");

        assert!(changes(&repo, &begin).is_empty());
    }

    #[test]
    fn staging_during_the_turn_is_staged_and_a_commit_is_committed() {
        let repo = TestRepository::new();
        repo.commit_file("a.txt", "um\n", "base");
        repo.commit_file("b.txt", "um\n", "base b");
        std::fs::write(repo.path.join("a.txt"), "dois\n").expect("write");
        let begin = begin(&repo);
        repo.git(&["add", "a.txt"]);
        std::fs::write(repo.path.join("b.txt"), "dois\n").expect("write");
        repo.git(&["add", "b.txt"]);
        repo.git(&["commit", "-q", "-m", "turno"]);

        assert_eq!(
            changes(&repo, &begin),
            vec![
                ("a.txt".to_owned(), TurnChangeKind::Committed),
                ("b.txt".to_owned(), TurnChangeKind::Committed),
            ]
        );
    }

    #[test]
    fn a_change_the_turn_undid_is_reverted() {
        let repo = TestRepository::new();
        repo.commit_file("a.txt", "um\n", "base");
        std::fs::write(repo.path.join("a.txt"), "dois\n").expect("write");
        let begin = begin(&repo);
        repo.git(&["checkout", "--", "a.txt"]);

        assert_eq!(
            changes(&repo, &begin),
            vec![("a.txt".to_owned(), TurnChangeKind::Reverted)]
        );
    }

    #[test]
    fn capturing_never_writes_the_index() {
        let repo = TestRepository::new();
        repo.commit_file("a.txt", "um\n", "base");
        std::fs::write(repo.path.join("a.txt"), "dois\n").expect("write");
        let index = repo.path.join(".git").join("index");
        let before = std::fs::read(&index).expect("the index exists");

        let begin = begin(&repo);
        std::fs::write(repo.path.join("a.txt"), "tres\n").expect("write");
        summarize(&repo.path, &begin, window()).expect("the end is read");

        assert_eq!(std::fs::read(&index).expect("the index exists"), before);
    }

    #[test]
    fn a_folder_that_is_not_a_repository_is_an_error_and_nothing_is_listed() {
        let dir = tempfile::tempdir().expect("temp dir");

        assert!(capture(dir.path(), &BTreeSet::new()).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_is_read_as_its_target_and_never_followed() {
        let repo = TestRepository::new();
        repo.commit_file("dentro.txt", "dentro\n", "base");
        let outside = tempfile::tempdir().expect("temp dir");
        let secret = outside.path().join("segredo.txt");
        std::fs::write(&secret, "conteudo fora\n").expect("write");
        std::os::unix::fs::symlink(&secret, repo.path.join("fora.txt")).expect("link");
        std::os::unix::fs::symlink("dentro.txt", repo.path.join("link.txt")).expect("link");

        // A link is its target's text, whether the target is inside the worktree or not: nothing it points to is read.
        assert_eq!(
            digest_of(&repo.path, "fora.txt"),
            Digest::Link(secret.to_string_lossy().into_owned())
        );
        assert_eq!(
            digest_of(&repo.path, "link.txt"),
            Digest::Link("dentro.txt".to_owned())
        );
    }

    #[test]
    fn a_large_file_is_compared_by_its_size_and_time_not_its_content() {
        let repo = TestRepository::new();
        let big = vec![b'a'; usize::try_from(MAX_HASH_BYTES).expect("fits") + 1];
        std::fs::write(repo.path.join("grande.bin"), &big).expect("write");

        assert!(matches!(
            digest_of(&repo.path, "grande.bin"),
            Digest::Metadata(_, _)
        ));
    }

    #[test]
    fn a_committed_path_that_was_clean_at_the_start_is_still_committed() {
        let repo = TestRepository::new();
        repo.commit_file("base.txt", "x\n", "base");
        let begin = begin(&repo);
        std::fs::write(repo.path.join("base.txt"), "y\n").expect("write");
        repo.git(&["commit", "-q", "-am", "turno"]);

        assert_eq!(
            changes(&repo, &begin),
            vec![("base.txt".to_owned(), TurnChangeKind::Committed)]
        );
    }
}

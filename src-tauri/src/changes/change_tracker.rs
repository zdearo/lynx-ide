//! The changed files of the worktree on screen, kept by the backend. Each change makes a new
//! version, which is sent to the screen; the screen never decides when to read again.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use serde::Serialize;
use specta::Type;
use tauri_specta::Event;

use crate::git::GitError;
use crate::git::git_command::git;

use super::change_list::{ChangedFile, list_changes};

/// The changed files of a worktree at one version. Sent only when something changed.
#[derive(Debug, Clone, Serialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeChangesChanged {
    pub worktree_path: String,
    /// Grows with every change; the screen keeps the newest version it has seen.
    pub version: u32,
    pub files: Vec<ChangedFile>,
    /// HEAD moved since the last version: the branch and the commits may differ too.
    pub git: bool,
}

pub type ChangesSink = Arc<dyn Fn(WorktreeChangesChanged) + Send + Sync>;

#[derive(Default)]
struct Latest {
    version: u32,
    files: Vec<ChangedFile>,
    head: Option<String>,
}

/// Reads one worktree's changes, and sends a new version when they differ from the last one.
pub struct ChangeTracker {
    root: PathBuf,
    reported: String,
    sink: ChangesSink,
    latest: Mutex<Latest>,
}

impl ChangeTracker {
    /// `reported` is the path the screen knows the worktree by; versions carry it.
    pub fn new(root: PathBuf, reported: String, sink: ChangesSink) -> Self {
        Self {
            root,
            reported,
            sink,
            latest: Mutex::default(),
        }
    }

    /// Reads Git again and returns the new version when something changed. `content_may_differ`
    /// says files may have changed on disk: a changed file's content can differ while the list
    /// stays the same, so that is a change too.
    pub fn read(
        &self,
        content_may_differ: bool,
    ) -> Result<Option<WorktreeChangesChanged>, GitError> {
        let mut latest = self.latest.lock().unwrap_or_else(PoisonError::into_inner);
        let files = list_changes(&self.root)?;
        let head = read_head(&self.root);
        let git = latest.version == 0 || head != latest.head;
        if latest.version > 0 && !content_may_differ && !git && files == latest.files {
            return Ok(None);
        }
        latest.version += 1;
        latest.head = head;
        latest.files = files.clone();
        Ok(Some(WorktreeChangesChanged {
            worktree_path: self.reported.clone(),
            version: latest.version,
            files,
            git,
        }))
    }

    /// Reads Git again and sends the new version, if there is one, to the screen.
    pub fn publish(&self, content_may_differ: bool) -> Result<(), GitError> {
        if let Some(change) = self.read(content_may_differ)? {
            (self.sink)(change);
        }
        Ok(())
    }
}

/// The commit HEAD points to; `None` before the first commit.
fn read_head(root: &Path) -> Option<String> {
    git(root)
        .args(["rev-parse", "-q", "--verify", "HEAD"])
        .run()
        .ok()
        .map(|head| head.trim().to_owned())
}

/// Reads the tracker again every `interval`, until the returned sender is dropped. Without a
/// native watch (`content_may_differ`), nothing tells the timer that a file's content changed, so
/// each read is a version; with a watch, the watch reports content and the timer only list changes.
pub fn keep_reading(
    tracker: Arc<ChangeTracker>,
    interval: Duration,
    content_may_differ: bool,
) -> Sender<()> {
    let (keep, stopped) = mpsc::channel::<()>();
    // Without the timer the screen still has the watch, or the reads it asks for.
    let _ = thread::Builder::new()
        .name("changes-tracker".to_owned())
        .spawn(move || {
            while let Err(RecvTimeoutError::Timeout) = stopped.recv_timeout(interval) {
                if let Err(error) = tracker.publish(content_may_differ) {
                    log::error!("could not read the worktree's changes: {error}");
                }
            }
        });
    keep
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::Mutex;

    use super::*;
    use crate::git::test_repository::TestRepository;

    type Seen = Arc<Mutex<Vec<WorktreeChangesChanged>>>;

    fn tracker_of(root: &Path) -> (ChangeTracker, Seen) {
        let seen: Seen = Arc::default();
        let sink = {
            let seen = Arc::clone(&seen);
            Arc::new(move |change| seen.lock().expect("seen").push(change)) as ChangesSink
        };
        (
            ChangeTracker::new(root.to_owned(), "/reported".to_owned(), sink),
            seen,
        )
    }

    #[test]
    fn the_first_read_is_a_version_and_an_unchanged_read_is_no_event() {
        let repo = TestRepository::new();
        fs::write(repo.path.join("a.txt"), "x\n").expect("write");
        let (tracker, seen) = tracker_of(&repo.path);

        tracker.publish(false).expect("first");
        tracker.publish(false).expect("second");

        let seen = seen.lock().expect("seen");
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].version, 1);
        assert_eq!(seen[0].worktree_path, "/reported");
        assert_eq!(seen[0].files.len(), 1);
    }

    #[test]
    fn a_changed_list_is_the_next_version() {
        let repo = TestRepository::new();
        let (tracker, seen) = tracker_of(&repo.path);
        tracker.publish(false).expect("first");

        fs::write(repo.path.join("a.txt"), "x\n").expect("write");
        tracker.publish(false).expect("second");

        let versions: Vec<u32> = seen
            .lock()
            .expect("seen")
            .iter()
            .map(|change| change.version)
            .collect();
        assert_eq!(versions, [1, 2]);
    }

    #[test]
    fn a_content_change_is_a_new_version_even_when_the_list_is_the_same() {
        let repo = TestRepository::new();
        fs::write(repo.path.join("a.txt"), "x\n").expect("write");
        let (tracker, seen) = tracker_of(&repo.path);
        tracker.publish(false).expect("first");

        tracker.publish(true).expect("content change");

        let seen = seen.lock().expect("seen");
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[1].version, 2);
        assert!(!seen[1].git);
    }

    #[test]
    fn without_a_watch_every_timer_read_is_a_version_even_when_nothing_changed() {
        let repo = TestRepository::new();
        let (tracker, seen) = tracker_of(&repo.path);
        let timer = keep_reading(Arc::new(tracker), Duration::from_millis(10), true);

        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while seen.lock().expect("seen").len() < 3 && std::time::Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        drop(timer);

        let versions: Vec<u32> = seen
            .lock()
            .expect("seen")
            .iter()
            .map(|change| change.version)
            .collect();
        assert!(versions.len() >= 3, "got {versions:?}");
        assert!(
            versions.windows(2).all(|pair| pair[0] < pair[1]),
            "{versions:?}"
        );
    }

    #[test]
    fn with_a_watch_an_unchanged_timer_read_is_no_event() {
        let repo = TestRepository::new();
        let (tracker, seen) = tracker_of(&repo.path);
        let tracker = Arc::new(tracker);
        tracker.publish(false).expect("first");
        let timer = keep_reading(Arc::clone(&tracker), Duration::from_millis(10), false);

        thread::sleep(Duration::from_millis(200));
        drop(timer);

        assert_eq!(seen.lock().expect("seen").len(), 1);
    }

    #[test]
    fn a_new_commit_moves_head_and_says_so() {
        let repo = TestRepository::new();
        let (tracker, seen) = tracker_of(&repo.path);
        tracker.publish(false).expect("first");

        repo.commit_file("b.txt", "x\n", "second");
        tracker.publish(false).expect("after commit");

        let seen = seen.lock().expect("seen");
        assert_eq!(seen.len(), 2);
        assert!(seen[1].git);
    }
}

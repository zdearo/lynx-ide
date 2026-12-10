//! The changed files of the worktree on screen, kept by the backend. Each change makes a new
//! version, which is sent to the screen; the screen never decides when to read again.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri_specta::Event;

use crate::error::AppError;
use crate::git::git_command::git;
use crate::remote::{RemoteState, project};

use super::change_list::{ChangedFile, list_changes, parse_status};
use super::line_counts::parse_numstat;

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

/// The app's version sequence, shared by every watch. A retired watch cannot issue another version.
#[derive(Clone, Default)]
pub struct ChangeVersions(Arc<Mutex<VersionClock>>);

#[derive(Default)]
struct VersionClock {
    watch: u64,
    version: u32,
}

impl ChangeVersions {
    pub fn retire(&self) {
        self.start();
    }

    fn start(&self) -> u64 {
        let mut clock = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        clock.watch += 1;
        clock.watch
    }

    fn current(&self, watch: u64) -> bool {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).watch == watch
    }

    fn next(&self, watch: u64) -> Option<u32> {
        let mut clock = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if clock.watch != watch {
            return None;
        }
        clock.version += 1;
        Some(clock.version)
    }
}

#[derive(Default)]
struct Latest {
    version: u32,
    files: Vec<ChangedFile>,
    head: Option<String>,
}

/// Reads one worktree's changes, and sends a new version when they differ from the last one.
type ChangeReader =
    Box<dyn Fn() -> Result<(Vec<ChangedFile>, Option<String>), AppError> + Send + Sync>;

pub struct ChangeTracker {
    read_change: ChangeReader,
    reported: String,
    sink: ChangesSink,
    latest: Mutex<Latest>,
    versions: ChangeVersions,
    watch: u64,
}

impl ChangeTracker {
    /// `reported` is the path the screen knows the worktree by; versions carry it.
    pub fn new(
        root: PathBuf,
        reported: String,
        sink: ChangesSink,
        versions: ChangeVersions,
    ) -> Self {
        Self::with_reader(
            reported,
            sink,
            versions,
            Box::new(move || Ok((list_changes(&root)?, read_head(&root)))),
        )
    }

    pub fn new_remote(
        remote: Arc<RemoteState>,
        reported: String,
        sink: ChangesSink,
        versions: ChangeVersions,
    ) -> Self {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Snapshot {
            status: String,
            head: Option<String>,
            staged_counts: String,
            unstaged_counts: String,
        }
        let key = reported.clone();
        Self::with_reader(
            reported,
            sink,
            versions,
            Box::new(move || {
                // Resolve again on each poll: forgetting a host or checkout revokes the watch.
                let (host, workspace) = remote
                    .workspace_for_key(&key)
                    .map_err(AppError::TaskFailed)?
                    .ok_or_else(|| AppError::WorktreeNotFound(key.clone()))?;
                let snapshot: Snapshot = project::ui(
                    &host.alias,
                    &workspace.checkout,
                    "status",
                    serde_json::Value::Null,
                )?;
                let staged = parse_numstat(&snapshot.staged_counts);
                let unstaged = parse_numstat(&snapshot.unstaged_counts);
                let mut files = parse_status(&snapshot.status);
                for file in &mut files {
                    file.staged_lines = staged.get(&file.path).copied();
                    file.unstaged_lines = unstaged.get(&file.path).copied();
                }
                Ok((files, snapshot.head))
            }),
        )
    }

    fn with_reader(
        reported: String,
        sink: ChangesSink,
        versions: ChangeVersions,
        read_change: ChangeReader,
    ) -> Self {
        let watch = versions.start();
        Self {
            read_change,
            reported,
            sink,
            latest: Mutex::default(),
            versions,
            watch,
        }
    }

    /// Reads Git again and returns the new version when something changed. `content_may_differ`
    /// says files may have changed on disk: a changed file's content can differ while the list
    /// stays the same, so that is a change too.
    pub fn read(
        &self,
        content_may_differ: bool,
    ) -> Result<Option<WorktreeChangesChanged>, AppError> {
        self.read_with_git_hint(content_may_differ, false)
    }

    fn read_with_git_hint(
        &self,
        content_may_differ: bool,
        git_may_differ: bool,
    ) -> Result<Option<WorktreeChangesChanged>, AppError> {
        let mut latest = self.latest.lock().unwrap_or_else(PoisonError::into_inner);
        if !self.versions.current(self.watch) {
            return Ok(None);
        }
        let (files, head) = (self.read_change)()?;
        let git = git_may_differ || latest.version == 0 || head != latest.head;
        if latest.version > 0 && !content_may_differ && !git && files == latest.files {
            return Ok(None);
        }
        // A timer or explicit refresh can still hold the old tracker while the new watch starts.
        let Some(version) = self.versions.next(self.watch) else {
            return Ok(None);
        };
        latest.version = version;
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
    pub fn publish(&self, content_may_differ: bool) -> Result<(), AppError> {
        self.publish_with_git_hint(content_may_differ, false)
    }

    /// A native watch saw the index or HEAD change, even if HEAD still points to the same commit.
    pub fn publish_watched_change(&self, git_may_differ: bool) -> Result<(), AppError> {
        self.publish_with_git_hint(true, git_may_differ)
    }

    fn publish_with_git_hint(
        &self,
        content_may_differ: bool,
        git_may_differ: bool,
    ) -> Result<(), AppError> {
        if let Some(change) = self.read_with_git_hint(content_may_differ, git_may_differ)? {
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
            ChangeTracker::new(
                root.to_owned(),
                "/reported".to_owned(),
                sink,
                ChangeVersions::default(),
            ),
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
    fn returning_to_a_worktree_keeps_versions_newer_and_retires_old_trackers() {
        let a = TestRepository::new();
        let b = TestRepository::new();
        let versions = ChangeVersions::default();
        let seen = Arc::<Mutex<Vec<WorktreeChangesChanged>>>::default();
        let sink: ChangesSink = {
            let seen = Arc::clone(&seen);
            Arc::new(move |change| seen.lock().expect("seen").push(change))
        };
        let watch = |root: &Path, reported: &str| {
            ChangeTracker::new(
                root.to_owned(),
                reported.to_owned(),
                Arc::clone(&sink),
                versions.clone(),
            )
        };

        let first_a = watch(&a.path, "/a");
        first_a.publish(false).expect("A");
        first_a.publish(true).expect("A edited");
        let old_b = watch(&b.path, "/b");
        old_b.publish(false).expect("B");
        fs::write(a.path.join("new-on-a.txt"), "x\n").expect("write while away");
        let returned_a = watch(&a.path, "/a");
        returned_a.publish(false).expect("return to A");

        first_a.publish(true).expect("late A timer");
        old_b.publish(true).expect("late B timer");
        versions.retire();
        returned_a.publish(true).expect("timer after stop");

        let seen = seen.lock().expect("seen");
        let revisions: Vec<_> = seen
            .iter()
            .map(|change| (change.worktree_path.as_str(), change.version))
            .collect();
        assert_eq!(revisions, [("/a", 1), ("/a", 2), ("/b", 3), ("/a", 4)]);
        assert_eq!(seen[3].files.len(), 1);
        assert_eq!(seen[3].files[0].path, "new-on-a.txt");
    }

    #[test]
    fn switching_branches_at_the_same_commit_still_reports_git() {
        let repo = TestRepository::new();
        let (tracker, seen) = tracker_of(&repo.path);
        tracker.publish(false).expect("baseline");

        repo.git(&["switch", "-c", "same-commit"]);
        tracker
            .publish_watched_change(true)
            .expect("native HEAD change");

        let seen = seen.lock().expect("seen");
        assert_eq!(seen.len(), 2);
        assert!(seen[1].git);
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

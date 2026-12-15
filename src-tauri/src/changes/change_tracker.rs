//! The changed files of watched worktrees, kept by the backend. Each change makes a new
//! version, which is sent to the screen; the screen never decides when to read again.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use serde::Serialize;
use specta::Type;
use tauri_specta::Event;

use crate::error::AppError;

use lynx_core::changes::change_list::ChangedFile;
use lynx_core::watching::ChangeSnapshot;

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

/// The app's version sequence, shared by every watch. Each watch has its own lifetime: stopping
/// one does not retire another.
#[derive(Clone, Default)]
pub struct ChangeVersions(Arc<Mutex<VersionClock>>);

#[derive(Default)]
struct VersionClock {
    version: u32,
}

/// One watch's lifetime. Retiring it stops late reads from that tracker without touching others.
#[derive(Clone)]
pub struct WatchToken(Arc<AtomicBool>);

impl WatchToken {
    fn active(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

impl ChangeVersions {
    fn start(&self) -> WatchToken {
        WatchToken(Arc::new(AtomicBool::new(true)))
    }

    fn current(&self, watch: &WatchToken) -> bool {
        watch.active()
    }

    fn next(&self, watch: &WatchToken) -> Option<u32> {
        if !self.current(watch) {
            return None;
        }
        let mut clock = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if !self.current(watch) {
            return None;
        }
        clock.version += 1;
        Some(clock.version)
    }

    pub fn retire(&self, watch: &WatchToken) {
        watch.0.store(false, Ordering::Release);
    }
}

#[derive(Default)]
struct Latest {
    version: u32,
    files: Vec<ChangedFile>,
    head: Option<String>,
    git: bool,
}

/// Reads one worktree's changes, and sends a new version when they differ from the last one.
type ChangeReader = Box<dyn Fn() -> Result<ChangeSnapshot, AppError> + Send + Sync>;

pub struct ChangeTracker {
    read_change: ChangeReader,
    reported: String,
    sink: ChangesSink,
    latest: Mutex<Latest>,
    versions: ChangeVersions,
    watch: WatchToken,
}

impl ChangeTracker {
    /// `reported` is the path the screen knows the worktree by; versions carry it.
    pub fn new(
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

    /// Stops this tracker from issuing any more versions. Other trackers keep running.
    pub fn retire(&self) {
        self.versions.retire(&self.watch);
    }

    /// The newest version already read, for a screen that joins a worktree already watched.
    /// It neither reads Git nor sends an event.
    pub fn latest_change(&self) -> Option<WorktreeChangesChanged> {
        let latest = self.latest.lock().unwrap_or_else(PoisonError::into_inner);
        (latest.version > 0).then(|| WorktreeChangesChanged {
            worktree_path: self.reported.clone(),
            version: latest.version,
            files: latest.files.clone(),
            git: latest.git,
        })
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
        if !self.versions.current(&self.watch) {
            return Ok(None);
        }
        let (files, head) = (self.read_change)()?;
        let git = git_may_differ || latest.version == 0 || head != latest.head;
        if latest.version > 0 && !content_may_differ && !git && files == latest.files {
            return Ok(None);
        }
        // A timer or explicit refresh can still hold the old tracker while its watch is stopped.
        let Some(version) = self.versions.next(&self.watch) else {
            return Ok(None);
        };
        latest.version = version;
        latest.head = head;
        latest.git = git;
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
    use lynx_core::watching;
    use std::fs;
    use std::path::Path;
    use std::sync::Mutex;

    use super::*;
    use crate::git::test_repository::TestRepository;

    fn local_reader(root: &Path) -> ChangeReader {
        let root = root.to_owned();
        Box::new(move || Ok(watching::read_changes(&root)?))
    }

    type Seen = Arc<Mutex<Vec<WorktreeChangesChanged>>>;

    fn tracker_of(root: &Path) -> (ChangeTracker, Seen) {
        let seen: Seen = Arc::default();
        let sink = {
            let seen = Arc::clone(&seen);
            Arc::new(move |change| seen.lock().expect("seen").push(change)) as ChangesSink
        };
        (
            ChangeTracker::new(
                "/reported".to_owned(),
                sink,
                ChangeVersions::default(),
                local_reader(root),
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
    fn latest_change_returns_the_last_version_without_reading_or_emitting() {
        let repo = TestRepository::new();
        fs::write(repo.path.join("a.txt"), "x\n").expect("write");
        let (tracker, seen) = tracker_of(&repo.path);

        assert!(tracker.latest_change().is_none());
        tracker.publish(false).expect("first");
        fs::write(repo.path.join("b.txt"), "y\n").expect("write");

        let latest = tracker.latest_change().expect("latest");
        assert_eq!(latest.version, 1);
        assert_eq!(latest.files.len(), 1);
        assert_eq!(seen.lock().expect("seen").len(), 1);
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
    fn simultaneous_worktrees_have_independent_trackers_and_versions() {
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
                reported.to_owned(),
                Arc::clone(&sink),
                versions.clone(),
                local_reader(root),
            )
        };

        let first = watch(&a.path, "/a");
        let second = watch(&b.path, "/b");
        first.publish(false).expect("A");
        second.publish(false).expect("B");

        first.retire();
        second.publish(true).expect("B still active");
        first.publish(true).expect("A retired");
        second.retire();
        second.publish(true).expect("B retired");

        let seen = seen.lock().expect("seen");
        let revisions: Vec<_> = seen
            .iter()
            .map(|change| (change.worktree_path.as_str(), change.version))
            .collect();
        assert_eq!(revisions, [("/a", 1), ("/b", 2), ("/b", 3)]);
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
                reported.to_owned(),
                Arc::clone(&sink),
                versions.clone(),
                local_reader(root),
            )
        };

        let first_a = watch(&a.path, "/a");
        first_a.publish(false).expect("A");
        first_a.publish(true).expect("A edited");
        let old_b = watch(&b.path, "/b");
        old_b.publish(false).expect("B");
        first_a.retire();
        old_b.retire();
        fs::write(a.path.join("new-on-a.txt"), "x\n").expect("write while away");
        let returned_a = watch(&a.path, "/a");
        returned_a.publish(false).expect("return to A");

        first_a.publish(true).expect("late A timer");
        old_b.publish(true).expect("late B timer");
        returned_a.retire();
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

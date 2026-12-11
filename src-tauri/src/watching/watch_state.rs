use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tauri::AppHandle;
use tauri_specta::Event;

use crate::changes::change_tracker::{
    ChangeTracker, ChangeVersions, WorktreeChangesChanged, keep_reading,
};
use crate::error::AppError;
use crate::remote::RemoteState;
use crate::workspace::workspace_service::WorkspaceService;
use crate::workspace::worktree_target::WorktreeTarget;

use super::worktree_events::WorktreeChanged;
use super::worktree_watcher::{ChangeSink, WorktreeWatcher};

/// How often the changes are read again when no native watch runs: the only way to notice them.
const UNWATCHED_INTERVAL: Duration = Duration::from_secs(4);
/// With a native watch, the timer only catches what the watch cannot see: ignored folders, a remote.
const WATCHED_INTERVAL: Duration = Duration::from_secs(30);

/// The one worktree being watched: the one on screen.
#[derive(Clone, Default)]
pub struct WatchState {
    active: Arc<Mutex<Option<Watching>>>,
    versions: ChangeVersions,
}

struct Watching {
    reported: String,
    tracker: Arc<ChangeTracker>,
    /// Dropping it stops the timer; the native watch stops with `_watcher`.
    _timer: Sender<()>,
    _watcher: Option<WorktreeWatcher>,
}

impl WatchState {
    fn tracker_of(&self, reported: &str) -> Option<Arc<ChangeTracker>> {
        let active = self.active.lock().unwrap_or_else(PoisonError::into_inner);
        active
            .as_ref()
            .filter(|watching| watching.reported == reported)
            .map(|watching| Arc::clone(&watching.tracker))
    }

    pub fn watch(
        &self,
        app: AppHandle,
        workspace: &WorkspaceService,
        remote: Arc<RemoteState>,
        worktree_path: Option<String>,
    ) -> Result<Option<WorktreeChangesChanged>, AppError> {
        let mut active = self.active.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(reported) = worktree_path else {
            self.versions.retire();
            *active = None;
            return Ok(None);
        };
        let target =
            WorktreeTarget::from_key(Some(&remote), &reported, "SSH worktrees are unavailable.")
                .map_err(AppError::TaskFailed)?;
        if active
            .as_ref()
            .is_some_and(|watching| watching.reported == reported)
        {
            return Ok(None);
        }
        let WorktreeTarget::Local(_) = target else {
            *active = None;
            let changes_app = app.clone();
            let file_status = Mutex::new(Vec::new());
            let key = reported.clone();
            let tracker = Arc::new(ChangeTracker::new(
                reported.clone(),
                Arc::new(move |change| {
                    // Refresh normal Files listings only when Git detects changed paths.
                    // Polling alone does not cause a directory reload every few seconds.
                    let mut paths = file_status.lock().unwrap_or_else(PoisonError::into_inner);
                    let current: Vec<_> = change
                        .files
                        .iter()
                        .map(|file| (file.path.clone(), file.staged, file.unstaged))
                        .collect();
                    if current != *paths {
                        *paths = current;
                        let _ = (WorktreeChanged {
                            worktree_path: change.worktree_path.clone(),
                            directories: Vec::new(),
                            everything: true,
                            git: change.git,
                        })
                        .emit(&changes_app);
                    }
                    let _ = change.emit(&changes_app);
                }),
                self.versions.clone(),
                Box::new(move || WorktreeTarget::poll_changes(&remote, &key)),
            ));
            let timer = keep_reading(Arc::clone(&tracker), UNWATCHED_INTERVAL, true);
            *active = Some(Watching {
                reported,
                tracker: Arc::clone(&tracker),
                _timer: timer,
                _watcher: None,
            });
            // SSH latency must not hold the selection lock and stall switching to another worktree.
            drop(active);
            return tracker.read(false);
        };

        let root = workspace.resolve_worktree(&reported)?;
        // Stop the old watch first: two native watchers on one worktree would report twice.
        *active = None;

        let changes_app = app.clone();
        let target = WorktreeTarget::Local(root.clone());
        let tracker = Arc::new(ChangeTracker::new(
            reported.clone(),
            Arc::new(move |change| {
                let _ = change.emit(&changes_app);
            }),
            self.versions.clone(),
            Box::new(move || target.read_changes()),
        ));

        let watch_tracker = Arc::clone(&tracker);
        let watch_app = app.clone();
        let sink: ChangeSink = Arc::new(move |change| {
            let git = change.git;
            let _ = change.emit(&watch_app);
            if let Err(error) = watch_tracker.publish_watched_change(git) {
                log::error!("could not read the worktree's changes: {error}");
            }
        });
        let watcher = WorktreeWatcher::start(&root, reported.clone(), sink).ok();
        let interval = if watcher.is_some() {
            WATCHED_INTERVAL
        } else {
            UNWATCHED_INTERVAL
        };
        let timer = keep_reading(Arc::clone(&tracker), interval, watcher.is_none());

        // The first version is returned, not sent: the screen takes it before it listens for events.
        // A failure is reported, and the timer retries.
        let first = tracker.read(false);
        *active = Some(Watching {
            reported,
            tracker,
            _timer: timer,
            _watcher: watcher,
        });
        let change = first?;
        Ok(change)
    }

    pub fn refresh(&self, worktree_path: &str) -> Result<(), AppError> {
        if let Some(tracker) = self.tracker_of(worktree_path) {
            tracker.publish(true)?;
        }
        Ok(())
    }
}

use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tauri::{AppHandle, State};
use tauri_specta::Event;

use crate::changes::change_tracker::{
    ChangeTracker, ChangeVersions, WorktreeChangesChanged, keep_reading,
};
use crate::error::{AppError, IpcError};
use crate::process::blocking_task::run_blocking;
use crate::remote::RemoteState;
use crate::workspace::workspace_service::WorkspaceService;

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
}

/// Watches this worktree, and stops watching the previous one. `None` only stops. The changed
/// files are read here too and sent to the screen as they change.
#[tauri::command]
#[specta::specta]
pub async fn watch_worktree(
    app: AppHandle,
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    state: State<'_, WatchState>,
    worktree_path: Option<String>,
) -> Result<Option<WorktreeChangesChanged>, IpcError> {
    let workspace = workspace.inner().clone();
    let remote = Arc::clone(remote.inner());
    let state = state.inner().clone();
    run_blocking(move || {
        let mut active = state.active.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(reported) = worktree_path else {
            state.versions.retire();
            *active = None;
            return Ok(None);
        };
        let is_remote = remote
            .workspace_for_key(&reported)
            .map_err(AppError::TaskFailed)?
            .is_some();
        if active
            .as_ref()
            .is_some_and(|watching| watching.reported == reported)
        {
            return Ok(None);
        }
        if is_remote {
            *active = None;
            let changes_app = app.clone();
            let file_status = Mutex::new(Vec::new());
            let tracker = Arc::new(ChangeTracker::new_remote(
                remote,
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
                state.versions.clone(),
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
        }

        let root: PathBuf = workspace.resolve_worktree(&reported)?;
        // Stop the old watch first: two native watchers on one worktree would report twice.
        *active = None;

        let changes_app = app.clone();
        let tracker = Arc::new(ChangeTracker::new(
            root.clone(),
            reported.clone(),
            Arc::new(move |change| {
                let _ = change.emit(&changes_app);
            }),
            state.versions.clone(),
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
    })
    .await
}

/// Reads the changes of the worktree on screen again now, after the screen changed something on
/// disk. A new version goes out even when the list is the same: a diff on screen may be stale.
/// A worktree that is not on screen has nothing to read for, so it is a no-op.
#[tauri::command]
#[specta::specta]
pub async fn refresh_changes(
    state: State<'_, WatchState>,
    worktree_path: String,
) -> Result<(), IpcError> {
    let state = state.inner().clone();
    run_blocking(move || {
        if let Some(tracker) = state.tracker_of(&worktree_path) {
            tracker.publish(true)?;
        }
        Ok(())
    })
    .await
}

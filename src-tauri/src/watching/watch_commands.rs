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
use crate::workspace::workspace_service::WorkspaceService;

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
    state: State<'_, WatchState>,
    worktree_path: Option<String>,
) -> Result<Option<WorktreeChangesChanged>, IpcError> {
    let workspace = workspace.inner().clone();
    let state = state.inner().clone();
    run_blocking(move || {
        let mut active = state.active.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(reported) = worktree_path else {
            state.versions.retire();
            *active = None;
            return Ok(None);
        };
        let root: PathBuf = workspace.resolve_worktree(&reported)?;
        if active
            .as_ref()
            .is_some_and(|watching| watching.reported == reported)
        {
            return Ok(None);
        }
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
        let first = tracker.read(false).map_err(AppError::from);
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
            tracker.publish(true).map_err(AppError::from)?;
        }
        Ok(())
    })
    .await
}

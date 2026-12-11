use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tauri::AppHandle;
use tauri_specta::Event;

use lynx_server::protocol::ServerEvent;

use crate::changes::change_tracker::{
    ChangeTracker, ChangeVersions, WorktreeChangesChanged, keep_reading,
};
use crate::error::AppError;
use crate::remote::RemoteState;
use crate::remote::server_connection::WatchHandle;
use crate::workspace::workspace_service::WorkspaceService;
use crate::workspace::worktree_target::WorktreeTarget;

use super::worktree_events::WorktreeChanged;
use super::{ChangeSink, WorktreeWatcher};

/// How often the changes are read again when no native watch runs: the only way to notice them.
const UNWATCHED_INTERVAL: Duration = Duration::from_secs(4);
/// With a native watch (here or on the remote host), the timer only catches what the watch
/// cannot see: ignored folders. The remote worktree's events come over the server channel.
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
    _remote_watch: Option<Arc<WatchHandle>>,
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
        if let WorktreeTarget::Remote(_, saved, endpoint) = target {
            // Stop the old watch first: the host keeps only this subscription.
            *active = None;
            let changes_app = app.clone();
            let key = reported.clone();
            let reader_remote = Arc::clone(&remote);
            let tracker = Arc::new(ChangeTracker::new(
                reported.clone(),
                Arc::new(move |change| {
                    let _ = change.emit(&changes_app);
                }),
                self.versions.clone(),
                Box::new(move || WorktreeTarget::read_changes_for_key(&reader_remote, &key)),
            ));

            let watch_tracker = Arc::clone(&tracker);
            let watch_app = app.clone();
            let event_path = reported.clone();
            let sink: Arc<dyn Fn(ServerEvent) + Send + Sync> = Arc::new(move |event| match event {
                ServerEvent::WatchChanged {
                    directories,
                    everything,
                    git,
                } => {
                    let _ = (WorktreeChanged {
                        worktree_path: event_path.clone(),
                        directories,
                        everything,
                        git,
                    })
                    .emit(&watch_app);
                    if let Err(error) = watch_tracker.publish_watched_change(git) {
                        log::error!("could not read the worktree's changes: {error}");
                    }
                }
                ServerEvent::WatchError { message } => {
                    log::warn!("the remote watcher stopped: {message}");
                }
                _ => {}
            });
            let remote_watch = endpoint.watch(saved.checkout.path.clone(), sink);
            let timer = keep_reading(Arc::clone(&tracker), WATCHED_INTERVAL, false);

            *active = Some(Watching {
                reported,
                tracker: Arc::clone(&tracker),
                _timer: timer,
                _watcher: None,
                _remote_watch: Some(remote_watch),
            });
            // Stored first, then the lock drops: the first read goes over SSH and must not
            // stall switching to another worktree. It is returned, not sent: the screen
            // takes it before it listens for events. The slow timer is the safety net for
            // what the watch cannot see.
            drop(active);
            return tracker.read(false);
        }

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
            let _ = WorktreeChanged::from(&change).emit(&watch_app);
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
            _remote_watch: None,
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

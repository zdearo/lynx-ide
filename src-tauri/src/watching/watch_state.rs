use std::collections::{HashMap, HashSet};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use tauri::Emitter;
use tauri::{AppHandle, EventTarget, Runtime, WebviewWindow};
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

type Subscribers = Arc<Mutex<HashSet<String>>>;

/// Watches worktrees for every window. Each window owns one selection; windows watching the same
/// worktree share its watch, and a window closes alone without stopping another's watch.
#[derive(Clone, Default)]
pub struct WatchState {
    registry: Arc<Mutex<Registry>>,
    versions: ChangeVersions,
}

#[derive(Default)]
struct Registry {
    windows: HashMap<String, WindowWatch>,
    watches: HashMap<String, Arc<SharedWatch>>,
    hooked: HashSet<String>,
    destroyed: HashSet<String>,
}

struct WindowWatch {
    reported: String,
    watch: Arc<SharedWatch>,
}

struct SharedWatch {
    tracker: Arc<ChangeTracker>,
    subscribers: Subscribers,
    initialized: Mutex<bool>,
    initialized_changed: Condvar,
    _resources: Mutex<SharedResources>,
}

struct SharedResources {
    /// Dropping it stops the timer; the native watch stops with `_watcher`.
    _timer: Sender<()>,
    _watcher: Option<WorktreeWatcher>,
    _remote_watch: Option<Arc<WatchHandle>>,
}

impl Drop for SharedWatch {
    fn drop(&mut self) {
        self.tracker.retire();
    }
}

impl SharedWatch {
    fn new(
        tracker: Arc<ChangeTracker>,
        subscribers: Subscribers,
        timer: Sender<()>,
        watcher: Option<WorktreeWatcher>,
        remote_watch: Option<Arc<WatchHandle>>,
    ) -> Self {
        Self {
            tracker,
            subscribers,
            initialized: Mutex::new(false),
            initialized_changed: Condvar::new(),
            _resources: Mutex::new(SharedResources {
                _timer: timer,
                _watcher: watcher,
                _remote_watch: remote_watch,
            }),
        }
    }

    fn add_subscriber(&self, window_label: &str) {
        self.subscribers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(window_label.to_owned());
    }

    /// Removes the window and says whether no subscriber is left.
    fn remove_subscriber(&self, window_label: &str) -> bool {
        let mut subscribers = self
            .subscribers
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        subscribers.remove(window_label);
        subscribers.is_empty()
    }

    fn wait_initialized(&self) {
        let mut initialized = self
            .initialized
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        while !*initialized {
            initialized = self
                .initialized_changed
                .wait(initialized)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn mark_initialized(&self) {
        let mut initialized = self
            .initialized
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *initialized = true;
        self.initialized_changed.notify_all();
    }
}

fn subscriber_labels(subscribers: &Subscribers) -> Vec<String> {
    subscribers
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .cloned()
        .collect()
}

fn emit_changes<R: Runtime>(
    app: &AppHandle<R>,
    subscribers: &Subscribers,
    change: &WorktreeChangesChanged,
) {
    for label in subscriber_labels(subscribers) {
        let _ = app.emit_to(
            EventTarget::webview_window(label),
            WorktreeChangesChanged::NAME,
            change.clone(),
        );
    }
}

fn emit_worktree_changed<R: Runtime>(
    app: &AppHandle<R>,
    subscribers: &Subscribers,
    change: &WorktreeChanged,
) {
    for label in subscriber_labels(subscribers) {
        let _ = app.emit_to(
            EventTarget::webview_window(label),
            WorktreeChanged::NAME,
            change.clone(),
        );
    }
}

/// Removes a window's selection. Returns the watch to retire when it has no subscribers left.
fn detach_window(registry: &mut Registry, window_label: &str) -> Option<Arc<SharedWatch>> {
    let window = registry.windows.remove(window_label)?;
    if !window.watch.remove_subscriber(window_label) {
        return None;
    }
    if registry
        .watches
        .get(&window.reported)
        .is_some_and(|watch| Arc::ptr_eq(watch, &window.watch))
    {
        registry.watches.remove(&window.reported);
    }
    Some(window.watch)
}

fn retire_watch(watch: Option<Arc<SharedWatch>>) {
    if let Some(watch) = watch {
        watch.tracker.retire();
        drop(watch);
    }
}

impl WatchState {
    /// Watches a worktree for one window, replacing that window's previous selection. `None`
    /// only suspends it. A reload of the same worktree reuses the watch and returns its latest
    /// baseline without reading Git again.
    pub fn watch<R: Runtime>(
        &self,
        app: AppHandle<R>,
        workspace: &WorkspaceService,
        remote: &Arc<RemoteState>,
        window_label: &str,
        worktree_path: Option<String>,
    ) -> Result<Option<WorktreeChangesChanged>, AppError> {
        self.watch_in(app, workspace, Some(remote), window_label, worktree_path)
    }

    fn watch_in<R: Runtime>(
        &self,
        app: AppHandle<R>,
        workspace: &WorkspaceService,
        remote: Option<&Arc<RemoteState>>,
        window_label: &str,
        worktree_path: Option<String>,
    ) -> Result<Option<WorktreeChangesChanged>, AppError> {
        let Some(reported) = worktree_path else {
            self.suspend_window(window_label);
            return Ok(None);
        };
        let mut registry = self.registry.lock().unwrap_or_else(PoisonError::into_inner);
        if registry.destroyed.contains(window_label) {
            return Ok(None);
        }
        if let Some(window) = registry.windows.get(window_label)
            && window.reported == reported
        {
            let existing = Arc::clone(&window.watch);
            drop(registry);
            existing.wait_initialized();
            return Ok(existing.tracker.latest_change());
        }
        if let Some(existing) = registry.watches.get(&reported).cloned() {
            let retired = detach_window(&mut registry, window_label);
            existing.add_subscriber(window_label);
            registry.windows.insert(
                window_label.to_owned(),
                WindowWatch {
                    reported,
                    watch: Arc::clone(&existing),
                },
            );
            drop(registry);
            retire_watch(retired);
            existing.wait_initialized();
            return Ok(existing.tracker.latest_change());
        }
        let shared =
            self.create_shared_watch(&app, workspace, remote, reported.clone(), window_label)?;
        let retired = detach_window(&mut registry, window_label);
        registry
            .watches
            .insert(reported.clone(), Arc::clone(&shared));
        registry.windows.insert(
            window_label.to_owned(),
            WindowWatch {
                reported,
                watch: Arc::clone(&shared),
            },
        );
        drop(registry);
        retire_watch(retired);

        // The first version is returned, not sent: the screen takes it before it listens for
        // events. Another window joining meanwhile waits for it and receives the same baseline.
        let first = shared.tracker.read(false);
        shared.mark_initialized();
        first
    }

    fn create_shared_watch<R: Runtime>(
        &self,
        app: &AppHandle<R>,
        workspace: &WorkspaceService,
        remote: Option<&Arc<RemoteState>>,
        reported: String,
        window_label: &str,
    ) -> Result<Arc<SharedWatch>, AppError> {
        let target = WorktreeTarget::from_key(
            remote.map(Arc::as_ref),
            &reported,
            "SSH worktrees are unavailable.",
        )
        .map_err(AppError::TaskFailed)?;
        let subscribers: Subscribers = Arc::new(Mutex::new(HashSet::new()));
        subscribers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(window_label.to_owned());

        if let WorktreeTarget::Remote(_, saved, endpoint) = target {
            let Some(remote) = remote else {
                return Err(AppError::TaskFailed(
                    "SSH worktrees are unavailable.".into(),
                ));
            };
            let changes_app = app.clone();
            let change_subscribers = Arc::clone(&subscribers);
            let reader_remote = Arc::clone(remote);
            let reader_key = reported.clone();
            let tracker = Arc::new(ChangeTracker::new(
                reported.clone(),
                Arc::new(move |change| {
                    emit_changes(&changes_app, &change_subscribers, &change);
                }),
                self.versions.clone(),
                Box::new(move || WorktreeTarget::read_changes_for_key(&reader_remote, &reader_key)),
            ));

            let watch_tracker = Arc::clone(&tracker);
            let watch_app = app.clone();
            let watch_subscribers = Arc::clone(&subscribers);
            let event_path = reported;
            let sink: Arc<dyn Fn(ServerEvent) + Send + Sync> = Arc::new(move |event| match event {
                ServerEvent::WatchChanged {
                    directories,
                    everything,
                    git,
                } => {
                    let changed = WorktreeChanged {
                        worktree_path: event_path.clone(),
                        directories,
                        everything,
                        git,
                    };
                    emit_worktree_changed(&watch_app, &watch_subscribers, &changed);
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
            return Ok(Arc::new(SharedWatch::new(
                tracker,
                subscribers,
                timer,
                None,
                Some(remote_watch),
            )));
        }

        let root = workspace.resolve_worktree(&reported)?;
        let changes_app = app.clone();
        let change_subscribers = Arc::clone(&subscribers);
        let target = WorktreeTarget::Local(root.clone());
        let tracker = Arc::new(ChangeTracker::new(
            reported.clone(),
            Arc::new(move |change| {
                emit_changes(&changes_app, &change_subscribers, &change);
            }),
            self.versions.clone(),
            Box::new(move || target.read_changes()),
        ));

        let watch_tracker = Arc::clone(&tracker);
        let watch_app = app.clone();
        let watch_subscribers = Arc::clone(&subscribers);
        let sink: ChangeSink = Arc::new(move |change| {
            let git = change.git;
            let changed = WorktreeChanged::from(&change);
            emit_worktree_changed(&watch_app, &watch_subscribers, &changed);
            if let Err(error) = watch_tracker.publish_watched_change(git) {
                log::error!("could not read the worktree's changes: {error}");
            }
        });
        let watcher = WorktreeWatcher::start(&root, reported, sink).ok();
        let interval = if watcher.is_some() {
            WATCHED_INTERVAL
        } else {
            UNWATCHED_INTERVAL
        };
        let timer = keep_reading(Arc::clone(&tracker), interval, watcher.is_none());
        Ok(Arc::new(SharedWatch::new(
            tracker,
            subscribers,
            timer,
            watcher,
            None,
        )))
    }

    /// Reads the changes of the worktree this window watches again now. A worktree another window
    /// watches, or one this window is not watching, has nothing to do here.
    pub fn refresh(&self, window_label: &str, worktree_path: &str) -> Result<(), AppError> {
        let watch = {
            let registry = self.registry.lock().unwrap_or_else(PoisonError::into_inner);
            registry
                .windows
                .get(window_label)
                .filter(|window| window.reported == worktree_path)
                .map(|window| Arc::clone(&window.watch))
        };
        if let Some(watch) = watch {
            watch.tracker.publish(true)?;
        }
        Ok(())
    }

    /// Stops watching for a window without destroying its hook. Switching the window to no
    /// worktree uses this, so returning to a worktree does not register another Destroyed listener.
    fn suspend_window(&self, window_label: &str) {
        let retired = {
            let mut registry = self.registry.lock().unwrap_or_else(PoisonError::into_inner);
            detach_window(&mut registry, window_label)
        };
        retire_watch(retired);
    }

    /// Stops watching for a destroyed window without touching other windows. Rust window
    /// lifecycle code can call this directly; the watch command also hooks each window's
    /// `Destroyed` event.
    pub fn release_window(&self, window_label: &str) {
        let retired = {
            let mut registry = self.registry.lock().unwrap_or_else(PoisonError::into_inner);
            registry.hooked.remove(window_label);
            registry.destroyed.insert(window_label.to_owned());
            detach_window(&mut registry, window_label)
        };
        retire_watch(retired);
    }

    /// Reserves the single Destroyed listener for a window label. A new window reusing a label
    /// clears the destroyed mark so it can be watched again.
    fn register_window_hook(&self, window_label: &str) -> bool {
        let mut registry = self.registry.lock().unwrap_or_else(PoisonError::into_inner);
        if !registry.hooked.insert(window_label.to_owned()) {
            return false;
        }
        registry.destroyed.remove(window_label);
        true
    }

    /// Registers one `Destroyed` cleanup for a window label, called by the watch command.
    pub fn hook_window_destroy(&self, window: &WebviewWindow) {
        let label = window.label().to_owned();
        if !self.register_window_hook(&label) {
            return;
        }
        let state = self.clone();
        window.on_window_event(move |event| {
            if matches!(event, tauri::WindowEvent::Destroyed) {
                state.release_window(&label);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::PoisonError;
    use std::time::{Duration, Instant};

    use crate::git::test_repository::TestRepository;
    use crate::persistence::AppDatabase;

    use super::*;

    fn workspace_for(repositories: &[&TestRepository]) -> (WorkspaceService, tempfile::TempDir) {
        let dir = tempfile::tempdir().expect("state dir");
        let database = AppDatabase::open(&dir.path().join("app.db")).expect("open database");
        let service = WorkspaceService::new(database, Arc::new(|| None));
        for repo in repositories {
            let added = service
                .add_repo(&repo.path.to_string_lossy(), None)
                .expect("add repo");
            service.list_worktrees(&added.id).expect("list worktrees");
        }
        (service, dir)
    }

    fn mock_app() -> tauri::App<tauri::test::MockRuntime> {
        tauri::test::mock_builder()
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .expect("app")
    }

    fn reported(repo: &TestRepository) -> String {
        repo.path.to_string_lossy().into_owned()
    }

    fn latest_for(state: &WatchState, window_label: &str) -> Option<WorktreeChangesChanged> {
        let watch = {
            let registry = state
                .registry
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            Arc::clone(&registry.windows.get(window_label)?.watch)
        };
        watch.tracker.latest_change()
    }

    fn watch(
        state: &WatchState,
        app: &tauri::App<tauri::test::MockRuntime>,
        workspace: &WorkspaceService,
        window_label: &str,
        repo: &TestRepository,
    ) -> Option<WorktreeChangesChanged> {
        state
            .watch_in(
                app.handle().clone(),
                workspace,
                None,
                window_label,
                Some(reported(repo)),
            )
            .expect("watch")
    }

    #[test]
    fn two_windows_watch_two_worktrees_and_refresh_independently() {
        let a = TestRepository::new();
        let b = TestRepository::new();
        let (workspace, _dir) = workspace_for(&[&a, &b]);
        let app = mock_app();
        let state = WatchState::default();
        assert!(state.register_window_hook("work-1"));
        assert!(state.register_window_hook("work-2"));

        let first_a = watch(&state, &app, &workspace, "work-1", &a).expect("baseline A");
        let first_b = watch(&state, &app, &workspace, "work-2", &b).expect("baseline B");
        assert_eq!(first_a.worktree_path, reported(&a));
        assert_eq!(first_b.worktree_path, reported(&b));
        assert!(first_b.version > first_a.version);
        {
            let registry = state
                .registry
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            assert_eq!(registry.watches.len(), 2);
            assert_eq!(registry.windows.len(), 2);
        }

        state.refresh("work-1", &reported(&a)).expect("refresh A");
        let after_a = latest_for(&state, "work-1").expect("A latest");
        let unchanged_b = latest_for(&state, "work-2").expect("B latest");
        assert!(after_a.version > first_a.version);
        assert_eq!(unchanged_b.version, first_b.version);

        state.refresh("work-2", &reported(&b)).expect("refresh B");
        let after_b = latest_for(&state, "work-2").expect("B latest");
        assert!(after_b.version > unchanged_b.version);
        assert_eq!(
            latest_for(&state, "work-1").expect("A latest").version,
            after_a.version
        );

        state.release_window("work-1");
        {
            let registry = state
                .registry
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            assert_eq!(registry.watches.len(), 1);
            assert_eq!(registry.windows.len(), 1);
        }
        state.release_window("work-2");
        {
            let registry = state
                .registry
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            assert!(registry.watches.is_empty());
            assert!(registry.windows.is_empty());
        }
    }

    #[test]
    fn two_windows_on_one_worktree_share_it_and_release_independently() {
        let a = TestRepository::new();
        let (workspace, _dir) = workspace_for(&[&a]);
        let app = mock_app();
        let state = WatchState::default();
        assert!(state.register_window_hook("work-1"));
        assert!(state.register_window_hook("work-2"));

        let first = watch(&state, &app, &workspace, "work-1", &a).expect("baseline");
        let second = watch(&state, &app, &workspace, "work-2", &a).expect("shared baseline");
        assert_eq!(first.version, second.version);
        {
            let registry = state
                .registry
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            assert_eq!(registry.watches.len(), 1);
            let shared = registry.watches.get(&reported(&a)).expect("shared watch");
            assert_eq!(shared.subscribers.lock().expect("subscribers").len(), 2);
        }

        state
            .refresh("work-1", &reported(&a))
            .expect("refresh shared");
        let refreshed = latest_for(&state, "work-2").expect("same tracker");
        assert!(refreshed.version > first.version);

        state.release_window("work-1");
        {
            let registry = state
                .registry
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            assert_eq!(registry.watches.len(), 1);
            assert!(registry.windows.contains_key("work-2"));
        }
        state
            .refresh("work-2", &reported(&a))
            .expect("still watching");
        let still_watching = latest_for(&state, "work-2").expect("latest");
        assert!(still_watching.version > refreshed.version);

        state.release_window("work-2");
        assert!(state.registry.lock().expect("registry").watches.is_empty());
        assert!(state.register_window_hook("work-1"));
        let returned = watch(&state, &app, &workspace, "work-1", &a).expect("new baseline");
        assert!(returned.version > still_watching.version);
        state.release_window("work-1");
    }

    #[test]
    fn switching_one_window_does_not_disturb_another_windows_watch() {
        let a = TestRepository::new();
        let b = TestRepository::new();
        let (workspace, _dir) = workspace_for(&[&a, &b]);
        let app = mock_app();
        let state = WatchState::default();
        assert!(state.register_window_hook("work-1"));
        assert!(state.register_window_hook("work-2"));

        let first_a = watch(&state, &app, &workspace, "work-1", &a).expect("A");
        let shared_a = watch(&state, &app, &workspace, "work-2", &a).expect("shared A");
        let reloaded = watch(&state, &app, &workspace, "work-1", &a)
            .expect("the same worktree returns its latest baseline");
        assert_eq!(reloaded.worktree_path, reported(&a));
        assert_eq!(reloaded.version, first_a.version);
        assert_eq!(shared_a.version, first_a.version);
        {
            let registry = state
                .registry
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            assert_eq!(registry.watches.len(), 1);
            let shared = registry.watches.get(&reported(&a)).expect("shared A");
            let subscribers = shared.subscribers.lock().expect("subscribers");
            assert_eq!(subscribers.len(), 2);
            assert!(subscribers.contains("work-1"));
            assert!(subscribers.contains("work-2"));
        }

        let switched = watch(&state, &app, &workspace, "work-1", &b).expect("B");
        assert_eq!(switched.worktree_path, reported(&b));
        assert!(switched.version > first_a.version);
        {
            let registry = state
                .registry
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            assert!(registry.watches.contains_key(&reported(&a)));
            assert!(registry.watches.contains_key(&reported(&b)));
            let shared = registry.watches.get(&reported(&a)).expect("shared A");
            let subscribers = shared.subscribers.lock().expect("subscribers");
            assert_eq!(subscribers.len(), 1);
            assert!(subscribers.contains("work-2"));
        }

        state.release_window("work-1");
        {
            let registry = state
                .registry
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            assert!(registry.watches.contains_key(&reported(&a)));
            assert!(!registry.watches.contains_key(&reported(&b)));
        }
        assert_eq!(
            latest_for(&state, "work-2")
                .expect("shared A stays active")
                .version,
            first_a.version
        );
        state.refresh("work-1", &reported(&a)).expect("not watched");
        assert_eq!(
            latest_for(&state, "work-2")
                .expect("shared A stays active")
                .version,
            first_a.version
        );
        state.release_window("work-2");
        assert!(state.registry.lock().expect("registry").watches.is_empty());
    }

    #[test]
    fn stopping_a_window_suspends_it_without_forgetting_its_destroyed_hook() {
        let a = TestRepository::new();
        let (workspace, _dir) = workspace_for(&[&a]);
        let app = mock_app();
        let state = WatchState::default();
        assert!(state.register_window_hook("work-1"));

        watch(&state, &app, &workspace, "work-1", &a).expect("A");
        state
            .watch_in(app.handle().clone(), &workspace, None, "work-1", None)
            .expect("stop");
        state
            .watch_in(app.handle().clone(), &workspace, None, "work-1", None)
            .expect("stop again");
        {
            let registry = state
                .registry
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            assert!(registry.watches.is_empty());
            assert!(registry.windows.is_empty());
            assert!(registry.hooked.contains("work-1"));
            assert!(!registry.destroyed.contains("work-1"));
        }
        assert!(
            !state.register_window_hook("work-1"),
            "suspending does not register another listener"
        );
    }

    #[test]
    fn a_destroyed_window_cannot_create_an_orphan_watch() {
        let a = TestRepository::new();
        let (workspace, _dir) = workspace_for(&[&a]);
        let app = mock_app();
        let state = WatchState::default();
        assert!(state.register_window_hook("work-1"));
        state.release_window("work-1");
        {
            let registry = state
                .registry
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            assert!(registry.destroyed.contains("work-1"));
            assert!(!registry.hooked.contains("work-1"));
        }

        assert!(
            watch(&state, &app, &workspace, "work-1", &a).is_none(),
            "a late watch after Destroyed does nothing"
        );
        assert!(state.registry.lock().expect("registry").watches.is_empty());

        assert!(state.register_window_hook("work-1"));
        let fresh = watch(&state, &app, &workspace, "work-1", &a).expect("new window");
        assert_eq!(fresh.worktree_path, reported(&a));
        state.release_window("work-1");
    }

    #[test]
    fn reloading_the_same_window_and_worktree_returns_the_latest_baseline() {
        let a = TestRepository::new();
        let (workspace, _dir) = workspace_for(&[&a]);
        let app = mock_app();
        let state = WatchState::default();
        assert!(state.register_window_hook("work-1"));

        let first = watch(&state, &app, &workspace, "work-1", &a).expect("baseline");
        let watch_before = {
            let registry = state
                .registry
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            Arc::clone(&registry.windows.get("work-1").expect("window").watch)
        };
        let reloaded = watch(&state, &app, &workspace, "work-1", &a)
            .expect("reload gets the baseline, not None");
        assert_eq!(reloaded.version, first.version);
        assert_eq!(reloaded.files, first.files);
        let watch_after = {
            let registry = state
                .registry
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            Arc::clone(&registry.windows.get("work-1").expect("window").watch)
        };
        assert!(Arc::ptr_eq(&watch_before, &watch_after));
        state.release_window("work-1");
    }

    #[test]
    fn the_rust_window_cleanup_function_releases_the_watch() {
        let a = TestRepository::new();
        let (workspace, _dir) = workspace_for(&[&a]);
        let state = WatchState::default();
        let app = tauri::test::mock_builder()
            .manage(state.clone())
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .expect("app");
        assert!(state.register_window_hook("work-1"));

        watch(&state, &app, &workspace, "work-1", &a).expect("A");
        tauri::Manager::state::<WatchState>(app.handle()).release_window("work-1");
        let registry = state
            .registry
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        assert!(registry.watches.is_empty());
        assert!(registry.windows.is_empty());
        assert!(registry.destroyed.contains("work-1"));
    }

    #[test]
    fn a_worktree_joined_while_its_first_read_runs_waits_for_the_baseline() {
        let a = TestRepository::new();
        let (workspace, _dir) = workspace_for(&[&a]);
        let app = mock_app();
        let state = WatchState::default();
        let key = reported(&a);

        let shared = state
            .create_shared_watch(app.handle(), &workspace, None, key.clone(), "work-1")
            .expect("shared");
        {
            let mut registry = state.registry.lock().expect("registry");
            registry.watches.insert(key.clone(), Arc::clone(&shared));
            registry.windows.insert(
                "work-1".to_owned(),
                WindowWatch {
                    reported: key.clone(),
                    watch: Arc::clone(&shared),
                },
            );
        }
        let writer = {
            let shared = Arc::clone(&shared);
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(30));
                let first = shared.tracker.read(false).expect("first read");
                shared.mark_initialized();
                first
            })
        };
        let base = Instant::now();
        let joined = state
            .watch_in(app.handle().clone(), &workspace, None, "work-2", Some(key))
            .expect("join");
        let first = writer.join().expect("join thread").expect("baseline");
        assert!(base.elapsed() < Duration::from_secs(5));
        assert_eq!(joined.expect("joined baseline").version, first.version);
        state.release_window("work-1");
        state.release_window("work-2");
    }
}

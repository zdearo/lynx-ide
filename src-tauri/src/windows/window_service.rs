use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager};

use crate::persistence::AppDatabase;
use crate::remote::RemoteState;
use crate::remote::workspace_view::RemoteProjectsView;
use crate::terminal::terminal_manager::TerminalManager;
use crate::workspace::workspace_models::{Folder, Repo};
use crate::workspace::workspace_service::WorkspaceService;

use super::window_error::WindowError;
use super::window_events::{emit_windows_changed, notify_window_closed};
use super::window_host::{SharedWindowHost, TauriWindowHost};
use super::window_labels::{MAIN_WINDOW_LABEL, is_app_window};
use super::window_models::{WindowClaim, WindowSnapshot};
use super::window_ownership::{OwnershipContextSource, WindowOwnershipContext};
use super::window_registry::WindowRegistry;
use super::window_store::WindowStore;

type ContextCache = Arc<Mutex<Option<(Instant, WindowOwnershipContext)>>>;
const CONTEXT_CACHE_TTL: Duration = Duration::from_millis(500);

pub struct WindowService {
    app: AppHandle,
    registry: Arc<WindowRegistry>,
    scheduled: Arc<Mutex<HashSet<String>>>,
    context_cache: ContextCache,
    timeout_serial: AtomicU64,
}

impl WindowService {
    pub fn new(app: AppHandle, database: Arc<AppDatabase>) -> Result<Self, WindowError> {
        let host: SharedWindowHost = Arc::new(TauriWindowHost::new(app.clone()));
        let context_cache: ContextCache = Arc::new(Mutex::new(None));
        let context_app = app.clone();
        let cache = Arc::clone(&context_cache);
        let context_source: OwnershipContextSource = Arc::new(move || {
            let now = Instant::now();
            let cached = cache
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_ref()
                .filter(|(at, _)| now.duration_since(*at) < CONTEXT_CACHE_TTL)
                .map(|(_, context)| context.clone());
            if let Some(context) = cached {
                return context;
            }
            let context = app_ownership_context(&context_app);
            *cache.lock().unwrap_or_else(PoisonError::into_inner) = Some((now, context.clone()));
            context
        });
        let store = WindowStore::new(database);
        let registry = Arc::new(WindowRegistry::new(store, host, context_source)?);
        Ok(Self {
            app,
            registry,
            scheduled: Arc::new(Mutex::new(HashSet::new())),
            context_cache,
            timeout_serial: AtomicU64::new(0),
        })
    }

    pub fn restore(&self) -> Result<(), WindowError> {
        let changed = self.registry.restore(Instant::now())?;
        self.schedule_unready();
        if changed {
            emit_windows_changed(&self.app, &self.registry);
        }
        Ok(())
    }

    pub fn snapshot(&self, caller: &str) -> Result<WindowSnapshot, WindowError> {
        self.expire_now();
        self.registry.snapshot(caller)
    }

    pub fn move_claim(
        &self,
        caller: &str,
        claim: WindowClaim,
        target_label: Option<String>,
    ) -> Result<WindowSnapshot, WindowError> {
        self.expire_now();
        let outcome = self
            .registry
            .move_claim(caller, claim, target_label, Instant::now())?;
        self.schedule_unready();
        if outcome.changed {
            emit_windows_changed(&self.app, &self.registry);
        }
        Ok(outcome.snapshot)
    }

    pub fn focus(&self, caller: &str, label: &str) -> Result<(), WindowError> {
        self.registry.focus(caller, label)
    }

    pub fn ready(&self, caller: &str, label: &str) -> Result<WindowSnapshot, WindowError> {
        let outcome = self.registry.ready(caller, label)?;
        if outcome.changed {
            emit_windows_changed(&self.app, &self.registry);
        }
        Ok(outcome.snapshot)
    }

    pub fn release(&self, caller: &str, label: &str) -> Result<WindowSnapshot, WindowError> {
        let outcome = self.registry.release(caller, label)?;
        if outcome.changed {
            notify_window_closed(label);
            emit_windows_changed(&self.app, &self.registry);
        }
        Ok(outcome.snapshot)
    }

    pub fn window_closed(&self, label: &str) -> Result<bool, WindowError> {
        let changed = self.registry.window_closed(label)?;
        if changed {
            notify_window_closed(label);
            emit_windows_changed(&self.app, &self.registry);
        }
        Ok(changed)
    }

    pub fn mark_exiting(&self) {
        self.registry.mark_exiting();
    }

    pub fn update_position(&self, label: &str, x: i32, y: i32) -> Result<(), WindowError> {
        self.registry.update_position(label, x, y)
    }

    pub fn update_size(&self, label: &str, width: u32, height: u32) -> Result<(), WindowError> {
        self.registry.update_size(label, width, height)
    }

    pub fn claim_owner(&self, claim: &WindowClaim) -> Option<String> {
        self.registry.claim_owner(claim)
    }

    pub fn resolved_claim_owner(&self, claim: &WindowClaim) -> String {
        self.registry.resolved_claim_owner(claim)
    }

    pub fn owner_of_terminal(&self, session_id: &str) -> Option<String> {
        if let Some(owner) = self.registry.owner_of_terminal(session_id) {
            return Some(owner);
        }
        // A terminal created a moment ago may not be in the cached hierarchy yet.
        *self
            .context_cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
        self.registry.owner_of_terminal(session_id)
    }

    /// Confirms the main window is gone, preserves the saved layout and closes every work window.
    pub fn main_destroyed(&self) {
        let _ = self.registry.window_closed(MAIN_WINDOW_LABEL);
        for (label, window) in self.app.webview_windows() {
            if is_app_window(&label) && label != MAIN_WINDOW_LABEL {
                let _ = window.destroy();
            }
        }
    }

    fn expire_now(&self) {
        match self.registry.expire_due(Instant::now()) {
            Ok(closed) if !closed.is_empty() => {
                for label in closed {
                    notify_window_closed(&label);
                }
                emit_windows_changed(&self.app, &self.registry);
            }
            Ok(_) => {}
            Err(error) => log::warn!("Could not expire unready windows: {error}"),
        }
    }

    fn schedule_unready(&self) {
        let deadlines = self.registry.unready_deadlines();
        for (label, deadline) in deadlines {
            let inserted = self
                .scheduled
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(label.clone());
            if !inserted {
                continue;
            }
            let registry = Arc::clone(&self.registry);
            let app = self.app.clone();
            let scheduled = Arc::clone(&self.scheduled);
            let thread_label = label.clone();
            let spare_label = label.clone();
            let wait = deadline.saturating_duration_since(Instant::now());
            let serial = self
                .timeout_serial
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let spawned = std::thread::Builder::new()
                .name(format!("window-ready-{serial}"))
                .spawn(move || {
                    if !wait.is_zero() {
                        std::thread::sleep(wait);
                    }
                    match registry.expire_due(Instant::now()) {
                        Ok(closed) if !closed.is_empty() => {
                            for closed_label in closed {
                                notify_window_closed(&closed_label);
                            }
                            emit_windows_changed(&app, &registry);
                        }
                        Ok(_) => {}
                        Err(error) => {
                            log::warn!("Could not expire window {thread_label}: {error}")
                        }
                    }
                    scheduled
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .remove(&thread_label);
                });
            if spawned.is_err() {
                self.scheduled
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .remove(&spare_label);
                log::warn!("Could not start the readiness timer for window {label}");
            }
        }
    }
}

fn app_ownership_context(app: &AppHandle) -> WindowOwnershipContext {
    let mut folders = Vec::new();
    let mut local_repos = Vec::new();
    let mut local_worktrees = HashMap::new();
    if let Some(workspace) = app.try_state::<WorkspaceService>() {
        folders = workspace.list_folders().unwrap_or_default();
        local_repos = workspace.list_repos().unwrap_or_default();
        // Only already-known local worktrees: this must not run Git or SSH from the owner check path.
        local_worktrees = workspace.known_worktree_repos();
    }

    let mut remote_view = RemoteProjectsView::default();
    if let Some(remote) = app.try_state::<Arc<RemoteState>>() {
        match remote.projects_view(&local_repos) {
            Ok(view) => remote_view = view,
            Err(error) => {
                log::warn!("Could not read SSH projects for window ownership: {error}")
            }
        }
    }

    let terminals: Vec<(String, String)> = app
        .try_state::<TerminalManager>()
        .map(|terminals| {
            terminals
                .list()
                .into_iter()
                .map(|session| (session.id, session.worktree_path))
                .collect()
        })
        .unwrap_or_default();

    ownership_context_from(
        &folders,
        &local_repos,
        &local_worktrees,
        &remote_view,
        &terminals,
    )
}

/// Builds the hierarchy from local folders/repos, already-known local worktrees, the
/// registered SSH catalog and terminal sessions. No Git, SSH or network access happens here.
pub(super) fn ownership_context_from(
    folders: &[Folder],
    local_repos: &[Repo],
    local_worktrees: &HashMap<String, String>,
    remote: &RemoteProjectsView,
    terminals: &[(String, String)],
) -> WindowOwnershipContext {
    let mut context = WindowOwnershipContext::default();
    let folder_parents: HashMap<String, Option<String>> = folders
        .iter()
        .map(|folder| (folder.id.clone(), folder.parent_id.clone()))
        .collect();

    for repo in local_repos {
        insert_repo(&mut context, repo, &folder_parents);
    }
    for (path, repo_id) in local_worktrees {
        context
            .worktree_project
            .insert(path.clone(), repo_id.clone());
    }

    for repo in &remote.repos {
        insert_repo(&mut context, repo, &folder_parents);
    }
    for (repo_id, worktrees) in &remote.worktrees {
        for worktree in worktrees {
            context
                .worktree_project
                .insert(worktree.path.clone(), repo_id.clone());
        }
    }

    for (session_id, worktree_path) in terminals {
        context
            .terminal_worktree
            .insert(session_id.clone(), worktree_path.clone());
    }
    context
}

fn insert_repo(
    context: &mut WindowOwnershipContext,
    repo: &Repo,
    folder_parents: &HashMap<String, Option<String>>,
) {
    let scope = repo
        .folder_id
        .as_deref()
        .map(|folder_id| top_workspace(folder_id, folder_parents))
        .unwrap_or_default();
    context.project_workspace.insert(repo.id.clone(), scope);
    context
        .worktree_project
        .insert(repo.path.clone(), repo.id.clone());
}

fn top_workspace(folder_id: &str, parents: &HashMap<String, Option<String>>) -> String {
    let mut current = Some(folder_id.to_owned());
    let mut seen = HashSet::new();
    while let Some(id) = current {
        if !seen.insert(id.clone()) {
            return String::new();
        }
        match parents.get(&id) {
            Some(Some(parent)) => current = Some(parent.clone()),
            Some(None) => return id,
            None => return String::new(),
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::workspace_models::WorktreeInfo;

    fn folder(id: &str, parent: Option<&str>) -> Folder {
        Folder {
            id: id.to_owned(),
            name: id.to_owned(),
            parent_id: parent.map(str::to_owned),
            collapsed: false,
            source_path: None,
            linked_root_id: None,
            missing: false,
        }
    }

    fn repo(id: &str, path: &str, folder_id: Option<&str>) -> Repo {
        Repo {
            id: id.to_owned(),
            name: id.to_owned(),
            path: path.to_owned(),
            folder_id: folder_id.map(str::to_owned),
            linked_root_id: None,
            missing: false,
        }
    }

    fn worktree(path: &str) -> WorktreeInfo {
        WorktreeInfo {
            path: path.to_owned(),
            name: path.to_owned(),
            branch: None,
            head: None,
            base_ref: None,
            is_main: false,
            locked: false,
            prunable: false,
            destination: None,
        }
    }

    fn windows(
        workspace_claim_window: &str,
        project_claim_window: &str,
    ) -> Vec<super::super::window_models::WindowInfo> {
        use super::super::window_models::{WindowClaim, WindowClaimKind};
        vec![
            super::super::window_models::WindowInfo {
                label: "main".to_owned(),
                number: 1,
                claims: vec![],
            },
            super::super::window_models::WindowInfo {
                label: workspace_claim_window.to_owned(),
                number: 2,
                claims: vec![WindowClaim {
                    kind: WindowClaimKind::Workspace,
                    id: "ws1".to_owned(),
                }],
            },
            super::super::window_models::WindowInfo {
                label: project_claim_window.to_owned(),
                number: 3,
                claims: vec![WindowClaim {
                    kind: WindowClaimKind::Project,
                    id: "p-linked".to_owned(),
                }],
            },
        ]
    }

    #[test]
    fn remote_repos_and_linked_ssh_worktrees_map_to_the_same_owner_as_the_frontend() {
        let folders = vec![folder("ws1", None), folder("group", Some("ws1"))];
        let local = vec![repo("p-local", "/home/me/local", Some("group"))];
        let local_worktrees = HashMap::from([
            ("/home/me/local".to_owned(), "p-local".to_owned()),
            ("/home/me/local-feat".to_owned(), "p-local".to_owned()),
        ]);
        let mut remote = RemoteProjectsView::default();
        remote.repos.push(repo(
            "lynx-ssh-project:remote",
            "lynx-ssh://remote-main",
            Some("ws1"),
        ));
        remote.worktrees.insert(
            "p-linked".to_owned(),
            vec![
                worktree("lynx-ssh://linked-feat"),
                worktree("lynx-ssh://linked-main"),
            ],
        );
        remote.worktrees.insert(
            "lynx-ssh-project:remote".to_owned(),
            vec![
                worktree("lynx-ssh://remote-main"),
                worktree("lynx-ssh://remote-feat"),
            ],
        );
        let terminals = vec![
            (
                "term-ssh-linked".to_owned(),
                "lynx-ssh://linked-feat".to_owned(),
            ),
            (
                "term-ssh-remote".to_owned(),
                "lynx-ssh://remote-feat".to_owned(),
            ),
        ];

        let context =
            ownership_context_from(&folders, &local, &local_worktrees, &remote, &terminals);
        assert_eq!(
            context.project_workspace.get("p-local").map(String::as_str),
            Some("ws1")
        );
        assert_eq!(
            context
                .project_workspace
                .get("lynx-ssh-project:remote")
                .map(String::as_str),
            Some("ws1")
        );
        assert_eq!(
            context
                .worktree_project
                .get("lynx-ssh://linked-feat")
                .map(String::as_str),
            Some("p-linked")
        );
        assert_eq!(
            context
                .worktree_project
                .get("lynx-ssh://remote-feat")
                .map(String::as_str),
            Some("lynx-ssh-project:remote")
        );
        assert_eq!(
            context
                .worktree_project
                .get("/home/me/local-feat")
                .map(String::as_str),
            Some("p-local")
        );

        let snapshot_windows = windows("work-ws", "work-linked");
        let linked_terminal = super::super::window_models::WindowClaim {
            kind: super::super::window_models::WindowClaimKind::Terminal,
            id: "term-ssh-linked".to_owned(),
        };
        assert_eq!(
            super::super::window_ownership::resolve_claim_owner(
                &snapshot_windows,
                &context,
                &linked_terminal
            ),
            "work-linked"
        );
        let remote_terminal = super::super::window_models::WindowClaim {
            kind: super::super::window_models::WindowClaimKind::Terminal,
            id: "term-ssh-remote".to_owned(),
        };
        assert_eq!(
            super::super::window_ownership::resolve_claim_owner(
                &snapshot_windows,
                &context,
                &remote_terminal
            ),
            "work-ws"
        );
    }

    #[test]
    fn imported_remote_project_without_folder_uses_the_unassigned_scope() {
        let mut remote = RemoteProjectsView::default();
        remote.repos.push(repo(
            "lynx-ssh-project:remote",
            "lynx-ssh://remote-root",
            None,
        ));
        remote.worktrees.insert(
            "lynx-ssh-project:remote".to_owned(),
            vec![worktree("lynx-ssh://remote-root")],
        );
        let terminals = vec![("term-ssh".to_owned(), "lynx-ssh://remote-root".to_owned())];
        let context = ownership_context_from(&[], &[], &HashMap::new(), &remote, &terminals);
        assert_eq!(
            context
                .project_workspace
                .get("lynx-ssh-project:remote")
                .map(String::as_str),
            Some("")
        );
        let snapshot_windows = vec![super::super::window_models::WindowInfo {
            label: "work-unassigned".to_owned(),
            number: 2,
            claims: vec![super::super::window_models::WindowClaim {
                kind: super::super::window_models::WindowClaimKind::Workspace,
                id: "unassigned".to_owned(),
            }],
        }];
        let claim = super::super::window_models::WindowClaim {
            kind: super::super::window_models::WindowClaimKind::Terminal,
            id: "term-ssh".to_owned(),
        };
        assert_eq!(
            super::super::window_ownership::resolve_claim_owner(
                &snapshot_windows,
                &context,
                &claim
            ),
            "work-unassigned"
        );
    }
}

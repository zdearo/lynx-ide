//! SSH checkouts share the normal Projects, Team and terminal interfaces. An opaque
//! worktree key resolves to an authenticated host before any remote operation.

pub mod accounts;
mod bootstrap;
#[cfg(all(test, unix))]
mod bot_tests;
#[cfg(all(test, unix))]
mod browser_real_host_test;
pub mod host_commands;
pub(crate) mod host_script;
pub mod host_sessions;
mod host_setup;
pub mod hosts;
pub mod machine_check;
pub mod machine_commands;
pub mod preview;
#[cfg(all(test, unix))]
mod real_host_tests;
mod registry;
pub(crate) mod server_connection;
#[cfg(all(test, unix))]
mod server_fixture;
mod server_install;
pub mod ssh;
pub mod ssh_config;
mod ssh_io;
pub mod terminal;
#[cfg(all(test, unix))]
mod workspace_terminal_tests;
pub(crate) mod workspace_view;

use lynx_core::orchestration::WORKTREE_PREFIX;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{State, ipc::Channel};
use uuid::Uuid;

use crate::browser::{BrowserService, PageOwner};
use crate::terminal::terminal_manager::TerminalManager;
use crate::workspace::workspace_service::WorkspaceService;

use crate::persistence::AppDatabase;
use crate::workspace::empty_project::validate_project_name;
use hosts::{HostRegistry, RemoteHost};
use lynx_server::rpc::{Operation, RemoteCheckout, Request, validate_origin};
use preview::{EndpointOpener, RemotePreview, RemotePreviews};
use terminal::{RemoteTerminalEvent, RemoteTerminals};

const CREATE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
const MAX_CHECKOUTS: usize = 128;

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoteWorkspace {
    pub id: String,
    pub host_id: String,
    pub checkout: RemoteCheckout,
    #[serde(default)]
    pub linked_repo_id: Option<String>,
    #[serde(default)]
    pub scope_id: Option<String>,
    #[serde(default)]
    pub display_name: Option<String>,
}

#[derive(Default)]
struct ProjectPlacement {
    linked_repo_id: Option<String>,
    scope_id: Option<String>,
    display_name: Option<String>,
}

impl ProjectPlacement {
    fn related_to(source: RemoteWorkspace) -> Self {
        Self {
            linked_repo_id: source.linked_repo_id,
            scope_id: source.scope_id,
            display_name: None,
        }
    }
}

pub struct RemoteState {
    hosts: HostRegistry,
    servers: server_connection::Servers,
    registry: Mutex<()>,
    terminal_starts: Mutex<BTreeMap<String, usize>>,
    previews: RemotePreviews,
    preview_pages: Mutex<BTreeMap<String, u32>>,
    terminals: RemoteTerminals,
    on_endpoint: OnceLock<EndpointListener>,
}

type EndpointListener = Box<dyn Fn(&RemoteHost, Arc<server_connection::Endpoint>) + Send + Sync>;

impl crate::browser::engine_link::RemoteEngines for RemoteState {
    fn resolve(
        &self,
        worktree_key: &str,
    ) -> Result<Option<crate::browser::engine_link::RemoteEngine>, String> {
        let Some((host, workspace)) = self.workspace_for_key(worktree_key)? else {
            return Ok(None);
        };
        Ok(Some(crate::browser::engine_link::RemoteEngine {
            endpoint: self.endpoint(&host)?,
            host_id: host.id,
            host_name: host.alias,
            path: workspace.checkout.path,
        }))
    }

    fn host(
        &self,
        host_id: &str,
    ) -> Result<Option<crate::browser::engine_link::RemoteEngine>, String> {
        let host = self.hosts.get(host_id)?;
        Ok(Some(crate::browser::engine_link::RemoteEngine {
            endpoint: self.endpoint(&host)?,
            host_id: host.id,
            host_name: host.alias,
            // A bot's pages belong to no worktree.
            path: String::new(),
        }))
    }

    fn worktree_key(&self, host_id: &str, path: &str) -> Option<String> {
        self.checkouts()
            .ok()?
            .into_iter()
            .find(|workspace| workspace.host_id == host_id && workspace.checkout.path == path)
            .map(|workspace| format!("{WORKTREE_PREFIX}{}", workspace.id))
    }
}

impl RemoteState {
    pub fn new(profile: PathBuf, database: Arc<AppDatabase>, resources: PathBuf) -> Self {
        Self::with_servers(
            profile,
            database,
            server_connection::Servers::new(Some(resources)),
        )
    }

    fn with_servers(
        profile: PathBuf,
        database: Arc<AppDatabase>,
        servers: server_connection::Servers,
    ) -> Self {
        Self {
            hosts: HostRegistry(Arc::new(registry::Registry::new(
                database,
                profile.join("remote"),
            ))),
            servers,
            registry: Mutex::new(()),
            terminal_starts: Mutex::new(BTreeMap::new()),
            previews: RemotePreviews::default(),
            preview_pages: Mutex::new(BTreeMap::new()),
            terminals: RemoteTerminals::default(),
            on_endpoint: OnceLock::new(),
        }
    }

    pub(crate) fn host_label(&self, id: &str) -> Option<String> {
        self.hosts.get(id).ok().map(|host| host.label)
    }

    /// Every registered host, as `(id, label)`.
    pub(crate) fn host_labels(&self) -> Vec<(String, String)> {
        let hosts = self.hosts.list().unwrap_or_default();
        hosts
            .into_iter()
            .map(|host| (host.id, host.label))
            .collect()
    }

    pub(crate) fn host_alias(&self, id: &str) -> Result<String, String> {
        Ok(self.hosts.get(id)?.alias)
    }

    /// The hosts whose connection is up now.
    pub(crate) fn connected_hosts(&self) -> Vec<String> {
        let hosts = self.hosts.list().unwrap_or_default();
        hosts
            .into_iter()
            .filter(|host| {
                self.servers.status(&host.id).state
                    == server_connection::ConnectionStatus::Connected
            })
            .map(|host| host.id)
            .collect()
    }

    /// Asks the bot daemon of a registered host, connecting first when needed.
    pub(crate) fn bot_call<T: serde::de::DeserializeOwned>(
        &self,
        host: &str,
        bot: lynx_server::bot_rpc::BotRequest,
    ) -> Result<T, String> {
        let host = self.hosts.get(host)?;
        self.endpoint(&host)?
            .call(lynx_server::rpc::Request::Bot { bot: Box::new(bot) })
            .map_err(|error| error.to_string())
    }

    pub(crate) fn has_host(&self, id: &str) -> Result<bool, crate::error::AppError> {
        self.hosts
            .list()
            .map(|hosts| hosts.iter().any(|host| host.id == id))
            .map_err(crate::error::AppError::TaskFailed)
    }

    fn checkouts(&self) -> Result<Vec<RemoteWorkspace>, String> {
        self.hosts.0.checkouts().map_err(|error| error.to_string())
    }

    fn store_checkouts(&self, workspaces: Vec<RemoteWorkspace>) -> Result<(), String> {
        self.hosts
            .0
            .store_checkouts(&workspaces)
            .map_err(|error| error.to_string())
    }

    pub(crate) fn endpoint(
        &self,
        host: &RemoteHost,
    ) -> Result<Arc<server_connection::Endpoint>, String> {
        let (current, endpoint) = {
            let _gate = self
                .registry
                .lock()
                .map_err(|_| "Remote registry is unavailable")?;
            let current = self.hosts.get(&host.id)?;
            let endpoint = self.servers.endpoint(&current)?;
            (current, endpoint)
        };
        if let Some(listener) = self.on_endpoint.get() {
            listener(&current, Arc::clone(&endpoint));
        }
        Ok(endpoint)
    }

    /// Hears of every host used, each time it is.
    pub(crate) fn on_endpoint(&self, listener: EndpointListener) {
        let _ = self.on_endpoint.set(listener);
    }

    fn remember(
        &self,
        host: &RemoteHost,
        checkout: RemoteCheckout,
        placement: Option<ProjectPlacement>,
    ) -> Result<RemoteWorkspace, String> {
        let _gate = self
            .registry
            .lock()
            .map_err(|_| "Remote registry is unavailable")?;
        // Opening a repo is asynchronous. A deleted host must not be
        // resurrected if the SSH response returns after its removal.
        let current = self.hosts.get(&host.id)?;
        if current.alias != host.alias {
            return Err("The remote host changed while opening this checkout".to_owned());
        }
        let mut workspaces = self.checkouts()?;
        if let Some(existing) = workspaces.iter_mut().find(|workspace| {
            workspace.host_id == host.id && workspace.checkout.path == checkout.path
        }) {
            if existing.checkout.git_common_dir != checkout.git_common_dir
                || existing.checkout.git_identity != checkout.git_identity
            {
                return Err(
                    "This path now points to a different repository. Remove the old checkout first"
                        .to_owned(),
                );
            }
            existing.checkout = checkout;
            if let Some(placement) = placement {
                existing.linked_repo_id = placement.linked_repo_id;
                existing.scope_id = placement.scope_id;
                if placement.display_name.is_some() {
                    existing.display_name = placement.display_name;
                }
            }
            let result = existing.clone();
            self.store_checkouts(workspaces)?;
            return Ok(result);
        }
        if workspaces.len() >= MAX_CHECKOUTS {
            return Err("Remove a saved checkout before adding another".to_owned());
        }
        let placement = placement.unwrap_or_default();
        let workspace = RemoteWorkspace {
            id: Uuid::new_v4().to_string(),
            host_id: host.id.clone(),
            checkout,
            linked_repo_id: placement.linked_repo_id,
            scope_id: placement.scope_id,
            display_name: placement.display_name,
        };
        workspaces.push(workspace.clone());
        self.store_checkouts(workspaces)?;
        Ok(workspace)
    }

    pub(crate) fn remember_related(
        &self,
        host: &RemoteHost,
        checkout: RemoteCheckout,
        source: RemoteWorkspace,
    ) -> Result<RemoteWorkspace, String> {
        self.remember(host, checkout, Some(ProjectPlacement::related_to(source)))
    }

    /// The key of the checkout at `path` of a host, registering it under the project it belongs to.
    pub(crate) fn register_worktree(&self, host: &str, path: String) -> Result<String, String> {
        let host = self.hosts.get(host)?;
        let checkout: RemoteCheckout = self
            .endpoint(&host)?
            .call(Request::Inspect { path })
            .map_err(|error| error.to_string())?;
        let source = self
            .checkouts()?
            .into_iter()
            .find(|one| {
                one.host_id == host.id && one.checkout.git_common_dir == checkout.git_common_dir
            })
            .ok_or("That project is no longer registered on this host.")?;
        let saved = self.remember_related(&host, checkout, source)?;
        Ok(format!("{}{}", workspace_view::WORKTREE_PREFIX, saved.id))
    }

    fn workspace(&self, id: &str) -> Result<(RemoteHost, RemoteWorkspace), String> {
        let workspace = self
            .checkouts()?
            .into_iter()
            .find(|workspace| workspace.id == id)
            .ok_or_else(|| "That remote checkout is no longer registered".to_owned())?;
        Ok((self.hosts.get(&workspace.host_id)?, workspace))
    }

    fn drop_closed_preview_pages(&self, browser: &BrowserService) {
        let stale = if let Ok(mut pages) = self.preview_pages.lock() {
            let mut stale = Vec::new();
            pages.retain(|id, page| {
                // Disconnected and reconnecting previews retain the same
                // origin and page. Only an explicitly removed tunnel ends it.
                if self.previews.get(id).is_ok() {
                    true
                } else {
                    stale.push(*page);
                    false
                }
            });
            stale
        } else {
            Vec::new()
        };
        for page in stale {
            let _ = browser.close_page(page);
        }
    }

    pub fn shutdown(&self) {
        self.servers.close();
        self.previews.shutdown();
        self.terminals.close_all();
    }
}

async fn work<T: Send + 'static>(
    operation: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(operation)
        .await
        .map_err(|_| "The remote operation could not finish".to_owned())?
}

#[tauri::command]
#[specta::specta]
pub async fn remote_hosts(state: State<'_, Arc<RemoteState>>) -> Result<Vec<RemoteHost>, String> {
    let state = Arc::clone(state.inner());
    work(move || {
        let mut hosts = state.hosts.list()?;
        for host in &mut hosts {
            let status = state.servers.status(&host.id);
            host.status = status.state;
            host.connection_detail = status.detail;
        }
        Ok(hosts)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_host_save(
    state: State<'_, Arc<RemoteState>>,
    id: Option<String>,
    label: String,
    alias: String,
    server_directory: Option<String>,
) -> Result<RemoteHost, String> {
    let state = Arc::clone(state.inner());
    work(move || {
        let _gate = state
            .registry
            .lock()
            .map_err(|_| "Remote registry is unavailable")?;
        let previous = id.as_deref().map(|id| state.hosts.get(id)).transpose()?;
        let mut host =
            state
                .hosts
                .save(id.as_deref(), &label, &alias, server_directory.as_deref())?;
        if previous.is_some_and(|previous| previous.server_directory != host.server_directory) {
            state.servers.remove(&host.id);
        }
        let status = state.servers.status(&host.id);
        host.status = status.state;
        host.connection_detail = status.detail;
        Ok(host)
    })
    .await
}

/// Forgets a machine. Its copied accounts are deleted first; with `stop`, what runs there ends.
/// `force` removes it even when the machine cannot be reached. Files there are never deleted.
#[tauri::command]
#[specta::specta]
pub async fn remote_host_remove(
    state: State<'_, Arc<RemoteState>>,
    browser: State<'_, Arc<BrowserService>>,
    service: State<'_, WorkspaceService>,
    terminals: State<'_, Arc<TerminalManager>>,
    id: String,
    stop: bool,
    force: bool,
) -> Result<bool, String> {
    let state = Arc::clone(state.inner());
    let browser = Arc::clone(browser.inner());
    let service = service.inner().clone();
    let terminals = Arc::clone(terminals.inner());
    work(move || {
        let host = state.hosts.get(&id)?;
        let cleaned = if stop {
            host_sessions::stop_all(&host.alias)
        } else {
            Ok(())
        }
        .and_then(|()| accounts::remove(&host.alias));
        if let Err(error) = cleaned
            && !force
        {
            return Err(error);
        }
        let _gate = state
            .registry
            .lock()
            .map_err(|_| "Remote registry is unavailable")?;
        let mut checkouts = state.checkouts()?;
        let gone: Vec<String> = checkouts
            .iter()
            .filter(|workspace| workspace.host_id == id)
            .map(|workspace| workspace.id.clone())
            .collect();
        for checkout in &gone {
            terminals.forget_ssh_in(&format!("{}{checkout}", workspace_view::WORKTREE_PREFIX));
            state.terminals.close_workspace(checkout);
        }
        checkouts.retain(|workspace| workspace.host_id != id);
        state.store_checkouts(checkouts)?;
        let removed = state.hosts.remove(&id)?;
        if removed {
            state.servers.remove(&id);
            use crate::workspace::sidebar_icons::{self, SidebarIconKind};
            sidebar_icons::forget(&service, SidebarIconKind::Host, &id);
            state
                .terminals
                .close_workspace(&host_commands::shell_scope(&id));
        }
        state.previews.stop_host(&id);
        state.drop_closed_preview_pages(&browser);
        Ok(removed)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_host_probe(
    state: State<'_, Arc<RemoteState>>,
    id: String,
) -> Result<(), String> {
    let state = Arc::clone(state.inner());
    work(move || {
        let host = state.hosts.get(&id)?;
        state
            .endpoint(&host)?
            .connect()
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_host_setup_check(alias: String) -> Result<host_setup::HostSetupReport, String> {
    work(move || host_setup::check(&alias)).await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_host_setup_install(
    alias: String,
    packages: Vec<host_setup::HostSetupPackage>,
) -> Result<host_setup::HostSetupReport, String> {
    work(move || host_setup::install(&alias, &packages)).await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_host_setup_open_install(
    state: State<'_, Arc<RemoteState>>,
    alias: String,
    packages: Vec<host_setup::HostSetupPackage>,
    cols: u16,
    rows: u16,
    on_output: Channel<RemoteTerminalEvent>,
) -> Result<String, String> {
    let state = Arc::clone(state.inner());
    work(move || {
        host_setup::open_interactive(
            &state.terminals,
            &alias,
            &packages,
            cols,
            rows,
            move |event| on_output.send(event).is_ok(),
        )
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_checkouts(
    state: State<'_, Arc<RemoteState>>,
) -> Result<Vec<RemoteWorkspace>, String> {
    let state = Arc::clone(state.inner());
    work(move || state.checkouts()).await
}

fn project_scope(id: Option<String>) -> Result<Option<String>, String> {
    if id.as_deref().is_some_and(|id| Uuid::parse_str(id).is_err()) {
        return Err("Choose a valid Projects workspace".to_owned());
    }
    Ok(id)
}

#[tauri::command]
#[specta::specta]
pub async fn remote_project_import(
    state: State<'_, Arc<RemoteState>>,
    host_id: String,
    path: String,
    scope_id: Option<String>,
) -> Result<RemoteWorkspace, String> {
    let scope = project_scope(scope_id)?;
    let state = Arc::clone(state.inner());
    work(move || {
        let host = state.hosts.get(&host_id)?;
        let checkout = state
            .endpoint(&host)?
            .call(Request::Inspect { path })
            .map_err(|error| error.to_string())?;
        state.remember(
            &host,
            checkout,
            Some(ProjectPlacement {
                scope_id: scope,
                ..ProjectPlacement::default()
            }),
        )
    })
    .await
}

/// A new empty repository in a folder of the host. The names travel on stdin.
const CREATE_PROJECT: &str = r#"IFS= read -r parent && IFS= read -r name && cd "$parent" &&
mkdir -- "$name" && { git init --quiet -- "$name" || { rmdir -- "$name"; exit 1; }; }"#;

#[tauri::command]
#[specta::specta]
pub async fn remote_project_create(
    state: State<'_, Arc<RemoteState>>,
    host_id: String,
    parent: String,
    name: String,
    scope_id: Option<String>,
) -> Result<RemoteWorkspace, String> {
    let scope = project_scope(scope_id)?;
    let name = validate_project_name(&name).map_err(|error| error.to_string())?;
    if !parent.starts_with('/') || parent.contains(['\n', '\r']) {
        return Err("Choose a folder on the machine".to_owned());
    }
    let state = Arc::clone(state.inner());
    work(move || {
        let host = state.hosts.get(&host_id)?;
        if state.checkouts()?.len() >= MAX_CHECKOUTS {
            return Err("Remove a saved checkout before adding another".to_owned());
        }
        host_script::run(
            &host.alias,
            CREATE_PROJECT,
            format!("{parent}\n{name}\n").into_bytes(),
            CREATE_TIMEOUT,
        )?;
        let checkout = state
            .endpoint(&host)?
            .call(Request::Inspect {
                path: format!("{}/{name}", parent.trim_end_matches('/')),
            })
            .map_err(|error| error.to_string())?;
        state.remember(
            &host,
            checkout,
            Some(ProjectPlacement {
                scope_id: scope,
                ..ProjectPlacement::default()
            }),
        )
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_project_clone(
    state: State<'_, Arc<RemoteState>>,
    host_id: String,
    url: String,
    scope_id: Option<String>,
) -> Result<RemoteWorkspace, String> {
    let scope = project_scope(scope_id)?;
    let state = Arc::clone(state.inner());
    work(move || {
        let host = state.hosts.get(&host_id)?;
        if state.checkouts()?.len() >= MAX_CHECKOUTS {
            return Err("Remove a saved checkout before adding another".to_owned());
        }
        let origin = validate_origin(&url)?.to_owned();
        let checkout = state
            .endpoint(&host)?
            .call(Request::Clone { origin })
            .map_err(|error| error.to_string())?;
        // The validated origin path is a clearer name than its internal cache directory.
        let leaf = url
            .trim_end_matches('/')
            .rsplit(['/', ':'])
            .next()
            .unwrap_or("Project");
        let name = leaf
            .strip_suffix(".git")
            .filter(|name| !name.is_empty())
            .unwrap_or(leaf);
        state.remember(
            &host,
            checkout,
            Some(ProjectPlacement {
                scope_id: scope,
                display_name: Some(name.chars().take(100).collect()),
                ..ProjectPlacement::default()
            }),
        )
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_create_project_worktree(
    state: State<'_, Arc<RemoteState>>,
    projects: State<'_, WorkspaceService>,
    repo_id: String,
    host_id: String,
    base: String,
    branch: String,
) -> Result<RemoteWorkspace, String> {
    let state = Arc::clone(state.inner());
    let projects = projects.inner().clone();
    work(move || {
        let host = state.hosts.get(&host_id)?;
        let repo = projects
            .list_repos()
            .map_err(|error| error.to_string())?
            .into_iter()
            .find(|repo| repo.id == repo_id && !repo.missing)
            .ok_or("That local project is no longer available")?;
        if state.checkouts()?.len() >= MAX_CHECKOUTS {
            return Err("Remove a saved checkout before adding another".to_owned());
        }
        let endpoint = state.endpoint(&host)?;
        let checkout =
            bootstrap::create_worktree(&endpoint, Path::new(&repo.path), &base, &branch)?;
        state.remember(
            &host,
            checkout,
            Some(ProjectPlacement {
                linked_repo_id: Some(repo_id),
                ..ProjectPlacement::default()
            }),
        )
    })
    .await
}

fn remote_parts(
    state: &RemoteState,
    worktree_path: &str,
) -> Result<
    (
        RemoteHost,
        RemoteWorkspace,
        Arc<server_connection::Endpoint>,
    ),
    String,
> {
    match crate::workspace::worktree_target::WorktreeTarget::from_key(
        Some(state),
        worktree_path,
        "SSH worktrees are unavailable.",
    )? {
        crate::workspace::worktree_target::WorktreeTarget::Remote(host, entry, endpoint) => {
            Ok((host, *entry, endpoint))
        }
        crate::workspace::worktree_target::WorktreeTarget::Local(_) => {
            Err("This worktree is not on an SSH host".to_owned())
        }
    }
}

#[tauri::command]
#[specta::specta]
pub async fn remote_worktree_ports(
    state: State<'_, Arc<RemoteState>>,
    worktree_path: String,
) -> Result<Vec<u16>, String> {
    let state = Arc::clone(state.inner());
    work(move || {
        let (_, entry, endpoint) = remote_parts(&state, &worktree_path)?;
        endpoint
            .call(Request::Worktree {
                checkout: entry.checkout,
                operation: Operation::Ports,
            })
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_worktree_agents(
    state: State<'_, Arc<RemoteState>>,
    worktree_path: String,
) -> Result<Vec<crate::agents::harness::HarnessId>, String> {
    let state = Arc::clone(state.inner());
    work(move || {
        let (_, entry, endpoint) = remote_parts(&state, &worktree_path)?;
        endpoint
            .call(Request::Worktree {
                checkout: entry.checkout,
                operation: Operation::AvailableAgents,
            })
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_worktree_preview_open(
    state: State<'_, Arc<RemoteState>>,
    browser: State<'_, Arc<BrowserService>>,
    worktree_path: String,
    port: u16,
) -> Result<crate::browser::BrowserPageInfo, String> {
    let state = Arc::clone(state.inner());
    let browser = Arc::clone(browser.inner());
    work(move || {
        // Only a worktree that is on a host: its pages run there, where `localhost` is the host.
        remote_parts(&state, &worktree_path)?;
        let owner = PageOwner::Workspace { worktree_path };
        let origin = format!("http://localhost:{port}");
        let open = browser.pages().into_iter().find(|page| {
            page.owner == owner
                && page
                    .url
                    .strip_prefix(&origin)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        });
        match open {
            Some(page) => Ok(page),
            None => browser
                .new_background_page(owner, &origin)
                .map_err(|error| error.to_string()),
        }
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_preview_start(
    state: State<'_, Arc<RemoteState>>,
    host_id: String,
    remote_port: u16,
) -> Result<RemotePreview, String> {
    let state = Arc::clone(state.inner());
    work(move || {
        let host = state.hosts.get(&host_id)?;
        let endpoint = state.endpoint(&host)?;
        state
            .previews
            .start(host, Arc::new(EndpointOpener(endpoint)), remote_port)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_previews(
    state: State<'_, Arc<RemoteState>>,
    browser: State<'_, Arc<BrowserService>>,
) -> Result<Vec<RemotePreview>, String> {
    let state = Arc::clone(state.inner());
    let browser = Arc::clone(browser.inner());
    work(move || {
        state.drop_closed_preview_pages(&browser);
        Ok(state.previews.list())
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_preview_stop(
    state: State<'_, Arc<RemoteState>>,
    browser: State<'_, Arc<BrowserService>>,
    id: String,
) -> Result<(), String> {
    let state = Arc::clone(state.inner());
    let browser = Arc::clone(browser.inner());
    work(move || {
        state.previews.stop(&id);
        state.drop_closed_preview_pages(&browser);
        Ok(())
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_terminal_write(
    state: State<'_, Arc<RemoteState>>,
    session_id: String,
    data: String,
) -> Result<(), String> {
    let state = Arc::clone(state.inner());
    work(move || {
        state
            .terminals
            .write(&session_id, &data)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub fn remote_terminal_ack(
    state: State<'_, Arc<RemoteState>>,
    session_id: String,
    seq: u32,
) -> Result<(), String> {
    state
        .terminals
        .ack(&session_id, seq)
        .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn remote_terminal_resize(
    state: State<'_, Arc<RemoteState>>,
    session_id: String,
    cols: u16,
    rows: u16,
) -> Result<(), String> {
    let state = Arc::clone(state.inner());
    work(move || {
        state
            .terminals
            .resize(&session_id, cols, rows)
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_terminal_close(
    state: State<'_, Arc<RemoteState>>,
    session_id: String,
) -> Result<(), String> {
    let state = Arc::clone(state.inner());
    work(move || {
        state
            .terminals
            .close(&session_id)
            .map_err(|error| error.to_string())
    })
    .await
}

#[cfg(all(test, unix))]
mod create_project_tests {
    use std::io::Write;
    use std::process::{Command, Stdio};

    fn run(parent: &std::path::Path, name: &str) -> bool {
        let mut child = Command::new("sh")
            .args(["-c", super::CREATE_PROJECT])
            .stdin(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let input = format!("{}\n{name}\n", parent.display());
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        child.wait().unwrap().success()
    }

    #[test]
    fn the_host_script_makes_a_repository_and_never_reuses_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        assert!(run(dir.path(), "my notes $(x)"));
        assert!(dir.path().join("my notes $(x)/.git").is_dir());
        assert!(!run(dir.path(), "my notes $(x)"));
    }
}

//! SSH checkouts share the normal Projects, Team and terminal interfaces. An opaque
//! worktree key resolves to an authenticated host before any remote operation.

mod bootstrap;
pub mod host_commands;
mod host_setup;
pub mod hosts;
pub(crate) mod persistent_terminal;
pub mod preview;
pub mod project;
pub mod ssh;
pub mod terminal;
pub(crate) mod worker;
pub(crate) mod worker_stream;
#[cfg(all(test, unix))]
mod workspace_terminal_tests;
pub(crate) mod workspace_view;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{State, ipc::Channel};
use uuid::Uuid;

use crate::browser::{BrowserPageInfo, BrowserService, PageOwner};
use crate::workspace::workspace_service::WorkspaceService;

use hosts::{HostRegistry, RemoteHost};
use preview::{RemotePreview, RemotePreviewState, RemotePreviews};
use project::{RemoteCheckout, RemoteFileDocument, RemoteFileEntry, RemoteGitFile, RemoteWorktree};
use terminal::{RemoteTerminalEvent, RemoteTerminals};

const MAX_CHECKOUTS: usize = 128;
const MAX_CHECKOUT_FILE: usize = 256 * 1024;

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

#[derive(Serialize, Deserialize)]
struct CheckoutDocument {
    version: u8,
    workspaces: Vec<RemoteWorkspace>,
}

pub struct RemoteState {
    hosts: HostRegistry,
    checkout_file: PathBuf,
    registry: Mutex<()>,
    terminal_starts: Mutex<BTreeMap<String, usize>>,
    previews: RemotePreviews,
    preview_pages: Mutex<BTreeMap<String, u32>>,
    terminals: RemoteTerminals,
}

impl RemoteState {
    pub fn new(profile: PathBuf) -> Self {
        let directory = profile.join("remote");
        Self {
            hosts: HostRegistry::new(directory.join("hosts.json")),
            checkout_file: directory.join("checkouts.json"),
            registry: Mutex::new(()),
            terminal_starts: Mutex::new(BTreeMap::new()),
            previews: RemotePreviews::default(),
            preview_pages: Mutex::new(BTreeMap::new()),
            terminals: RemoteTerminals::default(),
        }
    }

    pub(crate) fn has_host(&self, id: &str) -> Result<bool, crate::error::AppError> {
        self.hosts
            .list()
            .map(|hosts| hosts.iter().any(|host| host.id == id))
            .map_err(crate::error::AppError::TaskFailed)
    }

    fn checkouts(&self) -> Result<Vec<RemoteWorkspace>, String> {
        let file = match fs::File::open(&self.checkout_file) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(format!("Could not read remote checkouts: {error}")),
            Ok(file) => file,
        };
        let mut bytes = Vec::new();
        file.take((MAX_CHECKOUT_FILE + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|error| format!("Could not read remote checkouts: {error}"))?;
        if bytes.len() > MAX_CHECKOUT_FILE {
            return Err("The remote checkout list is too large; it was not changed".to_owned());
        }
        let document: CheckoutDocument = serde_json::from_slice(&bytes)
            .map_err(|_| "The remote checkout list is invalid; it was not changed".to_owned())?;
        let mut ids = BTreeSet::new();
        if document.version != 1
            || document.workspaces.len() > MAX_CHECKOUTS
            || document.workspaces.iter().any(|workspace| {
                Uuid::parse_str(&workspace.id).is_err()
                    || Uuid::parse_str(&workspace.host_id).is_err()
                    || !ids.insert(&workspace.id)
            })
        {
            return Err("The remote checkout list is invalid; it was not changed".to_owned());
        }
        Ok(document.workspaces)
    }

    fn store_checkouts(&self, workspaces: Vec<RemoteWorkspace>) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(&CheckoutDocument {
            version: 1,
            workspaces,
        })
        .map_err(|_| "Could not encode remote checkouts".to_owned())?;
        if bytes.len() > MAX_CHECKOUT_FILE {
            return Err("The remote checkout list is too large".to_owned());
        }
        let directory = self
            .checkout_file
            .parent()
            .expect("checkout file has a directory");
        fs::create_dir_all(directory)
            .map_err(|error| format!("Could not create remote settings: {error}"))?;
        let mut pending = tempfile::NamedTempFile::new_in(directory)
            .map_err(|error| format!("Could not save remote checkouts: {error}"))?;
        pending
            .write_all(&bytes)
            .and_then(|_| pending.as_file().sync_all())
            .map_err(|error| format!("Could not save remote checkouts: {error}"))?;
        pending
            .persist(&self.checkout_file)
            .map_err(|error| format!("Could not save remote checkouts: {}", error.error))?;
        Ok(())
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

    fn workspace(&self, id: &str) -> Result<(RemoteHost, RemoteWorkspace), String> {
        let workspace = self
            .checkouts()?
            .into_iter()
            .find(|workspace| workspace.id == id)
            .ok_or_else(|| "That remote checkout is no longer registered".to_owned())?;
        Ok((self.hosts.get(&workspace.host_id)?, workspace))
    }

    fn ready_preview(&self, id: &str, checkout_id: &str) -> Result<RemotePreview, String> {
        let (host, _) = self.workspace(checkout_id)?;
        let preview = self.previews.get(id)?;
        if preview.host_id != host.id || preview.state != RemotePreviewState::Ready {
            return Err("This preview is not connected to the selected host".to_owned());
        }
        Ok(preview)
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
    work(move || state.hosts.list()).await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_host_save(
    state: State<'_, Arc<RemoteState>>,
    id: Option<String>,
    label: String,
    alias: String,
) -> Result<RemoteHost, String> {
    let state = Arc::clone(state.inner());
    work(move || {
        let _gate = state
            .registry
            .lock()
            .map_err(|_| "Remote registry is unavailable")?;
        state.hosts.save(id.as_deref(), &label, &alias)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_host_remove(
    state: State<'_, Arc<RemoteState>>,
    browser: State<'_, Arc<BrowserService>>,
    service: State<'_, WorkspaceService>,
    id: String,
) -> Result<bool, String> {
    let state = Arc::clone(state.inner());
    let browser = Arc::clone(browser.inner());
    let service = service.inner().clone();
    work(move || {
        let _gate = state
            .registry
            .lock()
            .map_err(|_| "Remote registry is unavailable")?;
        if state
            .checkouts()?
            .iter()
            .any(|workspace| workspace.host_id == id)
        {
            return Err("Remove this host's saved checkouts first".to_owned());
        }
        let removed = state.hosts.remove(&id)?;
        if removed {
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
    work(move || ssh::probe(&state.hosts.get(&id)?.alias)).await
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

#[tauri::command]
#[specta::specta]
pub async fn remote_checkout_open(
    state: State<'_, Arc<RemoteState>>,
    host_id: String,
    path: String,
) -> Result<RemoteWorkspace, String> {
    let state = Arc::clone(state.inner());
    work(move || {
        let host = state.hosts.get(&host_id)?;
        let checkout = project::inspect_checkout(&host.alias, &path)?;
        state.remember(&host, checkout, None)
    })
    .await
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
        let checkout = project::inspect_checkout(&host.alias, &path)?;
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
        let checkout = bootstrap::clone_project(&host.alias, &url)?;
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
        let checkout =
            bootstrap::create_worktree(&host.alias, Path::new(&repo.path), &base, &branch)?;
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

#[tauri::command]
#[specta::specta]
pub async fn remote_project_worktree_open(
    state: State<'_, Arc<RemoteState>>,
    id: String,
    path: String,
) -> Result<RemoteWorkspace, String> {
    let state = Arc::clone(state.inner());
    work(move || {
        let (host, source) = state.workspace(&id)?;
        let checkout = project::inspect_checkout(&host.alias, &path)?;
        if checkout.git_common_dir != source.checkout.git_common_dir
            || checkout.git_identity != source.checkout.git_identity
        {
            return Err("This worktree does not belong to the selected remote project".to_owned());
        }
        state.remember(&host, checkout, Some(ProjectPlacement::related_to(source)))
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_checkout_remove(
    state: State<'_, Arc<RemoteState>>,
    canvas_terminals: State<'_, crate::terminal::terminal_manager::TerminalManager>,
    id: String,
) -> Result<bool, String> {
    let state = Arc::clone(state.inner());
    let terminals = canvas_terminals.inner().clone();
    work(move || state.forget_worktree_key(&id, &terminals)).await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_files(
    state: State<'_, Arc<RemoteState>>,
    id: String,
    path: String,
) -> Result<Vec<RemoteFileEntry>, String> {
    let state = Arc::clone(state.inner());
    work(move || {
        let (host, workspace) = state.workspace(&id)?;
        project::list_directory(&host.alias, &workspace.checkout, &path)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_read(
    state: State<'_, Arc<RemoteState>>,
    id: String,
    path: String,
) -> Result<RemoteFileDocument, String> {
    let state = Arc::clone(state.inner());
    work(move || {
        let (host, workspace) = state.workspace(&id)?;
        project::read_file(&host.alias, &workspace.checkout, &path)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_save(
    state: State<'_, Arc<RemoteState>>,
    id: String,
    path: String,
    expected_revision: String,
    content: String,
) -> Result<RemoteFileDocument, String> {
    let state = Arc::clone(state.inner());
    work(move || {
        let (host, workspace) = state.workspace(&id)?;
        project::save_file(
            &host.alias,
            &workspace.checkout,
            &path,
            &expected_revision,
            &content,
        )
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_git_status(
    state: State<'_, Arc<RemoteState>>,
    id: String,
) -> Result<Vec<RemoteGitFile>, String> {
    let state = Arc::clone(state.inner());
    work(move || {
        let (host, workspace) = state.workspace(&id)?;
        project::git_status(&host.alias, &workspace.checkout)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_git_diff(
    state: State<'_, Arc<RemoteState>>,
    id: String,
    path: Option<String>,
    staged: bool,
) -> Result<String, String> {
    let state = Arc::clone(state.inner());
    work(move || {
        let (host, workspace) = state.workspace(&id)?;
        project::git_diff(&host.alias, &workspace.checkout, path.as_deref(), staged)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_worktrees(
    state: State<'_, Arc<RemoteState>>,
    id: String,
) -> Result<Vec<RemoteWorktree>, String> {
    let state = Arc::clone(state.inner());
    work(move || {
        let (host, workspace) = state.workspace(&id)?;
        project::list_worktrees(&host.alias, &workspace.checkout)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_create_worktree(
    state: State<'_, Arc<RemoteState>>,
    id: String,
    path: String,
    branch: String,
) -> Result<RemoteWorkspace, String> {
    let state = Arc::clone(state.inner());
    work(move || {
        let (host, workspace) = state.workspace(&id)?;
        // Reject known capacity problems before the remote Git command.
        if state.checkouts()?.len() >= MAX_CHECKOUTS {
            return Err("Remove a saved checkout before adding another".to_owned());
        }
        let checkout = project::create_worktree(&host.alias, &workspace.checkout, &path, &branch)?;
        state.remember(
            &host,
            checkout,
            Some(ProjectPlacement::related_to(workspace)),
        )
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
        let _gate = state
            .registry
            .lock()
            .map_err(|_| "Remote registry is unavailable")?;
        state
            .previews
            .start(state.hosts.get(&host_id)?, remote_port)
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
pub async fn remote_preview_open(
    state: State<'_, Arc<RemoteState>>,
    browser: State<'_, Arc<BrowserService>>,
    id: String,
    checkout_id: String,
) -> Result<BrowserPageInfo, String> {
    let state = Arc::clone(state.inner());
    let browser = Arc::clone(browser.inner());
    work(move || {
        let preview = state.ready_preview(&id, &checkout_id)?;
        let mut pages = state
            .preview_pages
            .lock()
            .map_err(|_| "Preview pages are unavailable")?;
        if let Some(existing) = pages.get(&id).and_then(|page| browser.page_info(*page)) {
            let expected_owner = PageOwner::Workspace {
                worktree_path: format!("lynx-remote:{checkout_id}"),
            };
            if existing.owner == expected_owner {
                return Ok(existing);
            }
        }
        let page = browser
            .new_background_page(
                PageOwner::Workspace {
                    worktree_path: format!("lynx-remote:{checkout_id}"),
                },
                &preview.url,
            )
            .map_err(|error| error.to_string())?;
        if let Err(error) = state.ready_preview(&id, &checkout_id) {
            let _ = browser.close_page(page.id);
            return Err(error);
        }
        if let Some(previous) = pages.insert(id, page.id)
            && previous != page.id
        {
            let _ = browser.close_page(previous);
        }
        Ok(page)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_preview_open_external(
    state: State<'_, Arc<RemoteState>>,
    id: String,
    checkout_id: String,
) -> Result<(), String> {
    let state = Arc::clone(state.inner());
    work(move || {
        let preview = state.ready_preview(&id, &checkout_id)?;
        // Unlike the general open-link command, this URL is generated by Rust
        // from the live loopback listener, not passed in from the renderer.
        open::that(preview.url).map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_terminal_open(
    state: State<'_, Arc<RemoteState>>,
    id: String,
    cols: u16,
    rows: u16,
    on_output: Channel<RemoteTerminalEvent>,
) -> Result<String, String> {
    let state = Arc::clone(state.inner());
    work(move || {
        let (host, workspace) = state.workspace(&id)?;
        let stable_session = workspace.id.replace('-', "");
        let invocation =
            project::terminal_invocation(&host.alias, &workspace.checkout, &stable_session)?;
        let _gate = state
            .registry
            .lock()
            .map_err(|_| "Remote registry is unavailable")?;
        let (current, saved) = state.workspace(&id)?;
        if current.alias != host.alias || saved.checkout.path != workspace.checkout.path {
            return Err("The remote checkout changed before opening its terminal".to_owned());
        }
        state
            .terminals
            .open(&id, invocation, cols, rows, move |event| {
                on_output.send(event).is_ok()
            })
            .map_err(|error| error.to_string())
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

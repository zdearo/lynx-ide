//! IPC of "Add machine" and the Remote view. Commands validate and delegate.

use std::sync::Arc;

use tauri::{State, ipc::Channel};

use super::accounts::{self, Account, AccountCopy};
use super::host_sessions::{self, HostFolders, HostSession};
use super::machine_check::{self, MachineCheck, MachineTask};
use super::ssh_config::{self, SshAliasDraft, SshHost};
use super::terminal::RemoteTerminalEvent;
use super::{RemoteState, work};
use crate::git::git_command::git;
use crate::workspace::workspace_service::WorkspaceService;

#[tauri::command]
#[specta::specta]
pub async fn remote_ssh_hosts() -> Result<Vec<SshHost>, String> {
    work(|| Ok(ssh_config::hosts())).await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_ssh_alias_draft(target: String) -> Result<SshAliasDraft, String> {
    work(move || ssh_config::draft_for(&target)).await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_ssh_alias_add(target: String) -> Result<String, String> {
    work(move || ssh_config::add(&target)).await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_machine_check(alias: String) -> Result<MachineCheck, String> {
    work(move || machine_check::check(&alias)).await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_machine_trust(alias: String, fingerprint: String) -> Result<(), String> {
    work(move || machine_check::trust(&alias, &fingerprint)).await
}

/// One visible terminal at a time per machine; closing it is `remote_terminal_close`.
#[tauri::command]
#[specta::specta]
pub async fn remote_machine_terminal(
    state: State<'_, Arc<RemoteState>>,
    alias: String,
    task: MachineTask,
    cols: u16,
    rows: u16,
    on_output: Channel<RemoteTerminalEvent>,
) -> Result<String, String> {
    let state = Arc::clone(state.inner());
    work(move || {
        let invocation = machine_check::task_invocation(&alias, task)?;
        state
            .terminals
            .open(
                &format!("setup:{alias}"),
                invocation,
                cols,
                rows,
                move |event| on_output.send(event).is_ok(),
            )
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_accounts_local() -> Result<Vec<Account>, String> {
    work(|| Ok(accounts::local())).await
}

/// Copies only the accounts named; returns those that did not make it.
#[tauri::command]
#[specta::specta]
pub async fn remote_accounts_copy(
    alias: String,
    copies: Vec<AccountCopy>,
) -> Result<Vec<Account>, String> {
    work(move || accounts::copy(&alias, copies)).await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_host_sessions(
    state: State<'_, Arc<RemoteState>>,
    id: String,
) -> Result<Vec<HostSession>, String> {
    let state = Arc::clone(state.inner());
    work(move || host_sessions::list(&state.hosts.get(&id)?.alias)).await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_host_session_stop(
    state: State<'_, Arc<RemoteState>>,
    id: String,
    session: String,
) -> Result<(), String> {
    let state = Arc::clone(state.inner());
    work(move || host_sessions::stop(&state.hosts.get(&id)?.alias, &session)).await
}

/// Ends the host's terminals, so their daemon gives way to this build's, and connects again.
#[tauri::command]
#[specta::specta]
pub async fn remote_host_server_update(
    state: State<'_, Arc<RemoteState>>,
    id: String,
) -> Result<(), String> {
    let state = Arc::clone(state.inner());
    work(move || {
        let host = state.hosts.get(&id)?;
        host_sessions::stop_all(&host.alias)?;
        state.servers.remove(&id);
        state
            .endpoint(&host)?
            .connect()
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn remote_host_folders(alias: String, path: String) -> Result<HostFolders, String> {
    work(move || host_sessions::folders(&alias, &path)).await
}

/// The URL a local project would be cloned from on a machine; local changes never travel.
#[tauri::command]
#[specta::specta]
pub async fn remote_repo_origin(
    projects: State<'_, WorkspaceService>,
    repo_id: String,
) -> Result<Option<String>, String> {
    let projects = projects.inner().clone();
    work(move || {
        let repo = projects
            .list_repos()
            .map_err(|error| error.to_string())?
            .into_iter()
            .find(|repo| repo.id == repo_id && !repo.missing);
        Ok(repo.and_then(|repo| {
            let url = git(std::path::Path::new(&repo.path))
                .args(["remote", "get-url", "origin"])
                .run()
                .ok()?;
            lynx_server::rpc::validate_origin(&url)
                .ok()
                .map(str::to_owned)
        }))
    })
    .await
}

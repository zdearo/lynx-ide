use std::sync::Arc;

use tauri::State;

use crate::config::config_store::ConfigStore;
use crate::error::IpcError;
use crate::process::blocking_task::run_blocking;

use super::agent_catalog::{AgentEntry, catalog};
use super::harness::HarnessId;
use super::hook_hub::{HookHub, HubStatus};
use super::hook_install::HookInstallStatus;
use super::hook_targets::HookTargets;
use super::launch_line::launch_line;
use super::terminal_presets::{TerminalPreset, presets};

/// Every supported agent: whether it is on this computer, and whether its hooks are in.
#[tauri::command]
#[specta::specta]
pub async fn agent_catalog(targets: State<'_, HookTargets>) -> Result<Vec<AgentEntry>, IpcError> {
    let targets = targets.inner().clone();
    run_blocking(move || Ok(catalog(&targets))).await
}

/// Whether the hub listens for hooks and CLI tools, and why not when it does not.
#[tauri::command]
#[specta::specta]
pub fn hub_status(hub: State<'_, HookHub>) -> HubStatus {
    hub.status()
}

#[tauri::command]
#[specta::specta]
pub async fn hook_status(
    targets: State<'_, HookTargets>,
    harness: HarnessId,
) -> Result<HookInstallStatus, IpcError> {
    let targets = targets.inner().clone();
    run_blocking(move || Ok(targets.status(harness))).await
}

/// Turns an agent on: writes its hooks and adds the browser tools. The switch in the settings is
/// the user's yes; nothing here runs on its own.
#[tauri::command]
#[specta::specta]
pub async fn install_hooks(
    targets: State<'_, HookTargets>,
    harness: HarnessId,
) -> Result<HookInstallStatus, IpcError> {
    let targets = targets.inner().clone();
    run_blocking(move || Ok(targets.install(harness)?)).await
}

#[tauri::command]
#[specta::specta]
pub async fn remove_hooks(
    targets: State<'_, HookTargets>,
    harness: HarnessId,
) -> Result<HookInstallStatus, IpcError> {
    let targets = targets.inner().clone();
    run_blocking(move || Ok(targets.remove(harness)?)).await
}

/// Saves a long prompt to a file and returns its path, for an agent to be told to read.
#[tauri::command]
#[specta::specta]
pub async fn write_agent_prompt(prompt: String) -> Result<String, IpcError> {
    run_blocking(move || {
        let path = super::agent_prompt_file::write(&prompt)?;
        Ok(path.to_string_lossy().into_owned())
    })
    .await
}

/// The same, in the worktree the prompt is for: a remote worktree's terminals cannot
/// read this machine's temp folder, so the prompt file is written on its host.
#[tauri::command]
#[specta::specta]
pub async fn prepare_agent_prompt(
    workspace: State<'_, crate::workspace::workspace_service::WorkspaceService>,
    remote: State<'_, Arc<crate::remote::RemoteState>>,
    worktree_path: String,
    prompt: String,
) -> Result<String, IpcError> {
    let workspace = workspace.inner().clone();
    let remote = Arc::clone(remote.inner());
    run_blocking(move || {
        crate::workspace::worktree_target::WorktreeTarget::resolve(
            &workspace,
            &remote,
            &worktree_path,
        )?
        .prepare_agent_prompt(&prompt)
    })
    .await
}

/// The presets a new terminal offers: the shell, then each agent Lynx supports.
#[tauri::command]
#[specta::specta]
pub fn agent_presets() -> Vec<TerminalPreset> {
    presets()
}

/// The line that starts an agent, with the launch mode and the arguments Settings hold now.
#[tauri::command]
#[specta::specta]
pub fn agent_launch_line(store: State<'_, Arc<ConfigStore>>, harness: HarnessId) -> String {
    let agents = store.config().agents;
    launch_line(harness, agents.launch_mode, &agents.launch_arguments)
}

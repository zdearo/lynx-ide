//! Owner-only IPC. Agent tools can query behavior, but never write host grants.

use std::sync::Arc;
use tauri::{State, WebviewWindow};

use super::bot_execution_policy::{
    self as policy, ExecutionMode, HostGrantChange, LOCAL_HOST, Once,
};
use super::bot_folder::{BotFolder, BotsRoot};
use super::conversation_key::SessionKey;
use crate::remote::RemoteState;
use crate::team::{team_model::TaskState, team_service::TeamService};

#[derive(serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionTask {
    id: String,
    title: String,
    host_id: String,
    worktree: String,
    access_granted: bool,
    // Set when the worktree's registered SSH host is gone: the task stays visible so its
    // one-time grant can still be revoked, instead of vanishing from the settings.
    host_error: Option<String>,
}

#[derive(serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionSettings {
    mode: ExecutionMode,
    isolation_error: Option<String>,
    always_hosts: Vec<String>,
    tasks: Vec<ExecutionTask>,
}

fn main_window(window: &WebviewWindow) -> Result<(), String> {
    if window.label() == "main" {
        Ok(())
    } else {
        Err("Open the bot in Lynx to configure its execution permissions.".into())
    }
}

fn existing(bots: &BotsRoot, bot: &str) -> Result<(), String> {
    BotFolder::existing(&bots.0, bot)
        .map(|_| ())
        .map_err(|error| error.to_string())
}

pub fn host_for(remote: &RemoteState, key: &str) -> Result<String, String> {
    if crate::remote::workspace_view::worktree_id_for_key(key)?.is_none() {
        return Ok(LOCAL_HOST.into());
    }
    remote
        .workspace_for_key(key)?
        .map(|(host, _)| host.id)
        .ok_or_else(|| "The worktree's registered SSH host is missing.".into())
}

#[tauri::command]
#[specta::specta]
pub async fn bots_execution_settings(
    window: WebviewWindow,
    bots: State<'_, Arc<BotsRoot>>,
    team: State<'_, Arc<TeamService>>,
    remote: State<'_, Arc<RemoteState>>,
    bot: String,
) -> Result<ExecutionSettings, String> {
    main_window(&window)?;
    existing(&bots, &bot)?;
    let bots = Arc::clone(bots.inner());
    let team = Arc::clone(team.inner());
    let remote = Arc::clone(remote.inner());
    tauri::async_runtime::spawn_blocking(move || {
        let mode = policy::mode_for(&bots.0, &bot)?;
        let (hosts, once) = policy::grants(&bots.0, &bot)?;
        let tasks = team
            .bot_work(&bot, None)
            .map_err(|error| error.to_string())?
            .into_iter()
            .filter(|row| {
                !row.archived
                    && row.task_state == Some(TaskState::Pending)
                    && matches!(
                        row.origin
                            .as_deref()
                            .and_then(|s| s.parse::<SessionKey>().ok()),
                        Some(SessionKey::Thread { .. })
                    )
            })
            .map(|row| {
                let (host_id, host_error) = match host_for(&remote, &row.execution_worktree) {
                    Ok(host) => (host, None),
                    Err(error) => (String::new(), Some(error)),
                };
                ExecutionTask {
                    access_granted: once.contains(&row.id),
                    host_id,
                    host_error,
                    id: row.id,
                    title: row.task,
                    worktree: row.execution_worktree,
                }
            })
            .collect();
        Ok(ExecutionSettings {
            mode,
            isolation_error: super::worktree_command::inspect().err(),
            always_hosts: hosts.into_iter().collect(),
            tasks,
        })
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
#[specta::specta]
pub fn bots_execution_set_mode(
    window: WebviewWindow,
    bots: State<'_, Arc<BotsRoot>>,
    bot: String,
    mode: ExecutionMode,
) -> Result<(), String> {
    main_window(&window)?;
    existing(&bots, &bot)?;
    policy::set_mode(&bots.0, &bot, mode)
}

#[tauri::command]
#[specta::specta]
#[allow(clippy::too_many_arguments)]
pub fn bots_execution_host_grant(
    window: WebviewWindow,
    bots: State<'_, Arc<BotsRoot>>,
    team: State<'_, Arc<TeamService>>,
    remote: State<'_, Arc<RemoteState>>,
    bot: String,
    host_id: String,
    change: HostGrantChange,
    task_id: Option<String>,
) -> Result<(), String> {
    main_window(&window)?;
    existing(&bots, &bot)?;
    if !matches!(change, HostGrantChange::Revoke)
        && host_id != LOCAL_HOST
        && !remote
            .has_host(&host_id)
            .map_err(|error| error.to_string())?
    {
        return Err("Select a registered host.".into());
    }
    let task = if matches!(
        change,
        HostGrantChange::AllowTask | HostGrantChange::RevokeTask
    ) {
        let id = task_id.as_deref().ok_or("Select a pending task.")?;
        let row = team
            .bot_work(&bot, None)
            .map_err(|error| error.to_string())?
            .into_iter()
            .find(|row| row.id == id && !row.archived && row.task_state == Some(TaskState::Pending))
            .ok_or("The selected task is no longer pending.")?;
        let origin = row.origin.ok_or("This task has no source conversation.")?;
        if !matches!(origin.parse::<SessionKey>(), Ok(SessionKey::Thread { bot: owner, .. }) if owner == bot)
        {
            return Err(
                "Only a task from a direct chat with this bot can use one-time host access.".into(),
            );
        }
        // Revoking needs no live host: the grant is dropped by task id even when the
        // registered SSH host is gone, so the caller's host id stands in for the check.
        let host = if matches!(change, HostGrantChange::RevokeTask) {
            host_id.clone()
        } else {
            host_for(&remote, &row.execution_worktree)?
        };
        Some((
            id,
            Once {
                host,
                origin,
                member: row.member_id,
                worktree: row.execution_worktree,
            },
        ))
    } else {
        None
    };
    policy::change_host(&bots.0, &bot, &host_id, change, task)
}

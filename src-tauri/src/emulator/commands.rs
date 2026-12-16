//! Thin Tauri commands for the emulator service. Blocking adb work runs off the async runtime.

use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, State};
use tauri_specta::Event;

use crate::browser::SessionOwners;
use crate::error::{AppError, IpcError};
use crate::process::blocking_task::run_blocking;
use crate::team::team_service::TeamService;

use super::service::EmulatorService;
use super::types::{
    EmulatorDevice, EmulatorFrameBytes, EmulatorInput, EmulatorLink, EmulatorSession,
    EmulatorStopResult,
};

#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct EmulatorSessionChanged {
    pub session: EmulatorSession,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct EmulatorSessionRemoved {
    pub session_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct EmulatorDevicesChanged {
    pub worktree_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct EmulatorLinksChanged {
    pub worktree_path: String,
}

fn emit_changed(app: &AppHandle, session: &EmulatorSession) {
    let _ = EmulatorSessionChanged {
        session: session.clone(),
    }
    .emit(app);
}

fn emit_removed(app: &AppHandle, session_id: &str) {
    let _ = EmulatorSessionRemoved {
        session_id: session_id.to_owned(),
    }
    .emit(app);
}

fn emit_devices(app: &AppHandle, worktree_path: &str) {
    let _ = EmulatorDevicesChanged {
        worktree_path: worktree_path.to_owned(),
    }
    .emit(app);
}

fn emit_links(app: &AppHandle, worktree_path: &str) {
    let _ = EmulatorLinksChanged {
        worktree_path: worktree_path.to_owned(),
    }
    .emit(app);
}

#[tauri::command]
#[specta::specta]
pub async fn emulator_list(
    service: State<'_, Arc<EmulatorService>>,
    worktree_path: Option<String>,
) -> Result<Vec<EmulatorDevice>, IpcError> {
    let service = Arc::clone(service.inner());
    run_blocking(move || {
        service
            .list_devices(worktree_path.as_deref())
            .map_err(AppError::from)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn emulator_open(
    app: AppHandle,
    service: State<'_, Arc<EmulatorService>>,
    worktree_path: String,
    device_id: Option<String>,
    session_id: Option<String>,
    visible: Option<bool>,
) -> Result<EmulatorSession, IpcError> {
    let service = Arc::clone(service.inner());
    let worktree_for_events = worktree_path.clone();
    let session = run_blocking(move || {
        service
            .open(
                &worktree_path,
                device_id.as_deref(),
                session_id.as_deref(),
                visible.unwrap_or(true),
            )
            .map_err(AppError::from)
    })
    .await?;
    emit_changed(&app, &session);
    emit_devices(&app, &worktree_for_events);
    Ok(session)
}

#[tauri::command]
#[specta::specta]
pub async fn emulator_sessions(
    service: State<'_, Arc<EmulatorService>>,
    worktree_path: Option<String>,
) -> Result<Vec<EmulatorSession>, IpcError> {
    Ok(service.sessions(worktree_path.as_deref()))
}

#[tauri::command]
#[specta::specta]
pub async fn emulator_input(
    app: AppHandle,
    service: State<'_, Arc<EmulatorService>>,
    session_id: String,
    input: EmulatorInput,
) -> Result<(), IpcError> {
    let service = Arc::clone(service.inner());
    let service_for_call = Arc::clone(&service);
    let id = session_id.clone();
    let is_rotate = matches!(&input, EmulatorInput::Rotate { .. });
    run_blocking(move || service_for_call.input(&id, &input).map_err(AppError::from)).await?;
    if is_rotate && let Ok(session) = service.session_by_id(&session_id) {
        let serial = session.device_id;
        for linked in service
            .sessions(None)
            .into_iter()
            .filter(|candidate| candidate.device_id == serial)
        {
            emit_changed(&app, &linked);
        }
    }
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn emulator_visibility(
    app: AppHandle,
    service: State<'_, Arc<EmulatorService>>,
    session_id: String,
    visible: bool,
) -> Result<EmulatorSession, IpcError> {
    let service = Arc::clone(service.inner());
    let id = session_id.clone();
    let session =
        run_blocking(move || service.set_visibility(&id, visible).map_err(AppError::from)).await?;
    emit_changed(&app, &session);
    Ok(session)
}

#[tauri::command]
#[specta::specta]
pub async fn emulator_close(
    app: AppHandle,
    service: State<'_, Arc<EmulatorService>>,
    session_id: String,
) -> Result<EmulatorSession, IpcError> {
    let service = Arc::clone(service.inner());
    let id = session_id.clone();
    let session = run_blocking(move || service.disconnect(&id).map_err(AppError::from)).await?;
    emit_changed(&app, &session);
    emit_links(&app, &session.worktree_path);
    Ok(session)
}

#[tauri::command]
#[specta::specta]
pub async fn emulator_reconnect(
    app: AppHandle,
    service: State<'_, Arc<EmulatorService>>,
    session_id: String,
) -> Result<EmulatorSession, IpcError> {
    let service = Arc::clone(service.inner());
    let service_for_call = Arc::clone(&service);
    let id = session_id.clone();
    let result =
        run_blocking(move || service_for_call.reconnect(&id).map_err(AppError::from)).await;
    match result {
        Ok(session) => {
            emit_changed(&app, &session);
            emit_links(&app, &session.worktree_path);
            Ok(session)
        }
        Err(error) => {
            if let Ok(session) = service.session_by_id(&session_id) {
                emit_changed(&app, &session);
                emit_links(&app, &session.worktree_path);
            }
            Err(error)
        }
    }
}

#[tauri::command]
#[specta::specta]
pub async fn emulator_resume(
    app: AppHandle,
    service: State<'_, Arc<EmulatorService>>,
    session_id: String,
) -> Result<EmulatorSession, IpcError> {
    let service = Arc::clone(service.inner());
    let service_for_call = Arc::clone(&service);
    let id = session_id.clone();
    let result = run_blocking(move || service_for_call.resume(&id).map_err(AppError::from)).await;
    match result {
        Ok(session) => {
            emit_changed(&app, &session);
            emit_links(&app, &session.worktree_path);
            Ok(session)
        }
        Err(error) => {
            if let Ok(session) = service.session_by_id(&session_id) {
                emit_changed(&app, &session);
                emit_links(&app, &session.worktree_path);
            }
            Err(error)
        }
    }
}

#[tauri::command]
#[specta::specta]
pub async fn emulator_stop(
    app: AppHandle,
    service: State<'_, Arc<EmulatorService>>,
    session_id: String,
) -> Result<EmulatorStopResult, IpcError> {
    let service = Arc::clone(service.inner());
    let known_worktrees: HashMap<String, String> = service
        .sessions(None)
        .into_iter()
        .map(|session| (session.id, session.worktree_path))
        .collect();
    let target_worktree = known_worktrees.get(&session_id).cloned();
    let id = session_id.clone();
    let result = run_blocking(move || service.stop(&id).map_err(AppError::from)).await?;
    let mut worktrees = Vec::new();
    for removed in &result.removed_sessions {
        emit_removed(&app, removed);
        if let Some(worktree) = known_worktrees.get(removed)
            && !worktrees.contains(worktree)
        {
            worktrees.push(worktree.clone());
        }
    }
    if let Some(worktree) = target_worktree
        && !worktrees.contains(&worktree)
    {
        worktrees.push(worktree);
    }
    for worktree in worktrees {
        emit_devices(&app, &worktree);
        emit_links(&app, &worktree);
    }
    Ok(result)
}

#[tauri::command]
#[specta::specta]
pub async fn emulator_frame(
    service: State<'_, Arc<EmulatorService>>,
    session_id: String,
    after: u32,
) -> Result<EmulatorFrameBytes, IpcError> {
    service
        .frame(&session_id, after)
        .map(EmulatorFrameBytes)
        .map_err(|error| IpcError::from(AppError::from(error)))
}

#[tauri::command]
#[specta::specta]
pub async fn emulator_links(
    service: State<'_, Arc<EmulatorService>>,
    team: State<'_, Arc<TeamService>>,
    owners: State<'_, SessionOwners>,
    worktree_path: String,
) -> Result<Vec<EmulatorLink>, IpcError> {
    let service = Arc::clone(service.inner());
    let team = Arc::clone(team.inner());
    let owners = owners.inner().clone();
    run_blocking(move || {
        service
            .links(&worktree_path, team.as_ref(), &owners)
            .map_err(AppError::from)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn emulator_set_link(
    app: AppHandle,
    service: State<'_, Arc<EmulatorService>>,
    team: State<'_, Arc<TeamService>>,
    owners: State<'_, SessionOwners>,
    session_id: String,
    member_id: String,
    connected: bool,
) -> Result<Vec<EmulatorLink>, IpcError> {
    let service = Arc::clone(service.inner());
    let team = Arc::clone(team.inner());
    let owners = owners.inner().clone();
    let session_id = session_id.trim().to_owned();
    let member_id = member_id.trim().to_owned();
    let (links, worktree_path) = run_blocking(move || {
        let worktree_path = service
            .session_by_id(&session_id)
            .map_err(AppError::from)?
            .worktree_path;
        let links = service
            .set_link(&session_id, &member_id, connected, team.as_ref(), &owners)
            .map_err(AppError::from)?;
        Ok((links, worktree_path))
    })
    .await?;
    emit_links(&app, &worktree_path);
    Ok(links)
}

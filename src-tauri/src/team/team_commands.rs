//! Thin commands for the team. Each one hands its change to the team service, off the async runtime, and
//! tells the screens the team changed once the change is written.

use std::sync::Arc;

use tauri::{AppHandle, Manager, State};
use tauri_specta::Event;

use crate::browser::BrowserService;
use crate::changes::turn_changes::TurnChanges;
use crate::chat::chat_commands;
use crate::error::{AppError, IpcError};
use crate::orchestration::member_queries::QueryView;
use crate::orchestration::service::Orchestration;
use crate::orchestration::worker_progress::WorkerProgress;
use crate::process::blocking_task::run_blocking;
use crate::terminal::terminal_manager::TerminalManager;

use super::team_error::TeamError;
use super::team_events::TeamChanged;
use super::team_model::{NewTeamMember, TeamMember, TeamSnapshot};
use super::team_service::TeamService;

/// Runs a change, and announces it only when it was written.
async fn change<T, F>(app: &AppHandle, task: F) -> Result<T, IpcError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, TeamError> + Send + 'static,
{
    let value = run_blocking(move || task().map_err(AppError::from)).await?;
    let _ = TeamChanged {}.emit(app);
    Ok(value)
}

/// Every worktree's team: its members and lines, and the state of each worker among them.
#[tauri::command]
#[specta::specta]
pub async fn team_snapshot(
    service: State<'_, Arc<TeamService>>,
    orchestration: State<'_, Arc<Orchestration>>,
) -> Result<TeamSnapshot, IpcError> {
    let service = Arc::clone(service.inner());
    let orchestration = Arc::clone(orchestration.inner());
    run_blocking(move || {
        let mut snapshot = service.snapshot()?;
        orchestration.fill_worker_states(&mut snapshot);
        Ok::<_, AppError>(snapshot)
    })
    .await
}

/// Adds a member to the team of its worktree.
#[tauri::command]
#[specta::specta]
pub async fn team_add_member(
    app: AppHandle,
    service: State<'_, Arc<TeamService>>,
    member: NewTeamMember,
) -> Result<TeamMember, IpcError> {
    let service = Arc::clone(service.inner());
    change(&app, move || service.add_member(member)).await
}

#[tauri::command]
#[specta::specta]
pub async fn team_set_parent(
    app: AppHandle,
    service: State<'_, Arc<TeamService>>,
    member_id: String,
    parent_id: Option<String>,
) -> Result<(), IpcError> {
    let service = Arc::clone(service.inner());
    change(&app, move || {
        service.set_parent(&member_id, parent_id.as_deref())
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn team_set_orchestrator(
    app: AppHandle,
    service: State<'_, Arc<TeamService>>,
    member_id: String,
    orchestrator: bool,
) -> Result<(), IpcError> {
    let service = Arc::clone(service.inner());
    change(&app, move || {
        service.set_orchestrator(&member_id, orchestrator)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn team_set_role(
    app: AppHandle,
    service: State<'_, Arc<TeamService>>,
    member_id: String,
    role: String,
) -> Result<(), IpcError> {
    let service = Arc::clone(service.inner());
    change(&app, move || service.set_role(&member_id, &role)).await
}

#[tauri::command]
#[specta::specta]
pub async fn team_set_task(
    app: AppHandle,
    service: State<'_, Arc<TeamService>>,
    member_id: String,
    task: String,
    acceptance: String,
) -> Result<(), IpcError> {
    let service = Arc::clone(service.inner());
    change(&app, move || {
        service.set_task(&member_id, &task, &acceptance)
    })
    .await
}

/// Removes a member. Returns the terminal session it ran in, if any, so the screen can close that terminal.
#[tauri::command]
#[specta::specta]
pub async fn team_dismiss_member(
    app: AppHandle,
    service: State<'_, Arc<TeamService>>,
    terminals: State<'_, TerminalManager>,
    member_id: String,
) -> Result<Option<String>, IpcError> {
    let service = Arc::clone(service.inner());
    let terminals = terminals.inner().clone();
    let browser = app
        .try_state::<Arc<BrowserService>>()
        .map(|state| Arc::clone(state.inner()));
    let app_handle = app.clone();
    change(&app, move || {
        // Forget the browser session while the member is still in the database, so shares given
        // to the member are removed by both its session and its id; it also works after removal.
        let session_before = service.members().ok().and_then(|members| {
            members
                .into_iter()
                .find(|member| member.id == member_id)
                .and_then(|member| member.session_id)
        });
        if let (Some(browser), Some(session)) = (&browser, session_before.as_deref()) {
            browser.forget_session(session);
        }
        let session = service.dismiss_member(&member_id)?;
        if let (Some(browser), Some(session)) = (&browser, session.as_deref()) {
            browser.forget_session(session);
        }
        // The member's terminal closes with it. The screen confirms a running one before it asks for this.
        if let Some(session) = &session {
            let _ = terminals.close_and_announce(session);
        }
        chat_commands::close_member_on_host(&app_handle, &member_id);
        Ok(session)
    })
    .await
}

/// Sets what a member waits for. Only a member whose task has not started may change it.
#[tauri::command]
#[specta::specta]
pub async fn team_set_dependencies(
    app: AppHandle,
    service: State<'_, Arc<TeamService>>,
    member_id: String,
    depends_on: Vec<String>,
) -> Result<(), IpcError> {
    let service = Arc::clone(service.inner());
    change(&app, move || {
        service.set_dependencies(&member_id, &depends_on)
    })
    .await
}

/// Opens or closes a member's branch in the team tree.
#[tauri::command]
#[specta::specta]
pub async fn team_set_expanded(
    app: AppHandle,
    service: State<'_, Arc<TeamService>>,
    member_id: String,
    expanded: bool,
) -> Result<(), IpcError> {
    let service = Arc::clone(service.inner());
    change(&app, move || service.set_expanded(&member_id, expanded)).await
}

#[tauri::command]
#[specta::specta]
pub async fn team_set_linked(
    app: AppHandle,
    service: State<'_, Arc<TeamService>>,
    a: String,
    b: String,
    linked: bool,
) -> Result<(), IpcError> {
    let service = Arc::clone(service.inner());
    change(&app, move || service.set_linked(&a, &b, linked)).await
}

/// Creates a note, or replaces its text when the note still reads `expected` (None for a new note). Returns false and
/// writes nothing when the note moved on meanwhile, so the screen keeps the text it has and shows the current one.
#[tauri::command]
#[specta::specta]
pub async fn team_note_save(
    app: AppHandle,
    service: State<'_, Arc<TeamService>>,
    worktree: String,
    name: String,
    expected: Option<String>,
    content: String,
) -> Result<bool, IpcError> {
    let service = Arc::clone(service.inner());
    change(&app, move || {
        service.save_note_if(&worktree, &name, expected.as_deref(), &content)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn team_note_delete(
    app: AppHandle,
    service: State<'_, Arc<TeamService>>,
    worktree: String,
    name: String,
) -> Result<(), IpcError> {
    let service = Arc::clone(service.inner());
    change(&app, move || service.delete_note(&worktree, &name)).await
}

/// Links a note to a member of its worktree for on-demand reads. Changes no task and starts nothing.
#[tauri::command]
#[specta::specta]
pub async fn team_note_link(
    app: AppHandle,
    service: State<'_, Arc<TeamService>>,
    worktree: String,
    name: String,
    member_id: String,
) -> Result<(), IpcError> {
    let service = Arc::clone(service.inner());
    change(&app, move || {
        service.link_note(&worktree, &name, &member_id)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn team_note_unlink(
    app: AppHandle,
    service: State<'_, Arc<TeamService>>,
    worktree: String,
    name: String,
    member_id: String,
) -> Result<(), IpcError> {
    let service = Arc::clone(service.inner());
    change(&app, move || {
        service.unlink_note(&worktree, &name, &member_id)
    })
    .await
}

/// The progress of the workers a bot's thread started: `origin` is that thread's session. Read only, and not yet
/// registered in the command table, which the IPC owner does.
#[tauri::command]
#[specta::specta]
pub async fn team_worker_progress(
    orchestration: State<'_, Arc<Orchestration>>,
    origin: String,
) -> Result<Vec<WorkerProgress>, IpcError> {
    let orchestration = Arc::clone(orchestration.inner());
    run_blocking(move || Ok::<_, AppError>(orchestration.worker_progress(&origin)?)).await
}

/// The changes a turn made, kept with the report that ended it. None when no summary was kept for that message.
#[tauri::command]
#[specta::specta]
pub async fn team_turn_changes(
    service: State<'_, Arc<TeamService>>,
    message_id: String,
) -> Result<Option<TurnChanges>, IpcError> {
    let service = Arc::clone(service.inner());
    run_blocking(move || Ok::<_, AppError>(service.turn_changes_of(&message_id)?)).await
}

/// The questions of a worktree's team, each with the state it shows now.
#[tauri::command]
#[specta::specta]
pub async fn team_queries(
    orchestration: State<'_, Arc<Orchestration>>,
    worktree: String,
) -> Result<Vec<QueryView>, IpcError> {
    let orchestration = Arc::clone(orchestration.inner());
    run_blocking(move || Ok::<_, AppError>(orchestration.queries_of(&worktree)?)).await
}

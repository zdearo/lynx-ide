//! Commands and events of the persistent browser registry: logical instances and tabs with stable
//! ids kept apart from the live engine `PageId`, lazy tab restoration, and explicit-page commands
//! for views other than the single legacy shown page.

use std::sync::Arc;

use lynx_browser_protocol::message::PageCommand;
use tauri::{AppHandle, State};

use crate::error::{AppError, IpcError};
use crate::process::blocking_task::run_blocking;

use super::detached_window;
use super::{
    BrowserError, BrowserInstanceInfo, BrowserRegistrySnapshot, BrowserService, BrowserTabInfo,
    BrowserTabState, PageOwner,
};

/// The whole persisted layout and the live per-tab state for first paint.
#[tauri::command]
#[specta::specta]
pub async fn browser_registry_snapshot(
    service: State<'_, Arc<BrowserService>>,
) -> Result<BrowserRegistrySnapshot, IpcError> {
    Ok(service.registry_snapshot())
}

#[tauri::command]
#[specta::specta]
pub async fn browser_instances_list(
    service: State<'_, Arc<BrowserService>>,
) -> Result<Vec<BrowserInstanceInfo>, IpcError> {
    Ok(service.instance_list())
}

#[tauri::command]
#[specta::specta]
pub async fn browser_instance_get(
    service: State<'_, Arc<BrowserService>>,
    instance_id: String,
) -> Result<BrowserInstanceInfo, IpcError> {
    service
        .instance_get(&instance_id)
        .map_err(browser_error)
}

#[tauri::command]
#[specta::specta]
pub async fn browser_instance_create(
    service: State<'_, Arc<BrowserService>>,
    owner: PageOwner,
    title: Option<String>,
    profile_id: Option<String>,
    url: Option<String>,
) -> Result<BrowserInstanceInfo, IpcError> {
    service
        .create_instance(owner, title, profile_id, url)
        .map_err(browser_error)
}

#[tauri::command]
#[specta::specta]
pub async fn browser_instance_rename(
    service: State<'_, Arc<BrowserService>>,
    instance_id: String,
    title: String,
) -> Result<BrowserInstanceInfo, IpcError> {
    service
        .rename_instance(&instance_id, &title)
        .map_err(browser_error)
}

#[tauri::command]
#[specta::specta]
pub async fn browser_instance_delete(
    app: AppHandle,
    service: State<'_, Arc<BrowserService>>,
    instance_id: String,
) -> Result<(), IpcError> {
    let pages: Vec<u32> = service
        .instance_get(&instance_id)
        .map(|info| info.tabs.into_iter().filter_map(|tab| tab.page).collect())
        .unwrap_or_default();
    service
        .delete_instance(&instance_id)
        .map_err(browser_error)?;
    for page in pages {
        detached_window::close(&app, page);
    }
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn browser_instance_duplicate(
    service: State<'_, Arc<BrowserService>>,
    instance_id: String,
) -> Result<BrowserInstanceInfo, IpcError> {
    service
        .duplicate_instance(&instance_id)
        .map_err(browser_error)
}

/// Selects an instance and one of its tabs, lazily restoring and showing that tab's page.
#[tauri::command]
#[specta::specta]
pub async fn browser_instance_select(
    app: AppHandle,
    service: State<'_, Arc<BrowserService>>,
    instance_id: String,
    tab_id: Option<String>,
) -> Result<BrowserTabState, IpcError> {
    check_supported()?;
    let task_service = Arc::clone(&service);
    let state = run_blocking(move || {
        Ok(task_service.instance_select(&instance_id, tab_id.as_deref())?)
    })
    .await?;
    focus_if_detached(&app, &service, &state);
    Ok(state)
}

#[tauri::command]
#[specta::specta]
pub async fn browser_tabs_list(
    service: State<'_, Arc<BrowserService>>,
    instance_id: String,
) -> Result<Vec<BrowserTabInfo>, IpcError> {
    service.tab_list(&instance_id).map_err(browser_error)
}

#[tauri::command]
#[specta::specta]
pub async fn browser_tab_get(
    service: State<'_, Arc<BrowserService>>,
    tab_id: String,
) -> Result<BrowserTabInfo, IpcError> {
    service.tab_get(&tab_id).map_err(browser_error)
}

#[tauri::command]
#[specta::specta]
pub async fn browser_tab_state(
    service: State<'_, Arc<BrowserService>>,
    tab_id: String,
) -> Result<BrowserTabState, IpcError> {
    service.tab_state(&tab_id).map_err(browser_error)
}

/// Adds a tab to an instance and selects it. With `activate`, its live page is created at once,
/// without taking over the legacy shown page.
#[tauri::command]
#[specta::specta]
pub async fn browser_tab_create(
    service: State<'_, Arc<BrowserService>>,
    instance_id: String,
    url: Option<String>,
    activate: Option<bool>,
) -> Result<BrowserTabInfo, IpcError> {
    let activate = activate.unwrap_or(false);
    if activate {
        check_supported()?;
    }
    let task_service = Arc::clone(&service);
    run_blocking(move || Ok(task_service.create_tab(&instance_id, url, activate)?)).await
}

/// Opens or lazily restores one logical tab. `show` also makes its page the legacy shown page;
/// with `false` the live page is created and selected in the registry only.
#[tauri::command]
#[specta::specta]
pub async fn browser_tab_open(
    app: AppHandle,
    service: State<'_, Arc<BrowserService>>,
    tab_id: String,
    show: bool,
) -> Result<BrowserTabState, IpcError> {
    check_supported()?;
    let task_service = Arc::clone(&service);
    let state = run_blocking(move || Ok(task_service.open_tab(&tab_id, show)?)).await?;
    focus_if_detached(&app, &service, &state);
    Ok(state)
}

/// Reopens the most recently closed tab of an instance in its original profile, selected and
/// with a fresh live page. Returns null when that instance has no closed tab to reopen.
#[tauri::command]
#[specta::specta]
pub async fn browser_tab_reopen(
    service: State<'_, Arc<BrowserService>>,
    instance_id: String,
) -> Result<Option<BrowserTabInfo>, IpcError> {
    check_supported()?;
    let task_service = Arc::clone(&service);
    run_blocking(move || Ok(task_service.reopen_tab(&instance_id)?)).await
}

/// Selects a tab, lazily restoring and showing its page (legacy single-page view).
#[tauri::command]
#[specta::specta]
pub async fn browser_tab_select(
    app: AppHandle,
    service: State<'_, Arc<BrowserService>>,
    tab_id: String,
) -> Result<BrowserTabState, IpcError> {
    check_supported()?;
    let task_service = Arc::clone(&service);
    let state = run_blocking(move || Ok(task_service.tab_select(&tab_id)?)).await?;
    focus_if_detached(&app, &service, &state);
    Ok(state)
}

#[tauri::command]
#[specta::specta]
pub async fn browser_tab_rename(
    service: State<'_, Arc<BrowserService>>,
    tab_id: String,
    title: String,
) -> Result<BrowserTabInfo, IpcError> {
    service
        .rename_tab(&tab_id, &title)
        .map_err(browser_error)
}

#[tauri::command]
#[specta::specta]
pub async fn browser_tab_delete(
    app: AppHandle,
    service: State<'_, Arc<BrowserService>>,
    tab_id: String,
) -> Result<(), IpcError> {
    let page = service.tab_get(&tab_id).ok().and_then(|tab| tab.page);
    service.delete_tab(&tab_id).map_err(browser_error)?;
    if let Some(page) = page {
        detached_window::close(&app, page);
    }
    Ok(())
}

/// Moves a tab to a 0-based position of the target instance (or the end when omitted). Moving
/// within the same instance reorders it. Tabs only move between instances of the same owner.
#[tauri::command]
#[specta::specta]
pub async fn browser_tab_move(
    service: State<'_, Arc<BrowserService>>,
    tab_id: String,
    target_instance_id: String,
    position: Option<u32>,
) -> Result<BrowserInstanceInfo, IpcError> {
    service
        .move_tab(&tab_id, &target_instance_id, position)
        .map_err(browser_error)
}

/// Splits a tab into a new instance of the same owner, keeping the same logical tab.
#[tauri::command]
#[specta::specta]
pub async fn browser_tab_split(
    service: State<'_, Arc<BrowserService>>,
    tab_id: String,
    title: Option<String>,
    profile_id: Option<String>,
) -> Result<BrowserInstanceInfo, IpcError> {
    service
        .split_tab(&tab_id, title, profile_id)
        .map_err(browser_error)
}

/// Duplicates a logical tab in the same instance. The duplicate restores lazily: no live page,
/// cookies, form values, recordings or control state are copied.
#[tauri::command]
#[specta::specta]
pub async fn browser_tab_duplicate(
    service: State<'_, Arc<BrowserService>>,
    tab_id: String,
) -> Result<BrowserTabInfo, IpcError> {
    service.duplicate_tab(&tab_id).map_err(browser_error)
}

/// Navigates one explicit page, without touching the global shown page.
#[tauri::command]
#[specta::specta]
pub async fn browser_page_navigate(
    service: State<'_, Arc<BrowserService>>,
    page: u32,
    url: String,
) -> Result<(), IpcError> {
    check_supported()?;
    service
        .navigate_page(page, &url)
        .map_err(browser_error)
}

#[tauri::command]
#[specta::specta]
pub async fn browser_page_back(
    service: State<'_, Arc<BrowserService>>,
    page: u32,
) -> Result<(), IpcError> {
    check_supported()?;
    service
        .page_command(page, PageCommand::Back)
        .map_err(browser_error)
}

#[tauri::command]
#[specta::specta]
pub async fn browser_page_forward(
    service: State<'_, Arc<BrowserService>>,
    page: u32,
) -> Result<(), IpcError> {
    check_supported()?;
    service
        .page_command(page, PageCommand::Forward)
        .map_err(browser_error)
}

#[tauri::command]
#[specta::specta]
pub async fn browser_page_reload(
    service: State<'_, Arc<BrowserService>>,
    page: u32,
    ignore_cache: Option<bool>,
) -> Result<(), IpcError> {
    check_supported()?;
    service
        .page_command(
            page,
            PageCommand::Reload {
                ignore_cache: ignore_cache.unwrap_or(false),
            },
        )
        .map_err(browser_error)
}

#[tauri::command]
#[specta::specta]
pub async fn browser_page_stop(
    service: State<'_, Arc<BrowserService>>,
    page: u32,
) -> Result<(), IpcError> {
    check_supported()?;
    service
        .page_command(page, PageCommand::Stop)
        .map_err(browser_error)
}

/// Finds text on one explicit page. The term is sent to the engine and never stored or logged.
#[tauri::command]
#[specta::specta]
pub async fn browser_page_find(
    service: State<'_, Arc<BrowserService>>,
    page: u32,
    text: String,
    forward: bool,
    match_case: bool,
    find_next: bool,
) -> Result<(), IpcError> {
    check_supported()?;
    service
        .find_page(page, &text, forward, match_case, find_next)
        .map_err(browser_error)
}

#[tauri::command]
#[specta::specta]
pub async fn browser_page_stop_find(
    service: State<'_, Arc<BrowserService>>,
    page: u32,
) -> Result<(), IpcError> {
    check_supported()?;
    service.stop_find(page).map_err(browser_error)
}

#[tauri::command]
#[specta::specta]
pub async fn browser_page_set_zoom(
    service: State<'_, Arc<BrowserService>>,
    page: u32,
    percent: f64,
) -> Result<(), IpcError> {
    check_supported()?;
    service.set_zoom(page, percent).map_err(browser_error)
}

#[tauri::command]
#[specta::specta]
pub async fn browser_page_set_muted(
    service: State<'_, Arc<BrowserService>>,
    page: u32,
    muted: bool,
) -> Result<(), IpcError> {
    check_supported()?;
    service.set_muted(page, muted).map_err(browser_error)
}

fn browser_error(error: BrowserError) -> IpcError {
    IpcError::from(AppError::from(error))
}

fn check_supported() -> Result<(), IpcError> {
    if cfg!(not(any(target_os = "linux", windows))) {
        Err(browser_error(BrowserError::Unsupported))
    } else {
        Ok(())
    }
}

fn focus_if_detached(app: &AppHandle, service: &BrowserService, state: &BrowserTabState) {
    if let Some(page) = state.page
        && service.is_detached(page)
    {
        detached_window::focus(app, page);
    }
}

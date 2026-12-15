use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use tauri::{AppHandle, Manager};
use tauri_specta::Event;

use super::window_labels::is_app_window;
use super::window_registry::WindowRegistry;
use super::window_service::WindowService;

pub type WindowClosedListener = Arc<dyn Fn(&str) + Send + Sync>;

static CLOSE_LISTENERS: OnceLock<Mutex<Vec<WindowClosedListener>>> = OnceLock::new();

/// Called when an app window releases its claims, closes or times out.
pub fn on_window_closed<F>(listener: F)
where
    F: Fn(&str) + Send + Sync + 'static,
{
    CLOSE_LISTENERS
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(Arc::new(listener));
}

pub(super) fn notify_window_closed(label: &str) {
    let Some(listeners) = CLOSE_LISTENERS.get() else {
        return;
    };
    let snapshot: Vec<WindowClosedListener> = listeners
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    for listener in snapshot {
        listener(label);
    }
}

/// The event is global because every window listens to it. Its snapshot carries no caller label;
/// the interface keeps its own window identity.
pub(super) fn emit_windows_changed(app: &AppHandle, registry: &WindowRegistry) {
    let snapshot = registry.global_snapshot();
    let _ = snapshot.emit(app);
}

pub fn on_window_event(window: &tauri::Window, event: &tauri::WindowEvent) {
    let label = window.label().to_owned();
    if !is_app_window(&label) {
        return;
    }
    let app = window.app_handle();
    let Some(service) = app.try_state::<Arc<WindowService>>() else {
        return;
    };
    let service = Arc::clone(service.inner());
    match event {
        tauri::WindowEvent::Destroyed => {
            if label == super::window_labels::MAIN_WINDOW_LABEL {
                service.main_destroyed();
                return;
            }
            if let Err(error) = service.window_closed(&label) {
                log::warn!("Could not handle destroyed window {label}: {error}");
            }
        }
        tauri::WindowEvent::Moved(position) => {
            if let Err(error) = service.update_position(&label, position.x, position.y) {
                log::warn!("Could not persist the position of window {label}: {error}");
            }
        }
        tauri::WindowEvent::Resized(size) => {
            if let Err(error) = service.update_size(&label, size.width, size.height) {
                log::warn!("Could not persist the size of window {label}: {error}");
            }
        }
        _ => {}
    }
}

/// Exposed for tests and callers that need the event name directly.
pub const WINDOWS_CHANGED_EVENT: &str = "lynx-windows-changed";

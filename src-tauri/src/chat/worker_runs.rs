//! The app's side of a chat's workers: `lynx_core::chat::worker_runs` over the app's state.

use serde::Serialize;
use specta::Type;
use tauri::AppHandle;
use tauri_specta::Event;

use super::chat_commands::dispatcher;

pub use lynx_core::chat::worker_runs::{PREFIX, WorkerRuns, WorkerSpec, WorkerStarted};

/// A worker began: the screen puts it in the conversation that started it.
#[derive(Debug, Clone, Serialize, Type, Event)]
pub struct ChatWorkerStarted(pub WorkerStarted);

/// Starts the worker of `spec` and sends it its task. Returns its session.
pub fn start(app: &AppHandle, spec: WorkerSpec) -> Result<String, String> {
    dispatcher(app).start_worker(spec)
}

/// Types into a worker that is still there.
pub fn send(app: &AppHandle, session: &str, text: &str) -> Result<(), String> {
    dispatcher(app).send_to_worker(session, text)
}

/// Ends a worker's process. Its transcript stays.
pub fn stop(app: &AppHandle, session: &str) {
    dispatcher(app).stop_worker(session);
}

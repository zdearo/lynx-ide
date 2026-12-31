//! The agent conversation an automated bot run starts to change code, under the rules of
//! `lynx_core::chat::restricted`.

use std::sync::Arc;

use lynx_core::chat::restricted::{PREFIX, restrict};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager};
use tauri_specta::Event;

use super::chat_queue::Outgoing;
use super::chat_sessions::{ChatAgent, ChatChoice};
use crate::workspace::workspace_events::WorktreeCreated;
use crate::workspace::workspace_service::WorkspaceService;

/// A conversation that began without the person, for the window to list.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct ChatStarted {
    pub session: String,
}

/// Starts the conversation in `worktree` with `task` as its first message.
pub fn start(app: &AppHandle, worktree: &str, task: &str) -> Result<String, String> {
    let session = format!("{PREFIX}{}", uuid::Uuid::new_v4());
    let message = Outgoing {
        worktree: worktree.to_owned(),
        agent: ChatAgent::Claude,
        choice: restrict(ChatChoice::default()),
        text: task.to_owned(),
        images: Vec::new(),
        to: None,
        origin: None,
    };
    super::chat_commands::submit(app, &session, &message).map_err(|error| error.to_string())?;
    let started = ChatStarted {
        session: session.clone(),
    };
    if let Err(error) = started.emit(app) {
        log::error!("could not list a triggered conversation: {error}");
    }
    Ok(session)
}

/// Makes a worktree and branch named `name` in a project and starts the work there.
pub type Starter = Arc<dyn Fn(&str, &str, &str) -> Result<String, String> + Send + Sync>;

pub fn starter(app: &AppHandle) -> Starter {
    let app = app.clone();
    Arc::new(move |project: &str, name: &str, task: &str| {
        let worktree = app
            .state::<WorkspaceService>()
            .create_worktree(project, name, None)
            .map_err(|error| error.to_string())?;
        let made = WorktreeCreated {
            repo_id: project.to_owned(),
        };
        if let Err(error) = made.emit(&app) {
            log::error!("could not show the worktree of a triggered run: {error}");
        }
        start(&app, &worktree.path, task)?;
        Ok(worktree.path)
    })
}

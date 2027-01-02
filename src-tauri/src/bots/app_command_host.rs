//! The app's side of the commands a bot leaves running: its terminals.

use std::path::Path;

use tauri::{AppHandle, Manager};

use super::bot_processes::CommandHost;
use crate::terminal::TerminalError;
use crate::terminal::session_members::Owner;
use crate::terminal::terminal_manager::TerminalManager;
use lynx_core::process::visible_text;

pub struct AppCommandHost {
    app: AppHandle,
}

impl AppCommandHost {
    pub fn new(app: AppHandle) -> Self {
        Self { app }
    }

    fn terminals(&self) -> tauri::State<'_, TerminalManager> {
        self.app.state::<TerminalManager>()
    }
}

impl CommandHost for AppCommandHost {
    fn start(&self, cwd: &Path, command: &str) -> Result<String, String> {
        self.terminals()
            .create(&cwd.to_string_lossy(), Some(command), 120, 32, Owner::None)
            .map(|info| info.id)
            .map_err(|error| error.to_string())
    }

    fn running(&self, session: &str) -> bool {
        let terminals = self.terminals();
        terminals.info(session).is_ok_and(|info| {
            // A lost connection ends nothing: the host keeps the command.
            info.running || (info.restorable && terminals.host_may_hold(session))
        })
    }

    fn output(&self, session: &str) -> String {
        self.terminals()
            .snapshot(session)
            .map(|snapshot| visible_text(&snapshot.data))
            .unwrap_or_default()
    }

    fn stop(&self, session: &str) -> Result<(), String> {
        match self.terminals().close(session) {
            Ok(()) | Err(TerminalError::NotFound(_)) => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }
}

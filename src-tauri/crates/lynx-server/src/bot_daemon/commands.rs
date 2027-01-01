//! Commands a host bot leaves running: sessions of the host's PTY daemon, so they go on with the
//! desktop away, and their end wakes the bot in the conversation that started them.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use lynx_core::bots::bot_command_tools;
use lynx_core::bots::bot_processes::{BotProcesses, CommandHost};
use lynx_core::chat::ChatMode;
use lynx_core::chat::conversation_key::SessionKey;
use lynx_core::process::visible_text;
use lynx_pty_daemon::client::Client;
use lynx_pty_daemon::message::{Message, Request};
use serde_json::Value;

use super::Daemon;
use crate::terminal_daemon;

/// The raw output kept of one command; what is shown of it is far shorter.
const KEPT: usize = 32 * 1024;

#[derive(Default)]
struct Terminal {
    ended: bool,
    data: String,
}

impl Terminal {
    fn push(&mut self, data: &str) {
        self.data.push_str(data);
        if self.data.len() > KEPT {
            let cut = self.data.ceil_char_boundary(self.data.len() - KEPT);
            self.data.drain(..cut);
        }
    }
}

#[derive(Default)]
struct HostTerminals(Mutex<HashMap<String, Arc<Mutex<Terminal>>>>);

impl HostTerminals {
    fn terminal(&self, session: &str) -> Option<Arc<Mutex<Terminal>>> {
        let all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.get(session).cloned()
    }
}

/// Follows one session until its command ends, then takes it from the PTY daemon.
fn follow(client: Client, session: String, terminal: Arc<Mutex<Terminal>>) {
    loop {
        let message = client.recv_timeout(Duration::from_secs(1));
        let mut terminal = terminal.lock().unwrap_or_else(PoisonError::into_inner);
        match message {
            Ok(Message::Snapshot { data, .. }) => terminal.push(&data),
            Ok(Message::Output { data, .. }) => terminal.push(&data),
            Ok(Message::Exit { .. } | Message::Error { .. })
            | Err(RecvTimeoutError::Disconnected) => break,
            // A stopped command's session is gone, and may say nothing more.
            Err(RecvTimeoutError::Timeout) if terminal.ended => break,
            _ => {}
        }
    }
    let _ = terminal_daemon::kill(&session);
    terminal
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .ended = true;
}

impl CommandHost for HostTerminals {
    fn start(&self, cwd: &Path, command: &str) -> Result<String, String> {
        let session = format!("bot-command-{}", uuid::Uuid::new_v4().simple());
        // A login shell, so the command finds the PATH the account's terminals have.
        let shell = terminal_daemon::host_shell();
        let posix = ["/bash", "/zsh"].iter().any(|name| shell.ends_with(name));
        let (program, flags) = if posix {
            (shell.as_str(), "-lic")
        } else {
            ("/bin/sh", "-lc")
        };
        terminal_daemon::create(
            &session,
            &cwd.to_string_lossy(),
            program,
            &[flags.to_owned(), command.to_owned()],
            &terminal_daemon::claude_token_env()
                .into_iter()
                .collect::<Vec<_>>(),
            120,
            32,
        )?;
        let attached = Client::connect(&terminal_daemon::dir())
            .and_then(|mut client| {
                client.send(&Request::Attach {
                    id: session.clone(),
                })?;
                Ok(client)
            })
            .map_err(|error| {
                let _ = terminal_daemon::kill(&session);
                error.to_string()
            })?;
        let terminal = Arc::new(Mutex::new(Terminal::default()));
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(session.clone(), terminal.clone());
        let followed = session.clone();
        std::thread::spawn(move || follow(attached, followed, terminal));
        Ok(session)
    }

    fn running(&self, session: &str) -> bool {
        self.terminal(session).is_some_and(|terminal| {
            !terminal
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .ended
        })
    }

    fn output(&self, session: &str) -> String {
        self.terminal(session).map_or_else(String::new, |terminal| {
            visible_text(&terminal.lock().unwrap_or_else(PoisonError::into_inner).data)
        })
    }

    fn stop(&self, session: &str) -> Result<(), String> {
        let terminal = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(session);
        if let Some(terminal) = terminal {
            terminal
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .ended = true;
        }
        // On this host: a session the PTY daemon no longer has is a stopped one.
        let _ = terminal_daemon::kill(session);
        Ok(())
    }
}

/// A host bot runs what it wants, as its Bash already does.
// shortcut: the list lives with this daemon; one that crashes leaves its commands running unwatched.
pub(super) fn processes(bots: PathBuf) -> Arc<BotProcesses> {
    let processes = Arc::new(BotProcesses::new(Arc::new(HostTerminals::default()), bots));
    processes.attach_unrestricted(Box::new(|_| true));
    processes
}

pub(super) fn connect(daemon: &Arc<Daemon>) {
    let waking: Weak<Daemon> = Arc::downgrade(daemon);
    daemon
        .commands
        .on_ended(Arc::new(move |session: &SessionKey, note: &str| {
            let Some(daemon) = waking.upgrade() else {
                return;
            };
            if let Err(error) = daemon
                .chat
                .submit_report(&session.to_string(), note, ChatMode::All)
            {
                eprintln!("could not wake a bot after its command: {error}");
            }
        }));
}

impl Daemon {
    pub(super) fn command_tool(
        &self,
        session: &SessionKey,
        tool: &str,
        arguments: &Value,
    ) -> Result<String, String> {
        bot_command_tools::call(&self.commands, &self.bots, session, tool, arguments)
    }
}

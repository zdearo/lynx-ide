//! The live conversations, one per worktree. An agent starts on the first message.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use lynx_core::acp::{ChatError, ChatEvent, ChatSession, opencode_environment};

/// What a terminal session of Lynx carries. A chat must not act as the one Lynx was started from.
const SESSION_VARIABLES: [&str; 4] = [
    "LYNX_SESSION_ID",
    "LYNX_HOOK_SOCKET",
    "LYNX_HOOK_TOKEN",
    "LYNX_HUB_FILE",
];

type Sink = Arc<dyn Fn(&str, ChatEvent) + Send + Sync>;

struct Conversation {
    session: ChatSession,
    /// Set before the session is dropped, so its last events do not reach the next one.
    retired: Arc<AtomicBool>,
}

type Slot = Arc<Mutex<Option<Conversation>>>;

pub struct ChatSessions {
    home: PathBuf,
    sink: Sink,
    slots: Mutex<HashMap<String, Slot>>,
}

#[derive(Debug, thiserror::Error)]
pub enum ChatStartError {
    #[error("could not write the agent's context file: {0}")]
    Context(#[from] std::io::Error),
    #[error(transparent)]
    Config(#[from] opencode_environment::InvalidConfig),
    #[error(transparent)]
    Chat(#[from] ChatError),
}

impl ChatSessions {
    pub fn new(home: PathBuf, sink: impl Fn(&str, ChatEvent) + Send + Sync + 'static) -> Self {
        Self {
            home,
            sink: Arc::new(sink),
            slots: Mutex::default(),
        }
    }

    /// Sends `text` to the worktree's agent, starting it first if it is not running.
    pub fn send(&self, worktree: &str, text: String) -> Result<(), ChatStartError> {
        let context = self.context_file()?;
        let existing = std::env::var(opencode_environment::VARIABLE).ok();
        let config = opencode_environment::config_content(existing.as_deref(), &context)?;
        self.send_with(worktree, text, || {
            // shortcut: an npm-installed `opencode.cmd` is not found on Windows.
            let mut command = Command::new("opencode");
            command
                .arg("acp")
                .env(opencode_environment::VARIABLE, &config);
            for name in SESSION_VARIABLES {
                command.env_remove(name);
            }
            command
        })
    }

    fn send_with(
        &self,
        worktree: &str,
        text: String,
        command: impl FnOnce() -> Command,
    ) -> Result<(), ChatStartError> {
        let slot = self.slot(worktree);
        let mut conversation = lock(&slot);
        if let Some(current) = conversation.as_ref() {
            match current.session.prompt(text.clone()) {
                // The agent died since the last message: start another one below.
                Err(ChatError::Closed) => retire(conversation.take()),
                result => return Ok(result?),
            }
        }
        let retired = Arc::new(AtomicBool::new(false));
        let (silent, sink, name) = (retired.clone(), self.sink.clone(), worktree.to_owned());
        let session = ChatSession::start(command(), PathBuf::from(worktree), move |event| {
            if !silent.load(Ordering::SeqCst) {
                sink(&name, event);
            }
        })?;
        session.prompt(text)?;
        *conversation = Some(Conversation { session, retired });
        Ok(())
    }

    pub fn answer(&self, worktree: &str, permission: u32, choice: String) -> Result<(), ChatError> {
        match lock(&self.slot(worktree)).as_ref() {
            Some(current) => current.session.answer(permission, choice),
            None => Err(ChatError::Closed),
        }
    }

    pub fn cancel(&self, worktree: &str) -> Result<(), ChatError> {
        match lock(&self.slot(worktree)).as_ref() {
            Some(current) => current.session.cancel(),
            None => Ok(()),
        }
    }

    pub fn close(&self, worktree: &str) {
        retire(lock(&self.slot(worktree)).take());
    }

    /// Ends every agent, so none outlives the app.
    pub fn shutdown(&self) {
        let slots: Vec<Slot> = lock(&self.slots).drain().map(|(_, slot)| slot).collect();
        for slot in slots {
            retire(lock(&slot).take());
        }
    }

    fn slot(&self, worktree: &str) -> Slot {
        lock(&self.slots)
            .entry(worktree.to_owned())
            .or_default()
            .clone()
    }

    fn context_file(&self) -> std::io::Result<PathBuf> {
        let directory: &Path = &self.home.join("chat");
        std::fs::create_dir_all(directory)?;
        let file = directory.join("lynx-context.md");
        std::fs::write(&file, opencode_environment::LYNX_CONTEXT)?;
        Ok(file)
    }
}

fn retire(conversation: Option<Conversation>) {
    if let Some(conversation) = conversation {
        conversation.retired.store(true, Ordering::SeqCst);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(all(test, unix))]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    /// Answers the handshake, then exits as soon as it reads a prompt.
    fn short_lived_agent() -> Command {
        let mut command = Command::new("sh");
        command.args([
            "-c",
            r#"
            answer() {
                read -r line
                id=$(printf '%s' "$line" | sed 's/.*"id":"\([^"]*\)".*/\1/')
                printf '{"jsonrpc":"2.0","id":"%s","result":%s}\n' "$id" "$1"
            }
            answer '{"protocolVersion":1}'
            answer '{"sessionId":"session"}'
            read -r prompt
            "#,
        ]);
        command
    }

    #[test]
    fn a_message_after_the_agent_died_starts_another() {
        let (sent, events) = mpsc::channel();
        let sessions = ChatSessions::new(PathBuf::from("/"), move |_, event| {
            let _ = sent.send(event);
        });
        let closed = || {
            while events.recv_timeout(Duration::from_secs(5)).unwrap() != ChatEvent::Closed {}
        };
        for _ in 0..2 {
            sessions
                .send_with("/", "go".to_owned(), short_lived_agent)
                .unwrap();
            closed();
        }
    }
}

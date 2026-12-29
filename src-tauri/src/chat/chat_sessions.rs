//! The live conversations, several per worktree. An agent starts on the first message.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use lynx_core::chat::{
    ChatError, ChatEvent, ChatSession, ClaudeSession, CodexSession, claude_session,
    opencode_environment,
};
use serde::{Deserialize, Serialize};
use specta::Type;

/// What a terminal session of Lynx carries. A chat must not act as the one Lynx was started from.
const SESSION_VARIABLES: [&str; 4] = [
    "LYNX_SESSION_ID",
    "LYNX_HOOK_SOCKET",
    "LYNX_HOOK_TOKEN",
    "LYNX_HUB_FILE",
];

/// Who answers in a conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ChatAgent {
    Opencode,
    Claude,
    Codex,
}

impl ChatAgent {
    /// As stored and as the screen names it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Opencode => "opencode",
            Self::Claude => "claude",
            Self::Codex => "codex",
        }
    }
}

/// What the person picked for the conversation; `None` keeps the agent's own.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ChatChoice {
    pub model: Option<String>,
    pub effort: Option<String>,
}

enum Session {
    Acp(ChatSession),
    Claude(ClaudeSession),
    Codex(CodexSession),
}

impl Session {
    /// Model and effort of what comes next. Claude takes them only when it starts.
    fn configure(&self, choice: &ChatChoice) -> Result<(), ChatError> {
        match self {
            Self::Acp(session) => {
                session.configure("model", choice.model.as_deref())?;
                session.configure("effort", choice.effort.as_deref())
            }
            Self::Claude(_) => Ok(()),
            Self::Codex(session) => {
                session.configure(choice.model.as_deref(), choice.effort.as_deref());
                Ok(())
            }
        }
    }

    fn prompt(&self, text: String) -> Result<(), ChatError> {
        match self {
            Self::Acp(session) => session.prompt(text),
            Self::Claude(session) => session.prompt(text),
            Self::Codex(session) => session.prompt(text),
        }
    }

    fn id(&self) -> Option<String> {
        match self {
            Self::Acp(session) => session.session_id(),
            Self::Claude(session) => session.session_id(),
            Self::Codex(session) => session.session_id(),
        }
    }

    fn cancel(&self) -> Result<(), ChatError> {
        match self {
            Self::Acp(session) => session.cancel(),
            Self::Claude(session) => session.cancel(),
            Self::Codex(session) => session.cancel(),
        }
    }

    fn answer(&self, permission: u32, choice: String) -> Result<(), ChatError> {
        match self {
            Self::Acp(session) => session.answer(permission, choice),
            Self::Claude(session) => session.answer(permission, choice),
            Self::Codex(session) => session.answer(permission, choice),
        }
    }
}

type Sink = Arc<dyn Fn(&str, ChatEvent) + Send + Sync>;

struct Conversation {
    agent: ChatAgent,
    choice: ChatChoice,
    session: Session,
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

    /// Sends `text` to the session's agent, starting it in `worktree` first if it is not running.
    #[allow(clippy::too_many_arguments)]
    pub fn send(
        &self,
        session: &str,
        worktree: &str,
        agent: ChatAgent,
        choice: ChatChoice,
        resume: Option<&str>,
        text: String,
    ) -> Result<(), ChatStartError> {
        match agent {
            ChatAgent::Opencode => {
                let context = self.context_file()?;
                let existing = std::env::var(opencode_environment::VARIABLE).ok();
                let config = opencode_environment::config_content(existing.as_deref(), &context)?;
                // shortcut: an npm-installed `opencode.cmd` is not found on Windows.
                let mut command = program("opencode");
                command
                    .arg("acp")
                    .env(opencode_environment::VARIABLE, &config);
                self.send_with(session, worktree, agent, choice, resume, text, command)
            }
            ChatAgent::Codex => {
                // shortcut: an npm-installed `codex.cmd` is not found on Windows.
                let mut command = program("codex");
                command.arg("app-server");
                self.send_with(session, worktree, agent, choice, resume, text, command)
            }
            ChatAgent::Claude => {
                let mut command = program("claude");
                command
                    .args(claude_session::PROTOCOL_ARGUMENTS)
                    // Delegating is Lynx's job, and there is no screen for the agent's questions yet.
                    .args(["--disallowedTools", "Task,Agent,AskUserQuestion"])
                    .args(["--append-system-prompt", opencode_environment::LYNX_CONTEXT])
                    .env_remove("CLAUDECODE");
                if let Some(model) = &choice.model {
                    command.arg(format!("--model={model}"));
                }
                if let Some(effort) = &choice.effort {
                    command.arg(format!("--effort={effort}"));
                }
                self.send_with(session, worktree, agent, choice, resume, text, command)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn send_with(
        &self,
        id: &str,
        worktree: &str,
        agent: ChatAgent,
        choice: ChatChoice,
        resume: Option<&str>,
        text: String,
        mut command: Command,
    ) -> Result<(), ChatStartError> {
        let slot = self.slot(id);
        let mut conversation = lock(&slot);
        if conversation.as_ref().is_some_and(|c| c.agent != agent) {
            retire(conversation.take());
        }
        // The agent's own id of the conversation, for when a new process has to take it up.
        let mut resume = resume.map(str::to_owned);
        // Claude takes model and effort only at start: a new pick resumes the same conversation.
        if let Some(Conversation {
            session: Session::Claude(session),
            choice: current,
            ..
        }) = conversation.as_ref()
            && *current != choice
        {
            resume = session.session_id().or(resume);
            retire(conversation.take());
        }
        if let Some(current) = conversation.as_ref() {
            current.session.configure(&choice)?;
            match current.session.prompt(text.clone()) {
                // The agent died since the last message: start another one below.
                Err(ChatError::Closed) => {
                    resume = current.session.id().or(resume);
                    retire(conversation.take());
                }
                result => return Ok(result?),
            }
        }
        let retired = Arc::new(AtomicBool::new(false));
        let (silent, sink, name) = (retired.clone(), self.sink.clone(), id.to_owned());
        let directory = PathBuf::from(worktree);
        let emit = move |event| {
            if !silent.load(Ordering::SeqCst) {
                sink(&name, event);
            }
        };
        if agent == ChatAgent::Claude
            && let Some(id) = &resume
        {
            command.args(["--resume", id]);
        }
        let session = match agent {
            ChatAgent::Opencode => {
                Session::Acp(ChatSession::start(command, directory, resume, emit)?)
            }
            ChatAgent::Claude => Session::Claude(ClaudeSession::start(command, directory, emit)?),
            ChatAgent::Codex => {
                Session::Codex(CodexSession::start(command, directory, resume, emit)?)
            }
        };
        session.configure(&choice)?;
        session.prompt(text)?;
        *conversation = Some(Conversation {
            agent,
            choice,
            session,
            retired,
        });
        Ok(())
    }

    /// The running agent's own id of the conversation, once it has one.
    pub fn agent_session(&self, id: &str) -> Option<String> {
        let slot = lock(&self.slots).get(id).cloned()?;
        lock(&slot)
            .as_ref()
            .and_then(|current| current.session.id())
    }

    pub fn answer(&self, id: &str, permission: u32, choice: String) -> Result<(), ChatError> {
        match lock(&self.slot(id)).as_ref() {
            Some(current) => current.session.answer(permission, choice),
            None => Err(ChatError::Closed),
        }
    }

    pub fn cancel(&self, id: &str) -> Result<(), ChatError> {
        match lock(&self.slot(id)).as_ref() {
            Some(current) => current.session.cancel(),
            None => Ok(()),
        }
    }

    pub fn close(&self, id: &str) {
        if let Some(slot) = lock(&self.slots).remove(id) {
            retire(lock(&slot).take());
        }
    }

    /// Ends every agent, so none outlives the app.
    pub fn shutdown(&self) {
        let slots: Vec<Slot> = lock(&self.slots).drain().map(|(_, slot)| slot).collect();
        for slot in slots {
            retire(lock(&slot).take());
        }
    }

    fn slot(&self, id: &str) -> Slot {
        lock(&self.slots).entry(id.to_owned()).or_default().clone()
    }

    fn context_file(&self) -> std::io::Result<PathBuf> {
        let directory: &Path = &self.home.join("chat");
        std::fs::create_dir_all(directory)?;
        let file = directory.join("lynx-context.md");
        std::fs::write(&file, opencode_environment::LYNX_CONTEXT)?;
        Ok(file)
    }
}

fn program(name: &str) -> Command {
    let mut command = Command::new(name);
    for variable in SESSION_VARIABLES {
        command.env_remove(variable);
    }
    command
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
                .send_with(
                    "session",
                    "/",
                    ChatAgent::Opencode,
                    ChatChoice::default(),
                    None,
                    "go".to_owned(),
                    short_lived_agent(),
                )
                .unwrap();
            closed();
        }
    }

    /// Needs both CLIs signed in: `cargo test -p lynx-ide --lib real_picks -- --ignored --nocapture`.
    #[test]
    #[ignore = "uses the user's plans"]
    fn real_picks_of_model_and_effort_keep_the_conversation() {
        let folder = tempfile::tempdir().unwrap();
        let worktree = folder.path().to_str().unwrap();
        let (sent, events) = mpsc::channel();
        let sessions = ChatSessions::new(folder.path().to_owned(), move |_, event| {
            let _ = sent.send(event);
        });
        let answer = || {
            let mut said = String::new();
            loop {
                match events.recv_timeout(Duration::from_secs(120)).unwrap() {
                    ChatEvent::Message { text } => said.push_str(&text),
                    ChatEvent::TurnEnded { .. } => return said,
                    ChatEvent::Failed { message } => panic!("{message}"),
                    _ => {}
                }
            }
        };
        let pick = |model: &str| ChatChoice {
            model: Some(model.to_owned()),
            effort: Some("low".to_owned()),
        };
        for (agent, first, second) in [
            (ChatAgent::Claude, "haiku", "sonnet"),
            (
                ChatAgent::Opencode,
                "opencode-go/claude-haiku-5-5",
                "opencode-go/deepseek-v4.1-flash",
            ),
        ] {
            let ask = |choice, resume: Option<&str>, text: &str| {
                sessions
                    .send("s", worktree, agent, choice, resume, text.to_owned())
                    .unwrap();
                answer()
            };
            ask(
                pick(first),
                None,
                "The code word is PINEAPPLE. Reply only: ok",
            );
            let said = ask(pick(second), None, "What is the code word? No tools.");
            println!("{agent:?}: {said}");
            assert!(said.contains("PINEAPPLE"));
            // As after closing the app: no process left, only the saved id.
            let id = sessions.agent_session("s").unwrap();
            sessions.shutdown();
            let said = ask(
                pick(second),
                Some(&id),
                "Say the code word again. No tools.",
            );
            println!("{agent:?} resumed: {said}");
            assert!(said.contains("PINEAPPLE"));
        }
        sessions.shutdown();
    }
}

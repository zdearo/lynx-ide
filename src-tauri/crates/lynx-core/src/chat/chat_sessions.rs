//! The live conversations, several per worktree. An agent starts on the first message.
//! The desktop and a host run this same code.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, TryLockError};

use crate::chat::{
    ChatError, ChatEvent, ChatMode, ChatSession, ClaudeSession, CodexSession, Prompt,
    claude_session, opencode_environment,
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
    pub mode: Option<ChatMode>,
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
                session.configure("effort", choice.effort.as_deref())?;
                // Its planning agent, where it has one; the permissions are set when it starts.
                let agent = choice.mode.map(|mode| match mode {
                    ChatMode::Plan => "plan",
                    ChatMode::Ask | ChatMode::All => "build",
                });
                session.configure("mode", agent)
            }
            Self::Claude(_) => Ok(()),
            Self::Codex(session) => {
                session.configure(
                    choice.model.as_deref(),
                    choice.effort.as_deref(),
                    choice.mode,
                );
                Ok(())
            }
        }
    }

    fn prompt(&self, prompt: Prompt) -> Result<(), ChatError> {
        match self {
            Self::Acp(session) => session.prompt(prompt),
            Self::Claude(session) => session.prompt(prompt),
            Self::Codex(session) => session.prompt(prompt),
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

    fn reply(&self, question: u32, answers: Vec<Vec<String>>) -> Result<(), ChatError> {
        match self {
            // ACP has no questions, so there is none to answer.
            Self::Acp(_) => Err(ChatError::UnknownPermission),
            Self::Claude(session) => session.reply(question, answers),
            Self::Codex(session) => session.reply(question, answers),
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

/// What makes a chat a session of Lynx, where the app around it can give it tools.
pub trait SessionTools: Send + Sync {
    /// The variables the agent's process needs.
    fn open(&self, session: &str, worktree: &str) -> Vec<(String, String)>;
    /// What the agent is told about Lynx.
    fn context(&self) -> String;
    /// The conversation was deleted.
    fn forget(&self, session: &str);
    /// Its process ended and the conversation stays.
    fn release(&self, session: &str);
    /// Whether delegating goes through Lynx's workers, so the agent's own subagents are off.
    fn delegates(&self) -> bool {
        true
    }
}

type Sink = Arc<dyn Fn(&str, ChatEvent) + Send + Sync>;

struct Conversation {
    agent: ChatAgent,
    worktree: String,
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
    /// Absent in tests: the agent then runs without the Lynx tools.
    tools: OnceLock<Arc<dyn SessionTools>>,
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
            tools: OnceLock::new(),
        }
    }

    pub fn connect(&self, tools: Arc<dyn SessionTools>) {
        let _ = self.tools.set(tools);
    }

    /// The worktree and agent of a running conversation.
    pub fn origin(&self, id: &str) -> Option<(String, ChatAgent)> {
        let slot = lock(&self.slots).get(id).cloned()?;
        lock(&slot)
            .as_ref()
            .map(|current| (current.worktree.clone(), current.agent))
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
        prompt: impl Into<Prompt>,
    ) -> Result<(), ChatStartError> {
        let prompt = prompt.into();
        match agent {
            ChatAgent::Opencode => {
                let context = self.context_file(&self.context())?;
                let existing = std::env::var(opencode_environment::VARIABLE).ok();
                let config = opencode_environment::config_content(
                    existing.as_deref(),
                    &context,
                    choice.mode,
                )?;
                // shortcut: an npm-installed `opencode.cmd` is not found on Windows.
                let mut command = program("opencode");
                command
                    .arg("acp")
                    .env(opencode_environment::VARIABLE, &config);
                self.send_with(session, worktree, agent, choice, resume, prompt, command)
            }
            ChatAgent::Codex => {
                // shortcut: an npm-installed `codex.cmd` is not found on Windows.
                let mut command = program("codex");
                command.arg("app-server");
                self.send_with(session, worktree, agent, choice, resume, prompt, command)
            }
            ChatAgent::Claude => {
                let mut command = program("claude");
                command
                    .args(claude_session::PROTOCOL_ARGUMENTS)
                    .args(["--append-system-prompt", &self.context()])
                    .env_remove("CLAUDECODE");
                // Delegating is Lynx's job.
                if self.tools.get().is_none_or(|tools| tools.delegates()) {
                    command.args(["--disallowedTools", "Task,Agent"]);
                }
                if let Some(model) = &choice.model {
                    command.arg(format!("--model={model}"));
                }
                if let Some(effort) = &choice.effort {
                    command.arg(format!("--effort={effort}"));
                }
                if let Some(mode) = choice.mode {
                    let mode = match mode {
                        ChatMode::Plan => "plan",
                        ChatMode::Ask => "default",
                        ChatMode::All => "bypassPermissions",
                    };
                    command.arg(format!("--permission-mode={mode}"));
                }
                self.send_with(session, worktree, agent, choice, resume, prompt, command)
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
        prompt: Prompt,
        mut command: Command,
    ) -> Result<(), ChatStartError> {
        let slot = self.slot(id);
        let mut conversation = lock(&slot);
        if conversation.as_ref().is_some_and(|c| c.agent != agent) {
            retire(conversation.take());
        }
        // The agent's own id of the conversation, for when a new process has to take it up.
        let mut resume = resume.map(str::to_owned);
        // Claude takes its picks only at start, and OpenCode its permissions: a new pick resumes the
        // same conversation in another process.
        if let Some(current) = conversation.as_ref()
            && match current.agent {
                ChatAgent::Claude => current.choice != choice,
                ChatAgent::Opencode => current.choice.mode != choice.mode,
                ChatAgent::Codex => false,
            }
        {
            resume = current.session.id().or(resume);
            retire(conversation.take());
        }
        if let Some(current) = conversation.as_mut() {
            current.session.configure(&choice)?;
            current.choice = choice.clone();
            match current.session.prompt(prompt.clone()) {
                // The agent died since the last message: start another one below.
                Err(ChatError::Closed) => {
                    resume = current.session.id().or(resume);
                    retire(conversation.take());
                }
                result => return Ok(result?),
            }
        }
        if let Some(tools) = self.tools.get() {
            command.envs(tools.open(id, worktree));
        }
        // A new process has nothing of the old one's running.
        (self.sink)(id, ChatEvent::Background { tasks: Vec::new() });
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
            ChatAgent::Codex => Session::Codex(CodexSession::start(
                command,
                directory,
                resume,
                self.context(),
                emit,
            )?),
        };
        session.configure(&choice)?;
        session.prompt(prompt)?;
        *conversation = Some(Conversation {
            agent,
            worktree: worktree.to_owned(),
            choice,
            session,
            retired,
        });
        Ok(())
    }

    /// The running agent's own id of the conversation, once it has one.
    pub fn agent_session(&self, id: &str) -> Option<String> {
        let slot = lock(&self.slots).get(id).cloned()?;
        // Events ask from inside `send`, which holds this lock: never wait, a later event asks again.
        let conversation = match slot.try_lock() {
            Ok(conversation) => conversation,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return None,
        };
        conversation
            .as_ref()
            .and_then(|current| current.session.id())
    }

    pub fn answer(&self, id: &str, permission: u32, choice: String) -> Result<(), ChatError> {
        match lock(&self.slot(id)).as_ref() {
            Some(current) => current.session.answer(permission, choice),
            None => Err(ChatError::Closed),
        }
    }

    pub fn reply(
        &self,
        id: &str,
        question: u32,
        answers: Vec<Vec<String>>,
    ) -> Result<(), ChatError> {
        match lock(&self.slot(id)).as_ref() {
            Some(current) => current.session.reply(question, answers),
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
        if let Some(tools) = self.tools.get() {
            tools.forget(id);
        }
    }

    /// Ends the process and keeps everything else.
    pub fn end(&self, id: &str) {
        let slot = lock(&self.slots).remove(id);
        if let Some(slot) = slot {
            retire(lock(&slot).take());
        }
        if let Some(tools) = self.tools.get() {
            tools.release(id);
        }
    }

    /// Another message to a running agent.
    pub fn follow_up(&self, id: &str, text: &str) -> Result<(), ChatError> {
        match lock(&self.slot(id)).as_ref() {
            Some(current) => current.session.prompt(text.to_owned().into()),
            None => Err(ChatError::Closed),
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

    fn context(&self) -> String {
        self.tools.get().map_or_else(
            || opencode_environment::LYNX_CONTEXT.to_owned(),
            |tools| tools.context(),
        )
    }

    fn context_file(&self, context: &str) -> std::io::Result<PathBuf> {
        let directory: &Path = &self.home.join("chat");
        std::fs::create_dir_all(directory)?;
        let file = directory.join("lynx-context.md");
        std::fs::write(&file, context)?;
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

    /// The sink of a worker asks for the agent's id, also on what a send itself emits.
    #[test]
    fn asking_for_the_agent_session_from_inside_a_send_does_not_deadlock() {
        let (done, finished) = mpsc::channel();
        std::thread::spawn(move || {
            let slot = Arc::new(OnceLock::<std::sync::Weak<ChatSessions>>::new());
            let seen = slot.clone();
            let sessions = Arc::new(ChatSessions::new(std::env::temp_dir(), move |id, _| {
                if let Some(sessions) = seen.get().and_then(std::sync::Weak::upgrade) {
                    sessions.agent_session(id);
                }
            }));
            let _ = slot.set(Arc::downgrade(&sessions));
            let choice = ChatChoice {
                model: None,
                effort: None,
                mode: None,
            };
            let sent = sessions.send_with(
                "worker-a",
                ".",
                ChatAgent::Claude,
                choice,
                None,
                String::new().into(),
                Command::new("lynx-no-such-agent"),
            );
            let _ = done.send(sent.is_err());
        });
        assert_eq!(finished.recv_timeout(Duration::from_secs(10)), Ok(true));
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
                    "go".to_owned().into(),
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
            mode: Some(ChatMode::All),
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

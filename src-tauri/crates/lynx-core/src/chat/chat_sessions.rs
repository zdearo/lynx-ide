//! The live conversations, several per worktree. An agent starts on the first message.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, TryLockError};
use std::time::{Duration, Instant};

use crate::chat::{
    ChatError, ChatEvent, ChatMode, ChatSession, ClaudeSession, CodexSession, Prompt,
    claude_session, opencode_environment,
};
use serde::{Deserialize, Serialize};
use specta::Type;

use super::restricted as triggered_chat;

/// What the host of the sessions gives the agents besides the protocol: tools, pages, a place in a team.
pub trait SessionTools: Send + Sync {
    /// The variables the agent's process needs.
    fn open(&self, session: &str, worktree: &str) -> Vec<(String, String)>;
    /// What the agent is told about where it runs.
    fn context(&self) -> String;
    /// The process of a session ended; it owns nothing more.
    fn release(&self, session: &str);
    /// The conversation was deleted.
    fn forget(&self, session: &str);
}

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

type Sink = Arc<dyn Fn(&str, ChatEvent) + Send + Sync>;

/// What a process is started with. Whatever changes it needs a new process.
pub struct LaunchProfile {
    pub agent: ChatAgent,
    /// The folder it runs in.
    pub worktree: String,
    pub command: Command,
    /// What the agent is told about where it runs. A conversation does not take a new one: it starts over.
    pub context: String,
    /// What Codex gets as its instructions when they are more than `context`.
    pub instructions: Option<String>,
    /// Model and mode of its own, whatever the conversation asks for.
    pub choice: Option<ChatChoice>,
    /// Whether the chat gives it the Lynx tools; a bot brings its own.
    pub lynx_tools: bool,
    /// What the agent remembers, part of its prompt when the conversation starts. Changes are told to it
    /// in a message instead of starting over.
    pub memory: String,
    /// What the agent recalls about a message, to go in front of it.
    pub recall: Option<Recall>,
    /// Called only when a process is started; what it returns is kept as long as the process.
    pub open: Option<Opener>,
}

pub type Recall = Box<dyn Fn(&str) -> Option<String> + Send>;

pub type Opener = Box<dyn FnOnce() -> Box<dyn std::any::Any + Send> + Send>;

/// Builds the profile of the conversations that are not an agent in a worktree; none for those.
type Profiles = Box<dyn Fn(&str) -> Option<Result<LaunchProfile, String>> + Send + Sync>;

impl LaunchProfile {
    fn fingerprint(&self) -> String {
        format!(
            "{:?} {} {:?} {:?} {:?}",
            self.agent,
            self.worktree,
            self.command.get_program(),
            self.command.get_args().collect::<Vec<_>>(),
            self.command.get_envs().collect::<Vec<_>>(),
        )
    }
}

/// Whether a process is doing anything, so an idle one can be ended.
struct Activity {
    turn: bool,
    background: bool,
    since: Instant,
}

impl Activity {
    fn note(&mut self, event: &ChatEvent) {
        match event {
            ChatEvent::TurnStarted => self.turn = true,
            ChatEvent::TurnEnded { .. } | ChatEvent::Failed { .. } | ChatEvent::Closed => {
                self.turn = false;
            }
            ChatEvent::Background { tasks } => self.background = !tasks.is_empty(),
            _ => {}
        }
        self.since = Instant::now();
    }

    fn idle_for(&self, after: Duration) -> bool {
        !self.turn && !self.background && self.since.elapsed() >= after
    }
}

struct Conversation {
    context: String,
    _held: Option<Box<dyn std::any::Any + Send>>,
    fingerprint: String,
    activity: Arc<Mutex<Activity>>,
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
    profiles: OnceLock<Profiles>,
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
            profiles: OnceLock::new(),
        }
    }

    pub fn connect(&self, tools: Arc<dyn SessionTools>) {
        let _ = self.tools.set(tools);
    }

    pub fn register_profiles(
        &self,
        profiles: impl Fn(&str) -> Option<Result<LaunchProfile, String>> + Send + Sync + 'static,
    ) {
        let _ = self.profiles.set(Box::new(profiles));
    }

    /// The profile of a conversation that brings its own, such as a bot's.
    pub fn profile_of(&self, session: &str) -> Option<Result<LaunchProfile, String>> {
        self.profiles.get()?(session)
    }

    /// The worktree and agent of a running conversation.
    pub fn origin(&self, id: &str) -> Option<(String, ChatAgent)> {
        let slot = lock(&self.slots).get(id).cloned()?;
        lock(&slot)
            .as_ref()
            .map(|current| (current.worktree.clone(), current.agent))
    }

    /// Adds `instructions` to the system context of `session`, from its next process on.
    /// Kept on disk: a worker written to after this process started again still has them.
    pub fn brief(&self, session: &str, instructions: &str) {
        let file = self.brief_file(session);
        let written = std::fs::create_dir_all(self.home.join("chat"))
            .and_then(|()| std::fs::write(file, instructions));
        if let Err(error) = written {
            log::error!("could not keep what a conversation is told: {error}");
        }
    }

    fn brief_file(&self, session: &str) -> PathBuf {
        self.home.join("chat").join(format!("brief-{session}.md"))
    }

    fn context_of(&self, session: &str) -> String {
        match std::fs::read_to_string(self.brief_file(session)) {
            Ok(brief) => format!("{}\n\n{brief}", self.context()),
            Err(_) => self.context(),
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
        prompt: impl Into<Prompt>,
    ) -> Result<(), ChatStartError> {
        let prompt = prompt.into();
        // Held to its rules here, the one place every message to an agent passes.
        let restricted = session.starts_with(triggered_chat::PREFIX);
        if restricted && agent != ChatAgent::Claude {
            return Err(ChatError::Start(
                "This conversation started from an outside event and only runs on Claude Code."
                    .to_owned(),
            )
            .into());
        }
        let choice = if restricted {
            triggered_chat::restrict(choice)
        } else {
            choice
        };
        let command = match agent {
            ChatAgent::Opencode => {
                let context = self.context_file(session, &self.context_of(session))?;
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
                command
            }
            ChatAgent::Codex => {
                // shortcut: an npm-installed `codex.cmd` is not found on Windows.
                let mut command = program("codex");
                command.arg("app-server");
                command
            }
            ChatAgent::Claude => {
                let mut command = program("claude");
                command
                    .args(claude_session::PROTOCOL_ARGUMENTS)
                    // Delegating is Lynx's job.
                    .args(["--disallowedTools", "Task,Agent"])
                    .args(["--append-system-prompt", &self.context_of(session)])
                    .env_remove("CLAUDECODE");
                if let Some(model) = &choice.model {
                    command.arg(format!("--model={model}"));
                }
                if let Some(effort) = &choice.effort {
                    command.arg(format!("--effort={effort}"));
                }
                if restricted {
                    let plan = choice.mode == Some(ChatMode::Plan);
                    triggered_chat::arguments(&mut command, plan);
                } else if let Some(mode) = choice.mode {
                    let mode = match mode {
                        ChatMode::Plan => "plan",
                        ChatMode::Ask => "default",
                        ChatMode::All => "bypassPermissions",
                    };
                    command.arg(format!("--permission-mode={mode}"));
                }
                command
            }
        };
        let profile = LaunchProfile {
            agent,
            worktree: worktree.to_owned(),
            command,
            context: self.context_of(session),
            instructions: None,
            choice: None,
            // Lynx's tools can start a worker with every permission.
            lynx_tools: !restricted,
            memory: String::new(),
            recall: None,
            open: None,
        };
        self.send_with(session, profile, choice, resume, prompt)
    }

    pub fn send_with(
        &self,
        id: &str,
        profile: LaunchProfile,
        choice: ChatChoice,
        resume: Option<&str>,
        prompt: Prompt,
    ) -> Result<(), ChatStartError> {
        let fingerprint = profile.fingerprint();
        let LaunchProfile {
            agent,
            worktree,
            mut command,
            context,
            instructions,
            choice: own_choice,
            lynx_tools,
            memory: _,
            recall: _,
            open,
        } = profile;
        let choice = own_choice.unwrap_or(choice);
        let slot = self.slot(id);
        let mut conversation = lock(&slot);
        // The agent's own id of the conversation, for when a new process has to take it up.
        let mut resume = resume.map(str::to_owned);
        // Fixed at start: resume the same conversation in another process.
        if let Some(current) = conversation.as_ref()
            && (current.fingerprint != fingerprint || current.context != context)
        {
            // A new context is only heard by a new conversation; the caller says what was said.
            if current.context == context {
                resume = current.session.id().or(resume);
            }
            retire(conversation.take());
        }
        if let Some(current) = conversation.as_mut() {
            current.session.configure(&choice)?;
            current.choice = choice.clone();
            lock(&current.activity).turn = true;
            match current.session.prompt(prompt.clone()) {
                // The agent died since the last message: start another one below.
                Err(ChatError::Closed) => {
                    resume = current.session.id().or(resume);
                    retire(conversation.take());
                }
                result => return Ok(result?),
            }
        }
        if let Some(tools) = self.tools.get().filter(|_| lynx_tools) {
            command.envs(tools.open(id, &worktree));
        }
        // After the old process is retired, so its end does not close what the new one opens.
        let held = open.map(|open| open());
        // A new process has nothing of the old one's running.
        (self.sink)(id, ChatEvent::Background { tasks: Vec::new() });
        let retired = Arc::new(AtomicBool::new(false));
        let (silent, sink, name) = (retired.clone(), self.sink.clone(), id.to_owned());
        let directory = PathBuf::from(&worktree);
        let activity = Arc::new(Mutex::new(Activity {
            turn: true,
            background: false,
            since: Instant::now(),
        }));
        let noted = activity.clone();
        // A start that fails is told by its error: its own parting events say nothing more.
        let started = Arc::new(AtomicBool::new(false));
        let running = started.clone();
        let emit = move |event| {
            let parting = matches!(event, ChatEvent::Closed | ChatEvent::Failed { .. });
            if !silent.load(Ordering::SeqCst) && (running.load(Ordering::SeqCst) || !parting) {
                lock(&noted).note(&event);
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
                instructions.unwrap_or_else(|| context.clone()),
                emit,
            )?),
        };
        started.store(true, Ordering::SeqCst);
        session.configure(&choice)?;
        session.prompt(prompt)?;
        *conversation = Some(Conversation {
            context,
            _held: held,
            fingerprint,
            activity,
            agent,
            worktree,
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
        let _ = std::fs::remove_file(self.brief_file(id));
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
            Some(current) => {
                lock(&current.activity).turn = true;
                current.session.prompt(text.to_owned().into())
            }
            None => Err(ChatError::Closed),
        }
    }

    /// Whether an agent of a conversation beginning with `prefix` is answering or has work behind it.
    pub fn occupied(&self, prefix: &str) -> bool {
        let slots: Vec<Slot> = lock(&self.slots)
            .iter()
            .filter(|(id, _)| id.starts_with(prefix))
            .map(|(_, slot)| slot.clone())
            .collect();
        slots.into_iter().any(|slot| match slot.try_lock() {
            Ok(conversation) => conversation
                .as_ref()
                .is_some_and(|current| !lock(&current.activity).idle_for(Duration::ZERO)),
            // Busy sending is not idle.
            Err(_) => true,
        })
    }

    /// Ends the processes that did nothing for `after`: the next message resumes the conversation.
    pub fn end_idle(&self, after: Duration) {
        let slots: Vec<(String, Slot)> = lock(&self.slots)
            .iter()
            .map(|(id, slot)| (id.clone(), slot.clone()))
            .collect();
        for (id, slot) in slots {
            // Busy sending is not idle.
            let Ok(mut conversation) = slot.try_lock() else {
                continue;
            };
            // Without the agent's own id there is no way back to this conversation.
            if conversation.as_ref().is_some_and(|current| {
                lock(&current.activity).idle_for(after) && current.session.id().is_some()
            }) {
                retire(conversation.take());
                if let Some(tools) = self.tools.get() {
                    tools.release(&id);
                }
            }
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

    fn context_file(&self, session: &str, context: &str) -> std::io::Result<PathBuf> {
        let directory: &Path = &self.home.join("chat");
        std::fs::create_dir_all(directory)?;
        // A briefed conversation has a file of its own; the others share one.
        let file = match self.brief_file(session).is_file() {
            true => directory.join(format!("context-{session}.md")),
            false => directory.join("lynx-context.md"),
        };
        std::fs::write(&file, context)?;
        Ok(file)
    }
}

pub(crate) fn program(name: &str) -> Command {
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
    #[test]
    fn what_a_worker_was_told_outlives_the_process_that_was_told() {
        let home = tempfile::tempdir().expect("home");
        let sessions = || super::ChatSessions::new(home.path().to_owned(), |_, _| {});
        sessions().brief("worker-1", "Do only your task.");
        let later = sessions();
        assert!(later.context_of("worker-1").ends_with("Do only your task."));
        assert_eq!(later.context_of("worker-2"), later.context());
        later.close("worker-1");
        assert_eq!(later.context_of("worker-1"), later.context());
    }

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

    fn profile(agent: ChatAgent, worktree: &str, command: Command) -> LaunchProfile {
        LaunchProfile {
            agent,
            worktree: worktree.to_owned(),
            command,
            context: String::new(),
            instructions: None,
            choice: None,
            lynx_tools: false,
            memory: String::new(),
            recall: None,
            open: None,
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_profile_built_for_a_running_process_opens_nothing() {
        let opened = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (ended, turns) = mpsc::channel();
        let sessions = ChatSessions::new(std::env::temp_dir(), move |_, event| {
            if matches!(event, ChatEvent::TurnEnded { .. }) {
                let _ = ended.send(());
            }
        });
        for _ in 0..2 {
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
                answer '{"stopReason":"end_turn"}'
                answer '{"stopReason":"end_turn"}'
                cat >/dev/null
                "#,
            ]);
            let mut profile = profile(ChatAgent::Opencode, ".", command);
            let counted = opened.clone();
            profile.open = Some(Box::new(move || {
                counted.fetch_add(1, Ordering::SeqCst);
                Box::new(())
            }));
            sessions
                .send_with(
                    "c",
                    profile,
                    ChatChoice::default(),
                    None,
                    "hi".to_owned().into(),
                )
                .expect("send");
            turns
                .recv_timeout(Duration::from_secs(10))
                .expect("turn ended");
        }
        assert_eq!(opened.load(Ordering::SeqCst), 1);
        sessions.shutdown();
    }

    #[test]
    fn only_a_quiet_process_is_idle() {
        let long = Duration::from_secs(60);
        let mut activity = Activity {
            turn: true,
            background: false,
            since: Instant::now(),
        };
        assert!(!activity.idle_for(Duration::ZERO));
        activity.note(&ChatEvent::Background {
            tasks: vec!["bun dev".to_owned()],
        });
        activity.note(&ChatEvent::TurnEnded {
            stop_reason: "end_turn".to_owned(),
        });
        assert!(!activity.idle_for(Duration::ZERO));
        activity.note(&ChatEvent::Background { tasks: Vec::new() });
        assert!(activity.idle_for(Duration::ZERO));
        assert!(!activity.idle_for(long));
    }

    #[test]
    fn what_the_command_takes_changes_the_fingerprint() {
        let of = |argument: &str| {
            let mut command = Command::new("claude");
            command.arg(argument);
            profile(ChatAgent::Claude, "/w", command).fingerprint()
        };
        assert_eq!(of("--model=a"), of("--model=a"));
        assert_ne!(of("--model=a"), of("--model=b"));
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
            let profile = profile(ChatAgent::Claude, ".", Command::new("lynx-no-such-agent"));
            let sent = sessions.send_with("worker-a", profile, choice, None, String::new().into());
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
                    profile(ChatAgent::Opencode, "/", short_lived_agent()),
                    ChatChoice::default(),
                    None,
                    "go".to_owned().into(),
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
            sessions.end_idle(Duration::ZERO);
            assert_eq!(sessions.agent_session("s"), None);
            let said = ask(
                pick(second),
                Some(&id),
                "Say the code word again. No tools.",
            );
            println!("{agent:?} resumed: {said}");
            assert!(said.contains("PINEAPPLE"));
            // What the app answers with a recap: the agent no longer knows the conversation.
            sessions.end("s");
            let lost = sessions.send(
                "s",
                worktree,
                agent,
                pick(second),
                Some("00000000-0000-0000-0000-000000000000"),
                "hi".to_owned(),
            );
            assert!(
                matches!(lost, Err(ChatStartError::Chat(ChatError::Start(_)))),
                "{lost:?}"
            );
            sessions.end("s");
        }
        sessions.shutdown();
    }
}

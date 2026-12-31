//! The Lynx tools of a conversation that runs on this host: its agent coordinates workers, and each
//! worker is a conversation of its own in the same process, over the same protocols.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::thread;

use lynx_browser_protocol::remote::HostTool;
use lynx_core::agents::activity::AgentStatus;
use lynx_core::agents::agent_prompt_file;
use lynx_core::agents::harness::{HarnessId, harness_name};
use lynx_core::agents::hook_hub::{HookHub, ToolHandler};
use lynx_core::chat::ChatEvent;
use lynx_core::chat::chat_sessions::{ChatAgent, ChatChoice, ChatSessions, SessionTools};
use lynx_core::orchestration::reports::ReportSource;
use lynx_core::orchestration::service::{ChatWorker, Orchestration, WorkerHost};
use lynx_core::orchestration::tools;
use lynx_core::orchestration::{AgentEffort, OrchestrationConfig};
use lynx_core::storage::Database;
use lynx_core::team::team_model::Outcome;
use lynx_core::team::team_service::TeamService;
use serde_json::{Value, json};

use crate::browser_tools;
use crate::protocol::WorkerStarted;

/// The same mark the desktop gives a worker's conversation.
const PREFIX: &str = "worker-";
const BROWSER: &str = "browser_";
/// The longest final answer kept as the report, in characters.
const MAX_REPORT: usize = 4_000;

/// What the workers have to tell the desktop.
pub enum Note {
    Started(Box<WorkerStarted>),
    Event {
        worker: String,
        event: ChatEvent,
        agent_session: Option<String>,
    },
    /// What the workers reported, for the coordinator's next message.
    Report(String),
}

pub type Publish = Box<dyn Fn(Note) + Send + Sync>;

struct Run {
    status: AgentStatus,
    /// The text since the last tool call: at the end of the turn, the answer.
    said: String,
}

pub struct Workers {
    coordinator: String,
    dir: PathBuf,
    publish: Publish,
    sessions: Arc<OnceLock<Weak<ChatSessions>>>,
    team: Arc<TeamService>,
    orchestration: OnceLock<Arc<Orchestration>>,
    hub: HookHub,
    enabled: Mutex<bool>,
    /// The permissions the coordinator's last message ran with; its workers get the same.
    mode: Mutex<Option<lynx_core::chat::ChatMode>>,
    runs: Mutex<HashMap<String, Run>>,
    /// Each member's earlier conversation, to restore it.
    // shortcut: kept in memory, so a worker cannot be restored after this process restarts.
    earlier: Mutex<HashMap<String, (String, Option<String>)>>,
}

impl Workers {
    pub fn start(
        coordinator: &str,
        dir: PathBuf,
        database: &std::path::Path,
        sessions: Arc<OnceLock<Weak<ChatSessions>>>,
        publish: Publish,
    ) -> Result<Arc<Self>, String> {
        let database = Database::open(database).map_err(|error| error.to_string())?;
        let team = Arc::new(TeamService::new(Arc::new(database), Box::new(|_| false)));
        let workers = Arc::new(Self {
            coordinator: coordinator.to_owned(),
            hub: HookHub::start(&dir),
            dir,
            publish,
            sessions,
            team: Arc::clone(&team),
            orchestration: OnceLock::new(),
            enabled: Mutex::new(false),
            mode: Mutex::default(),
            runs: Mutex::default(),
            earlier: Mutex::default(),
        });
        let orchestration = Arc::new(Orchestration::new(
            team,
            Arc::new(Host(Arc::downgrade(&workers))),
        ));
        let _ = workers.orchestration.set(orchestration);
        workers
            .hub
            .set_tool_handler(Arc::new(Tools(Arc::downgrade(&workers))));
        Ok(workers)
    }

    /// The user's settings, as they are when a message is sent.
    pub fn configure(&self, enabled: bool, mode: Option<lynx_core::chat::ChatMode>) {
        *lock(&self.enabled) = enabled;
        *lock(&self.mode) = mode;
    }

    pub fn any_running(&self) -> bool {
        !lock(&self.runs).is_empty()
    }

    pub fn is_worker(&self, session: &str) -> bool {
        lock(&self.runs).contains_key(session)
    }

    /// The person answered what a worker asked.
    pub fn resumed(&self, session: &str) {
        if let Some(run) = lock(&self.runs).get_mut(session) {
            run.status = AgentStatus::Working;
        }
    }

    /// Ends a worker's process.
    pub fn stop(&self, session: &str) {
        let cut = lock(&self.runs).remove(session).is_some();
        if let Some(sessions) = self.sessions.get().and_then(Weak::upgrade) {
            sessions.end(session);
        }
        if cut {
            self.said(session, ChatEvent::Closed);
        }
    }

    fn said(&self, worker: &str, event: ChatEvent) {
        let agent_session = self
            .sessions
            .get()
            .and_then(Weak::upgrade)
            .and_then(|sessions| sessions.agent_session(worker));
        (self.publish)(Note::Event {
            worker: worker.to_owned(),
            event,
            agent_session,
        });
    }

    /// Every event of a worker. A turn that ends reports its last words, and the worker is gone.
    pub fn observe(self: &Arc<Self>, session: &str, event: ChatEvent) {
        self.said(session, event.clone());
        if let Some(id) = self
            .sessions
            .get()
            .and_then(Weak::upgrade)
            .and_then(|sessions| sessions.agent_session(session))
            && let Some(kept) = lock(&self.earlier)
                .values_mut()
                .find(|(worker, _)| worker == session)
        {
            kept.1 = Some(id);
        }
        let said = {
            let mut runs = lock(&self.runs);
            let Some(run) = runs.get_mut(session) else {
                return;
            };
            match &event {
                ChatEvent::Message { text } => run.said.push_str(text),
                ChatEvent::Tool(_) => run.said.clear(),
                ChatEvent::Permission { .. } | ChatEvent::Question { .. } => {
                    run.status = AgentStatus::NeedsYou;
                }
                _ => {}
            }
            let ended = matches!(
                event,
                ChatEvent::TurnEnded { .. } | ChatEvent::Failed { .. } | ChatEvent::Closed
            );
            if !ended {
                return;
            }
            run.said.clone()
        };
        let (workers, session) = (Arc::clone(self), session.to_owned());
        // Off the protocol's own thread, which ending the session waits for.
        thread::spawn(move || workers.finish(&session, &event, &said));
    }

    fn finish(&self, session: &str, event: &ChatEvent, said: &str) {
        let Some(orchestration) = self.orchestration.get() else {
            return;
        };
        let report = match event {
            ChatEvent::TurnEnded { stop_reason } if stop_reason != "cancelled" => {
                Some(verdict(said))
            }
            ChatEvent::Failed { message } => Some((Outcome::Failed, message.clone())),
            _ => None,
        };
        if let Some((outcome, summary)) = report
            && let Err(error) = orchestration.report(session, outcome, &summary)
        {
            eprintln!("a worker's turn was not reported: {error}");
        }
        self.stop(session);
        if let Err(error) = orchestration.worker_status_changed(session) {
            eprintln!("could not note that a worker ended: {error}");
        }
    }

    /// Gives the conversation its place in the worktree's team, once.
    fn join(&self, session: &str) {
        let Some(sessions) = self.sessions.get().and_then(Weak::upgrade) else {
            return;
        };
        let Some((worktree, agent)) = sessions.origin(session) else {
            return;
        };
        let held = self.team.members().is_ok_and(|members| {
            members
                .iter()
                .any(|member| member.session_id.as_deref() == Some(session))
        });
        if held {
            return;
        }
        let harness = match agent {
            ChatAgent::Claude => HarnessId::Claude,
            ChatAgent::Codex => HarnessId::Codex,
            ChatAgent::Opencode => HarnessId::Opencode,
        };
        if let Err(error) = self
            .team
            .adopt_session(session, &worktree, Some(harness))
            .and_then(|member| self.team.set_orchestrator(&member.id, true))
        {
            eprintln!("a chat could not join the team: {error}");
        }
    }

    fn start_worker(self: &Arc<Self>, worker: ChatWorker<'_>) -> Result<String, String> {
        let agent = match worker.harness {
            HarnessId::Claude => ChatAgent::Claude,
            HarnessId::Codex => ChatAgent::Codex,
            HarnessId::Opencode => ChatAgent::Opencode,
            _ => return Err("This agent has no chat protocol.".to_owned()),
        };
        let earlier = if worker.setup.restore {
            let found = lock(&self.earlier).get(worker.member_id).cloned();
            Some(found.ok_or("This member has no earlier worker to restore.")?)
        } else {
            None
        };
        let session = earlier.as_ref().map_or_else(
            || format!("{PREFIX}{}", uuid::Uuid::new_v4()),
            |(id, _)| id.clone(),
        );
        let resume = earlier.and_then(|(_, agent_session)| agent_session);
        let effort = worker.setup.effort.and_then(effort_name);
        (self.publish)(Note::Started(Box::new(WorkerStarted {
            session: session.clone(),
            member: worker.member_id.to_owned(),
            role: worker.role.to_owned(),
            agent: harness_name(worker.harness).to_owned(),
            model: worker.setup.model.clone(),
            effort: effort.clone(),
            text: worker.text.to_owned(),
        })));
        lock(&self.runs).insert(
            session.clone(),
            Run {
                status: AgentStatus::Working,
                said: String::new(),
            },
        );
        lock(&self.earlier).insert(
            worker.member_id.to_owned(),
            (session.clone(), resume.clone()),
        );
        let sessions = self
            .sessions
            .get()
            .and_then(Weak::upgrade)
            .ok_or("The chat is closing.")?;
        let choice = ChatChoice {
            model: worker.setup.model.clone(),
            effort,
            mode: *lock(&self.mode),
        };
        if let Err(error) = sessions.send(
            &session,
            worker.worktree,
            agent,
            choice,
            resume.as_deref(),
            worker.text.to_owned(),
        ) {
            let message = error.to_string();
            lock(&self.runs).remove(&session);
            sessions.end(&session);
            self.said(
                &session,
                ChatEvent::Failed {
                    message: message.clone(),
                },
            );
            return Err(message);
        }
        Ok(session)
    }

    fn hand_over_reports(&self, coordinator: &str) {
        let Some(orchestration) = self.orchestration.get() else {
            return;
        };
        let Some(reports) = orchestration.take(coordinator) else {
            return;
        };
        (self.publish)(Note::Report(reports.text.clone()));
        orchestration.sent(&reports);
    }
}

/// The `lynx_*` calls of this process's agents.
struct Tools(Weak<Workers>);

impl ToolHandler for Tools {
    fn call(&self, session_id: &str, _agent: &str, tool: &str, arguments: Value) -> Value {
        let refuse = |text: &str| json!({"isError":true,"content":[{"type":"text","text":text}]});
        let Some(workers) = self.0.upgrade() else {
            return refuse("The chat is closing.");
        };
        if tool.starts_with(BROWSER) {
            let origin = workers.sessions.get().and_then(Weak::upgrade);
            let Some((worktree, agent)) = origin.and_then(|sessions| sessions.origin(session_id))
            else {
                return refuse("The chat is starting.");
            };
            return browser_tools::call(HostTool {
                worktree,
                session: session_id.to_owned(),
                agent: agent.name().to_owned(),
                name: tool.to_owned(),
                arguments,
            });
        }
        if !tool.starts_with(tools::PREFIX) {
            return refuse(
                "Only the lynx_* and browser_* tools work in a chat on a remote machine.",
            );
        }
        let Some(orchestration) = workers.orchestration.get() else {
            return refuse("The chat is starting.");
        };
        if session_id == workers.coordinator {
            workers.join(session_id);
        }
        tools::call(orchestration, session_id, tool, &arguments)
    }
}

/// What the agents of this process are told and given.
pub struct HostTools(pub Arc<Workers>);

impl SessionTools for HostTools {
    fn open(&self, session: &str, _worktree: &str) -> Vec<(String, String)> {
        self.0.hub.register_sink(session, Arc::new(|_| true));
        self.0.hub.session_env(session)
    }

    fn context(&self) -> String {
        let base = "You are running inside Lynx, on the person's remote machine.\n";
        match std::env::current_exe() {
            Ok(executable) => format!(
                "{base}The Lynx browser{} tools run from your shell: `\"{}\" --cli list` lists them.\n",
                if *lock(&self.0.enabled) {
                    " and worker"
                } else {
                    ""
                },
                executable.display()
            ),
            Err(_) => base.to_owned(),
        }
    }

    fn forget(&self, session: &str) {
        self.0.hub.unregister(session);
    }

    fn release(&self, session: &str) {
        self.0.hub.unregister(session);
    }
}

/// The boundary of the shared rules on a host: workers are conversations of this process.
struct Host(Weak<Workers>);

impl Host {
    fn workers(&self) -> Result<Arc<Workers>, String> {
        self.0
            .upgrade()
            .ok_or_else(|| "The chat is closing.".into())
    }
}

impl WorkerHost for Host {
    fn settings(&self) -> OrchestrationConfig {
        OrchestrationConfig {
            enabled: self.0.upgrade().is_some_and(|w| *lock(&w.enabled)),
        }
    }

    fn new_worktree(&self, _: &str, _: &str) -> Result<String, String> {
        Err("A worker cannot have its own worktree on a remote machine yet: use current.".into())
    }

    fn prompt_file(&self, text: &str) -> Result<String, String> {
        agent_prompt_file::write_in(&self.workers()?.dir.join("prompts"), text)
            .map(|path| path.to_string_lossy().into_owned())
            .map_err(|error| error.to_string())
    }

    fn launch_line(&self, _: &str, harness: HarnessId, _: bool, _: Option<AgentEffort>) -> String {
        harness_name(harness).to_owned()
    }

    fn start(&self, _: &str, _: &str, _: &str) -> Result<String, String> {
        Err("Only Claude Code, Codex and OpenCode can work on a remote machine yet.".into())
    }

    fn runs_chat_worker(&self, caller: &str, _: &str, harness: HarnessId) -> bool {
        self.0.upgrade().is_some_and(|w| w.coordinator == caller)
            && matches!(
                harness,
                HarnessId::Claude | HarnessId::Codex | HarnessId::Opencode
            )
    }

    fn start_chat_worker(&self, worker: ChatWorker<'_>) -> Result<String, String> {
        self.workers()?.start_worker(worker)
    }

    fn running(&self, session: &str) -> bool {
        self.0.upgrade().is_some_and(|w| w.is_worker(session))
    }

    fn status(&self, session: &str) -> Option<AgentStatus> {
        let workers = self.0.upgrade()?;
        lock(&workers.runs).get(session).map(|run| run.status)
    }

    fn output(&self, session: &str) -> Result<String, String> {
        let workers = self.workers()?;
        Ok(lock(&workers.runs)
            .get(session)
            .map(|run| run.said.clone())
            .unwrap_or_default())
    }

    fn stop(&self, session: &str) {
        if let Some(workers) = self.0.upgrade() {
            workers.stop(session);
        }
    }

    fn send(&self, session: &str, text: &str) -> Result<(), String> {
        let workers = self.workers()?;
        let sessions = workers
            .sessions
            .get()
            .and_then(Weak::upgrade)
            .ok_or("The chat is closing.")?;
        sessions
            .follow_up(session, text)
            .map_err(|error| error.to_string())?;
        workers.resumed(session);
        Ok(())
    }

    fn send_pasted(&self, session: &str, text: &str) -> Result<(), String> {
        self.send(session, text)
    }

    fn ready_for_input(&self, session: &str) -> bool {
        self.status(session) == Some(AgentStatus::Done)
    }

    fn notify(&self, session: &str) {
        let Some(workers) = self.0.upgrade() else {
            return;
        };
        let session = session.to_owned();
        // Off the caller's thread, which may hold the team's turn.
        thread::spawn(move || workers.hand_over_reports(&session));
    }
}

fn effort_name(effort: AgentEffort) -> Option<String> {
    serde_json::to_value(effort)
        .ok()?
        .as_str()
        .map(str::to_owned)
}

/// The report its final answer makes.
fn verdict(said: &str) -> (Outcome, String) {
    let said = said.trim();
    let summary: String = said.chars().take(MAX_REPORT).collect();
    if summary.is_empty() {
        return (
            Outcome::Done,
            "Finished without a written answer.".to_owned(),
        );
    }
    let outcome = if said.starts_with("FAILED") {
        Outcome::Failed
    } else {
        Outcome::Done
    };
    (outcome, summary)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

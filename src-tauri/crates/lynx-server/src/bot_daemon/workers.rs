//! What lets a bot or a project conversation of this host delegate: the tools its shell reaches, and
//! the orchestration's view of this machine, with git worktrees and workers that are chats of the daemon.

use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, Weak};

use lynx_browser_protocol::remote::HostTool;
use lynx_core::agents::activity::AgentStatus;
use lynx_core::agents::harness::{HarnessId, harness_named};
use lynx_core::agents::hook_hub::{HookHub, ToolHandler};
use lynx_core::agents::skill_file;
use lynx_core::bots::bot_profile::{self, BotTools};
use lynx_core::bots::bot_team::ensure_bot_worktree_team;
use lynx_core::bots::{bot_folder, bot_memory, bot_move, bot_topics};
use lynx_core::chat::chat_dispatch::ChatDispatch;
use lynx_core::chat::chat_history::shown_in;
use lynx_core::chat::chat_queue::Outgoing;
use lynx_core::chat::chat_sessions::{ChatAgent, ChatChoice, Opener};
use lynx_core::chat::conversation_key::{SessionKey, bot_of_session};
use lynx_core::chat::worker_runs::{self, WorkerSpec};
use lynx_core::chat::{ChatMode, PromptImage};
use lynx_core::git::{land, worktree_manager};
use lynx_core::orchestration::bot_work::{self, BotWorkItem, WorkSessionState};
use lynx_core::orchestration::reports::ReportSource;
use lynx_core::orchestration::service::{ChatWorker, Orchestration, WorkerHost};
use lynx_core::orchestration::{AgentEffort, OrchestrationConfig, ProjectTarget, tools};
use lynx_core::private_file;
use lynx_core::storage::ChatRecord;
use serde_json::{Value, json};

use super::Daemon;
use crate::bot_rpc::{HostProject, HostSetup};
use crate::{browser_tools, chat_host};

const SETUP: &str = "host-setup.json";
const LIST: &str = "bot_list_workspaces";
const BROWSER: &str = "browser_";

const INSTRUCTIONS: &str = "Chame as ferramentas bot_* e lynx_* pelo Bash, com o comando desta skill. Este bot mora num host SSH: os projetos são os registrados nessa máquina (os do computador da pessoa têm computer \"desktop\" e usam bot_request e bot_desktop_task), os workers são Claude Code, Codex ou OpenCode (para delegar, chame lynx_member_add com target.projectId, de bot_list_workspaces) e não há navegador, emulador, terminais nem pedidos de acesso. Não altere código diretamente: delegue aos workers. Quando uma ferramenta recusar, diga o motivo e o que falta para resolver.";

pub(super) fn saved_setup(dir: &Path) -> HostSetup {
    std::fs::read(dir.join(SETUP))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Kept on disk: a report can wake a bot after the daemon started again with no desktop around.
pub(super) fn keep_setup(daemon: &Daemon, setup: HostSetup) -> Result<(), String> {
    let bytes = serde_json::to_vec(&setup).map_err(|error| error.to_string())?;
    let mut kept = daemon.setup.lock().unwrap_or_else(PoisonError::into_inner);
    private_file::write(&daemon.dir.join(SETUP), &bytes).map_err(|error| error.to_string())?;
    *kept = setup;
    Ok(())
}

fn bot_definitions() -> Vec<Value> {
    let mut all: Vec<Value> = tools::bot_definitions()
        .into_iter()
        .filter(|tool| {
            !matches!(
                tool["name"].as_str(),
                Some("lynx_report" | "lynx_task_command")
            )
        })
        .collect();
    all.push(json!({
        "name": LIST,
        "description": "Lista os projetos registrados neste host. Passe projectId para listar as worktrees exatas de um deles.",
        "inputSchema": { "type": "object", "properties": { "projectId": { "type": "string" } } },
    }));
    all.extend(bot_memory::tool_definitions());
    all
}

/// The hub a bot's shell reaches with `--cli`.
#[derive(Clone)]
pub(super) struct Tools {
    hub: HookHub,
    executable: PathBuf,
}

impl Tools {
    pub(super) fn start(dir: &Path) -> Result<Self, String> {
        Ok(Self {
            hub: HookHub::start(dir),
            executable: std::env::current_exe().map_err(|error| error.to_string())?,
        })
    }
}

struct Open(HookHub, String);

impl Drop for Open {
    fn drop(&mut self) {
        self.0.unregister(&self.1);
    }
}

impl Tools {
    pub(super) fn hub(&self) -> HookHub {
        self.hub.clone()
    }
}

impl BotTools for Tools {
    fn executable(&self) -> &Path {
        &self.executable
    }

    fn session_env(&self, session: &str) -> Vec<(String, String)> {
        self.hub.session_env(session)
    }

    fn opener(&self, session: &str) -> Opener {
        let (hub, session) = (self.hub.clone(), session.to_owned());
        Box::new(move || {
            // The hub runs a tool only for a registered session; this one reports no hooks.
            hub.register_sink(&session, Arc::new(|_| true));
            Box::new(Open(hub, session))
        })
    }

    fn skill(&self, _session: &SessionKey) -> String {
        skill_file::render(
            &self.executable,
            skill_file::BOT_PURPOSE,
            &bot_definitions(),
            INSTRUCTIONS,
        )
    }
}

/// Builds the orchestration of this host and tells it what died with the daemon before this one.
pub(super) fn connect(daemon: &Arc<Daemon>, tools: &Tools, cut: &[String]) {
    let host = Arc::new(Workers(Arc::downgrade(daemon)));
    let orchestration = Arc::new(Orchestration::new(daemon.team.clone(), host));
    let _ = daemon.log.orchestration.set(orchestration.clone());
    for session in cut.iter().filter(|id| id.starts_with(worker_runs::PREFIX)) {
        if let Err(error) = orchestration.worker_status_changed(session) {
            eprintln!("could not note that a worker ended: {error}");
        }
    }
    tools.hub.set_tool_handler(Arc::new(Router {
        daemon: Arc::downgrade(daemon),
        orchestration,
    }));
}

fn workers_of(daemon: &Daemon, session: &str) -> Result<Vec<String>, String> {
    daemon
        .chat
        .history
        .database()
        .chat_workers(session)
        .map_err(|error| error.to_string())
}

/// The project conversation `session` is, or whose worker it is.
fn project_chat(daemon: &Daemon, session: &str) -> Option<String> {
    let known = |id: &str| chat_host::dir(id).is_some_and(|dir| dir.is_dir());
    if known(session) {
        return Some(session.to_owned());
    }
    if !session.starts_with(worker_runs::PREFIX) {
        return None;
    }
    let parent = daemon.chat.history.database().chat_parent(session);
    let (parent, _) = parent.ok().flatten()?;
    known(&parent).then_some(parent)
}

/// The agents of each harness that has a chat protocol.
fn chat_agent(harness: HarnessId) -> Option<ChatAgent> {
    match harness {
        HarnessId::Claude => Some(ChatAgent::Claude),
        HarnessId::Codex => Some(ChatAgent::Codex),
        HarnessId::Opencode => Some(ChatAgent::Opencode),
        _ => None,
    }
}

/// Stops and deletes the workers of a conversation that is going away.
pub(super) fn forget(daemon: &Daemon, session: &str) -> Result<(), crate::rpc::RpcFailure> {
    for worker in workers_of(daemon, session).map_err(super::failure)? {
        daemon.chat.stop_worker(&worker);
        daemon.chat.queue.forget(&worker);
        daemon.log.forget(&worker);
        daemon
            .chat
            .history
            .delete(&worker)
            .map_err(super::failure)?;
    }
    Ok(())
}

/// The bot of a conversation the desktop may read: one of the bot's, or a worker of one.
pub(super) fn bot_of(daemon: &Daemon, session: &str) -> Result<String, crate::rpc::RpcFailure> {
    if !session.starts_with(worker_runs::PREFIX) {
        return daemon.bot_of(session);
    }
    let parent = daemon.chat.history.database().chat_parent(session);
    // Started by a bot's conversation or by a channel member's session.
    let bot = parent
        .map_err(super::failure)?
        .and_then(|(parent, _)| bot_of_session(&parent));
    let bot = bot.ok_or_else(|| super::failure("That is not a bot's worker."))?;
    daemon.folder(&bot)?;
    Ok(bot)
}

/// Queues what the person wrote to a worker, with the agent and model it was started with.
pub(super) fn write(
    daemon: &Daemon,
    session: &str,
    text: String,
    images: Vec<PromptImage>,
    mode: ChatMode,
) -> super::Response {
    let bot = bot_of(daemon, session)?;
    if bot_move::moving(daemon.folder(&bot)?.dir()).is_some() {
        return Err(super::failure(bot_profile::ProfileError::Moving));
    }
    let all = daemon.chat.history.list().map_err(super::failure)?;
    let record = all.into_iter().find(|chat| chat.id == session);
    let record = record.ok_or_else(|| super::failure("That worker is gone."))?;
    let agent = harness_named(&record.agent)
        .and_then(chat_agent)
        .ok_or_else(|| super::failure("This agent has no chat protocol."))?;
    if let Some(parent) = &record.parent {
        daemon.log.adopt(session, &shown_in(parent));
    }
    let message = Outgoing {
        worktree: record.worktree,
        agent,
        choice: ChatChoice {
            model: record.model,
            effort: record.effort,
            mode: Some(mode),
        },
        text,
        images,
        to: None,
        origin: None,
    };
    daemon
        .chat
        .enqueue(session, &message)
        .map_err(super::failure)?;
    Ok(Value::Null)
}

/// Who a conversation put to work, for the desktop to draw them.
pub(super) fn records(
    daemon: &Daemon,
    session: &str,
) -> Result<Vec<ChatRecord>, crate::rpc::RpcFailure> {
    let mut all = daemon.chat.history.list().map_err(super::failure)?;
    all.retain(|chat| chat.parent.as_deref() == Some(session));
    Ok(all)
}

/// The person stops one worker of a conversation.
pub(super) fn stop_one(
    daemon: &Daemon,
    session: &str,
    member: &str,
) -> Result<(), crate::rpc::RpcFailure> {
    daemon.bot_of(session)?;
    let orchestration = daemon.log.orchestration.get();
    orchestration
        .ok_or_else(|| super::failure("The orchestration is not ready."))?
        .stop_worker(session, member)
        .map(|_| ())
        .map_err(super::failure)
}

/// The Work view of a bot, or of one of its conversations.
pub(super) fn work(
    daemon: &Daemon,
    bot: &str,
    origin: Option<&str>,
) -> Result<Vec<BotWorkItem>, crate::rpc::RpcFailure> {
    daemon.folder(bot)?;
    let Some(orchestration) = daemon.log.orchestration.get() else {
        return Ok(Vec::new());
    };
    let mut work = orchestration
        .bot_work(bot, origin)
        .map_err(super::failure)?;
    bot_work::with_launch(&mut work, daemon.chat.history.database()).map_err(super::failure)?;
    Ok(work)
}

/// Stop on a bot's conversation reaches who it put to work.
///
/// shortcut: a `lynx_worker_start` already in flight may still start one; stop again for that.
pub(super) fn stop(daemon: &Daemon, session: &str) -> Result<(), crate::rpc::RpcFailure> {
    let workers = workers_of(daemon, session).map_err(super::failure)?;
    let (Some(orchestration), Ok(key)) = (
        daemon.log.orchestration.get(),
        session.parse::<SessionKey>(),
    ) else {
        return Ok(());
    };
    if workers.is_empty() {
        return Ok(());
    }
    for row in orchestration
        .workers_of_bot(key.bot())
        .map_err(super::failure)?
    {
        if row.running && row.session_id.is_some_and(|id| workers.contains(&id)) {
            orchestration
                .stop_worker(session, &row.member_id)
                .map_err(super::failure)?;
        }
    }
    Ok(())
}

/// Whether a worker of a conversation beginning with `prefix` still works.
pub(super) fn running(daemon: &Daemon, prefix: &str) -> Result<bool, crate::rpc::RpcFailure> {
    let chats = daemon.chat.history.database().chats_starting_with(prefix);
    for chat in chats.map_err(super::failure)? {
        let workers = workers_of(daemon, &chat).map_err(super::failure)?;
        if workers
            .iter()
            .any(|worker| daemon.chat.runs.running(worker))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The worktrees git reports for a registered project.
fn worktrees(project: &HostProject) -> Result<Vec<String>, String> {
    let found = worktree_manager::list_worktrees(Path::new(&project.path))
        .map_err(|error| error.to_string())?;
    Ok(found
        .into_iter()
        .filter(|tree| !tree.prunable)
        .map(|tree| tree.path.display().to_string())
        .collect())
}

impl Daemon {
    /// The chat loop `session` runs in: its project conversation's, or the bots'.
    fn chat_of(self: &Arc<Self>, session: &str) -> Result<ChatDispatch, String> {
        match project_chat(self, session) {
            Some(parent) => self
                .projects
                .open(self, &parent)
                .map(|host| host.chat.clone())
                .map_err(|error| error.to_string()),
            None => Ok(self.chat.clone()),
        }
    }

    /// Whether the user lets an agent coordinate workers.
    pub(crate) fn orchestrates(&self) -> bool {
        let setup = self.setup.lock().unwrap_or_else(PoisonError::into_inner);
        setup.orchestration
    }

    pub(crate) fn set_orchestration(&self, enabled: bool) -> Result<(), String> {
        if self.orchestrates() == enabled {
            return Ok(());
        }
        let mut setup = self
            .setup
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        setup.orchestration = enabled;
        keep_setup(self, setup)
    }

    /// The projects of this host and those of the desktop, marked as such.
    fn all_projects(&self) -> Value {
        let setup = self.setup.lock().unwrap_or_else(PoisonError::into_inner);
        let here = setup.projects.iter().map(|project| json!(project));
        let desktop = setup
            .desktop_projects
            .iter()
            .filter(|other| !setup.projects.iter().any(|one| one.id == other.id))
            .map(|other| json!({ "id": other.id, "name": other.name, "computer": "desktop" }));
        here.chain(desktop).collect()
    }

    pub(super) fn projects(&self) -> Vec<HostProject> {
        let setup = self.setup.lock().unwrap_or_else(PoisonError::into_inner);
        setup.projects.clone()
    }

    /// The registered project `worktree` is a checkout of.
    fn project_of(&self, worktree: &str) -> Result<(HostProject, Vec<String>), String> {
        for project in self.projects() {
            // A project that is gone from the disk does not hide the others.
            let trees = worktrees(&project).unwrap_or_default();
            if trees.iter().any(|tree| tree == worktree) {
                return Ok((project, trees));
            }
        }
        Err("That is not a worktree of a project registered on this host.".to_owned())
    }

    fn project(&self, id: &str) -> Result<HostProject, String> {
        self.projects()
            .into_iter()
            .find(|project| project.id == id)
            .ok_or_else(|| format!("No project {id} is registered on this host. Use {LIST}."))
    }
}

impl Daemon {
    /// A new branch of `repo` in a worktree out of the project's folder, apart from what a
    /// desktop made there.
    pub(super) fn add_worktree(&self, repo: &Path, name: &str) -> Result<String, String> {
        let folder = self
            .dir
            .join("worktrees")
            .join(uuid::Uuid::new_v4().simple().to_string());
        std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
        let path = folder.join(name);
        let base = worktree_manager::default_base_ref(repo);
        worktree_manager::add_worktree(
            repo,
            &format!("{name}-{}", &uuid::Uuid::new_v4().simple().to_string()[..6]),
            &path,
            &base,
        )
        .map_err(|error| error.to_string())?;
        // As git names it, which is what later lookups compare with.
        let path = path.canonicalize().map_err(|error| error.to_string())?;
        Ok(path.display().to_string())
    }
}

struct Workers(Weak<Daemon>);

impl Workers {
    fn daemon(&self) -> Result<Arc<Daemon>, String> {
        self.0
            .upgrade()
            .ok_or_else(|| "The host is closing.".to_owned())
    }
}

const NO_TERMINALS: &str =
    "Workers on this host are chats of Claude Code, Codex or OpenCode; there are no terminals.";

impl WorkerHost for Workers {
    fn settings(&self) -> OrchestrationConfig {
        OrchestrationConfig {
            enabled: self.daemon().is_ok_and(|daemon| daemon.orchestrates()),
        }
    }

    fn new_worktree(&self, from: &str, name: &str) -> Result<String, String> {
        let daemon = self.daemon()?;
        // A project conversation may run in a folder nobody registered: git answers for it.
        let project = daemon.project_of(from).map(|(project, _)| project.path);
        daemon.add_worktree(project.as_deref().map_or(Path::new(from), Path::new), name)
    }

    fn prompt_file(&self, _text: &str) -> Result<String, String> {
        Err(NO_TERMINALS.to_owned())
    }

    fn launch_line(&self, _: &str, _: HarnessId, _: bool, _: Option<AgentEffort>) -> String {
        String::new()
    }

    fn start(&self, _member: &str, _worktree: &str, _command: &str) -> Result<String, String> {
        Err(NO_TERMINALS.to_owned())
    }

    fn ensure_agent(&self, _worktree: &str, harness: HarnessId) -> Result<bool, String> {
        match chat_agent(harness) {
            Some(_) => Ok(true),
            None => Err("Only Claude Code, Codex and OpenCode work on this host.".to_owned()),
        }
    }

    fn runs_chat_worker(&self, caller: &str, _worktree: &str, harness: HarnessId) -> bool {
        chat_agent(harness).is_some()
            && (bot_of_session(caller).is_some()
                || self
                    .daemon()
                    .is_ok_and(|daemon| project_chat(&daemon, caller).is_some()))
    }

    fn allow_start(&self, coordinator: &str, worktree: &str) -> Result<(), String> {
        let daemon = self.daemon()?;
        // The person opened a project conversation where they chose to.
        if project_chat(&daemon, coordinator).is_some() {
            return Ok(());
        }
        daemon.project_of(worktree).map(|_| ())
    }

    fn bot_target(
        &self,
        caller: &str,
        target: Option<&ProjectTarget>,
    ) -> Result<Option<String>, String> {
        let daemon = self.daemon()?;
        let Some(bot) = bot_of_session(caller) else {
            return match target {
                Some(_) => Err("A conversation delegates in its own project.".to_owned()),
                None => Ok(None),
            };
        };
        let settings = bot_folder::BotFolder::existing(&daemon.bots, &bot)
            .map_err(|error| error.to_string())?
            .settings()
            .map_err(|error| error.to_string())?;
        let Some(id) = target
            .map(|target| target.project_id.as_str())
            .or(settings.default_project_id.as_deref())
        else {
            return Ok(None);
        };
        let project = daemon.project(id)?;
        let trees = worktrees(&project)?;
        let wanted = target.and_then(|target| target.worktree.as_deref());
        let tree = wanted.unwrap_or(&project.path);
        if !trees.iter().any(|known| known == tree) {
            return Err(format!(
                "{tree} is not a worktree of that project. Use {LIST}."
            ));
        }
        ensure_bot_worktree_team(&daemon.bots, &daemon.team, &bot, tree)
            .map_err(|error| error.to_string())?;
        Ok(Some(tree.to_owned()))
    }

    fn last_used(&self, worktree: &str) -> Option<(HarnessId, Option<String>)> {
        let daemon = self.daemon().ok()?;
        let (_, trees) = daemon.project_of(worktree).ok()?;
        let picks = daemon.chat.history.database().chat_picks().ok()?;
        picks
            .into_iter()
            .filter(|(folder, ..)| trees.contains(folder))
            .find_map(|(_, agent, model)| {
                let harness = harness_named(&agent).filter(|id| chat_agent(*id).is_some())?;
                Some((harness, model))
            })
    }

    fn start_chat_worker(&self, worker: ChatWorker<'_>) -> Result<String, String> {
        let effort = worker
            .setup
            .effort
            .and_then(|effort| serde_json::to_value(effort).ok())
            .and_then(|value| value.as_str().map(str::to_owned));
        let agent = chat_agent(worker.harness).ok_or("This agent has no chat protocol.")?;
        // A bot is autonomous, and so is who works for it; a conversation's workers take its mode.
        let mode = bot_of_session(worker.caller).map(|_| ChatMode::All);
        self.daemon()?
            .chat_of(worker.caller)?
            .start_worker(WorkerSpec {
                parent: worker.caller,
                member: worker.member_id,
                role: worker.role,
                worktree: worker.worktree,
                agent,
                model: worker.setup.model.clone(),
                effort,
                text: worker.text,
                instructions: worker.instructions,
                restore: worker.setup.restore,
                mode,
            })
    }

    fn running(&self, session: &str) -> bool {
        self.daemon()
            .is_ok_and(|daemon| daemon.chat.runs.running(session))
    }

    fn status(&self, session: &str) -> Option<AgentStatus> {
        self.daemon().ok()?.chat.runs.status(session)
    }

    fn work_session(&self, session: &str, _worktree: &str) -> WorkSessionState {
        if self.running(session) {
            WorkSessionState::Connected(self.status(session))
        } else {
            WorkSessionState::Ended
        }
    }

    fn output(&self, session: &str) -> Result<String, String> {
        Ok(self.daemon()?.chat.runs.said(session).unwrap_or_default())
    }

    fn send(&self, session: &str, text: &str) -> Result<(), String> {
        self.daemon()?
            .chat_of(session)?
            .send_to_worker(session, text)
    }

    fn send_pasted(&self, session: &str, text: &str) -> Result<(), String> {
        self.send(session, text)
    }

    fn stop(&self, session: &str) {
        match self.daemon().and_then(|daemon| daemon.chat_of(session)) {
            Ok(chat) => chat.stop_worker(session),
            Err(error) => eprintln!("could not stop a worker: {error}"),
        }
    }

    fn land(&self, from: &str, into: &str) -> Result<String, String> {
        land::land_branch(Path::new(from), Path::new(into)).map_err(|error| error.to_string())
    }

    fn notify(&self, session: &str) {
        let Ok(daemon) = self.daemon() else {
            return;
        };
        let session = session.to_owned();
        // Off the caller's thread, which may hold the team's turn.
        std::thread::spawn(move || {
            let Some(orchestration) = daemon.log.orchestration.get() else {
                return;
            };
            let Some(reports) = orchestration.take(&session) else {
                return;
            };
            // Stored first, marked as read second: a crash in between repeats a report, never loses it.
            let stored = match project_chat(&daemon, &session) {
                Some(chat) => daemon
                    .projects
                    .open(&daemon, &chat)
                    .map_err(|error| error.to_string())
                    .and_then(|host| host.hand_over(&reports.text)),
                None => daemon.hand_to(&session, &reports.text),
            };
            match stored {
                Ok(()) => orchestration.sent(&reports),
                Err(error) => {
                    eprintln!("could not hand reports to a coordinator: {error}");
                    orchestration.undelivered(&reports);
                }
            }
        });
    }
}

struct Router {
    daemon: Weak<Daemon>,
    orchestration: Arc<Orchestration>,
}

impl Router {
    fn bot_tool(&self, key: &SessionKey, tool: &str, arguments: &Value) -> Result<String, String> {
        let daemon = self.daemon.upgrade().ok_or("The host is closing.")?;
        let folder = bot_folder::BotFolder::existing(&daemon.bots, key.bot())
            .map_err(|error| error.to_string())?;
        let text = |field: &str| {
            arguments
                .get(field)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|text| !text.is_empty())
        };
        let failed = |error: bot_folder::BotError| error.to_string();
        let dir = folder.dir();
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        match tool {
            LIST => match text("projectId") {
                Some(id) => Ok(worktrees(&daemon.project(id)?)?.join("\n")),
                None => Ok(daemon.all_projects().to_string()),
            },
            bot_memory::TOOL => match (text("add"), text("remove")) {
                (None, None) => Err("Informe add ou remove.".to_owned()),
                (add, remove) => {
                    if let Some(snippet) = remove {
                        bot_memory::remove(dir, snippet).map_err(failed)?;
                    }
                    if let Some(entry) = add {
                        bot_memory::add(dir, entry, &today).map_err(failed)?;
                    }
                    Ok("Anotei.".to_owned())
                }
            },
            bot_memory::TOPIC_TOOL => {
                let topic = text("topic").ok_or("Informe o tópico com o campo topic.")?;
                if let Some(entry) = text("add") {
                    bot_topics::append(dir, topic, text("title"), text("aliases"), entry, &today)
                        .map_err(failed)?;
                    Ok(format!("Anotei no tópico {topic}."))
                } else if let Some(whole) = text("write") {
                    bot_topics::write(dir, topic, whole).map_err(failed)?;
                    Ok(format!("Reescrevi o tópico {topic}."))
                } else {
                    bot_topics::read(dir, topic).map_err(failed)
                }
            }
            _ => Err("This tool is not available to a bot on a host.".to_owned()),
        }
    }
}

impl Router {
    /// The tools of a project conversation and of its workers.
    fn project_tool(
        &self,
        daemon: &Arc<Daemon>,
        chat: &str,
        session: &str,
        tool: &str,
        arguments: Value,
    ) -> Value {
        let refuse = |text: &str| json!({"isError":true,"content":[{"type":"text","text":text}]});
        let origin = daemon
            .chat_of(session)
            .ok()
            .and_then(|loops| loops.sessions.origin(session));
        if tool.starts_with(BROWSER) {
            let Some((worktree, agent)) = origin else {
                return refuse("The chat is starting.");
            };
            return browser_tools::call(HostTool {
                worktree,
                session: session.to_owned(),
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
        // The conversation takes its place in the worktree's team with its first call.
        if session == chat
            && let Some((worktree, agent)) = origin
            && let Err(error) = join(daemon, session, &worktree, agent)
        {
            eprintln!("a chat could not join the team: {error}");
        }
        tools::call(&self.orchestration, session, tool, &arguments)
    }
}

fn join(
    daemon: &Daemon,
    session: &str,
    worktree: &str,
    agent: ChatAgent,
) -> Result<(), lynx_core::team::team_error::TeamError> {
    let team = &daemon.team;
    if team
        .members()?
        .iter()
        .any(|member| member.session_id.as_deref() == Some(session))
    {
        return Ok(());
    }
    let harness = harness_named(agent.name());
    let member = team.adopt_session(session, worktree, harness)?;
    team.set_orchestrator(&member.id, true)?;
    Ok(())
}

impl ToolHandler for Router {
    fn call(&self, session: &str, _agent: &str, tool: &str, arguments: Value) -> Value {
        let answer = |text: String, error: bool| json!({ "isError": error, "content": [{ "type": "text", "text": text }] });
        if let Some(daemon) = self.daemon.upgrade()
            && let Some(chat) = project_chat(&daemon, session)
        {
            return self.project_tool(&daemon, &chat, session, tool, arguments);
        }
        let key = match session.parse::<SessionKey>() {
            // A run that read outside content reaches only its own tools: no free worker.
            Ok(key) if key.is_trigger_thread() => {
                let done = match self.daemon.upgrade() {
                    Some(daemon) => daemon.trigger_tool(session, tool, arguments),
                    None => Err("The host is closing.".to_owned()),
                };
                return match done {
                    Ok(text) => answer(text, false),
                    Err(error) => answer(error, true),
                };
            }
            Ok(key) => key,
            Err(_) => return answer("This session has no tools.".to_owned(), true),
        };
        if tool.starts_with(tools::PREFIX) {
            return tools::call(&self.orchestration, session, tool, &arguments);
        }
        match self.bot_tool(&key, tool, &arguments) {
            Ok(text) => answer(text, false),
            Err(error) => answer(error, true),
        }
    }
}

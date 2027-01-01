//! What lets a bot of this host delegate: the `lynx_*` and `bot_*` tools its shell reaches, and the
//! orchestration's view of this machine, with git worktrees and workers that are chats of the daemon.

use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, Weak};

use lynx_core::agents::activity::AgentStatus;
use lynx_core::agents::harness::{HarnessId, harness_named};
use lynx_core::agents::hook_hub::{HookHub, ToolHandler};
use lynx_core::agents::skill_file;
use lynx_core::bots::bot_profile::BotTools;
use lynx_core::bots::bot_team::ensure_bot_worktree_team;
use lynx_core::bots::{bot_folder, bot_memory, bot_topics};
use lynx_core::chat::chat_sessions::{ChatAgent, Opener};
use lynx_core::chat::conversation_key::{SessionKey, bot_of_session};
use lynx_core::chat::worker_runs::{self, WorkerSpec};
use lynx_core::chat::{ChatEvent, ChatMode};
use lynx_core::git::{land, worktree_manager};
use lynx_core::orchestration::bot_work::WorkSessionState;
use lynx_core::orchestration::reports::ReportSource;
use lynx_core::orchestration::service::{ChatWorker, Orchestration, WorkerHost};
use lynx_core::orchestration::{AgentEffort, OrchestrationConfig, ProjectTarget, tools};
use lynx_core::private_file;
use serde_json::{Value, json};

use super::Daemon;
use crate::bot_rpc::{HostProject, HostSetup};

const SETUP: &str = "host-setup.json";
const LIST: &str = "bot_list_workspaces";
/// What a worker is answered when it asks: no screen shows its questions.
const NOBODY: &str = "Nobody can answer a question on this host. Decide yourself, or say what you need in your final answer.";

const INSTRUCTIONS: &str = "Chame as ferramentas bot_* e lynx_* pelo Bash, com o comando desta skill. Este bot mora num host SSH: os projetos são os registrados nessa máquina, os workers são só Claude Code (para delegar, chame lynx_member_add com target.projectId, de bot_list_workspaces) e não há navegador, emulador, terminais nem pedidos de acesso. Não altere código diretamente: delegue aos workers. Quando uma ferramenta recusar, diga o motivo e o que falta para resolver.";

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

/// Answers what a worker asks, since no screen on any machine shows it. True when `event` was one.
pub(super) fn unattended(daemon: &Arc<Daemon>, session: &str, event: &ChatEvent) -> bool {
    if !session.starts_with(worker_runs::PREFIX) {
        return false;
    }
    let (daemon, session) = (daemon.clone(), session.to_owned());
    match event {
        ChatEvent::Question { id, questions } => {
            let (id, answers) = (*id, vec![vec![NOBODY.to_owned()]; questions.len()]);
            std::thread::spawn(move || {
                if let Err(error) = daemon.chat.sessions.reply(&session, id, answers) {
                    eprintln!("could not answer a worker's question: {error}");
                }
            });
        }
        // Refused: the last choice is the one that says no.
        ChatEvent::Permission { id, choices, .. } => {
            let (id, Some(no)) = (*id, choices.last().map(|choice| choice.id.clone())) else {
                return false;
            };
            std::thread::spawn(move || {
                if let Err(error) = daemon.chat.sessions.answer(&session, id, no) {
                    eprintln!("could not refuse a worker's permission: {error}");
                }
            });
        }
        _ => return false,
    }
    true
}

fn workers_of(daemon: &Daemon, session: &str) -> Result<Vec<String>, String> {
    daemon
        .chat
        .history
        .database()
        .chat_workers(session)
        .map_err(|error| error.to_string())
}

/// The desktop has no way to open a host's worker, so its card does not go either.
pub(super) fn without_cards(items: &str) -> Result<String, serde_json::Error> {
    let mut items: Vec<Value> = serde_json::from_str(items)?;
    items.retain(|item| item["kind"] != "worker");
    serde_json::to_string(&items)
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

/// Stop on a bot's conversation reaches who it put to work: nothing else on a screen can.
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
    fn projects(&self) -> Vec<HostProject> {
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

struct Workers(Weak<Daemon>);

impl Workers {
    fn daemon(&self) -> Result<Arc<Daemon>, String> {
        self.0
            .upgrade()
            .ok_or_else(|| "The host is closing.".to_owned())
    }
}

const NO_TERMINALS: &str = "Workers on this host are chats of Claude Code; there are no terminals.";

impl WorkerHost for Workers {
    fn settings(&self) -> OrchestrationConfig {
        OrchestrationConfig {
            enabled: self.daemon().is_ok_and(|daemon| {
                let setup = daemon.setup.lock().unwrap_or_else(PoisonError::into_inner);
                setup.orchestration
            }),
        }
    }

    fn new_worktree(&self, from: &str, name: &str) -> Result<String, String> {
        let daemon = self.daemon()?;
        let (project, _) = daemon.project_of(from)?;
        // Out of the project's folder, and apart from what a desktop made there.
        let folder = daemon
            .dir
            .join("worktrees")
            .join(uuid::Uuid::new_v4().simple().to_string());
        std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
        let path = folder.join(name);
        let repo = Path::new(&project.path);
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
        match harness {
            HarnessId::Claude => Ok(true),
            _ => Err("Only Claude Code workers run on this host.".to_owned()),
        }
    }

    fn runs_chat_worker(&self, caller: &str, _worktree: &str, harness: HarnessId) -> bool {
        harness == HarnessId::Claude && bot_of_session(caller).is_some()
    }

    fn allow_start(&self, _coordinator: &str, worktree: &str) -> Result<(), String> {
        self.daemon()?.project_of(worktree).map(|_| ())
    }

    fn bot_target(
        &self,
        caller: &str,
        target: Option<&ProjectTarget>,
    ) -> Result<Option<String>, String> {
        let daemon = self.daemon()?;
        let bot = bot_of_session(caller).ok_or("Only bots delegate on this host.")?;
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
            .filter(|(folder, agent, _)| agent == "claude" && trees.contains(folder))
            .find_map(|(_, agent, model)| Some((harness_named(&agent)?, model)))
    }

    fn start_chat_worker(&self, worker: ChatWorker<'_>) -> Result<String, String> {
        let effort = worker
            .setup
            .effort
            .and_then(|effort| serde_json::to_value(effort).ok())
            .and_then(|value| value.as_str().map(str::to_owned));
        self.daemon()?.chat.start_worker(WorkerSpec {
            parent: worker.caller,
            member: worker.member_id,
            role: worker.role,
            worktree: worker.worktree,
            agent: ChatAgent::Claude,
            model: worker.setup.model.clone(),
            effort,
            text: worker.text,
            instructions: worker.instructions,
            restore: worker.setup.restore,
            // A bot is autonomous, and so is who works for it.
            mode: Some(ChatMode::All),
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
        self.daemon()?.chat.send_to_worker(session, text)
    }

    fn send_pasted(&self, session: &str, text: &str) -> Result<(), String> {
        self.send(session, text)
    }

    fn stop(&self, session: &str) {
        if let Ok(daemon) = self.daemon() {
            daemon.chat.stop_worker(session);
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
            match daemon
                .chat
                .submit_report(&session, &reports.text, ChatMode::All)
            {
                Ok(()) => orchestration.sent(&reports),
                Err(error) => {
                    eprintln!("could not hand reports to a bot: {error}");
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
            LIST => {
                match text("projectId") {
                    Some(id) => Ok(worktrees(&daemon.project(id)?)?.join("\n")),
                    None => Ok(serde_json::to_string(&daemon.projects())
                        .map_err(|error| error.to_string())?),
                }
            }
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

impl ToolHandler for Router {
    fn call(&self, session: &str, _agent: &str, tool: &str, arguments: Value) -> Value {
        let answer = |text: String, error: bool| json!({ "isError": error, "content": [{ "type": "text", "text": text }] });
        let key = match session.parse::<SessionKey>() {
            // A run that read outside content reaches no tool: nothing that starts a free worker.
            Ok(key) if !key.is_trigger_thread() => key,
            _ => return answer("This session has no tools.".to_owned(), true),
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

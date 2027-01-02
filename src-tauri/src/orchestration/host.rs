//! The app's side of the orchestration: its terminals, worktrees, prompt files and settings, read
//! from the managed services when a call needs them.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use lynx_core::chat::ChatMode;
use lynx_core::process::visible_text;
use tauri::{AppHandle, Manager};
use tauri_specta::Event;

use crate::agents::activity::AgentStatus;
use crate::agents::agent_prompt_file;
use crate::agents::harness::{HarnessId, harness_named};
use crate::agents::hook_install::HookInstallState;
use crate::agents::hook_targets::HookTargets;
use crate::agents::launch_line::launch_line_with_effort;
use crate::bots::bot_access::{ProjectTarget, RegisteredRepos, target_worktree};
use crate::bots::bot_bridge::bot_of_session;
use crate::bots::bot_chat::BotChat;
use crate::bots::bot_execution_commands::host_for;
use crate::bots::bot_execution_policy::{
    self as execution_policy, ExecutionMode, Once, WorkerAccess,
};
use crate::bots::bot_folder::{BotFolder, BotsRoot};
use crate::bots::bots_commands::ensure_bot_worktree_team;
use crate::bots::conversation_key::SessionKey;
use crate::bots::host_projects::HostGrants;
use crate::bots::{host_bots, host_bridge};
use crate::browser::BrowserService;
use crate::changes::turn_changes::{TurnChanges, TurnSnapshot, TurnWindow};
use crate::config::ConfigStore;
use crate::config::app_config::{AgentEffort, LaunchMode, OrchestrationConfig};
use crate::remote::RemoteState;
use crate::remote::workspace_view::info as remote_worktree;
use crate::team::team_events::TeamChanged;
use crate::team::team_service::TeamService;
use crate::terminal::Shell;
use crate::terminal::pasted_text::as_paste;
use crate::terminal::session_members::Owner;
use crate::terminal::terminal_manager::TerminalManager;
use crate::workspace::workspace_events::WorktreeCreated;
use crate::workspace::workspace_service::WorkspaceService;
use crate::workspace::worktree_target::WorktreeTarget;

use super::agent_wake::{AgentWakes, free_to_type, type_and_submit};
use super::reports::ReportSource;
use super::service::Orchestration;
use super::service::{ChatWorker, FirstPrompt, WorkerHost, quote_for_shell};
use crate::chat::chat_commands;
use crate::chat::chat_history::ChatHistory;
use crate::chat::chat_sessions::ChatAgent;
use crate::chat::worker_runs::{self, WorkerRuns, WorkerSpec};

/// How often, and how many times, a worker's screen is looked at for its prompt before giving up (30 s).
const SUBMIT_POLL: Duration = Duration::from_millis(500);
const SUBMIT_TRIES: u32 = 60;

/// Workers are terminals of the app, in worktrees of the app's projects.
pub struct AppWorkers {
    app: AppHandle,
    config: Arc<ConfigStore>,
    one_task_workers: Mutex<HashMap<String, String>>,
}

impl AppWorkers {
    pub fn new(app: AppHandle, config: Arc<ConfigStore>) -> Self {
        // The terminal's member lifecycle reaches the browser through this single service, so a
        // person closing a terminal also drops its selections, owned tabs and shares. The service
        // is managed before the orchestration on the app's startup path.
        if let Some(browser) = app.try_state::<Arc<BrowserService>>() {
            crate::team::team_session_members::attach_browser(Arc::clone(browser.inner()));
        }
        Self {
            app,
            config,
            one_task_workers: Default::default(),
        }
    }

    fn runs(&self) -> tauri::State<'_, Arc<WorkerRuns>> {
        self.app.state::<Arc<WorkerRuns>>()
    }

    fn terminals(&self) -> tauri::State<'_, TerminalManager> {
        self.app.state::<TerminalManager>()
    }
}

fn chat_agent(harness: HarnessId) -> Option<ChatAgent> {
    match harness {
        HarnessId::Claude => Some(ChatAgent::Claude),
        HarnessId::Codex => Some(ChatAgent::Codex),
        HarnessId::Opencode => Some(ChatAgent::Opencode),
        HarnessId::Omp => None,
    }
}

impl AppWorkers {
    /// The main checkout of a project of this computer that a host's bot was let into.
    fn host_bot_target(
        &self,
        caller: &str,
        bot: &str,
        target: Option<&ProjectTarget>,
    ) -> Result<String, String> {
        let project = &target.ok_or("Name the project.")?.project_id;
        if !self.app.state::<Arc<HostGrants>>().granted(bot, project) {
            return Err("The person did not let this bot into that project.".to_owned());
        }
        let repos = self.app.state::<Arc<dyn RegisteredRepos>>();
        let trees = repos.project_worktrees(project)?;
        let tree = target_worktree(&trees, None, Some("local"))?;
        self.allow_start(caller, &tree.path)?;
        let team = self.app.state::<Arc<TeamService>>();
        let root = self.app.state::<Arc<BotsRoot>>();
        ensure_bot_worktree_team(&root.0, &team, bot, &tree.path)
            .map_err(|error| error.to_string())?;
        Ok(tree.path.clone())
    }
}

fn report_to_host(app: AppHandle, session: SessionKey) {
    // Off the caller's thread, which may hold the team's turn.
    std::thread::spawn(move || {
        let source: Arc<dyn ReportSource> = app.state::<Arc<Orchestration>>().inner().clone();
        if let Some(reports) = source.take(&session.to_string()) {
            // Kept on disk before it counts as read.
            host_bridge::answer(&app, &session, &reports.text);
            source.sent(&reports);
        }
    });
}

/// A chat has no terminal to paste into: its reports join the queue of the conversation.
fn hand_to_chat(app: AppHandle, session: String) {
    // Off the caller's thread, which may hold the team's turn.
    std::thread::spawn(move || {
        let source: Arc<dyn ReportSource> = app.state::<Arc<Orchestration>>().inner().clone();
        let Some(reports) = source.take(&session) else {
            return;
        };
        let mode = match app.state::<Arc<ConfigStore>>().config().agents.launch_mode {
            LaunchMode::Manual => ChatMode::Ask,
            LaunchMode::Yolo => ChatMode::All,
        };
        // Stored first, marked as read second: a crash in between repeats a report, never loses it.
        match crate::chat::chat_commands::submit_report(&app, &session, &reports.text, mode) {
            Ok(()) => source.sent(&reports),
            Err(error) => {
                log::error!("could not hand reports to a chat: {error}");
                source.undelivered(&reports);
            }
        }
    });
}

impl WorkerHost for AppWorkers {
    fn settings(&self) -> OrchestrationConfig {
        self.config.config().orchestration
    }

    fn notify(&self, session: &str) {
        // A bot first: it decides by itself whether the chat core's queue takes it.
        if let Ok(key) = session.parse::<SessionKey>() {
            // A host's bot is on its machine: its reports cross the bridge, which keeps them.
            if host_bots::split(key.bot()).is_some() {
                report_to_host(self.app.clone(), key);
                return;
            }
            let chat = Arc::clone(&*self.app.state::<Arc<BotChat>>());
            chat.wake_reports(&key);
            BotChat::kick(chat, key);
            return;
        }
        let chat_history = self.app.try_state::<Arc<ChatHistory>>();
        if chat_history.is_some_and(|history| history.contains(session)) {
            hand_to_chat(self.app.clone(), session.to_owned());
        } else if let Some(wakes) = self.app.try_state::<Arc<AgentWakes>>() {
            // An agent orchestrator is woken through its terminal, once it is idle.
            wakes.note(session);
        }
    }

    fn changed(&self) {
        let _ = TeamChanged {}.emit(&self.app);
    }

    fn submit_when_shown(&self, session: &str, text: &str, echoed: bool) {
        let app = self.app.clone();
        let session = session.to_owned();
        let text = text.to_owned();
        // The typed start line counts once when it carries the text, so the agent's own draw is the second sight.
        let times = if echoed { 2 } else { 1 };
        std::thread::spawn(move || {
            for _ in 0..SUBMIT_TRIES {
                std::thread::sleep(SUBMIT_POLL);
                let terminals = app.state::<TerminalManager>();
                let Ok(snapshot) = terminals.snapshot(&session) else {
                    return;
                };
                if drawn_at_least(&visible_text(&snapshot.data), &text, times) {
                    let _ = terminals.write(&session, "\r");
                    return;
                }
            }
        });
    }

    fn new_worktree(&self, from: &str, name: &str) -> Result<String, String> {
        let workspace = self.app.state::<WorkspaceService>();
        if let WorktreeTarget::Remote(host, source, _) = WorktreeTarget::for_app(&self.app, from)? {
            let state = self.app.state::<Arc<RemoteState>>();
            let catalogs = workspace.list_repos().map_err(|err| err.to_string())?;
            let repo = state
                .project_id_for_worktree(from, &catalogs)?
                .ok_or("The SSH worktree no longer belongs to a registered project.")?;
            let saved = state.create_worker_worktree(&host, *source, name)?;
            let _ = WorktreeCreated { repo_id: repo }.emit(&self.app);
            return Ok(remote_worktree(&saved, &host, false).path);
        }

        let repo = workspace
            .repo_id_of_worktree(from)
            .ok_or_else(|| "Lynx does not know the project this agent works in".to_owned())?;
        let worktree = workspace
            .create_worktree(&repo, name, None)
            .map_err(|error| error.to_string())?;
        // The screen reads a project's worktrees when told to, so one made here is missing until then.
        let told = WorktreeCreated {
            repo_id: repo.clone(),
        }
        .emit(&self.app);
        if let Err(error) = told {
            eprintln!(
                "lynx: could not tell the screen that {repo} has worktree {}: {error}",
                worktree.path
            );
        }
        Ok(worktree.path)
    }

    fn prompt_file(&self, text: &str) -> Result<String, String> {
        agent_prompt_file::write(text)
            .map(|path| path.to_string_lossy().into_owned())
            .map_err(|error| error.to_string())
    }

    fn first_prompt(&self, path: &str, text: &str) -> FirstPrompt {
        let shell = Shell::from_config(self.config.config().terminal.shell.as_deref());
        first_prompt_for(&shell.program, path, text, cfg!(windows))
    }

    fn launch_line(
        &self,
        worktree: &str,
        harness: HarnessId,
        unattended: bool,
        effort: Option<AgentEffort>,
    ) -> String {
        let mut config = self.config.config();
        // Free-form desktop arguments can contain credentials or paths.
        if WorktreeTarget::is_ssh_key(worktree) {
            config.agents.launch_arguments.clear();
        }
        let mode = if unattended {
            LaunchMode::Yolo
        } else {
            config.agents.launch_mode
        };
        launch_line_with_effort(harness, mode, &config.agents.launch_arguments, effort)
    }

    fn agent_on(&self, harness: HarnessId) -> bool {
        self.app.state::<HookTargets>().status(harness).state == HookInstallState::Installed
    }

    fn bot_target(
        &self,
        caller: &str,
        target: Option<&ProjectTarget>,
    ) -> Result<Option<String>, String> {
        let Some(bot) = bot_of_session(caller) else {
            return if target.is_some() {
                Err("Only bots can select a project target; use an existing Team parent.".into())
            } else {
                Ok(None)
            };
        };
        if host_bots::split(&bot).is_some() {
            return self.host_bot_target(caller, &bot, target).map(Some);
        }
        let root = self.app.state::<Arc<BotsRoot>>();
        let folder = BotFolder::existing(&root.0, &bot).map_err(|error| error.to_string())?;
        let settings = folder.settings().map_err(|error| error.to_string())?;
        let Some(project_id) = target
            .map(|route| route.project_id.as_str())
            .or(settings.default_project_id.as_deref())
        else {
            return Ok(None);
        };
        let repos = self.app.state::<Arc<dyn RegisteredRepos>>();
        if !repos.repos().iter().any(|repo| repo.id == project_id) {
            return Err("The selected/default project is no longer registered. Choose a project explicitly; work was not routed elsewhere.".into());
        }
        let grants = self
            .app
            .state::<Arc<BotChat>>()
            .grants(&bot)
            .map_err(|error| error.to_string())?;
        if !grants.iter().any(|grant| grant.id == project_id) {
            return Err(
                "Project context is not access. Ask for access to this project before delegating."
                    .into(),
            );
        }
        let trees = repos.project_worktrees(project_id)?;
        let tree = target_worktree(
            &trees,
            target.and_then(|route| route.worktree.as_deref()),
            target.and_then(|route| route.host_id.as_deref()),
        )?;
        self.allow_start(caller, &tree.path)?;
        let team = self.app.state::<Arc<TeamService>>();
        ensure_bot_worktree_team(&root.0, &team, &bot, &tree.path)
            .map_err(|error| error.to_string())?;
        Ok(Some(tree.path.clone()))
    }

    fn allow_start(&self, coordinator: &str, worktree: &str) -> Result<(), String> {
        let target = WorktreeTarget::for_app(&self.app, worktree)?;
        let Some(bot) = bot_of_session(coordinator) else {
            return Ok(());
        };
        let workspace = self.app.state::<WorkspaceService>();
        let repo = if let WorktreeTarget::Remote(..) = target {
            let local = workspace.list_repos().map_err(|err| err.to_string())?;
            self.app
                .state::<Arc<RemoteState>>()
                .project_id_for_worktree(worktree, &local)?
        } else {
            workspace.repo_id_of_worktree(worktree)
        };
        if host_bots::split(&bot).is_some() {
            let grants = self.app.state::<Arc<HostGrants>>();
            let local = !matches!(target, WorktreeTarget::Remote(..));
            return if local && repo.is_some_and(|repo| grants.granted(&bot, &repo)) {
                Ok(())
            } else {
                Err("The person did not let this bot into that project.".to_owned())
            };
        }
        let chat = self.app.state::<Arc<BotChat>>();
        // The project grant is shared by reading and delegation. Exact registered checkout
        // lookup above and the independent host/worktree execution policy still apply.
        if repo.as_ref().is_some_and(|repo| {
            chat.grants(&bot)
                .is_ok_and(|grants| grants.iter().any(|grant| grant.id == *repo))
        }) {
            Ok(())
        } else {
            Err("Você ainda não tem acesso a este projeto. Peça à pessoa com bot_request, kind \"project\" e o projeto em items; explique que precisa ler o contexto e coordenar workers nele.".to_owned())
        }
    }

    fn worker_access(
        &self,
        caller: &str,
        member: &str,
        worktree: &str,
        consume: bool,
    ) -> Result<bool, String> {
        let Some(bot) = bot_of_session(caller) else {
            return Ok(false);
        };
        // The grant of a host's bot is checked by `allow_start`; it has no execution mode here.
        if host_bots::split(&bot).is_some() {
            return Ok(false);
        }
        // An autonomous bot has no grant to check.
        let autonomous = caller
            .parse::<SessionKey>()
            .is_ok_and(|key| self.app.state::<Arc<BotChat>>().in_core(&key));
        let bots = self.app.state::<Arc<BotsRoot>>();
        if autonomous || execution_policy::mode_for(&bots.0, &bot)? == ExecutionMode::Legacy {
            return Ok(false);
        }
        let work = self
            .app
            .state::<Arc<TeamService>>()
            .bot_work(&bot, Some(caller))
            .map_err(|error| error.to_string())?
            .into_iter()
            .find(|row| {
                !row.archived && row.member_id == member && row.execution_worktree == worktree
            });
        let host = host_for(&self.app.state::<Arc<RemoteState>>(), worktree)?;
        let request = Once {
            host,
            origin: caller.to_owned(),
            member: member.to_owned(),
            worktree: worktree.to_owned(),
        };
        execution_policy::access(
            &bots.0,
            &bot,
            &request,
            work.as_ref().map(|row| row.id.as_str()),
            consume,
        )
        .map(|access| access == WorkerAccess::Once)
    }

    fn task_command(
        &self,
        caller: &str,
        worktree: &str,
        argv: &[String],
    ) -> Result<std::process::Output, String> {
        let Ok(SessionKey::Thread { bot, .. }) = caller.parse() else {
            return Err("Isolated task commands are available only in a bot's direct chat.".into());
        };
        let bots = self.app.state::<Arc<BotsRoot>>();
        if execution_policy::mode_for(&bots.0, &bot)? != ExecutionMode::Worktree {
            return Err("Choose Worktree only in the bot's execution settings first.".into());
        }
        if WorktreeTarget::is_ssh_key(worktree) {
            return Err(
                "Isolated commands require a local Linux worktree; no SSH command was started."
                    .into(),
            );
        }
        let path = self
            .app
            .state::<WorkspaceService>()
            .resolve_worktree(worktree)
            .map_err(|error| error.to_string())?;
        crate::bots::worktree_command::run(&path, argv)
    }

    fn check_worker_continuation(
        &self,
        caller: &str,
        worktree: &str,
        session: &str,
        retask: bool,
        running_task: bool,
    ) -> Result<(), String> {
        if let Some(origin) = self
            .one_task_workers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(session)
        {
            if !retask && running_task && origin == caller {
                return Ok(());
            }
            return Err("The worker's host access applies only to its original task.".into());
        }
        let bots = self.app.state::<Arc<BotsRoot>>();
        if execution_policy::one_task_sessions(&bots.0)?.contains(session) {
            return Err("A one-task host approval cannot survive an app restart.".into());
        }
        self.worker_access(caller, "", worktree, false).map(|_| ())
    }

    fn close_one_task_session(&self, session: &str) {
        let removed = self
            .one_task_workers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(session)
            .is_some();
        if removed {
            forget_browser_session(&self.app, session);
            let app = self.app.clone();
            let session = session.to_owned();
            std::thread::spawn(move || close_expired_session(&app, &session, true));
        }
    }

    fn member_left(&self, member: &str) {
        chat_commands::close_member_on_host(&self.app, member);
    }

    fn forget_browser_session(&self, session: &str) {
        forget_browser_session(&self.app, session);
    }

    fn send(&self, session: &str, text: &str) -> Result<(), String> {
        if session.starts_with(worker_runs::PREFIX) {
            return worker_runs::send(&self.app, session, text);
        }
        type_and_submit(&self.terminals(), session, text).map_err(|error| error.to_string())
    }

    fn ready_for_input(&self, session: &str) -> bool {
        if session.starts_with(worker_runs::PREFIX) {
            return self.runs().status(session) == Some(AgentStatus::Done);
        }
        if !self
            .terminals()
            .info(session)
            .is_ok_and(|info| info.running)
        {
            return false;
        }
        let draft = self
            .app
            .try_state::<Arc<AgentWakes>>()
            .is_some_and(|wakes| wakes.has_draft(session));
        free_to_type(self.status(session), draft)
    }

    fn send_pasted(&self, session: &str, text: &str) -> Result<(), String> {
        if session.starts_with(worker_runs::PREFIX) {
            return worker_runs::send(&self.app, session, text);
        }
        type_and_submit(&self.terminals(), session, &as_paste(text))
            .map_err(|error| error.to_string())
    }

    fn land(&self, from: &str, into: &str) -> Result<String, String> {
        WorktreeTarget::for_app(&self.app, from)?.land(WorktreeTarget::for_app(&self.app, into)?)
    }

    fn start(&self, member_id: &str, worktree: &str, command: &str) -> Result<String, String> {
        self.terminals()
            .create(
                worktree,
                Some(command),
                120,
                32,
                Owner::Member(member_id.to_owned()),
            )
            .map(|info| info.id)
            .map_err(|error| error.to_string())
    }

    fn start_one_task(
        &self,
        caller: &str,
        member: &str,
        worktree: &str,
        command: &str,
    ) -> Result<String, String> {
        let session = uuid::Uuid::new_v4().to_string();
        let bots = self.app.state::<Arc<BotsRoot>>();
        execution_policy::set_one_task_session(&bots.0, &session, true)?;
        self.one_task_workers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(session.clone(), caller.to_owned());
        match self.terminals().create_with_id(
            session.clone(),
            worktree,
            Some(command),
            (120, 32),
            Owner::Member(member.to_owned()),
        ) {
            Ok(_) => Ok(session),
            Err(error) => {
                self.close_one_task_session(&session);
                Err(error.to_string())
            }
        }
    }

    fn ensure_agent(&self, worktree: &str, harness: HarnessId) -> Result<bool, String> {
        match WorktreeTarget::for_app(&self.app, worktree)? {
            WorktreeTarget::Local(_) => Ok(self.agent_on(harness)),
            WorktreeTarget::Remote(_, _, endpoint) => {
                endpoint
                    .call::<()>(lynx_server::rpc::Request::EnsureAgent { harness })
                    .map_err(|error| error.to_string())?;
                Ok(true)
            }
        }
    }

    fn prepare_prompt(&self, worktree: &str, text: &str) -> Result<FirstPrompt, String> {
        #[derive(serde::Deserialize)]
        struct Prompt {
            path: String,
            shell: String,
        }
        match WorktreeTarget::for_app(&self.app, worktree)? {
            WorktreeTarget::Local(_) => Ok(self.first_prompt(&self.prompt_file(text)?, text)),
            WorktreeTarget::Remote(_, _, endpoint) => {
                let prompt: Prompt = endpoint
                    .call(lynx_server::rpc::Request::PreparePrompt {
                        text: text.to_owned(),
                    })
                    .map_err(|error| error.to_string())?;
                Ok(first_prompt_for(&prompt.shell, &prompt.path, text, false))
            }
        }
    }

    fn runs_chat_worker(&self, caller: &str, worktree: &str, harness: HarnessId) -> bool {
        let history = self.app.try_state::<Arc<ChatHistory>>();
        // The conversation of a host's bot is on its host; its worker here is a chat all the same.
        if bot_of_session(caller).is_some_and(|bot| host_bots::split(&bot).is_some()) {
            return history.is_some()
                && chat_agent(harness).is_some()
                && !WorktreeTarget::is_ssh_key(worktree);
        }
        // A bot's conversation left in the history by another run does not count without the chat core.
        let bot_outside = caller
            .parse::<SessionKey>()
            .is_ok_and(|key| !self.app.state::<Arc<BotChat>>().in_core(&key));
        !bot_outside
            && chat_agent(harness).is_some()
            && history.is_some_and(|history| history.contains(caller))
    }
    fn last_used(&self, worktree: &str) -> Option<(HarnessId, Option<String>)> {
        let workspace = self.app.state::<WorkspaceService>();
        let remote = self.app.try_state::<Arc<RemoteState>>();
        // The identity Projects shows, which covers SSH folders as much as local ones.
        let project_of = |folder: &str| {
            let remote = remote.as_ref().map(|state| state.inner().as_ref());
            workspace.role_project_id(remote, folder).ok().flatten()
        };
        let history = self.app.try_state::<Arc<ChatHistory>>()?;
        let picks = history.database().chat_picks().ok()?;
        last_pick(picks, worktree, project_of)
    }

    fn start_chat_worker(&self, worker: ChatWorker<'_>) -> Result<String, String> {
        let agent = chat_agent(worker.harness).ok_or("this agent has no chat protocol")?;
        let effort = worker
            .setup
            .effort
            .and_then(|effort| serde_json::to_value(effort).ok())
            .and_then(|value| value.as_str().map(str::to_owned));
        worker_runs::start(
            &self.app,
            WorkerSpec {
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
                // A bot is autonomous, and so is who works for it.
                mode: bot_of_session(worker.caller).map(|_| ChatMode::All),
            },
        )
    }
    fn running(&self, session: &str) -> bool {
        if session.starts_with(worker_runs::PREFIX) {
            return self.runs().running(session);
        }
        self.terminals().info(session).is_ok_and(|info| {
            info.running || (info.restorable && WorktreeTarget::is_ssh_key(&info.worktree_path))
        })
    }

    fn begin_turn(&self, worktree: &str) -> Result<TurnSnapshot, String> {
        WorktreeTarget::for_app(&self.app, worktree)?.begin_turn()
    }

    fn end_turn(
        &self,
        worktree: &str,
        begin: &TurnSnapshot,
        window: TurnWindow,
    ) -> Result<TurnChanges, String> {
        WorktreeTarget::for_app(&self.app, worktree)?.end_turn(begin, window)
    }

    fn work_session(&self, session: &str, worktree: &str) -> super::bot_work::WorkSessionState {
        use super::bot_work::WorkSessionState;
        if session.starts_with(worker_runs::PREFIX) {
            return if self.runs().running(session) {
                WorkSessionState::Connected(self.runs().status(session))
            } else {
                WorkSessionState::Ended
            };
        }
        let Ok(info) = self.terminals().info(session) else {
            return WorkSessionState::Unknown;
        };
        if info.worktree_path != worktree {
            return WorkSessionState::Unknown;
        }
        if info.running {
            WorkSessionState::Connected(info.agent_status)
        } else if info.restorable && WorktreeTarget::is_ssh_key(worktree) {
            WorkSessionState::Disconnected
        } else {
            WorkSessionState::Ended
        }
    }

    fn status(&self, session: &str) -> Option<AgentStatus> {
        if session.starts_with(worker_runs::PREFIX) {
            return self.runs().status(session);
        }
        self.terminals()
            .info(session)
            .ok()
            .and_then(|info| info.agent_status)
    }

    fn output(&self, session: &str) -> Result<String, String> {
        if session.starts_with(worker_runs::PREFIX) {
            return Ok(self.runs().said(session).unwrap_or_default());
        }
        self.terminals()
            .snapshot(session)
            .map(|snapshot| visible_text(&snapshot.data))
            .map_err(|error| error.to_string())
    }

    fn stop(&self, session: &str) {
        if let Err(error) = self.stop_checked(session) {
            log::warn!("could not close worker {session}: {error}");
        }
    }

    fn stop_checked(&self, session: &str) -> Result<(), String> {
        forget_browser_session(&self.app, session);
        if session.starts_with(worker_runs::PREFIX) {
            worker_runs::stop(&self.app, session);
            return Ok(());
        }
        self.one_task_workers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(session);
        let is_remote = self
            .terminals()
            .info(session)
            .is_ok_and(|info| WorktreeTarget::is_ssh_key(&info.worktree_path));
        // Closed, not only ended: the session leaves the list and the screen drops its tab.
        if let Err(error) = self.terminals().close_and_announce(session) {
            return if is_remote {
                Err(error.to_string())
            } else {
                Ok(())
            };
        }
        let bots = self.app.state::<Arc<BotsRoot>>();
        execution_policy::set_one_task_session(&bots.0, session, false)?;
        Ok(())
    }
}

/// The agent and model of the newest conversation of `worktree`'s project. `picks` come newest first.
fn last_pick(
    picks: Vec<(String, String, Option<String>)>,
    worktree: &str,
    project_of: impl Fn(&str) -> Option<String>,
) -> Option<(HarnessId, Option<String>)> {
    let project = project_of(worktree)?;
    let mut seen = HashMap::new();
    picks
        .into_iter()
        .filter(|(folder, ..)| {
            let found = seen
                .entry(folder.clone())
                .or_insert_with(|| project_of(folder));
            found.as_ref() == Some(&project)
        })
        .find_map(|(_, agent, model)| Some((harness_named(&agent)?, model)))
}

fn forget_browser_session(app: &AppHandle, session: &str) {
    if let Some(browser) = app.try_state::<Arc<BrowserService>>() {
        browser.forget_session(session);
    }
}

fn close_expired_session(app: &AppHandle, session: &str, notify_team: bool) {
    forget_browser_session(app, session);
    match app.state::<TerminalManager>().expire_one_task(session) {
        Ok(()) => {
            let bots = app.state::<Arc<BotsRoot>>();
            if let Err(error) = execution_policy::set_one_task_session(&bots.0, session, false) {
                log::warn!("Could not clear an expired worker record: {error}");
            }
            if notify_team
                && let Some(orchestration) = app.try_state::<Arc<super::service::Orchestration>>()
                && let Err(error) = orchestration.worker_status_changed(session)
            {
                log::warn!("Could not update an expired worker status: {error}");
            }
        }
        Err(error) => log::warn!("Could not close one-task host worker: {error}"),
    }
}

/// Never restore a worker that held temporary access in a previous app process.
pub(crate) fn restore_terminals(app: &AppHandle) -> Result<(), String> {
    let bots = app.state::<Arc<BotsRoot>>();
    let expired = execution_policy::one_task_sessions(&bots.0)?;
    app.state::<TerminalManager>().restore_excluding(&expired);
    close_one_task_workers(app, expired, false);
    Ok(())
}

pub(crate) fn close_one_task_workers_on_exit(app: &AppHandle) {
    let bots = app.state::<Arc<BotsRoot>>();
    if let Ok(sessions) = execution_policy::one_task_sessions(&bots.0) {
        close_one_task_workers(app, sessions, true);
    }
}

fn close_one_task_workers(app: &AppHandle, sessions: BTreeSet<String>, exiting: bool) {
    let terminals = app.state::<TerminalManager>();
    for id in sessions {
        if exiting {
            // Offline workers that were already excluded at startup remain excluded next time.
            if terminals.info(&id).is_ok() {
                close_expired_session(app, &id, false);
            }
        } else if terminals.is_remote_record(&id) {
            let app = app.clone();
            std::thread::spawn(move || close_expired_session(&app, &id, true));
        } else {
            close_expired_session(app, &id, true);
        }
    }
}

/// Characters of a prompt that must be on screen for it to count as drawn. A short start of it survives a screen that
/// wraps or boxes the input, where the whole text would not match.
const PROBE_CHARS: usize = 200;

/// Whether the start of `text` is on screen at least `times` times. Spaces are ignored, since a screen wraps lines.
pub fn drawn_at_least(screen: &str, text: &str, times: usize) -> bool {
    let squeezed = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    let probe: String = squeezed(text).chars().take(PROBE_CHARS).collect();
    !probe.is_empty() && squeezed(screen).matches(&probe).count() >= times
}

/// Shells whose command line reads `$(cat file)`, so the file's text is the agent's first message.
const POSIX_SHELLS: &[&str] = &["sh", "bash", "zsh", "dash", "ksh", "fish"];
/// PowerShell reads `$(Get-Content -Raw file)` the same way.
const POWERSHELLS: &[&str] = &["pwsh", "powershell"];

/// How an agent gets its first prompt, from the shell that types its start line. The shell reads the prompt file
/// into the agent's first message when it can. Otherwise, as cmd.exe must, the agent is told to read the file.
/// `shown` is what the agent draws in its input, and `echoed` says the typed line carries it too.
pub fn first_prompt_for(program: &str, path: &str, text: &str, windows: bool) -> FirstPrompt {
    let base = program.rsplit(['/', '\\']).next().unwrap_or(program);
    let name = base
        .strip_suffix(".exe")
        .unwrap_or(base)
        .to_ascii_lowercase();
    if !windows && POSIX_SHELLS.contains(&name.as_str()) {
        return FirstPrompt {
            argument: format!("\"$(cat {})\"", quote_for_shell(path, false)),
            shown: text.to_owned(),
            echoed: false,
            windows,
        };
    }
    if windows && POWERSHELLS.contains(&name.as_str()) {
        return FirstPrompt {
            argument: format!("\"$(Get-Content -Raw '{}')\"", path.replace('\'', "''")),
            shown: text.to_owned(),
            echoed: false,
            windows,
        };
    }
    let instruction = format!("Read {path} and follow the instructions in it.");
    FirstPrompt {
        argument: quote_for_shell(&instruction, windows),
        shown: instruction,
        echoed: true,
        windows,
    }
}

#[cfg(test)]
mod tests {
    use super::{HarnessId, drawn_at_least, first_prompt_for, last_pick};
    use crate::git::test_repository::{TestRepository, commit_file_in};
    use lynx_core::git::land::land_branch;

    #[test]
    fn a_worker_takes_the_last_agent_of_its_project_in_an_ssh_folder_too() {
        let pick = |folder: &str, agent: &str| (folder.to_owned(), agent.to_owned(), None);
        let picks = vec![
            pick("/other", "claude"),
            pick("lynx-ssh://b", "codex"),
            pick("lynx-ssh://a", "opencode"),
        ];
        // One project in two SSH folders, as Projects shows it.
        let project_of = |folder: &str| {
            Some(if folder.starts_with("lynx-ssh:") {
                "site".to_owned()
            } else {
                folder.to_owned()
            })
        };
        let last = last_pick(picks, "lynx-ssh://a", project_of);
        assert_eq!(last, Some((HarnessId::Codex, None)));
    }

    #[test]
    fn a_prompt_is_drawn_once_when_the_shell_reads_the_file_and_twice_when_the_line_echoes_it() {
        let text = "Escreva o guia.\nUse a seção de instalação.";
        let typed = "$ opencode --prompt \"$(cat '/tmp/p.md')\"\n";
        assert!(
            !drawn_at_least(typed, text, 1),
            "the typed line names the file, not the text"
        );

        let drawn = format!("{typed}Escreva o guia.\nUse a seção de instalação.");
        assert!(drawn_at_least(&drawn, text, 1));

        let echoed = "$ opencode --prompt 'Read /w/p.md and follow the instructions in it.'\n";
        let instruction = "Read /w/p.md and follow the instructions in it.";
        assert!(
            !drawn_at_least(echoed, instruction, 2),
            "the echo alone is not enough"
        );
        let shown = format!("{echoed}Read /w/p.md and follow the\ninstructions in it.");
        assert!(
            drawn_at_least(&shown, instruction, 2),
            "a line break does not hide it"
        );
    }

    #[test]
    fn a_posix_shell_reads_the_prompt_file_into_the_first_message() {
        let first = first_prompt_for("/bin/zsh", "/tmp/lynx-prompts/p.md", "Tarefa", false);

        assert_eq!(first.argument, "\"$(cat /tmp/lynx-prompts/p.md)\"");
        assert_eq!(first.shown, "Tarefa");
        assert!(!first.echoed);
    }

    #[test]
    fn powershell_reads_it_with_get_content_and_cmd_is_told_to_read_the_file() {
        let path = "C:\\Users\\Ana's\\lynx-prompts\\p.md";
        let pwsh = first_prompt_for(
            "C:\\Program Files\\PowerShell\\pwsh.exe",
            path,
            "Tarefa",
            true,
        );
        assert_eq!(
            pwsh.argument,
            "\"$(Get-Content -Raw 'C:\\Users\\Ana''s\\lynx-prompts\\p.md')\""
        );

        let cmd = first_prompt_for("cmd.exe", path, "Tarefa", true);
        assert_eq!(
            cmd.shown,
            format!("Read {path} and follow the instructions in it.")
        );
        assert!(cmd.echoed, "the typed line carries the instruction");
    }

    #[test]
    fn a_shell_nobody_listed_is_told_to_read_the_file() {
        let first = first_prompt_for("/usr/bin/tcsh", "/tmp/p.md", "Tarefa", false);

        assert_eq!(
            first.argument,
            "'Read /tmp/p.md and follow the instructions in it.'"
        );
        assert!(first.echoed);
    }

    #[test]
    fn landing_merges_a_clean_branch_and_undoes_one_that_conflicts() {
        let repo = TestRepository::new();
        let side = repo.path.with_file_name("side");
        repo.git(&[
            "worktree",
            "add",
            "-q",
            "-b",
            "task",
            &side.to_string_lossy(),
        ]);

        commit_file_in(&side, "new.txt", "from the worker\n", "worker work");
        std::fs::write(side.join("dirty.txt"), "x").expect("write");
        assert!(
            land_branch(&side, &repo.path)
                .expect_err("uncommitted work blocks landing")
                .to_string()
                .contains("uncommitted"),
        );
        std::fs::remove_file(side.join("dirty.txt")).expect("remove");

        let said = land_branch(&side, &repo.path).expect("a clean branch lands");
        assert_eq!(said, "merged task");
        assert!(repo.path.join("new.txt").exists());

        commit_file_in(&side, "README.md", "worker\n", "worker edit");
        commit_file_in(&repo.path, "README.md", "lead\n", "lead edit");
        let error = land_branch(&side, &repo.path).expect_err("a conflict is refused");
        assert!(error.to_string().contains("undone"), "{error}");
        assert!(
            repo.git(&["status", "--porcelain"]).trim().is_empty(),
            "the team's worktree is left as it was"
        );
    }
}

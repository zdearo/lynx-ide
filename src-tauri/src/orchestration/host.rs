//! The app's side of the orchestration: its terminals, worktrees, prompt files and settings, read
//! from the managed services when a call needs them.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::Duration;

use tauri::{AppHandle, Manager};
use tauri_specta::Event;

use crate::agents::activity::AgentStatus;
use crate::agents::agent_prompt_file;
use crate::agents::harness::HarnessId;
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
use crate::changes::turn_changes::{self, TurnChanges, TurnSnapshot, TurnWindow};
use crate::config::ConfigStore;
use crate::config::app_config::{AgentEffort, LaunchMode, OrchestrationConfig};
use crate::git::git_command::git;
use crate::remote::worker_stream::{Update, WorkerStreams};
use crate::remote::workspace_view::{info as remote_worktree, worktree_id_for_key};
use crate::remote::{RemoteState, RemoteWorkspace, hosts::RemoteHost, worker};
use crate::team::team_events::TeamChanged;
use crate::team::team_model::Outcome;
use crate::team::team_service::TeamService;
use crate::terminal::Shell;
use crate::terminal::pasted_text::as_paste;
use crate::terminal::session_members::Owner;
use crate::terminal::terminal_manager::TerminalManager;
use crate::terminal::terminal_session::TerminalInfo;
use crate::workspace::workspace_events::WorktreeCreated;
use crate::workspace::workspace_service::WorkspaceService;

use super::agent_wake::{AgentWakes, free_to_type, type_and_submit};
use super::service::{FirstPrompt, Orchestration, WorkerHost, quote_for_shell};

/// How often, and how many times, a worker's screen is looked at for its prompt before giving up (30 s).
const SUBMIT_POLL: Duration = Duration::from_millis(500);
const SUBMIT_TRIES: u32 = 60;

/// Workers are terminals of the app, in worktrees of the app's projects.
pub struct AppWorkers {
    app: AppHandle,
    config: Arc<ConfigStore>,
    remote_workers: Arc<Mutex<HashMap<String, ConnectedWorker>>>,
    one_task_workers: Mutex<HashMap<String, String>>,
    worker_streams: Arc<WorkerStreams>,
}

#[derive(Clone)]
struct ConnectedWorker {
    alias: String,
    host_id: String,
    worktree: String,
    run: String,
    harness: HarnessId,
    relaying: bool,
    latest_hook: Arc<Mutex<Option<serde_json::Value>>>,
}

impl AppWorkers {
    pub fn new(app: AppHandle, config: Arc<ConfigStore>) -> Self {
        Self {
            app,
            config,
            remote_workers: Default::default(),
            one_task_workers: Default::default(),
            worker_streams: Default::default(),
        }
    }

    fn terminals(&self) -> tauri::State<'_, TerminalManager> {
        self.app.state::<TerminalManager>()
    }
}

fn remote_target(
    app: &AppHandle,
    worktree: &str,
) -> Result<Option<(RemoteHost, RemoteWorkspace)>, String> {
    if worktree_id_for_key(worktree)?.is_none() {
        return Ok(None);
    }
    app.try_state::<Arc<RemoteState>>()
        .ok_or_else(|| "SSH worktrees are unavailable.".to_owned())?
        .workspace_for_key(worktree)
}

fn relay_worker(
    app: &AppHandle,
    sessions: &Mutex<HashMap<String, ConnectedWorker>>,
    streams: &WorkerStreams,
    connection: &ConnectedWorker,
    session: &str,
) {
    use super::service::OrchestrationError;

    let Ok(Some((host, workspace))) = remote_target(app, &connection.worktree) else {
        return;
    };
    if host.id != connection.host_id || host.alias != connection.alias {
        return;
    }
    let subscription =
        match streams.subscribe(&host.id, &host.alias, &connection.run, workspace.checkout) {
            Ok(subscription) => subscription,
            Err(error) => {
                log::warn!("could not subscribe to SSH worker events: {error}");
                return;
            }
        };
    let mut cleanup = false;
    'relay: while let Some(terminals) = app.try_state::<TerminalManager>() {
        let Some(orchestration) = app.try_state::<Arc<Orchestration>>() else {
            break;
        };
        let active = || {
            sessions
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .contains_key(session)
                && terminals
                    .info(session)
                    .is_ok_and(|info| info.worktree_path == connection.worktree)
                && orchestration.owns_worker_session(session, &connection.worktree)
                && remote_target(app, &connection.worktree).is_ok_and(|target| {
                    target.is_some_and(|(host, _)| {
                        host.id == connection.host_id && host.alias == connection.alias
                    })
                })
        };
        if !active() {
            break;
        }
        let mut batch = match subscription.recv_timeout(Duration::from_secs(4)) {
            Ok(Update::Batch(batch)) => batch,
            Ok(Update::Rejected) => {
                log::warn!("the SSH host rejected the worker event subscription");
                break;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        if !active() {
            break;
        }
        let deliver = |payload: serde_json::Value| {
            let mut latest = connection
                .latest_hook
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            *latest = Some(payload.clone());
            let _ = terminals.remote_agent_event(session, connection.harness, payload);
        };
        if let Some(payload) = batch.latest_hook.take() {
            deliver(payload);
        }
        for frame in std::mem::take(&mut batch.events) {
            if !active() {
                break 'relay;
            }
            match frame.event {
                worker::WorkerEvent::Hook { payload } => deliver(payload),
                worker::WorkerEvent::Report { outcome, summary } => {
                    if let Some(outcome) = Outcome::parse(&outcome)
                        && let Err(error) =
                            orchestration.report_ssh_worker(session, outcome, &summary, frame.id)
                    {
                        match error {
                            OrchestrationError::Disabled
                            | OrchestrationError::Database(_)
                            | OrchestrationError::Team(_) => {
                                // Dropping the batch returns only the cursor
                                // we durably applied, so this event can retry.
                                std::thread::sleep(Duration::from_secs(2));
                                continue 'relay;
                            }
                            _ => log::warn!("an SSH worker report was refused: {error}"),
                        }
                    }
                }
                worker::WorkerEvent::Exit { code } => {
                    if let Err(error) = orchestration.remote_worker_exited(session, code) {
                        log::warn!("could not record an SSH worker exit: {error}");
                        std::thread::sleep(Duration::from_secs(2));
                        continue 'relay;
                    }
                    deliver(worker::exit_hook(connection.harness));
                    cleanup = true;
                    break 'relay;
                }
            }
            batch.acknowledge(frame.id);
        }
    }
    drop(subscription);
    if cleanup {
        worker::remove(&connection.alias, &connection.run);
    }
}

impl WorkerHost for AppWorkers {
    fn settings(&self) -> OrchestrationConfig {
        self.config.config().orchestration
    }

    fn notify(&self, session: &str) {
        let Ok(key) = session.parse::<SessionKey>() else {
            // An agent orchestrator is woken through its terminal, once it is idle.
            if let Some(wakes) = self.app.try_state::<Arc<AgentWakes>>() {
                wakes.note(session);
            }
            return;
        };
        let chat = Arc::clone(&*self.app.state::<Arc<BotChat>>());
        chat.wake_reports(&key);
        BotChat::kick(chat, key);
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
        if let Some((host, source)) = remote_target(&self.app, from)? {
            let state = self.app.state::<Arc<RemoteState>>();
            let catalogs = workspace.list_repos().map_err(|err| err.to_string())?;
            let repo = state
                .project_id_for_worktree(from, &catalogs)?
                .ok_or("The SSH worktree no longer belongs to a registered project.")?;
            let saved = state.create_worker_worktree(&host, source, name)?;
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
        harness: HarnessId,
        unattended: bool,
        effort: Option<AgentEffort>,
    ) -> String {
        let config = self.config.config();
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
        if !settings.projects.iter().any(|grant| grant.id == project_id) {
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
        let target = remote_target(&self.app, worktree)?;
        let Some(bot) = bot_of_session(coordinator) else {
            return Ok(());
        };
        let workspace = self.app.state::<WorkspaceService>();
        let repo = if target.is_some() {
            let local = workspace.list_repos().map_err(|err| err.to_string())?;
            self.app
                .state::<Arc<RemoteState>>()
                .project_id_for_worktree(worktree, &local)?
        } else {
            workspace.repo_id_of_worktree(worktree)
        };
        let chat = self.app.state::<Arc<BotChat>>();
        let has = |grants: Vec<crate::bots::bot_access::Grant>| {
            repo.as_ref()
                .is_some_and(|repo| grants.iter().any(|grant| grant.id == *repo))
        };
        // Reading and launching workers are separate grants: the read grant alone
        // never starts a (possibly unattended, YOLO) worker. Worktree mode keeps its
        // own host checks in `worker_access`, on top of this gate.
        let reads = chat.grants(&bot).is_ok_and(has);
        let launches = chat.worker_grants(&bot).is_ok_and(has);
        if reads && launches {
            Ok(())
        } else if reads {
            Err("Você já pode ler este projeto, mas ainda não pode lançar workers nele. Peça à pessoa com bot_request, kind \"workers\" e o projeto em items; explique que precisa coordenar workers (lançar agentes) nesse projeto.".to_owned())
        } else {
            Err("Você ainda não tem acesso a este projeto. Peça à pessoa com bot_request, kind \"project\" e o projeto em items; explique que precisa ler esse projeto.".to_owned())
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
        let bots = self.app.state::<Arc<BotsRoot>>();
        if execution_policy::mode_for(&bots.0, &bot)? == ExecutionMode::Legacy {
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
        if remote_target(&self.app, worktree)?.is_some() {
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

    fn bind_one_task_session(&self, session: &str, caller: &str) -> Result<(), String> {
        let bots = self.app.state::<Arc<BotsRoot>>();
        execution_policy::set_one_task_session(&bots.0, session, true)?;
        self.one_task_workers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(session.to_owned(), caller.to_owned());
        Ok(())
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
        if self
            .one_task_workers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(session)
            .is_some()
        {
            let app = self.app.clone();
            let session = session.to_owned();
            let remote = self
                .remote_workers
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&session);
            std::thread::spawn(move || {
                close_expired_session(&app, &session);
                if let Some(remote) = remote {
                    worker::remove(&remote.alias, &remote.run);
                }
            });
        }
    }

    fn send(&self, session: &str, text: &str) -> Result<(), String> {
        type_and_submit(&self.terminals(), session, text).map_err(|error| error.to_string())
    }

    fn ready_for_input(&self, session: &str) -> bool {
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
        type_and_submit(&self.terminals(), session, &as_paste(text))
            .map_err(|error| error.to_string())
    }

    fn land(&self, from: &str, into: &str) -> Result<String, String> {
        match (remote_target(&self.app, from)?, remote_target(&self.app, into)?) {
            (None, None) => land_branch(Path::new(from), Path::new(into)),
            (Some((from_host, from)), Some((into_host, into))) if from_host.id == into_host.id => {
                worker::land(&from_host.alias, &from.checkout, &into.checkout)
            }
            _ => Err("Land the worker on its own host and repository first. Lynx will not copy changes between hosts.".to_owned()),
        }
    }

    fn start(&self, member_id: &str, worktree: &str, command: &str) -> Result<String, String> {
        if remote_target(&self.app, worktree)?.is_some() {
            return Err("An SSH worker must have a registered host-side launch bundle.".to_owned());
        }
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

    fn remote_agent_available(
        &self,
        worktree: &str,
        harness: HarnessId,
    ) -> Result<Option<()>, String> {
        remote_target(&self.app, worktree)?
            .map(|(host, workspace)| worker::check(&host.alias, &workspace.checkout, harness))
            .transpose()
    }

    fn start_remote(
        &self,
        member_id: &str,
        worktree: &str,
        launch: worker::WorkerLaunch<'_>,
    ) -> Result<Option<String>, String> {
        let Some((host, workspace)) = remote_target(&self.app, worktree)? else {
            return Ok(None);
        };
        let harness = launch.harness;
        let mode = if launch.unattended {
            LaunchMode::Yolo
        } else {
            self.config.config().agents.launch_mode
        };
        let bundle = worker::prepare(&host.alias, &workspace.checkout, launch, mode)?;
        let command = quote_for_shell(&bundle.command, false);
        match self.terminals().create(
            worktree,
            Some(&command),
            120,
            32,
            Owner::Member(member_id.to_owned()),
        ) {
            Ok(info) => {
                self.remote_workers
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(
                        info.id.clone(),
                        ConnectedWorker {
                            alias: host.alias,
                            host_id: host.id,
                            worktree: worktree.to_owned(),
                            run: bundle.run,
                            harness,
                            relaying: false,
                            latest_hook: Default::default(),
                        },
                    );
                Ok(Some(info.id))
            }
            Err(error) => {
                worker::remove(&host.alias, &bundle.run);
                Err(error.to_string())
            }
        }
    }

    fn worker_connected(&self, session: &str) {
        let workers = Arc::clone(&self.remote_workers);
        let connection = {
            let mut pool = workers.lock().unwrap_or_else(PoisonError::into_inner);
            pool.get_mut(session)
                .filter(|worker| !worker.relaying)
                .map(|worker| {
                    worker.relaying = true;
                    worker.clone()
                })
        };
        if let Some(connection) = connection {
            let app = self.app.clone();
            let session = session.to_owned();
            let streams = Arc::clone(&self.worker_streams);
            std::thread::spawn(move || {
                relay_worker(&app, &workers, &streams, &connection, &session);
                workers
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .remove(&session);
            });
        }
    }

    fn restore_remote_worker(&self, info: &TerminalInfo, harness: HarnessId) {
        let Some(run) = info
            .command
            .as_deref()
            .and_then(|line| worker::recorded_run(line, harness))
        else {
            return;
        };
        let Ok(Some((host, _))) = remote_target(&self.app, &info.worktree_path) else {
            return;
        };
        let latest = self
            .remote_workers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(info.id.clone())
            .or_insert_with(|| ConnectedWorker {
                alias: host.alias,
                host_id: host.id,
                worktree: info.worktree_path.clone(),
                run,
                harness,
                relaying: false,
                latest_hook: Default::default(),
            })
            .latest_hook
            .clone();
        // A living relay remembers its last hook even after the outbox ACK
        // removed it. Reattach to the new monitor immediately if possible.
        if let Some(payload) = latest
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
        {
            let _ = self
                .terminals()
                .remote_agent_event(&info.id, harness, payload);
        }
        self.worker_connected(&info.id);
    }

    fn running(&self, session: &str) -> bool {
        self.terminals().info(session).is_ok_and(|info| {
            info.running || (info.restorable && info.worktree_path.starts_with("lynx-ssh:"))
        })
    }

    fn begin_turn(&self, worktree: &str) -> Result<TurnSnapshot, String> {
        if let Some((host, source)) = remote_target(&self.app, worktree)? {
            return worker::begin_turn(&host.alias, &source.checkout);
        }
        turn_changes::capture(Path::new(worktree), &BTreeSet::new())
            .map_err(|error| error.to_string())
    }

    fn end_turn(
        &self,
        worktree: &str,
        begin: &TurnSnapshot,
        window: TurnWindow,
    ) -> Result<TurnChanges, String> {
        if let Some((host, source)) = remote_target(&self.app, worktree)? {
            return worker::end_turn(&host.alias, &source.checkout, begin, window);
        }
        turn_changes::summarize(Path::new(worktree), begin, window)
            .map_err(|error| error.to_string())
    }

    fn work_session(&self, session: &str, worktree: &str) -> super::bot_work::WorkSessionState {
        use super::bot_work::WorkSessionState;
        let Ok(info) = self.terminals().info(session) else {
            return WorkSessionState::Unknown;
        };
        if info.worktree_path != worktree {
            return WorkSessionState::Unknown;
        }
        if info.running {
            WorkSessionState::Connected(info.agent_status)
        } else if info.restorable && worktree.starts_with("lynx-ssh:") {
            WorkSessionState::Disconnected
        } else {
            WorkSessionState::Ended
        }
    }

    fn status(&self, session: &str) -> Option<AgentStatus> {
        self.terminals()
            .info(session)
            .ok()
            .and_then(|info| info.agent_status)
    }

    fn output(&self, session: &str) -> Result<String, String> {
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
        self.one_task_workers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(session);
        let is_remote = self
            .terminals()
            .info(session)
            .is_ok_and(|info| info.worktree_path.starts_with("lynx-ssh:"));
        // Closed, not only ended: the session leaves the list and the screen drops its tab.
        if let Err(error) = self.terminals().close_and_announce(session) {
            return if is_remote {
                Err(error.to_string())
            } else {
                Ok(())
            };
        }
        let remote = self
            .remote_workers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(session);
        let bots = self.app.state::<Arc<BotsRoot>>();
        let _ = execution_policy::set_one_task_session(&bots.0, session, false);
        if let Some(remote) = remote {
            std::thread::spawn(move || worker::remove(&remote.alias, &remote.run));
        }
        Ok(())
    }
}

fn close_expired_session(app: &AppHandle, session: &str) {
    match app.state::<TerminalManager>().close_and_announce(session) {
        Ok(()) | Err(crate::terminal::TerminalError::NotFound(_)) => {
            let bots = app.state::<Arc<BotsRoot>>();
            let _ = execution_policy::set_one_task_session(&bots.0, session, false);
        }
        Err(error) => log::warn!("Could not close one-task host worker: {error}"),
    }
}

/// Expire previous one-task authorizations before accepting new agent work.
pub(crate) fn close_expired_one_task_workers(app: &AppHandle) {
    let bots = app.state::<Arc<BotsRoot>>();
    let Ok(sessions) = execution_policy::one_task_sessions(&bots.0) else {
        return;
    };
    // The application must not wait on offline SSH hosts to display its window.
    let terminal = app.state::<TerminalManager>();
    let local: HashSet<String> = terminal
        .list()
        .into_iter()
        .filter(|info| worktree_id_for_key(&info.worktree_path).is_ok_and(|id| id.is_none()))
        .map(|info| info.id)
        .collect();
    for id in sessions {
        if local.contains(&id) {
            close_expired_session(app, &id);
        } else {
            let handle = app.clone();
            std::thread::spawn(move || close_expired_session(&handle, &id));
        }
    }
}

/// Merges the branch checked out in `from` into the one in `into`. Both worktrees must be clean, so no work is lost
/// or mixed in, and a merge that stops is aborted so `into` is left as it was.
fn land_branch(from: &Path, into: &Path) -> Result<String, String> {
    let ensure_clean = |path: &Path, who: &str| -> Result<(), String> {
        let status = git(path)
            .args(["status", "--porcelain"])
            .run()
            .map_err(|error| error.to_string())?;
        if status.trim().is_empty() {
            Ok(())
        } else {
            Err(format!(
                "{who} has uncommitted changes: they must be committed before landing"
            ))
        }
    };
    ensure_clean(from, "the worker's worktree")?;
    ensure_clean(into, "the team's worktree")?;
    let branch = git(from)
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .run()
        .map_err(|error| error.to_string())?;
    let branch = branch.trim();
    if branch == "HEAD" {
        return Err(
            "the worker's worktree is not on a branch, so there is nothing to merge".to_owned(),
        );
    }
    match git(into)
        .args(["merge", "--no-ff", "--no-edit", branch])
        .run()
    {
        Ok(_) => Ok(format!("merged {branch}")),
        Err(error) => {
            let _ = git(into).args(["merge", "--abort"]).run();
            Err(format!(
                "merging {branch} did not go cleanly and was undone: {error}"
            ))
        }
    }
}

/// The text a screen shows, without the escape sequences that move the cursor or colour it.
pub fn visible_text(data: &str) -> String {
    let mut out = String::with_capacity(data.len());
    let mut chars = data.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            if c == '\r' || c == '\n' || c == '\t' || !c.is_control() {
                out.push(c);
            }
            continue;
        }
        match chars.next() {
            // Control sequence: parameters, then one final byte between @ and ~.
            Some('[') => {
                for next in chars.by_ref() {
                    if ('\u{40}'..='\u{7e}').contains(&next) {
                        break;
                    }
                }
            }
            // Operating system command: ends at BEL or at ESC \.
            Some(']') => {
                while let Some(next) = chars.next() {
                    if next == '\u{7}' {
                        break;
                    }
                    if next == '\u{1b}' {
                        chars.next();
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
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
        };
    }
    if windows && POWERSHELLS.contains(&name.as_str()) {
        return FirstPrompt {
            argument: format!("\"$(Get-Content -Raw '{}')\"", path.replace('\'', "''")),
            shown: text.to_owned(),
            echoed: false,
        };
    }
    let instruction = format!("Read {path} and follow the instructions in it.");
    FirstPrompt {
        argument: quote_for_shell(&instruction, windows),
        shown: instruction,
        echoed: true,
    }
}

#[cfg(test)]
mod tests {
    use super::{drawn_at_least, first_prompt_for, land_branch, visible_text};
    use crate::git::test_repository::{TestRepository, commit_file_in};

    #[test]
    fn escape_sequences_are_dropped_and_the_text_kept() {
        assert_eq!(visible_text("\u{1b}[31mred\u{1b}[0m text"), "red text");
        assert_eq!(visible_text("\u{1b}]0;title\u{7}line\r\n"), "line\r\n");
        assert_eq!(visible_text("a\u{7}b"), "ab", "a bell is not text");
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
                .contains("uncommitted"),
        );
        std::fs::remove_file(side.join("dirty.txt")).expect("remove");

        let said = land_branch(&side, &repo.path).expect("a clean branch lands");
        assert_eq!(said, "merged task");
        assert!(repo.path.join("new.txt").exists());

        commit_file_in(&side, "README.md", "worker\n", "worker edit");
        commit_file_in(&repo.path, "README.md", "lead\n", "lead edit");
        let error = land_branch(&side, &repo.path).expect_err("a conflict is refused");
        assert!(error.contains("undone"), "{error}");
        assert!(
            repo.git(&["status", "--porcelain"]).trim().is_empty(),
            "the team's worktree is left as it was"
        );
    }
}

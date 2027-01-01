use crate::unix_secs::UnixSecs;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::team::role_catalog::{RoleScope, TeamRoleProfile, managed_id};
use crate::workspace::{workspace_service::WorkspaceService, worktree_target::WorktreeTarget};
use lynx_core::agents::startup_context::{self, RoleContext, StartupContext};
use lynx_pty_daemon::message::PendingEvent;

use lynx_pty_daemon::message::Request;

use crate::agents::activity::AgentStatus;
use crate::agents::agent_monitor::{self, AgentInput};
use crate::agents::codex_app_server;
use crate::agents::harness::{
    HarnessId, harness_for_command, harness_name, harness_named, resume_arguments,
};
use crate::agents::hook_hub::HookHub;
use crate::agents::launch_line::launch_line;
use crate::browser::{PageOwner, SessionOwners};
use crate::config::app_config::LaunchMode;
use crate::persistence::{AppDatabase, TerminalSessionRecord};
use crate::remote::{RemoteState, server_connection::Endpoint};

use super::daemon_host::{DaemonHost, DaemonState, DaemonStatus};
use super::remote_pty;
use super::session_members::{Owner, SessionMembers};
use super::session_records::SessionRecordSink;
use super::shell_resolution::Shell;
use super::ssh_workspace::{self, LaunchTarget, RemoteTerminal};
use super::terminal_error::TerminalError;
use super::terminal_events::TerminalEventSink;
use super::terminal_session::{
    SpawnRequest, TerminalInfo, TerminalSession, TerminalSnapshot, check_request,
};

/// All live terminal sessions. Sessions stay listed after their process exits,
/// so the last output remains readable until the view closes them.
#[derive(Clone)]
pub struct TerminalManager {
    inner: Arc<Inner>,
}

/// Resolved on every new terminal, so a changed setting applies without a restart.
pub type ShellProvider = Arc<dyn Fn() -> Shell + Send + Sync>;

struct Inner {
    shell: ShellProvider,
    /// Where events go: straight to the screen, or through the database record first.
    sink: Arc<dyn TerminalEventSink>,
    hooks: HookHub,
    remote: OnceLock<Arc<RemoteState>>,
    workspace: OnceLock<WorkspaceService>,
    /// Serialize create/reconnect/close and exit for the same SSH transport ID.
    ssh_lifecycle: Mutex<BTreeMap<String, Weak<Mutex<()>>>>,
    codex_runtime: Arc<OnceLock<codex_app_server::Runtime>>,
    hook_targets: OnceLock<crate::agents::hook_targets::HookTargets>,
    /// The team, which holds each session's member. Set once the app builds the team.
    members: Arc<OnceLock<Arc<dyn SessionMembers>>>,
    owners: SessionOwners,
    /// Runs sessions in the PTY daemon when it is on; sessions run in the app otherwise.
    daemon: Option<DaemonHost>,
    database: Option<Arc<AppDatabase>>,
    /// Whether closing the app leaves the daemon's sessions running for the next start.
    keep_on_exit: AtomicBool,
    sessions: Mutex<BTreeMap<String, Arc<TerminalSession>>>,
    /// Sessions the app stopped with, listed but not running until the person restores them.
    restorable: Mutex<BTreeMap<String, TerminalSessionRecord>>,
}

impl TerminalManager {
    pub fn new(
        shell: ShellProvider,
        sink: Arc<dyn TerminalEventSink>,
        hooks: HookHub,
        owners: SessionOwners,
        daemon: Option<DaemonHost>,
        database: Option<Arc<AppDatabase>>,
    ) -> Self {
        let codex_runtime = Arc::new(OnceLock::new());
        let sink = match &database {
            Some(database) => Arc::new(SessionRecordSink::new(
                sink,
                Arc::clone(database),
                Arc::clone(&codex_runtime),
            )) as Arc<dyn TerminalEventSink>,
            None => sink,
        };
        Self {
            inner: Arc::new(Inner {
                shell,
                sink,
                hooks,
                remote: OnceLock::new(),
                workspace: OnceLock::new(),
                ssh_lifecycle: Mutex::new(BTreeMap::new()),
                codex_runtime,
                hook_targets: OnceLock::new(),
                members: Arc::new(OnceLock::new()),
                owners,
                daemon,
                database,
                keep_on_exit: AtomicBool::new(false),
                sessions: Mutex::new(BTreeMap::new()),
                restorable: Mutex::new(BTreeMap::new()),
            }),
        }
    }

    /// Resolve SSH worktree identities before the first session is created/restored.
    pub fn enable_remote_workspaces(&self, state: Arc<RemoteState>) {
        let _ = self.inner.remote.set(state);
    }

    pub fn enable_startup_role_catalog(&self, workspace: WorkspaceService) {
        let _ = self.inner.workspace.set(workspace);
    }

    pub fn enable_startup_skill_lookup(&self, hooks: crate::agents::hook_targets::HookTargets) {
        let _ = self.inner.hook_targets.set(hooks);
    }

    pub fn enable_codex_app_server(&self, runtime: codex_app_server::Runtime) {
        let _ = self.inner.codex_runtime.set(runtime);
    }

    /// Lets the team hold the sessions. Set once, before the sessions are restored.
    pub fn set_session_members(&self, members: Arc<dyn SessionMembers>) {
        let _ = self.inner.members.set(members);
    }

    pub fn create(
        &self,
        worktree_path: &str,
        command: Option<&str>,
        cols: u16,
        rows: u16,
        owner: Owner,
    ) -> Result<TerminalInfo, TerminalError> {
        self.create_with_id(
            uuid::Uuid::new_v4().to_string(),
            worktree_path,
            command,
            (cols, rows),
            owner,
        )
    }

    pub(crate) fn create_with_id(
        &self,
        id: String,
        worktree_path: &str,
        command: Option<&str>,
        (cols, rows): (u16, u16),
        owner: Owner,
    ) -> Result<TerminalInfo, TerminalError> {
        let _workspace_lease = self.reserve_ssh_worktree(worktree_path)?;
        let target = ssh_workspace::resolve(
            self.inner.remote.get().map(Arc::as_ref),
            worktree_path,
            &id,
            || (self.inner.shell)(),
        )?;
        let command = command.map(str::trim).filter(|command| !command.is_empty());
        let gate = self.ssh_lifecycle(&id);
        let _ssh_lifecycle = if matches!(target, LaunchTarget::Ssh(_)) {
            if owner == Owner::None {
                return Err(TerminalError::Refused(
                    "An SSH terminal must belong to a persistent Team member".to_owned(),
                ));
            }
            if !(1..=4096).contains(&cols) || !(1..=4096).contains(&rows) {
                return Err(TerminalError::InvalidSize);
            }
            if command.is_some_and(|line| line.len() > 2048 || line.chars().any(char::is_control)) {
                return Err(TerminalError::Refused(
                    "Run commands longer than 2048 bytes or containing control characters in the SSH shell"
                        .to_owned(),
                ));
            }
            Some(gate.lock().unwrap_or_else(PoisonError::into_inner))
        } else {
            None
        };
        let harness = command.and_then(harness_for_command);
        let startup = self.check_startup_target(
            self.startup_context(&owner, harness, worktree_path)?,
            &target,
        )?;
        // A bot's command is kept in the bot's own registry, which the app forgets at quit, so it is not recorded.
        if owner != Owner::None {
            // Recorded before the process starts, so an agent that names its conversation at once finds it.
            self.record_new(&id, worktree_path, harness, command, target.shell_name());
            if matches!(target, LaunchTarget::Ssh(_)) && self.read_record(&id).is_none() {
                return Err(TerminalError::Refused(
                    "Could not save the SSH terminal identity; nothing was started.".to_owned(),
                ));
            }
        }
        if let Err(error) = self.claim(&id, worktree_path, harness, &owner) {
            self.record_ended(&id);
            return Err(error);
        }
        let result = match &target {
            LaunchTarget::Local(_) => self.launch(
                &id,
                worktree_path,
                command,
                &target,
                (cols, rows),
                None,
                startup,
            ),
            LaunchTarget::Ssh(ssh) => self.launch_over_ssh(
                &id,
                worktree_path,
                command,
                ssh,
                false,
                (cols, rows),
                startup,
            ),
        };
        result.inspect_err(|_| {
            // A member made for this session has nothing to show without it.
            if owner == Owner::Loose {
                self.dismiss_holder(&id);
            }
            self.record_ended(&id);
        })
    }

    fn reserve_ssh_worktree(
        &self,
        key: &str,
    ) -> Result<Option<crate::remote::workspace_view::SshTerminalReservation<'_>>, TerminalError>
    {
        if crate::remote::workspace_view::worktree_id_for_key(key)
            .map_err(TerminalError::Refused)?
            .is_none()
        {
            return Ok(None);
        }
        let remote =
            self.inner.remote.get().ok_or_else(|| {
                TerminalError::Refused("SSH worktrees are not available".to_owned())
            })?;
        remote
            .reserve_ssh_terminal(key)
            .map(Some)
            .map_err(TerminalError::Refused)
    }

    fn ssh_lifecycle(&self, id: &str) -> Arc<Mutex<()>> {
        let mut gates = self
            .inner
            .ssh_lifecycle
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(gate) = gates.get(id).and_then(Weak::upgrade) {
            return gate;
        }
        gates.retain(|_, previous| previous.strong_count() != 0);
        let gate = Arc::new(Mutex::new(()));
        gates.insert(id.to_owned(), Arc::downgrade(&gate));
        gate
    }

    fn startup_context(
        &self,
        owner: &Owner,
        harness: Option<HarnessId>,
        execution: &str,
    ) -> Result<Option<StartupContext>, TerminalError> {
        if owner == &Owner::None {
            return Ok(None);
        }
        if !harness.is_some_and(startup_context::supported) {
            if let (Owner::Member(member), Some(db)) = (owner, &self.inner.database)
                && db
                    .approved_role(member)
                    .map_err(|error| TerminalError::Refused(error.to_string()))?
                    .is_some()
            {
                return Err(TerminalError::Refused(
                    "This agent does not support the selected startup role. Use Claude Code or clear the role in Agent settings."
                        .to_owned(),
                ));
            }
            return Ok(None);
        }
        let mut context = StartupContext {
            node_name: None,
            team: None,
            role: None,
        };
        if let Owner::Member(member_id) = owner {
            let Some((name, team)) = self
                .inner
                .members
                .get()
                .and_then(|members| members.launch_member(member_id))
            else {
                return Ok(Some(context));
            };
            context.node_name = Some(name);
            // Team has no user-editable title separate from its worktree. Avoid leaking paths or registry UUIDs.
            context.team = Some("Team".to_owned());
            if let Some(db) = &self.inner.database
                && let Some((id, approved)) = db
                    .approved_role(member_id)
                    .map_err(|error| TerminalError::Refused(error.to_string()))?
            {
                let remote = self.inner.remote.get().map(Arc::as_ref);
                let unavailable = || {
                    TerminalError::Refused(
                    "The selected role isn't available here. Reopen Agent settings to review or clear it.".to_owned()
                )
                };
                let profile: TeamRoleProfile = if managed_id(&id) {
                    let workspace = self.inner.workspace.get().ok_or_else(unavailable)?;
                    let project = workspace
                        .role_project_id(remote, &team)
                        .map_err(|_| unavailable())?;
                    let role = db
                        .catalog_role(project.as_deref(), &id)
                        .map_err(|_| unavailable())?
                        .ok_or_else(unavailable)?;
                    if matches!(role.scope, RoleScope::Project)
                        && execution != team
                        && workspace
                            .role_project_id(remote, execution)
                            .map_err(|_| unavailable())?
                            != project
                    {
                        return Err(unavailable());
                    }
                    role
                } else {
                    let target = WorktreeTarget::from_key(
                        remote,
                        &team,
                        "SSH worktree is unavailable. Reopen Agent settings to check its role.",
                    )
                    .map_err(TerminalError::Refused)?;
                    target.role_profile(id).map_err(|_| unavailable())?.into()
                };
                if profile.revision != approved {
                    return Err(TerminalError::Refused(
                        "The selected role changed. Review it again in Agent settings before starting the session.".to_owned()
                    ));
                }
                context.role = Some(RoleContext {
                    label: profile.name,
                    instructions: profile.instructions,
                });
            }
        } else {
            context.node_name = harness
                .map(crate::agents::harness::harness_label)
                .map(str::to_owned);
        }
        Ok(Some(context))
    }

    fn check_startup_target(
        &self,
        startup: Option<StartupContext>,
        target: &LaunchTarget,
    ) -> Result<Option<StartupContext>, TerminalError> {
        if matches!(target, LaunchTarget::Ssh(_)) {
            return Ok(startup); // The SSH host verifies its own hook, never the desktop's.
        }
        let available = self.inner.hooks.status().listening
            && self
                .inner
                .hook_targets
                .get()
                .is_some_and(|targets| targets.has_startup_hook(HarnessId::Claude));
        if available {
            return Ok(startup);
        }
        if startup
            .as_ref()
            .is_some_and(|startup| startup.role.is_some())
        {
            return Err(TerminalError::Refused(
                "Enable Claude Code hooks in Lynx Settings → Agents before starting with a role, or clear the role."
                    .to_owned(),
            ));
        }
        Ok(None)
    }

    /// Gives the session to its member before its process starts, so a refused member starts nothing.
    fn claim(
        &self,
        id: &str,
        worktree_path: &str,
        harness: Option<HarnessId>,
        owner: &Owner,
    ) -> Result<(), TerminalError> {
        let members = || {
            self.inner
                .members
                .get()
                .ok_or_else(|| TerminalError::Refused("the team is not ready".to_owned()))
        };
        match owner {
            Owner::None => Ok(()),
            Owner::Member(member) => {
                let members = members()?;
                if worktree_path.starts_with("lynx-ssh:") {
                    members.attach_in_ssh_worktree(member, id, worktree_path)
                } else {
                    members.attach(member, id)
                }
                .map_err(TerminalError::Refused)
            }
            Owner::Loose => members()?
                .adopt(id, worktree_path, harness)
                .map_err(TerminalError::Refused),
        }
    }

    /// Dismisses the member a session belongs to. The session is already gone, so a failure is only logged.
    fn dismiss_holder(&self, id: &str) {
        if let Some(members) = self.inner.members.get()
            && let Err(error) = members.dismiss_holder(id)
        {
            log::error!("could not dismiss the member of session {id}: {error}");
        }
    }

    /// Gives a session that the app shows or can restore a member, when no member holds it yet.
    fn ensure_member(&self, id: &str, worktree_path: &str, harness: Option<&str>) {
        let Some(members) = self.inner.members.get() else {
            return;
        };
        let harness = harness.and_then(harness_named);
        if let Err(error) = members.adopt(id, worktree_path, harness) {
            log::error!("could not give session {id} a member: {error}");
        }
    }

    /// Starts the monitor and the process of a session under `id`. The caller keeps the record:
    /// a failed start is ended there, and a restored one stays as it was until it starts.
    #[allow(clippy::too_many_arguments)]
    fn launch(
        &self,
        id: &str,
        worktree_path: &str,
        command: Option<&str>,
        target: &LaunchTarget,
        (cols, rows): (u16, u16),
        resume_id: Option<&str>,
        startup: Option<StartupContext>,
    ) -> Result<TerminalInfo, TerminalError> {
        let LaunchTarget::Local(shell) = target else {
            return Err(TerminalError::Refused(
                "Expected a local terminal".to_owned(),
            ));
        };
        let harness = command.and_then(harness_for_command);
        // Set before anything below can fail, so each error path must remove it again.
        self.inner.owners.set(
            id,
            PageOwner::Workspace {
                worktree_path: worktree_path.to_owned(),
            },
        );
        // Every session is followed, so an agent started by hand in a shell is recognised too.
        let monitor = match agent_monitor::start(id, harness, Arc::clone(&self.inner.sink)) {
            Ok(monitor) => monitor,
            Err(error) => {
                self.inner.owners.remove(id);
                return Err(error);
            }
        };
        let mut env = self.inner.hooks.session_env(id);
        if let Some(daemon) = &self.inner.daemon {
            // A hook that finds the app closed leaves its event with this folder's daemon.
            env.push((
                lynx_pty_daemon::client::DIR_ENV.to_owned(),
                daemon.dir().to_string_lossy().into_owned(),
            ));
        }

        let managed = self.inner.codex_runtime.get().and_then(|runtime| {
            let line = runtime.launch_line(command?)?;
            let file = runtime.endpoint_file(id)?;
            // A previous job can have been killed before it removed its endpoint.
            let _ = std::fs::remove_file(&file);
            let file = file.into_os_string().into_string().ok()?;
            env.push((codex_app_server::ENDPOINT_ENV.to_owned(), file));
            env.push((
                codex_app_server::WORKTREE_ENV.to_owned(),
                worktree_path.to_owned(),
            ));
            Some(line)
        });
        // A resumed Codex can accept /rename before it emits the first hook.
        if managed.is_some()
            && let Some(thread) = resume_id
        {
            let _ = monitor
                .input
                .send(AgentInput::RestoreResume(thread.to_owned()));
        }
        agent_monitor::register_hooks(&self.inner.hooks, id, monitor.input.clone());
        if let Some(boot) = startup
            && let Some(harness) = harness
            && let Some(rendered) = boot.render(
                Path::new(worktree_path),
                false,
                self.inner
                    .hook_targets
                    .get()
                    .is_some_and(|hooks| hooks.has_lynx_skill(harness)),
            )
        {
            self.inner.hooks.prepare_startup(id, harness, rendered);
        }
        let request = SpawnRequest {
            cwd: Path::new(worktree_path),
            shell,
            command,
            initial_input: managed.as_deref().or(command),
            cols,
            rows,
            env: &env,
        };
        let daemon_process = self.inner.daemon.as_ref().and_then(|daemon| {
            check_request(&request).ok()?;
            daemon.spawn(id, &request)
        });
        let spawned = match daemon_process {
            Some(process) => TerminalSession::start(
                id.to_owned(),
                &request,
                Arc::clone(&self.inner.sink),
                monitor,
                process,
            ),
            None => TerminalSession::spawn(
                id.to_owned(),
                &request,
                Arc::clone(&self.inner.sink),
                monitor,
            ),
        };
        let session = match spawned {
            Ok(session) => session,
            Err(error) => {
                self.inner.hooks.unregister(id);
                self.inner.owners.remove(id);
                return Err(error);
            }
        };

        let info = session.info();
        self.sessions().insert(info.id.clone(), Arc::new(session));
        self.inner.sink.created(&info);
        Ok(info)
    }

    #[allow(clippy::too_many_arguments)]
    fn launch_over_ssh(
        &self,
        id: &str,
        worktree_path: &str,
        command: Option<&str>,
        target: &RemoteTerminal,
        attach_only: bool,
        (cols, rows): (u16, u16),
        startup: Option<StartupContext>,
    ) -> Result<TerminalInfo, TerminalError> {
        let shell = Shell {
            program: "ssh".to_owned(),
            args: Vec::new(),
        };
        let monitor = agent_monitor::start(
            id,
            command.and_then(harness_for_command),
            Arc::clone(&self.inner.sink),
        )?;
        agent_monitor::register_hooks(&self.inner.hooks, id, monitor.input.clone());
        self.inner.owners.set(
            id,
            PageOwner::Workspace {
                worktree_path: worktree_path.to_owned(),
            },
        );
        let process = if attach_only {
            remote_pty::attach_existing(target.endpoint(), id, (cols, rows), &self.inner.hooks)
        } else {
            remote_pty::spawn(
                target.endpoint(),
                id,
                target.cwd(),
                (cols, rows),
                &self.inner.hooks,
                startup,
            )
        };
        let process = process.map_err(|reason| {
            self.inner.hooks.unregister(id);
            self.inner.owners.remove(id);
            TerminalError::Refused(reason)
        })?;
        let initial = command.map(|line| {
            if harness_for_command(line).is_some() {
                format!("exec {line}")
            } else {
                line.to_owned()
            }
        });
        let request = SpawnRequest {
            cwd: Path::new(worktree_path),
            shell: &shell,
            command,
            // A fresh shell gets the requested line typed into it (queued by the link until
            // it attaches); an attach never sends input, so a resumed process is untouched.
            initial_input: if attach_only {
                None
            } else {
                initial.as_deref()
            },
            cols,
            rows,
            env: &[],
        };
        let session = TerminalSession::spawn_ssh(
            id.to_owned(),
            worktree_path,
            &request,
            Arc::clone(&self.inner.sink),
            monitor,
            process,
            target.clone(),
            self.ssh_lifecycle(id),
        )
        .inspect_err(|_| {
            self.inner.hooks.unregister(id);
            self.inner.owners.remove(id);
            if !attach_only {
                let _ = target.close(id);
            }
        })?;
        let info = session.info();
        self.sessions().insert(info.id.clone(), Arc::new(session));
        self.inner.sink.created(&info);
        Ok(info)
    }

    /// Brings back what the last run of the app left: sessions the daemon still runs are joined,
    /// the ones it lost are recorded as ended, and the daemon's sessions the app does not know are
    /// ended. Called once, before the screen opens.
    #[cfg(all(test, unix))]
    pub fn restore(&self) {
        self.restore_excluding(&BTreeSet::new());
    }

    pub(crate) fn restore_excluding(&self, expired: &BTreeSet<String>) {
        self.retire_outdated_daemon();
        let Some(database) = self.inner.database.as_ref() else {
            return;
        };
        let open = database.open_terminal_sessions().unwrap_or_default();
        let live = self
            .inner
            .daemon
            .as_ref()
            .and_then(DaemonHost::live_sessions)
            .unwrap_or_default();
        // Remote sessions: connect only to hosts that have open sessions or workers in the
        // database, and only reattach. Nothing new is launched at startup.
        let mut ssh_by_host: BTreeMap<String, Vec<TerminalSessionRecord>> = BTreeMap::new();
        for record in open.iter().filter(|record| !expired.contains(&record.id)) {
            if record.worktree_path.starts_with("lynx-ssh:") {
                match self.inner.remote.get().and_then(|remote| {
                    crate::workspace::worktree_target::WorktreeTarget::from_key(
                        Some(remote.as_ref()),
                        &record.worktree_path,
                        "SSH worktrees are unavailable.",
                    )
                    .ok()
                }) {
                    Some(crate::workspace::worktree_target::WorktreeTarget::Remote(host, _, _)) => {
                        ssh_by_host.entry(host.id).or_default().push(record.clone())
                    }
                    _ => self.record_stopped_open(&record.id),
                }
            } else if live.contains(&record.id) {
                if let Err(error) = self.reattach(record) {
                    eprintln!("lynx: could not rejoin session {}: {error}", record.id);
                    self.record_ended(&record.id);
                }
            } else {
                self.record_stopped_open(&record.id);
            }
        }
        self.restore_remote_sessions(ssh_by_host);
        let known: Vec<String> = open
            .iter()
            .map(|record| record.id.clone())
            .chain(self.adopt_outside_sessions())
            .collect();
        let unknown: Vec<String> = live.into_iter().filter(|id| !known.contains(id)).collect();
        if let (Some(daemon), false) = (self.inner.daemon.as_ref(), unknown.is_empty()) {
            daemon.end_sessions(&unknown);
        }
        let waiting = database.restorable_terminal_sessions().unwrap_or_default();
        // Sessions still open after the steps above, and the ones that wait to be restored, each keep a member.
        for record in database
            .open_terminal_sessions()
            .unwrap_or_default()
            .iter()
            .chain(&waiting)
            .filter(|record| !expired.contains(&record.id))
        {
            self.ensure_member(&record.id, &record.worktree_path, record.harness.as_deref());
        }
        self.restorable().extend(
            waiting
                .into_iter()
                .filter(|record| !expired.contains(&record.id))
                .map(|record| (record.id.clone(), record)),
        );
    }

    /// Connects to the hosts whose remote sessions the app had open, and reattaches to the
    /// sessions their daemons still hold. A host with workers but no open session is only
    /// connected, never launched into.
    fn restore_remote_sessions(&self, by_host: BTreeMap<String, Vec<TerminalSessionRecord>>) {
        let Some(remote) = self.inner.remote.get() else {
            for records in by_host.values() {
                for record in records {
                    self.record_stopped_open(&record.id);
                }
            }
            return;
        };
        // Workers in the database whose host has no open session here: connect only.
        if let Some(database) = self.inner.database.as_ref() {
            for key in database.remote_worker_worktrees().unwrap_or_default() {
                if let Ok(crate::workspace::worktree_target::WorktreeTarget::Remote(
                    host,
                    _,
                    endpoint,
                )) = crate::workspace::worktree_target::WorktreeTarget::from_key(
                    Some(remote.as_ref()),
                    &key,
                    "SSH worktrees are unavailable.",
                ) && !by_host.contains_key(&host.id)
                {
                    let _ = endpoint.connect();
                }
            }
        }
        for records in by_host.values() {
            let Some(record) = records.first() else {
                continue;
            };
            let endpoint = match self.remote_endpoint(&record.worktree_path) {
                Some(endpoint) => endpoint,
                None => {
                    for record in records {
                        self.record_stopped_open(&record.id);
                    }
                    continue;
                }
            };
            let held: Vec<String> = match endpoint.connect() {
                Ok(()) => endpoint
                    .call(lynx_server::rpc::Request::TerminalList)
                    .unwrap_or_default(),
                Err(_) => Vec::new(),
            };
            for record in records {
                if held.contains(&record.id) {
                    if let Err(error) = self.reattach_remote(record) {
                        eprintln!(
                            "lynx: could not rejoin remote session {}: {error}",
                            record.id
                        );
                        self.record_stopped_open(&record.id);
                    }
                } else {
                    self.record_stopped_open(&record.id);
                }
            }
        }
    }

    fn remote_endpoint(&self, worktree_path: &str) -> Option<Arc<Endpoint>> {
        let remote = self.inner.remote.get()?;
        match crate::workspace::worktree_target::WorktreeTarget::from_key(
            Some(remote.as_ref()),
            worktree_path,
            "SSH worktrees are unavailable.",
        ) {
            Ok(crate::workspace::worktree_target::WorktreeTarget::Remote(_, _, endpoint)) => {
                Some(endpoint)
            }
            _ => None,
        }
    }

    /// Joins a session the host daemon still runs, as the app had it. Attach only: the
    /// daemon session is never created here.
    fn reattach_remote(&self, record: &TerminalSessionRecord) -> Result<(), String> {
        let target = match ssh_workspace::resolve(
            self.inner.remote.get().map(Arc::as_ref),
            &record.worktree_path,
            &record.id,
            || unreachable!("SSH terminal cannot resolve to a local target"),
        )
        .map_err(|error| error.to_string())?
        {
            LaunchTarget::Ssh(target) => target,
            LaunchTarget::Local(_) => return Err("the session is not a remote terminal".to_owned()),
        };
        let gate = self.ssh_lifecycle(&record.id);
        let _lifecycle = gate.lock().unwrap_or_else(PoisonError::into_inner);
        self.launch_over_ssh(
            &record.id,
            &record.worktree_path,
            record.command.as_deref(),
            &target,
            true,
            (80, 24),
            None,
        )
        .map_err(|error| error.to_string())?;
        if let Some(database) = self.inner.database.as_ref()
            && let Err(error) = database.mark_terminal_reattached(&record.id)
        {
            log::error!(
                "Could not record reattached terminal {}: {error}",
                record.id
            );
        }
        Ok(())
    }

    /// A daemon of another version cannot answer the questions this one asks. It keeps its sessions;
    /// once it holds none, it is replaced by one of this version.
    fn retire_outdated_daemon(&self) {
        let Some(daemon) = self.inner.daemon.as_ref() else {
            return;
        };
        if !daemon.runs_this_version() && daemon.live_sessions().is_some_and(|ids| ids.is_empty()) {
            daemon.shut_down();
        }
    }

    /// Shows the sessions a command line started while the app was closed: each gets a record and
    /// is joined like any other. Returns the ids shown.
    fn adopt_outside_sessions(&self) -> Vec<String> {
        let (Some(daemon), Some(database)) =
            (self.inner.daemon.as_ref(), self.inner.database.as_ref())
        else {
            return Vec::new();
        };
        let mut shown = Vec::new();
        for session in daemon.outside_sessions().unwrap_or_default() {
            let record = TerminalSessionRecord {
                id: session.id.clone(),
                worktree_path: session.cwd,
                harness: None,
                command: None,
                shell: session.program,
                resume_id: None,
                started_at: now_seconds(),
                ended_at: None,
                exit_code: None,
                open_at_quit: false,
                agent_title: None,
            };
            let _ = database.insert_terminal_session(&record);
            match self.reattach(&record) {
                Ok(()) => {
                    daemon.adopt(&record.id);
                    shown.push(record.id);
                }
                Err(error) => {
                    eprintln!("lynx: could not show session {}: {error}", record.id);
                    self.record_ended(&record.id);
                }
            }
        }
        shown
    }

    /// Joins a session the daemon runs, as the app had it, with its agent's state from the record.
    fn reattach(&self, record: &TerminalSessionRecord) -> Result<(), String> {
        let daemon = self.inner.daemon.as_ref().ok_or("the daemon is off")?;
        let process = daemon
            .attach(&record.id, 80, 24)
            .ok_or("the daemon does not run the session")?;
        let harness = record.harness.as_deref().and_then(harness_named);
        let monitor = agent_monitor::start(&record.id, harness, Arc::clone(&self.inner.sink))
            .map_err(|error| error.to_string())?;
        if harness == Some(HarnessId::Codex)
            && let Some(thread) = &record.resume_id
            && self
                .inner
                .codex_runtime
                .get()
                .and_then(|runtime| runtime.endpoint_file(&record.id))
                .is_some_and(|file| codex_app_server::title_endpoint_exists(&file))
        {
            // Seed the monitor before replaying hooks that may already refer to another thread.
            let _ = monitor
                .input
                .send(AgentInput::RestoreResume(thread.clone()));
        }
        agent_monitor::register_hooks(&self.inner.hooks, &record.id, monitor.input.clone());
        // Events the daemon kept while no window was open reach the agent state first, in order.
        for event in daemon.take_events(&record.id) {
            deliver_stored(&monitor.input, &event);
        }
        self.inner.owners.set(
            &record.id,
            PageOwner::Workspace {
                worktree_path: record.worktree_path.clone(),
            },
        );
        let shell = Shell {
            program: record.shell.clone(),
            args: Vec::new(),
        };
        let request = SpawnRequest {
            cwd: Path::new(&record.worktree_path),
            shell: &shell,
            command: record.command.as_deref(),
            initial_input: None,
            cols: 80,
            rows: 24,
            env: &[],
        };
        let session = TerminalSession::start(
            record.id.clone(),
            &request,
            Arc::clone(&self.inner.sink),
            monitor,
            process,
        )
        .map_err(|error| error.to_string())?;
        self.sessions().insert(record.id.clone(), Arc::new(session));
        Ok(())
    }

    /// Starts again a session the app stopped with, under the same id, so the tab and the team
    /// member that point to it keep working. The agent starts with the launch mode and arguments
    /// Settings hold now. Refused when the session does not wait to be restored.
    pub fn relaunch(
        &self,
        id: &str,
        mode: LaunchMode,
        arguments: &BTreeMap<HarnessId, String>,
    ) -> Result<TerminalInfo, TerminalError> {
        let gate = self.ssh_lifecycle(id);
        let _lifecycle = gate.lock().unwrap_or_else(PoisonError::into_inner);
        let live = self.sessions().get(id).cloned();
        let record = if let Some(live) = live.as_ref() {
            let info = live.info();
            if !info.restorable {
                return Err(TerminalError::Refused(format!(
                    "terminal {id} cannot be restored"
                )));
            }
            self.read_record(id)
        } else {
            self.restorable().get(id).cloned()
        }
        .ok_or_else(|| TerminalError::Refused(format!("terminal {id} cannot be restored")))?;
        let _workspace_lease = self.reserve_ssh_worktree(&record.worktree_path)?;
        let target = ssh_workspace::resolve(
            self.inner.remote.get().map(Arc::as_ref),
            &record.worktree_path,
            id,
            || Shell {
                program: record.shell.clone(),
                args: Vec::new(),
            },
        )?;
        let info = match &target {
            LaunchTarget::Ssh(target) => {
                if !target.exists(id).map_err(TerminalError::Refused)? {
                    return Err(TerminalError::Refused(
                        "The remote terminal no longer exists. Close this tab and open a new terminal."
                            .to_owned(),
                    ));
                }
                // The original command is metadata only. Attach never sends
                // input or creates a shell, even if the session disappears here.
                let size = live
                    .as_ref()
                    .map(|session| {
                        let snapshot = session.snapshot();
                        (snapshot.cols, snapshot.rows)
                    })
                    .unwrap_or((80, 24));
                self.launch_over_ssh(
                    id,
                    &record.worktree_path,
                    record.command.as_deref(),
                    target,
                    true,
                    size,
                    None,
                )?
            }
            LaunchTarget::Local(_) => {
                let command = record
                    .harness
                    .as_deref()
                    .and_then(harness_named)
                    .map(|harness| {
                        relaunch_line(harness, mode, arguments, record.resume_id.as_deref())
                    });
                let startup = if record.resume_id.is_none() {
                    let member = self
                        .inner
                        .database
                        .as_ref()
                        .and_then(|db| db.team_members().ok())
                        .and_then(|members| {
                            members
                                .into_iter()
                                .find(|member| member.session_id.as_deref() == Some(id))
                        });
                    let owner = member.map_or(Owner::Loose, |member| Owner::Member(member.id));
                    self.startup_context(
                        &owner,
                        record.harness.as_deref().and_then(harness_named),
                        &record.worktree_path,
                    )?
                } else {
                    None
                };
                let startup = self.check_startup_target(startup, &target)?;
                self.launch(
                    id,
                    &record.worktree_path,
                    command.as_deref(),
                    &target,
                    (80, 24),
                    record.resume_id.as_deref(),
                    startup,
                )?
            }
        };
        // The SSH transport's exit waiter shares our lifecycle lock: even an
        // immediate exit cannot update the record before it is reopened.
        if let Some(database) = self.inner.database.as_ref() {
            let _ = database.reopen_terminal_session(id);
        }
        self.restorable().remove(id);
        self.ensure_member(id, &record.worktree_path, record.harness.as_deref());
        Ok(info)
    }

    fn read_record(&self, id: &str) -> Option<TerminalSessionRecord> {
        self.inner
            .database
            .as_ref()?
            .terminal_session(id)
            .ok()
            .flatten()
    }

    /// Whether forgetting this SSH worktree would leave an unidentified pane
    /// on the remote machine. The record is reserved before dialing SSH.
    pub(crate) fn has_open_ssh_in(&self, worktree: &str) -> bool {
        if crate::remote::workspace_view::worktree_id_for_key(worktree)
            .ok()
            .flatten()
            .is_none()
        {
            return false;
        }
        self.sessions().values().any(|session| {
            let info = session.info();
            info.worktree_path == worktree && (info.running || info.restorable)
        }) || self
            .restorable()
            .values()
            .any(|record| record.worktree_path == worktree)
            || self.inner.database.as_ref().is_some_and(|database| {
                database.open_terminal_sessions().map_or(true, |records| {
                    records
                        .iter()
                        .any(|record| record.worktree_path == worktree)
                })
            })
    }

    /// Chooses what closing the app does with the daemon's sessions: left running, or ended.
    pub fn set_keep_on_exit(&self, keep: bool) {
        self.inner.keep_on_exit.store(keep, Ordering::SeqCst);
    }

    /// Whether the app is closing with sessions the daemon holds, which the user chose to keep.
    pub fn daemon_sessions_running(&self) -> u32 {
        u32::try_from(
            self.sessions()
                .values()
                .filter(|session| session.daemon_owned() && session.info().running)
                .count(),
        )
        .unwrap_or(u32::MAX)
    }

    /// Runs as the app closes. Local sessions end with it. Daemon sessions end too, unless the user
    /// chose to keep them, and then the daemon outlives the app for the next start.
    pub fn quit(&self) {
        let keep = self.inner.keep_on_exit.load(Ordering::SeqCst);
        let sessions: Vec<(String, Arc<TerminalSession>)> = self
            .sessions()
            .iter()
            .map(|(id, session)| (id.clone(), Arc::clone(session)))
            .collect();
        for (id, session) in sessions {
            if session.ssh_target().is_some() {
                // The host daemon keeps the session running; the next start reattaches.
                if let Some(database) = self.inner.database.as_ref() {
                    let _ = database.mark_open_at_quit(&id);
                }
                continue;
            }
            if keep && session.daemon_owned() {
                continue;
            }
            // Marked before the process ends, so the record says the session was open at quit.
            if let Some(database) = self.inner.database.as_ref() {
                let _ = database.mark_open_at_quit(&id);
            }
            session.terminate();
        }
        if !keep && let Some(daemon) = self.inner.daemon.as_ref() {
            daemon.shut_down();
        }
    }

    fn record_new(
        &self,
        id: &str,
        worktree_path: &str,
        harness: Option<HarnessId>,
        command: Option<&str>,
        shell: &str,
    ) {
        if let Some(database) = self.inner.database.as_ref() {
            let _ = database.insert_terminal_session(&TerminalSessionRecord {
                id: id.to_owned(),
                worktree_path: worktree_path.to_owned(),
                harness: harness.map(|harness| harness_name(harness).to_owned()),
                command: command.map(str::to_owned),
                shell: shell.to_owned(),
                resume_id: None,
                started_at: now_seconds(),
                ended_at: None,
                exit_code: None,
                open_at_quit: false,
                agent_title: None,
            });
        }
    }

    fn record_ended(&self, id: &str) {
        if let Some(database) = self.inner.database.as_ref() {
            let _ = database.end_terminal_session(id, None);
        }
    }

    /// A session the app had open when it stopped, and the daemon no longer runs: it ends here and
    /// waits to be restored.
    fn record_stopped_open(&self, id: &str) {
        if let Some(database) = self.inner.database.as_ref() {
            let _ = database.mark_open_at_quit(id);
            let _ = database.end_terminal_session(id, None);
        }
    }

    /// The user looked at an agent session that had finished.
    pub fn mark_seen(&self, id: &str) -> Result<(), TerminalError> {
        self.session(id)?.mark_seen();
        Ok(())
    }

    pub fn daemon_status(&self) -> DaemonStatus {
        let sessions = self.daemon_sessions_running();
        match &self.inner.daemon {
            Some(daemon) => DaemonStatus {
                enabled: daemon.enabled(),
                state: daemon.state(),
                sessions,
            },
            None => DaemonStatus {
                enabled: false,
                state: DaemonState::Idle,
                sessions: 0,
            },
        }
    }

    /// Memory the daemon's sessions hold, in MiB. Measured when asked: nothing samples in between.
    pub fn daemon_memory_mib(&self) -> Option<u32> {
        let kib = self.daemon_usage()?.totals.rss_kib;
        Some(u32::try_from(kib / 1024).unwrap_or(u32::MAX))
    }

    pub(crate) fn daemon_usage(&self) -> Option<lynx_pty_daemon::client::UsageSnapshot> {
        self.inner.daemon.as_ref()?.usage()
    }

    /// One session as the screen sees it: whether it runs, and its agent status.
    pub fn info(&self, id: &str) -> Result<TerminalInfo, TerminalError> {
        let session = self.sessions().get(id).cloned();
        match session {
            Some(session) => Ok(self.with_title(session.info())),
            None => self
                .restorable()
                .get(id)
                .map(restorable_info)
                .ok_or_else(|| TerminalError::NotFound(id.to_owned())),
        }
    }

    /// Whether the host of an SSH session whose connection ended may still run it: it says so, or
    /// cannot be asked.
    pub fn host_may_hold(&self, id: &str) -> bool {
        let session = self.sessions().get(id).cloned();
        session
            .as_ref()
            .and_then(|session| session.ssh_target())
            .is_some_and(|ssh| ssh.exists(id).unwrap_or(true))
    }

    pub fn list(&self) -> Vec<TerminalInfo> {
        let sessions = self.sessions();
        let mut infos: Vec<TerminalInfo> = sessions
            .values()
            .map(|session| self.with_title(session.info()))
            .collect();
        // A session that runs again is listed once, as running.
        infos.extend(
            self.restorable()
                .values()
                .filter(|record| !sessions.contains_key(&record.id))
                .map(restorable_info),
        );
        infos
    }

    pub fn snapshot(&self, id: &str) -> Result<TerminalSnapshot, TerminalError> {
        Ok(self.session(id)?.snapshot())
    }

    /// What a view that attaches is replayed; see `TerminalSession::replay`.
    pub fn replay(&self, id: &str) -> Result<TerminalSnapshot, TerminalError> {
        Ok(self.session(id)?.replay())
    }

    pub fn write(&self, id: &str, data: &str) -> Result<(), TerminalError> {
        let session = self.session(id)?;
        session.write(data)?;
        // The daemon runs a frozen session again on input, so it is no longer frozen.
        session.set_hibernated(false);
        Ok(())
    }

    /// Freezes a session of the daemon the user is not using, so it takes no CPU. Refused while its
    /// agent works or a browser tool runs for it: a frozen program could not finish that work.
    pub fn hibernate(&self, id: &str) -> Result<(), TerminalError> {
        let session = self.session(id)?;
        if !session.info().running {
            return Err(TerminalError::NotRunning);
        }
        if session.ssh_target().is_some() {
            return Err(TerminalError::Refused(
                "only a terminal in the background process can sleep".to_owned(),
            ));
        }
        if !session.daemon_owned() {
            return Err(TerminalError::Refused(
                "only a terminal in the background process can sleep".to_owned(),
            ));
        }
        if session.info().agent_status == Some(AgentStatus::Working) {
            return Err(TerminalError::Refused(
                "the agent is working in this terminal".to_owned(),
            ));
        }
        if self.inner.hooks.tool_running(id) {
            return Err(TerminalError::Refused(
                "a browser tool is running for this terminal".to_owned(),
            ));
        }
        let daemon =
            self.inner.daemon.as_ref().ok_or_else(|| {
                TerminalError::Refused("the background process is off".to_owned())
            })?;
        daemon
            .command(&Request::Hibernate { id: id.to_owned() })
            .map_err(TerminalError::Refused)?;
        session.set_hibernated(true);
        Ok(())
    }

    pub fn resize(&self, id: &str, cols: u16, rows: u16) -> Result<(), TerminalError> {
        self.session(id)?.resize(cols, rows)
    }

    /// Closes a session the person closed: its process stops, and the member it belonged to is dismissed with it.
    pub fn close(&self, id: &str) -> Result<(), TerminalError> {
        self.end(id)?;
        self.dismiss_holder(id);
        Ok(())
    }

    /// Stops the process if it is still running and forgets the session. A session that waits to be
    /// restored has no process: closing it forgets its record. The member is left as it is.
    fn end(&self, id: &str) -> Result<(), TerminalError> {
        let gate = self.ssh_lifecycle(id);
        let _lifecycle = gate.lock().unwrap_or_else(PoisonError::into_inner);
        let session = self.sessions().get(id).cloned();
        if let Some(session) = &session {
            if let Some(ssh) = session.ssh_target() {
                let info = session.info();
                if info.running || info.restorable {
                    // Closing actually stops the remote pane. If the host
                    // cannot confirm it, leave the card and member retryable.
                    ssh.close(id).map_err(TerminalError::Refused)?;
                }
                self.forget_ssh_record(id)?;
                session.mark_ssh_closed();
            }
            self.sessions().remove(id);
            self.inner.hooks.unregister(id);
            self.inner.owners.remove(id);
            session.terminate();
            return Ok(());
        }
        let waiting = self.restorable().get(id).cloned();
        if let Some(record) = waiting.filter(|record| record.worktree_path.starts_with("lynx-ssh:"))
        {
            let LaunchTarget::Ssh(ssh) = ssh_workspace::resolve(
                self.inner.remote.get().map(Arc::as_ref),
                &record.worktree_path,
                id,
                || unreachable!("SSH terminal cannot resolve to a local target"),
            )?
            else {
                unreachable!("SSH terminal cannot resolve to a local target")
            };
            ssh.close(id).map_err(TerminalError::Refused)?;
            self.forget_ssh_record(id)?;
            self.restorable().remove(id);
            return Ok(());
        }
        self.close_restorable(id)
    }

    /// Drops the tabs of a machine being removed. Nothing is sent to it: what still runs there
    /// keeps running.
    pub(crate) fn forget_ssh_in(&self, worktree: &str) {
        let mut ids: Vec<String> = self
            .sessions()
            .iter()
            .filter(|(_, session)| session.info().worktree_path == worktree)
            .map(|(id, _)| id.clone())
            .collect();
        ids.extend(
            self.restorable()
                .values()
                .filter(|record| record.worktree_path == worktree)
                .map(|record| record.id.clone()),
        );
        for id in ids {
            let session = self.sessions().remove(&id);
            if let Some(session) = session {
                session.mark_ssh_closed();
                self.inner.hooks.unregister(&id);
                self.inner.owners.remove(&id);
                session.terminate();
            }
            self.restorable().remove(&id);
            if let Err(error) = self.forget_ssh_record(&id) {
                log::warn!("could not forget a remote terminal: {error}");
            }
            self.inner.sink.closed(&id);
        }
    }

    /// Expired one-task terminals are closed without ever reattaching their streams.
    pub(crate) fn expire_one_task(&self, id: &str) -> Result<(), TerminalError> {
        match self.close_and_announce(id) {
            Ok(()) => return Ok(()),
            Err(TerminalError::NotFound(_)) => {}
            Err(error) => return Err(error),
        }
        let Some(record) = self.read_record(id) else {
            return Ok(());
        };
        if crate::workspace::worktree_target::WorktreeTarget::is_ssh_key(&record.worktree_path) {
            let endpoint = self.remote_endpoint(&record.worktree_path).ok_or_else(|| {
                TerminalError::Refused("The one-task worker host is unavailable.".into())
            })?;
            endpoint
                .call::<()>(lynx_server::rpc::Request::TerminalKill {
                    session: id.to_owned(),
                })
                .map_err(|error| TerminalError::Refused(error.to_string()))?;
            self.forget_ssh_record(id)?;
        } else {
            if let Some(daemon) = self.inner.daemon.as_ref()
                && daemon
                    .live_sessions()
                    .is_some_and(|ids| ids.iter().any(|live| live == id))
            {
                daemon
                    .command(&Request::Kill { id: id.to_owned() })
                    .map_err(TerminalError::Refused)?;
            }
            if let Some(database) = self.inner.database.as_ref() {
                database
                    .expire_terminal_session(id)
                    .map_err(|error| TerminalError::Refused(error.to_string()))?;
            }
        }
        self.inner.sink.closed(id);
        Ok(())
    }

    pub(crate) fn is_remote_record(&self, id: &str) -> bool {
        self.read_record(id).is_some_and(|record| {
            crate::workspace::worktree_target::WorktreeTarget::is_ssh_key(&record.worktree_path)
        })
    }

    fn forget_ssh_record(&self, id: &str) -> Result<(), TerminalError> {
        if let Some(database) = self.inner.database.as_ref() {
            database
                .finish_ssh_terminal(id)
                .map_err(|error| TerminalError::Refused(error.to_string()))?;
        }
        Ok(())
    }

    fn close_restorable(&self, id: &str) -> Result<(), TerminalError> {
        let mut restorable = self.restorable();
        if !restorable.contains_key(id) {
            return Err(TerminalError::NotFound(id.to_owned()));
        }
        if let Some(database) = self.inner.database.as_ref() {
            database
                .delete_terminal_session(id)
                .map_err(|error| TerminalError::Refused(error.to_string()))?;
        }
        restorable.remove(id);
        Ok(())
    }

    /// Closes a session the backend ends for its own reasons, such as a worker a coordinator released, and
    /// tells the screen it is gone so its tab goes too. The member stays: its owner decides what becomes of it.
    pub fn close_and_announce(&self, id: &str) -> Result<(), TerminalError> {
        self.end(id)?;
        self.inner.sink.closed(id);
        Ok(())
    }

    #[cfg(test)]
    pub fn close_all(&self) {
        let sessions = std::mem::take(&mut *self.sessions());
        for (id, session) in &sessions {
            self.inner.hooks.unregister(id);
            self.inner.owners.remove(id);
            session.terminate();
        }
    }

    fn session(&self, id: &str) -> Result<Arc<TerminalSession>, TerminalError> {
        let session = self.sessions().get(id).cloned();
        session.ok_or_else(|| {
            if self.restorable().contains_key(id) {
                TerminalError::NotRunning
            } else {
                TerminalError::NotFound(id.to_owned())
            }
        })
    }

    fn sessions(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Arc<TerminalSession>>> {
        // The map is only mutated by single insert/remove calls, so it is never half-updated.
        self.inner
            .sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn restorable(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, TerminalSessionRecord>> {
        self.inner
            .restorable
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The name the agent gave its conversation: the title the record keeps, written when it changes.
    fn with_title(&self, mut info: TerminalInfo) -> TerminalInfo {
        info.title = self
            .inner
            .database
            .as_ref()
            .and_then(|database| database.terminal_session(&info.id).ok().flatten())
            .and_then(|record| record.agent_title);
        info
    }
}

/// What the screen shows for a session that waits to be restored: listed, not running.
fn restorable_info(record: &TerminalSessionRecord) -> TerminalInfo {
    TerminalInfo {
        id: record.id.clone(),
        worktree_path: record.worktree_path.clone(),
        command: record.command.clone(),
        shell: record.shell.clone(),
        running: false,
        hibernated: false,
        exit_code: record.exit_code,
        started_at: UnixSecs::new(u32::try_from(record.started_at).unwrap_or_default()),
        harness: record.harness.as_deref().and_then(harness_named),
        agent_status: None,
        restorable: true,
        title: record.agent_title.clone(),
    }
}

/// The line that starts an agent again: the line Settings start it with, then the arguments that resume
/// the conversation when the agent named it.
pub(super) fn relaunch_line(
    harness: HarnessId,
    mode: LaunchMode,
    arguments: &BTreeMap<HarnessId, String>,
    resume_id: Option<&str>,
) -> String {
    let resume = resume_id
        .map(|id| resume_arguments(harness, id))
        .unwrap_or_default();
    std::iter::once(launch_line(harness, mode, arguments))
        .chain(resume)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Hands a stored event to the session's monitor, as the hook hub does for a live one.
fn deliver_stored(input: &Sender<AgentInput>, event: &PendingEvent) {
    let (Some(harness), Ok(payload)) = (
        harness_named(&event.harness),
        serde_json::from_str(&event.payload),
    ) else {
        return;
    };
    let _ = input.send(AgentInput::Hook { harness, payload });
}

fn now_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
        })
}

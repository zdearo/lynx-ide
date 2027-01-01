//! The bots of this host: one daemon per account, started by the server and kept past the SSH
//! connection, so a turn goes on with the desktop away. It runs the same chat loop as the desktop
//! and keeps what happened in a numbered log the desktop reads from where it stopped.

mod bridge;
mod channels;
mod commands;
mod host_log;
mod manage;
mod memory_capture;
mod private;
mod triggers;
mod workers;

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant};

use lynx_core::agents::hook_hub::HookHub;
use lynx_core::bots::bot_connections::ConnectionAction;
use lynx_core::bots::bot_move::{self, BotMoves, MoveRequest};
use lynx_core::bots::bot_private::PrivateMessages;
use lynx_core::bots::bot_profile::BotTools;
use lynx_core::bots::bot_triggers::TriggerRequest;
use lynx_core::bots::channel_turns::channel_of;
use lynx_core::bots::mcp_policy_store::{self, McpPolicyStore};
use lynx_core::bots::{bot_folder, bot_memory, bot_profile};
use lynx_core::chat::chat_dispatch::ChatDispatch;
use lynx_core::chat::chat_history::{ChatHistory, shown_in};
use lynx_core::chat::chat_queue::Outgoing;
use lynx_core::chat::chat_sessions::{ChatChoice, ChatSessions, Opener};
use lynx_core::chat::conversation_key::SessionKey;
use lynx_core::chat::worker_runs;
use lynx_core::chat::{ChatEvent, ChatMode, PromptImage};
use lynx_core::private_file;
use lynx_core::storage::Database;
use lynx_core::team::team_service::TeamService;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::Digest;

use crate::bot_rpc::{
    BotChange, BotRequest, ChannelRequest, HostBot, HostHistory, HostPreview, HostSetup, HostThread,
};
use crate::chat_host::ProjectChats;
use crate::rpc::{FailureKind, RpcFailure};
use crate::terminal_daemon;
use host_log::HostLog;
use memory_capture::Capture;

/// The conversation every bot starts with.
const MAIN_THREAD: &str = "main";
const SOCKET: &str = "daemon.sock";
const TOKEN: &str = "token";
const LOCK: &str = "daemon.lock";
const START_LOCK: &str = "start.lock";
const VERSION_FILE: &str = "version";
const ERRORS: &str = "daemon.log";
const LAUNCH_WAIT: Duration = Duration::from_secs(10);
/// An agent process with nothing to do ends; the next message resumes it.
const IDLE_PROCESS: Duration = Duration::from_secs(30 * 60);
/// With nobody asking and nothing going on, the daemon leaves.
const IDLE_DAEMON: Duration = Duration::from_secs(10 * 60);
const MAX_LINE: u64 = 40 * 1024 * 1024;
const MAX_IMAGES: usize = 4;
const MAX_TITLE: usize = 60;
const PREVIEW_CHARS: usize = 2_000;

/// The first line of a connection that follows a project conversation instead of asking once.
#[derive(Deserialize, Serialize)]
struct Attach {
    token: String,
    attach: String,
}

#[derive(Deserialize, Serialize)]
struct Envelope {
    token: String,
    request: BotRequest,
}

type Response = Result<Value, RpcFailure>;

fn failure(message: impl ToString) -> RpcFailure {
    RpcFailure {
        kind: FailureKind::Internal,
        message: message.to_string(),
    }
}

/// What tells one build of the server from another: the crate version does not change per release.
fn version() -> String {
    std::env::current_exe()
        .and_then(|executable| executable.metadata())
        .ok()
        .and_then(|found| {
            let built = found.modified().ok()?;
            let built = built.duration_since(std::time::UNIX_EPOCH).ok()?;
            let token = terminal_daemon::claude_token_env()
                .map_or_else(String::new, |(_, token)| {
                    format!("-{:x}", sha2::Sha256::digest(token.as_bytes()))
                });
            Some(format!("{}-{}{token}", found.len(), built.as_nanos()))
        })
        .unwrap_or_default()
}

pub fn dir() -> PathBuf {
    terminal_daemon::state_home().join("bots")
}

/// Sends `request` to this host's daemon, starting it first when none runs.
pub(crate) fn call(request: BotRequest) -> Response {
    let dir = dir();
    if matches!(request, BotRequest::List) && !dir.join("bots").is_dir() {
        return Ok(json!([]));
    }
    ensure(&dir).map_err(failure)?;
    exchange(&dir, request)
}

/// A connection to one of this host's project conversations.
pub(crate) fn attach(session: &str) -> Result<UnixStream, String> {
    let dir = dir();
    ensure(&dir)?;
    let text = |error: io::Error| error.to_string();
    let token = std::fs::read_to_string(dir.join(TOKEN)).map_err(text)?;
    let attach = Attach {
        token,
        attach: session.to_owned(),
    };
    let mut line = serde_json::to_vec(&attach).map_err(|error| error.to_string())?;
    line.push(b'\n');
    let mut stream = UnixStream::connect(dir.join(SOCKET)).map_err(text)?;
    stream.write_all(&line).map_err(text)?;
    Ok(stream)
}

fn exchange(dir: &Path, request: BotRequest) -> Response {
    let token = std::fs::read_to_string(dir.join(TOKEN)).map_err(failure)?;
    let mut stream = UnixStream::connect(dir.join(SOCKET)).map_err(failure)?;
    let mut line = serde_json::to_vec(&Envelope { token, request }).map_err(failure)?;
    line.push(b'\n');
    stream.write_all(&line).map_err(failure)?;
    let mut answer = String::new();
    BufReader::new(stream)
        .read_line(&mut answer)
        .map_err(failure)?;
    serde_json::from_str(&answer).map_err(|_| failure("The bot daemon did not answer."))?
}

/// Held by one client at a time: after an update they all arrive at once, and one that asks a
/// leaving daemon anything would take the silence for it staying.
fn start_lock(dir: &Path) -> io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    let lock = std::fs::File::options()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(dir.join(START_LOCK))?;
    rustix::fs::flock(&lock, rustix::fs::FlockOperation::LockExclusive)?;
    Ok(lock)
}

fn ensure(dir: &Path) -> Result<(), String> {
    crate::stdio::private_directory(dir).map_err(|error| error.to_string())?;
    let _starting = start_lock(dir).map_err(|error| error.to_string())?;
    let running = || UnixStream::connect(dir.join(SOCKET)).is_ok();
    if running() {
        let same = std::fs::read_to_string(dir.join(VERSION_FILE)).is_ok_and(|v| v == version());
        // Another version's daemon keeps what it is doing; it is replaced once it has nothing.
        if same || exchange(dir, BotRequest::Retire) != Ok(json!(true)) {
            return Ok(());
        }
        let deadline = Instant::now() + LAUNCH_WAIT;
        while running() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    // Through the account's login shell, so agents find the PATH and variables its terminals have.
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let shell = terminal_daemon::host_shell();
    let posix = ["/bash", "/zsh"].iter().any(|name| shell.ends_with(name));
    let mut command = Command::new(if posix { shell.as_str() } else { "/bin/sh" });
    command
        .arg(if posix { "-lic" } else { "-lc" })
        .arg(r#"exec "$0" --bot-daemon "$1""#)
        .arg(executable)
        .arg(dir)
        .envs(terminal_daemon::claude_token_env())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        // The daemon has no terminal: this is where its failures can be read.
        .stderr(
            std::fs::File::create(dir.join(ERRORS)).map_or_else(|_| Stdio::null(), Stdio::from),
        );
    terminal_daemon::detach(&mut command);
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    let deadline = Instant::now() + LAUNCH_WAIT;
    while !running() {
        if Instant::now() >= deadline {
            return Err("The bot daemon did not start on this host.".to_owned());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

/// The PATH of a login shell: where the host's owner installed `claude`.
fn login_path() -> Option<String> {
    let output = Command::new(terminal_daemon::host_shell())
        .args(["-lc", "printf '\\n%s' \"$PATH\""])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    String::from_utf8(output.stdout)
        .ok()?
        .lines()
        .last()
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
}

/// The workers' tools, with the skill also telling of what `--cli` answers beside them.
struct HostBotTools(workers::Tools);

impl BotTools for HostBotTools {
    fn executable(&self) -> &Path {
        self.0.executable()
    }

    fn session_env(&self, session: &str) -> Vec<(String, String)> {
        self.0.session_env(session)
    }

    fn opener(&self, session: &str) -> Opener {
        self.0.opener(session)
    }

    fn skill(&self, session: &SessionKey) -> String {
        // shortcut: the base skill still says there is no browser or access request; fold these
        // tools into its catalog once `workers.rs` is free to change.
        let skill = self.0.skill(session).replace(
            "e não há navegador, emulador, terminais nem pedidos de acesso",
            "e não há emulador nem terminais",
        );
        let definitions: String = crate::bot_tools::definitions()
            .iter()
            .map(|tool| format!("{tool}\n"))
            .collect();
        format!(
            "{skill}\n## Navegador, acesso e imagens\n\n{}\n\n```json\n{definitions}```\n",
            crate::bot_tools::INSTRUCTIONS
        )
    }
}

pub(crate) struct Daemon {
    bots: PathBuf,
    rules: Arc<McpPolicyStore>,
    /// Held while the waiting requests are changed.
    asking: Mutex<()>,
    /// Held while the bridge's queue is changed.
    bridging: Mutex<()>,
    pub(crate) chat: ChatDispatch,
    /// What the shells of every agent here reach with `--cli`.
    pub(crate) hub: HookHub,
    log: Arc<HostLog>,
    capture: Capture,
    commands: Arc<lynx_core::bots::bot_processes::BotProcesses>,
    triggers: triggers::Triggers,
    pub(crate) projects: ProjectChats,
    /// The login shell's, where `claude` and `gh` are.
    path: Option<String>,
    team: Arc<TeamService>,
    /// What the desktop last said about this host.
    setup: Mutex<HostSetup>,
    dir: PathBuf,
    home: PathBuf,
    /// Held while an event is kept and logged, so a read sees it in both or in neither.
    relay: Mutex<()>,
    channels: channels::Channels,
    private: PrivateMessages,
    touched: Mutex<Instant>,
}

impl Daemon {
    fn open(dir: &Path) -> Result<Arc<Self>, String> {
        let bots = dir.join("bots");
        std::fs::create_dir_all(&bots).map_err(|error| error.to_string())?;
        let open = || Database::open(&dir.join("app.db")).map_err(|error| error.to_string());
        let history = Arc::new(ChatHistory::new(open()?));
        let folders = bots.clone();
        let team = Arc::new(TeamService::new(
            Arc::new(open()?),
            Box::new(move |bot: &str| bot_folder::BotFolder::existing(&folders, bot).is_ok()),
        ));
        // Whatever was answering died with the daemon before this one.
        let cut = history.database().open_chat_turns();
        let cut = cut.map_err(|error| error.to_string())?;
        for session in &cut {
            let interrupted = ChatEvent::Failed {
                message: "The turn was interrupted on this host. Send a message to go on."
                    .to_owned(),
            };
            history
                .record(session, &interrupted)
                .map_err(|error| error.to_string())?;
        }
        let log = Arc::new(HostLog::default());
        let slot = Arc::new(OnceLock::<Weak<Daemon>>::new());
        let daemon = slot.clone();
        let sessions = Arc::new(ChatSessions::new(dir.to_owned(), move |session, event| {
            if let Some(daemon) = daemon.get().and_then(Weak::upgrade) {
                if daemon.channel_event(session, &event) {
                    return;
                }
                let ended = matches!(event, ChatEvent::TurnEnded { .. });
                {
                    let _relay = daemon.relay.lock().unwrap_or_else(PoisonError::into_inner);
                    daemon.chat.relay(session, event);
                }
                if ended && daemon.capture.turn_ended(session) {
                    daemon.clone().file_memory(session.to_owned());
                }
            }
        }));
        let path_of_login = login_path();
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        let folders = bots.clone();
        let tools = workers::Tools::start(dir)?;
        let bridge = HostBotTools(tools.clone());
        let rules = Arc::new(McpPolicyStore::new(dir.join(mcp_policy_store::FILE_NAME)));
        let policy = rules.clone();
        let capture = Capture::new(home.clone(), path_of_login.clone());
        let triggers = triggers::Triggers::open(dir, bots.clone());
        let user_home = home.clone();
        let channels = channels::Channels::new(dir, home.clone(), path_of_login.clone());
        sessions.register_profiles(move |session| {
            let key = session.parse::<SessionKey>().ok()?;
            Some(
                bot_profile::launch(&folders, &home, Some(&bridge), Some(&policy), &key)
                    .map_err(|error| error.to_string()),
            )
        });
        let daemon = Arc::new(Self {
            commands: commands::processes(bots.clone()),
            bots,
            rules,
            asking: Mutex::default(),
            bridging: Mutex::default(),
            chat: ChatDispatch {
                history,
                sessions,
                queue: Arc::default(),
                runs: Arc::default(),
                host: log.clone(),
            },
            hub: tools.hub(),
            log,
            capture,
            triggers,
            projects: ProjectChats::default(),
            path: path_of_login,
            team,
            setup: Mutex::new(workers::saved_setup(dir)),
            dir: dir.to_owned(),
            home: user_home,
            relay: Mutex::default(),
            channels,
            private: PrivateMessages::new(dir.join("bots"), dir.join("channels")),
            touched: Mutex::new(Instant::now()),
        });
        let _ = slot.set(Arc::downgrade(&daemon));
        let weak = Arc::downgrade(&daemon);
        let _ = daemon
            .log
            .channels
            .set(Box::new(move |session, message| match weak.upgrade() {
                Some(daemon) => daemon.channel_take(session, message),
                None => Some(message),
            }));
        workers::connect(&daemon, &tools, &cut);
        commands::connect(&daemon);
        Ok(daemon)
    }

    fn file_memory(self: Arc<Self>, session: String) {
        std::thread::spawn(move || {
            let Ok(key) = session.parse::<SessionKey>() else {
                return;
            };
            let database = self.chat.history.database();
            self.capture.file(database, &self.bots, key.bot(), &session);
        });
    }

    fn folder(&self, bot: &str) -> Result<bot_folder::BotFolder, RpcFailure> {
        bot_folder::BotFolder::existing(&self.bots, bot).map_err(failure)
    }

    fn latest(&self, bot: &str) -> Result<Option<HostPreview>, RpcFailure> {
        let chats = self
            .chat
            .history
            .database()
            .chat_activity(&format!("bot:{bot}:"))
            .map_err(failure)?;
        Ok(chats
            .into_iter()
            .filter_map(|chat| {
                let (kind, text) = chat.last?;
                Some(HostPreview {
                    session: chat.id,
                    kind,
                    text: text.chars().take(PREVIEW_CHARS).collect(),
                    at: chat.at,
                })
            })
            .max_by_key(|preview| preview.at))
    }

    /// The bot's conversations with a permission, a question or a request to decide.
    fn waiting(&self, bot: &str) -> Vec<String> {
        let mut waiting = self.log.waiting(&format!("bot:{bot}:"));
        for ask in self.asks_of(bot) {
            // A channel member's request waits in its channel.
            let session = shown_in(&ask.session);
            if !waiting.contains(&session) {
                waiting.push(session);
            }
        }
        waiting
    }

    /// Every conversation of `bot`, the most recent first. Its main one is always there.
    fn threads(&self, bot: &str) -> Result<Vec<HostThread>, RpcFailure> {
        self.folder(bot)?;
        let prefix = format!("bot:{bot}:");
        let chats = self.chat.history.database().chat_activity(&prefix);
        let mut threads: Vec<HostThread> = chats
            .map_err(failure)?
            .into_iter()
            // What it said as a member of a channel is not a conversation of its own.
            .filter(|chat| !chat.id[prefix.len()..].starts_with("ch-"))
            .filter_map(|chat| {
                Some(HostThread {
                    id: chat.id.strip_prefix(&prefix)?.to_owned(),
                    title: chat.title.chars().take(MAX_TITLE).collect(),
                    at: chat.at,
                })
            })
            .collect();
        if !threads.iter().any(|thread| thread.id == MAIN_THREAD) {
            threads.push(HostThread {
                id: MAIN_THREAD.to_owned(),
                title: String::new(),
                at: 0,
            });
        }
        threads.sort_by_key(|thread| std::cmp::Reverse(thread.at));
        Ok(threads)
    }

    fn forget(&self, session: &str) -> Result<(), RpcFailure> {
        self.drop_member(session);
        self.chat.sessions.close(session);
        self.chat.queue.forget(session);
        workers::forget(self, session)?;
        self.forget_asks(session).map_err(failure)?;
        self.log.forget(session);
        // shortcut: the CLI's own transcript stays until its cleanupPeriodDays.
        self.chat.history.delete(session).map_err(failure)
    }

    /// The bot's conversation `session` names, refused for one that is not on this host.
    fn bot_of(&self, session: &str) -> Result<String, RpcFailure> {
        let Ok(key @ SessionKey::Thread { .. }) = session.parse::<SessionKey>() else {
            return Err(failure("That is not a bot's conversation."));
        };
        self.folder(key.bot())?;
        Ok(key.bot().to_owned())
    }

    fn move_step(&self, request: MoveRequest) -> Response {
        if let MoveRequest::Pack { id, .. } = &request {
            let prefix = format!("bot:{id}:");
            if self.log.occupied(&prefix)
                || workers::running(self, &prefix)?
                || self.commands.any_running(Some(id))
                || self.capture.busy()
                || self.triggers.running.load(Ordering::Acquire)
            {
                return Err(failure("The bot is busy. Stop it before moving it."));
            }
        }
        let leaving = match &request {
            MoveRequest::Pack { id, .. } | MoveRequest::Archive { id, .. } => Some(id.clone()),
            _ => None,
        };
        // Its processes end first, so nothing is written while it is packed or set aside.
        if let Some(id) = leaving {
            let chats = self.chat.history.database();
            let prefix = format!("bot:{id}:");
            for chat in chats.chats_starting_with(&prefix).map_err(failure)? {
                self.chat.sessions.close(&chat);
                self.log.forget(&chat);
            }
            self.chat.history.flush_all().map_err(failure)?;
        }
        BotMoves {
            bots: &self.bots,
            database: self.chat.history.database(),
            triggers: Some(&self.triggers.rules),
        }
        .handle(request)
        .map_err(failure)
    }

    /// Refuses a change to a bot that is leaving.
    fn staying(&self, request: &BotRequest) -> Result<(), RpcFailure> {
        let id = match request {
            BotRequest::Delete { id }
            | BotRequest::Edit { id, .. }
            | BotRequest::SaveMemory { id, .. }
            | BotRequest::CreateThread { id } => id.clone(),
            BotRequest::Manage { id, .. } if request.mutates() => id.clone(),
            BotRequest::Triggers { id, request } if !matches!(request, TriggerRequest::List) => {
                id.clone()
            }
            BotRequest::Connections { id, request }
                if !matches!(request, ConnectionAction::List) =>
            {
                id.clone()
            }
            BotRequest::RenameThread { session, .. }
            | BotRequest::DeleteThread { session }
            | BotRequest::Send { session, .. } => match session.parse::<SessionKey>() {
                Ok(key) => key.bot().to_owned(),
                Err(_) => return Ok(()),
            },
            _ => return Ok(()),
        };
        match bot_folder::BotFolder::existing(&self.bots, &id) {
            Ok(folder) if bot_move::moving(folder.dir()).is_some() => {
                Err(failure(bot_profile::ProfileError::Moving))
            }
            _ => Ok(()),
        }
    }

    fn handle(self: &Arc<Self>, request: BotRequest) -> Response {
        self.staying(&request)?;
        let database = self.chat.history.database();
        let value = match request {
            BotRequest::List => {
                let bots: Vec<HostBot> = bot_folder::list(&self.bots)
                    .map_err(failure)?
                    .into_iter()
                    .map(|bot| HostBot {
                        waiting: self.waiting(&bot.id),
                        asking_workers: self.log.asking_workers(&format!("bot:{}:", bot.id)),
                        latest: self.latest(&bot.id).unwrap_or_default(),
                        bot,
                    })
                    .collect();
                serde_json::to_value(bots)
            }
            BotRequest::Create { bot } => {
                if bot_profile::agent_of(&bot.provider).is_none() {
                    return Err(failure(bot_profile::ProfileError::Provider));
                }
                serde_json::to_value(bot_folder::create(&self.bots, bot).map_err(failure)?)
            }
            BotRequest::Delete { id } => {
                self.folder(&id)?;
                let prefix = format!("bot:{id}:");
                if self.chat.queue.answering(&prefix) {
                    return Err(failure(
                        "The bot is answering: delete it once its reply is written.",
                    ));
                }
                let pairs = self.pairs_to_delete(&id)?;
                for chat in database.chats_starting_with(&prefix).map_err(failure)? {
                    self.forget(&chat)?;
                }
                for pair in pairs {
                    self.channel_request(ChannelRequest::Delete { id: pair })?;
                }
                if let Some(orchestration) = self.log.orchestration.get() {
                    orchestration.remove_bot_members(&id).map_err(failure)?;
                }
                self.forget_asks(&prefix).map_err(failure)?;
                self.commands.stop_all(&id);
                bot_folder::delete(&self.bots, &id).map_err(failure)?;
                Ok(Value::Null)
            }
            BotRequest::Detail { id } => {
                serde_json::to_value(bot_folder::detail(&self.bots, &id).map_err(failure)?)
            }
            BotRequest::Edit { id, change } => {
                let detail = match change {
                    BotChange::Instructions(text) => {
                        bot_folder::update_instructions(&self.bots, &id, &text)
                    }
                    BotChange::Profile(profile) => {
                        bot_folder::update_profile(&self.bots, &id, profile)
                    }
                    BotChange::Setup(setup) => {
                        if bot_profile::agent_of(&setup.provider).is_none() {
                            return Err(failure(bot_profile::ProfileError::Provider));
                        }
                        bot_folder::update_setup(&self.bots, &id, setup)
                    }
                };
                serde_json::to_value(detail.map_err(failure)?)
            }
            BotRequest::Memory { id } => {
                serde_json::to_value(bot_memory::view(self.folder(&id)?.dir()))
            }
            BotRequest::SaveMemory { id, text } => serde_json::to_value(
                bot_memory::save(self.folder(&id)?.dir(), &text).map_err(failure)?,
            ),
            BotRequest::Threads { id } => serde_json::to_value(self.threads(&id)?),
            BotRequest::CreateThread { id } => {
                let folder = self.folder(&id)?;
                let thread = uuid::Uuid::new_v4().simple().to_string();
                let at = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |since| since.as_secs() as i64);
                database
                    .start_chat(
                        &format!("bot:{id}:{thread}"),
                        &folder.dir().display().to_string(),
                        at,
                    )
                    .map_err(failure)?;
                serde_json::to_value(HostThread {
                    id: thread,
                    title: String::new(),
                    at: at * 1000,
                })
            }
            BotRequest::RenameThread { session, title } => {
                let bot = self.bot_of(&session)?;
                let title = title.trim();
                if title.chars().count() > MAX_TITLE {
                    return Err(failure("That title is too long."));
                }
                let folder = self.folder(&bot)?.dir().display().to_string();
                database.start_chat(&session, &folder, 0).map_err(failure)?;
                database.set_chat_title(&session, title).map_err(failure)?;
                let id = session.rsplit(':').next().unwrap_or_default().to_owned();
                let at = self
                    .threads(&bot)?
                    .into_iter()
                    .find(|thread| thread.id == id);
                serde_json::to_value(HostThread {
                    title: title.to_owned(),
                    at: at.map_or(0, |thread| thread.at),
                    id,
                })
            }
            BotRequest::DeleteThread { session } => {
                self.bot_of(&session)?;
                if self.log.answering(&session) {
                    return Err(failure("The bot is answering in that conversation."));
                }
                self.forget(&session)?;
                Ok(Value::Null)
            }
            BotRequest::History { session, before } => {
                self.conversation(&session)?;
                let _relay = self.relay.lock().unwrap_or_else(PoisonError::into_inner);
                let page = self.chat.history.page(&session, before).map_err(failure)?;
                let queue = database
                    .queued_chat_messages()
                    .map_err(failure)?
                    .remove(&session)
                    .unwrap_or_default();
                let (pending, cursor) = self.log.pending(&session);
                serde_json::to_value(HostHistory {
                    page,
                    queue,
                    pending: if before.is_none() {
                        pending
                    } else {
                        Vec::new()
                    },
                    cursor,
                    workers: workers::records(self, &session)?,
                })
            }
            BotRequest::Send {
                session,
                text,
                images,
                plan,
                capture,
                setup,
            } => {
                workers::keep_setup(self, setup).map_err(failure)?;
                if let Some(id) = channel_of(&session) {
                    return self.send_to_channel(id, text, plan);
                }
                let accepted =
                    |image: &PromptImage| PromptImage::accepted(&image.mime, &image.data).is_some();
                if images.len() > MAX_IMAGES || !images.iter().all(accepted) {
                    return Err(failure("That image cannot be sent."));
                }
                let mode = if plan { ChatMode::Plan } else { ChatMode::All };
                if session.starts_with(worker_runs::PREFIX) {
                    return workers::write(self, &session, text, images, mode);
                }
                let bot = self.bot_of(&session)?;
                self.private.person_spoke(&[&bot]);
                if session
                    .parse::<SessionKey>()
                    .is_ok_and(|key| key.is_trigger_thread())
                {
                    return Err(failure(bot_profile::ProfileError::TriggerRun));
                }
                self.capture.on.store(capture, Ordering::Relaxed);
                let message = Outgoing {
                    worktree: self.bots.join(&bot).display().to_string(),
                    agent: bot_profile::agent_of(
                        &self.folder(&bot)?.settings().map_err(failure)?.provider,
                    )
                    .ok_or_else(|| failure(bot_profile::ProfileError::Provider))?,
                    choice: ChatChoice {
                        model: None,
                        effort: None,
                        mode: Some(mode),
                    },
                    text,
                    images,
                    to: None,
                    origin: None,
                };
                self.chat.enqueue(&session, &message).map_err(failure)?;
                Ok(Value::Null)
            }
            BotRequest::Unqueue { session, message } => {
                database
                    .unqueue_chat_message(&session, message)
                    .map_err(failure)?;
                self.chat.announce_queue(&session, None);
                Ok(Value::Null)
            }
            BotRequest::Answer {
                session,
                permission,
                choice,
            } => {
                let (target, asked) = self.asked(&session, permission)?;
                self.chat
                    .sessions
                    .answer(&target, asked, choice)
                    .map_err(failure)?;
                self.chat.runs.resumed(&session);
                self.log.answered(&session, permission);
                Ok(Value::Null)
            }
            BotRequest::Reply {
                session,
                question,
                answers,
            } => {
                let (target, asked) = self.asked(&session, question)?;
                self.chat
                    .sessions
                    .reply(&target, asked, answers)
                    .map_err(failure)?;
                self.chat.runs.resumed(&session);
                self.log.answered(&session, question);
                Ok(Value::Null)
            }
            BotRequest::Cancel { session } => {
                if let Some(id) = channel_of(&session) {
                    return self.stop_channel(id);
                }
                self.chat.sessions.cancel(&session).map_err(failure)?;
                workers::stop(self, &session)?;
                Ok(Value::Null)
            }
            BotRequest::StopWorker { session, member } => {
                workers::stop_one(self, &session, &member)?;
                Ok(Value::Null)
            }
            BotRequest::Work { id, origin } => {
                serde_json::to_value(workers::work(self, &id, origin.as_deref())?)
            }
            BotRequest::Events {
                epoch,
                after,
                wait_ms,
            } => serde_json::to_value(self.log.since(
                epoch,
                after,
                Duration::from_millis(u64::from(wait_ms.min(20_000))),
            )),
            BotRequest::Channel { request } => return self.channel_request(request),
            BotRequest::Bridge { request } => return self.bridge_request(request),
            BotRequest::Private => serde_json::to_value(self.private_state()),
            BotRequest::Upload { text } => serde_json::to_value(self.upload(&text)?),
            BotRequest::Move { request } => return self.move_step(request),
            BotRequest::Triggers { id, request } => {
                self.folder(&id)?;
                serde_json::to_value(self.triggers.rules.handle(&id, request).map_err(failure)?)
            }
            BotRequest::Connections { id, request } => {
                serde_json::to_value(self.triggers.connect(&id, request).map_err(failure)?)
            }
            BotRequest::HeldTriggers => {
                serde_json::to_value(self.triggers.rules.held().map_err(failure)?)
            }
            BotRequest::Manage { id, request } => return self.manage(&id, request),
            BotRequest::Tool {
                session,
                tool,
                arguments,
            } => Ok(self.tool(&session, &tool, &arguments)),
            BotRequest::Retire => Ok(json!(!self.busy())),
        };
        value.map_err(failure)
    }

    /// Keeps a file the person attached where the agents of this host can read it.
    fn upload(&self, text: &str) -> Result<String, RpcFailure> {
        let dir = self.dir.join("attachments");
        std::fs::create_dir_all(&dir).map_err(failure)?;
        let path = dir.join(format!("{}.md", uuid::Uuid::new_v4().simple()));
        private_file::write(&path, text.as_bytes()).map_err(failure)?;
        Ok(path.display().to_string())
    }

    fn busy(&self) -> bool {
        self.log.busy()
            // A worker's turn does not show in the log while the bot itself is quiet.
            || workers::running(self, "bot:").unwrap_or(true)
            || self.capture.busy() || self.triggers.running.load(Ordering::Acquire)
            || self.commands.any_running(None)
            || self.projects.busy()
    }

    fn quit(&self) {
        let _ = std::fs::remove_file(self.dir.join(SOCKET));
        if let Err(error) = self.chat.history.flush_all() {
            eprintln!("could not save the conversations: {error}");
        }
        self.chat.sessions.shutdown();
        self.projects.shutdown();
    }

    fn connection(self: &Arc<Self>, stream: UnixStream, token: &str) -> io::Result<()> {
        let mut line = String::new();
        let mut reader = BufReader::new(stream.try_clone()?);
        (&mut reader).take(MAX_LINE).read_line(&mut line)?;
        if let Ok(attach) = serde_json::from_str::<Attach>(&line) {
            if attach.token != token {
                return Ok(());
            }
            // What the client sent along with the first line is already in the reader.
            return self.projects.serve(self, &attach.attach, stream, reader);
        }
        let Ok(envelope) = serde_json::from_str::<Envelope>(&line) else {
            return Ok(());
        };
        if envelope.token != token {
            return Ok(());
        }
        let retiring = matches!(envelope.request, BotRequest::Retire);
        if !retiring {
            *self.touched.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
        }
        let response = self.handle(envelope.request);
        let leaving = retiring && response == Ok(json!(true));
        // Gone before the answer, so the next request starts another instead of reaching this one.
        if leaving {
            self.quit();
        }
        let mut answer = serde_json::to_vec(&response)?;
        answer.push(b'\n');
        let written = (&stream).write_all(&answer);
        if leaving {
            std::process::exit(0);
        }
        Ok(written?)
    }
}

/// Runs the daemon in `dir` until it has nothing left to do. A second one returns at once.
pub fn serve(dir: &Path) -> Result<(), String> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let text = |error: io::Error| error.to_string();
    crate::stdio::private_directory(dir).map_err(text)?;
    let lock = std::fs::File::options()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(dir.join(LOCK))
        .map_err(text)?;
    // Held with no socket to connect to: its holder is leaving, and this one takes its place.
    let deadline = Instant::now() + LAUNCH_WAIT;
    while rustix::fs::flock(&lock, rustix::fs::FlockOperation::NonBlockingLockExclusive).is_err() {
        if UnixStream::connect(dir.join(SOCKET)).is_ok() || Instant::now() >= deadline {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    // Read before anything can replace the file.
    let version = version();
    let daemon = Daemon::open(dir)?;
    let token = uuid::Uuid::new_v4().simple().to_string();
    private_file::write(&dir.join(TOKEN), token.as_bytes()).map_err(text)?;
    private_file::write(&dir.join(VERSION_FILE), version.as_bytes()).map_err(text)?;
    let socket = dir.join(SOCKET);
    let _ = std::fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket).map_err(text)?;
    std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600)).map_err(text)?;
    triggers::serve(daemon.clone());
    let watched = daemon.clone();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_secs(30));
            watched.chat.sessions.end_idle(IDLE_PROCESS);
            watched.projects.end_idle();
            let quiet = watched
                .touched
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .elapsed();
            // A bot with a trigger on keeps the daemon up for its events.
            // shortcut: nothing starts the daemon after a reboot until a desktop connects.
            if quiet >= IDLE_DAEMON
                && !watched.busy()
                && !watched.triggers.waiting()
                && !watched.projects.attached()
            {
                watched.quit();
                std::process::exit(0);
            }
        }
    });
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let (daemon, token) = (daemon.clone(), token.clone());
        std::thread::spawn(move || {
            if let Err(error) = daemon.connection(stream, &token) {
                eprintln!("bot daemon connection: {error}");
            }
        });
    }
    Ok(())
}

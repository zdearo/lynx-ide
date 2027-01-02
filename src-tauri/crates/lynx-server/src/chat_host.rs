//! The project conversations of this host, kept by its daemon so a turn outlives the SSH
//! connection and the desktop. Each runs the chat loop of the app, numbers every event into a log
//! a client can resume from, and applies each command once. Its workers and their reports are the
//! same as a bot's: `bot_daemon::workers`.

use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::net::Shutdown;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use lynx_core::agents::hook_hub::HookHub;
use lynx_core::chat::chat_dispatch::{ChatDispatch, ChatHost, PromptText};
use lynx_core::chat::chat_history::{self, ChatHistory};
use lynx_core::chat::chat_queue::{Outgoing, QueuedMessage};
use lynx_core::chat::chat_sessions::{ChatSessions, SessionTools};
use lynx_core::chat::worker_runs::WorkerStarted;
use lynx_core::chat::{ChatError, ChatEvent, ChatMode};
use uuid::Uuid;

use crate::bot_daemon::Daemon;
use crate::protocol::{self, ChatAction, ChatCommand, ChatRecord};

const LOG: &str = "events.jsonl";
/// Starts the one line that is not a record: why the conversation cannot open.
pub(crate) const UNAVAILABLE: char = '!';
/// How long a finished conversation with nobody watching keeps its agent process.
const IDLE: Duration = Duration::from_secs(30 * 60);
const INTERRUPTED: &str = "The host stopped this conversation's process during a turn. \
    Send a message to resume it.";

/// Marks what the desktop sent. Anything else that reaches a coordinator is a report of its
/// workers, which the desktop has to be told was said.
const FROM_DESKTOP: &str = "desktop";

/// The folder of one conversation, for an id that is safe to be a file name.
pub fn dir(session: &str) -> Option<PathBuf> {
    let safe = !session.is_empty()
        && session.len() <= 64
        && session
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
    safe.then(|| {
        crate::terminal_daemon::state_home()
            .join("chats")
            .join(session)
    })
}

/// Connects to the conversation in the host's daemon, starting the daemon when it is not running.
pub fn connect(session: &str) -> Result<UnixStream, String> {
    dir(session).ok_or("That conversation id is not valid.")?;
    crate::bot_daemon::attach(session)
}

struct Log {
    path: PathBuf,
    file: File,
    seq: u64,
    accepted: HashSet<Uuid>,
    /// A turn or a background task is running.
    busy: bool,
    clients: Vec<mpsc::Sender<String>>,
    /// Workers whose turn has not ended.
    workers: HashSet<String>,
    /// Connections now open, which `clients` only learns of at the next event.
    attached: usize,
    changed: Instant,
}

impl Log {
    fn open(dir: &Path) -> io::Result<Self> {
        let path = dir.join(LOG);
        let mut log = Self {
            file: OpenOptions::new()
                .create(true)
                .append(true)
                .mode(0o600)
                .open(&path)?,
            path,
            seq: 0,
            accepted: HashSet::new(),
            busy: false,
            clients: Vec::new(),
            workers: HashSet::new(),
            attached: 0,
            changed: Instant::now(),
        };
        for record in log.after(0)? {
            log.seq = record.seq;
            log.note(&record);
        }
        if log.busy {
            log.publish(said(ChatEvent::Failed {
                message: INTERRUPTED.to_owned(),
            }));
        }
        // Only a daemon that died leaves these: a conversation is not let go with a worker at work.
        for worker in std::mem::take(&mut log.workers) {
            log.publish(ChatRecord {
                worker: Some(worker),
                ..said(ChatEvent::Failed {
                    message: INTERRUPTED.to_owned(),
                })
            });
        }
        Ok(log)
    }

    fn after(&self, seq: u64) -> io::Result<impl Iterator<Item = ChatRecord> + use<>> {
        Ok(BufReader::new(File::open(&self.path)?)
            .lines()
            .map_while(Result::ok)
            // A line cut by a crash is skipped.
            .filter_map(|line| serde_json::from_str::<ChatRecord>(&line).ok())
            .filter(move |record| record.seq > seq))
    }

    fn note(&mut self, record: &ChatRecord) {
        if let Some(started) = &record.started {
            self.workers.insert(started.session.clone());
            return;
        }
        // A worker's events say nothing of the conversation's own turn.
        if let Some(worker) = &record.worker {
            if matches!(
                record.event,
                Some(ChatEvent::TurnEnded { .. } | ChatEvent::Failed { .. } | ChatEvent::Closed)
            ) {
                self.workers.remove(worker);
            }
            return;
        }
        self.busy &= !record.ended;
        self.busy |= record.opens_turn;
        if let Some(id) = record.accepted {
            self.accepted.insert(id);
        }
        match &record.event {
            Some(ChatEvent::TurnStarted) => self.busy = true,
            Some(ChatEvent::Background { tasks }) if !tasks.is_empty() => self.busy = true,
            Some(ChatEvent::TurnEnded { .. } | ChatEvent::Failed { .. } | ChatEvent::Closed) => {
                self.busy = false
            }
            _ => {}
        }
    }

    fn publish(&mut self, mut record: ChatRecord) {
        self.seq += 1;
        record.seq = self.seq;
        self.note(&record);
        self.changed = Instant::now();
        let Ok(line) = serde_json::to_string(&record) else {
            return;
        };
        if let Err(error) = writeln!(self.file, "{line}") {
            eprintln!("could not keep a chat event: {error}");
        }
        self.clients
            .retain(|client| client.send(line.clone()).is_ok());
    }
}

fn said(event: ChatEvent) -> ChatRecord {
    ChatRecord {
        event: Some(event),
        ..ChatRecord::default()
    }
}

fn lock(log: &Mutex<Log>) -> MutexGuard<'_, Log> {
    log.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Two desktops may answer the same card: the first answer counts, a later one changes nothing.
fn first_wins(outcome: Result<(), ChatError>) -> Result<(), String> {
    match outcome {
        Err(ChatError::UnknownPermission) => Ok(()),
        outcome => outcome.map_err(|error| error.to_string()),
    }
}

/// One conversation: its agents and the log of what they said.
pub(crate) struct Host {
    dir: PathBuf,
    session: String,
    log: Arc<Mutex<Log>>,
    /// The coordinator's and its workers' agents, over the history and the queue of the daemon.
    pub(crate) chat: ChatDispatch,
}

/// Where the loop of a project conversation tells what happens: its log.
struct Published {
    session: String,
    log: Arc<Mutex<Log>>,
    history: Arc<ChatHistory>,
    sessions: Weak<ChatSessions>,
    /// Keeps the team's tasks, the same for every conversation of the daemon.
    team: Arc<dyn ChatHost>,
}

impl ChatHost for Published {
    fn event(&self, session: &str, event: &ChatEvent) {
        let agent_session = self
            .sessions
            .upgrade()
            .and_then(|sessions| sessions.agent_session(session));
        lock(&self.log).publish(ChatRecord {
            worker: (session != self.session).then(|| session.to_owned()),
            agent_session,
            ..said(event.clone())
        });
    }

    fn queue(&self, session: &str, _: Vec<QueuedMessage>, sent: Option<PromptText>) {
        // A message that waited here begins a turn the desktop has not seen start.
        if sent.is_some() && session == self.session {
            lock(&self.log).publish(said(ChatEvent::TurnStarted));
        }
    }

    fn divert(&self, _: &str, event: ChatEvent) -> Option<ChatEvent> {
        Some(event)
    }

    fn take(&self, session: &str, message: Outgoing) -> Option<Outgoing> {
        if session == self.session && message.origin.as_deref() != Some(FROM_DESKTOP) {
            lock(&self.log).publish(ChatRecord {
                report: Some(message.text.clone()),
                ..ChatRecord::default()
            });
        }
        Some(message)
    }

    fn worker_started(&self, started: WorkerStarted) {
        let effort = self.history.database().chat_launch(&started.session);
        lock(&self.log).publish(ChatRecord {
            started: Some(Box::new(protocol::WorkerStarted {
                effort: effort.ok().flatten().and_then(|(.., effort)| effort),
                session: started.session,
                member: started.member,
                role: started.role,
                agent: started.agent,
                model: started.model,
                text: started.text,
            })),
            ..ChatRecord::default()
        });
    }

    fn report(&self, session: &str, failed: bool, summary: &str) -> Result<(), String> {
        self.team.report(session, failed, summary)
    }

    fn worker_ended(&self, session: &str) -> Result<(), String> {
        self.team.worker_ended(session)
    }
}

/// What the agents of a project conversation are told and given.
struct HostTools {
    hub: HookHub,
    daemon: Weak<Daemon>,
}

impl SessionTools for HostTools {
    fn open(&self, session: &str, _worktree: &str) -> Vec<(String, String)> {
        self.hub.register_sink(session, Arc::new(|_| true));
        self.hub.session_env(session)
    }

    fn context(&self) -> String {
        let base = "You are running inside Lynx, on the person's remote machine.\n";
        let workers = self
            .daemon
            .upgrade()
            .is_some_and(|daemon| daemon.orchestrates());
        match std::env::current_exe() {
            Ok(executable) => format!(
                "{base}The Lynx browser{} tools run from your shell: `\"{}\" --cli list` lists them.\n",
                if workers { " and worker" } else { "" },
                executable.display()
            ),
            Err(_) => base.to_owned(),
        }
    }

    fn forget(&self, session: &str) {
        self.hub.unregister(session);
    }

    fn release(&self, session: &str) {
        self.hub.unregister(session);
    }
}

/// The conversations in memory. One leaves when closed or left idle; its log stays on disk.
#[derive(Default)]
pub(crate) struct ProjectChats(Mutex<HashMap<String, Arc<Host>>>);

impl ProjectChats {
    fn hosts(&self) -> MutexGuard<'_, HashMap<String, Arc<Host>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The conversation of `session` in memory, taken from its folder if it is not.
    pub(crate) fn open(&self, daemon: &Arc<Daemon>, session: &str) -> io::Result<Arc<Host>> {
        let dir = dir(session).ok_or(io::ErrorKind::InvalidInput)?;
        let mut hosts = self.hosts();
        if let Some(host) = hosts.get(session) {
            return Ok(Arc::clone(host));
        }
        let host = Host::open(daemon, &dir, session)?;
        hosts.insert(session.to_owned(), Arc::clone(&host));
        Ok(host)
    }

    /// Serves one client of `session` until it leaves.
    pub(crate) fn serve(
        &self,
        daemon: &Arc<Daemon>,
        session: &str,
        mut stream: UnixStream,
        reader: BufReader<UnixStream>,
    ) -> io::Result<()> {
        let host = match self.open(daemon, session) {
            Ok(host) => host,
            Err(error) => {
                // Said, not just hung up on: the client would retry forever.
                writeln!(stream, "{UNAVAILABLE}{error}")?;
                return Err(error);
            }
        };
        lock(&host.log).attached += 1;
        let served = host.client(stream, reader, daemon);
        lock(&host.log).attached -= 1;
        served
    }

    /// A turn, a background task or a worker is running.
    pub(crate) fn busy(&self) -> bool {
        self.hosts()
            .values()
            .any(|host| lock(&host.log).busy || host.working())
    }

    pub(crate) fn attached(&self) -> bool {
        self.hosts()
            .values()
            .any(|host| lock(&host.log).attached > 0)
    }

    pub(crate) fn end_idle(&self) {
        self.hosts().retain(|_, host| {
            let log = lock(&host.log);
            let idle =
                log.attached == 0 && !log.busy && !host.working() && log.changed.elapsed() >= IDLE;
            if idle {
                host.chat.sessions.shutdown();
            }
            !idle
        });
    }

    pub(crate) fn shutdown(&self) {
        for host in self.hosts().values() {
            host.chat.sessions.shutdown();
        }
    }
}

impl Host {
    fn open(daemon: &Arc<Daemon>, dir: &Path, session: &str) -> io::Result<Arc<Self>> {
        let session = session.to_owned();
        crate::stdio::private_directory(dir)?;
        let log = Arc::new(Mutex::new(Log::open(dir)?));
        let slot: Arc<OnceLock<Weak<Host>>> = Arc::default();
        let relay = Arc::clone(&slot);
        let sessions = Arc::new(ChatSessions::new(dir.to_path_buf(), move |from, event| {
            if let Some(host) = relay.get().and_then(Weak::upgrade) {
                host.chat.relay(from, event);
            }
        }));
        sessions.connect(Arc::new(HostTools {
            hub: daemon.hub.clone(),
            daemon: Arc::downgrade(daemon),
        }));
        let published = Arc::new(Published {
            session: session.clone(),
            log: Arc::clone(&log),
            history: daemon.chat.history.clone(),
            sessions: Arc::downgrade(&sessions),
            team: daemon.chat.host.clone(),
        });
        let host = Arc::new(Self {
            dir: dir.to_path_buf(),
            session,
            log,
            chat: ChatDispatch {
                history: daemon.chat.history.clone(),
                sessions,
                queue: daemon.chat.queue.clone(),
                runs: daemon.chat.runs.clone(),
                host: published,
            },
        });
        let _ = slot.set(Arc::downgrade(&host));
        Ok(host)
    }

    fn workers(&self) -> Vec<String> {
        self.chat
            .history
            .workers(&self.session)
            .unwrap_or_else(|error| {
                eprintln!("could not read a chat's workers: {error}");
                Vec::new()
            })
    }

    /// An agent of this conversation has something going: a worker, or what it left running in the
    /// background after its turn, which ending the process would kill with nobody told.
    fn working(&self) -> bool {
        self.chat.sessions.occupied("")
            || self
                .workers()
                .iter()
                .any(|worker| self.chat.runs.running(worker))
    }

    /// Hands what the workers reported to the coordinator, now or when its turn ends.
    pub(crate) fn hand_over(&self, text: &str) -> Result<(), String> {
        let database = self.chat.history.database();
        let mode = database
            .chat_mode(&self.session)
            .map_err(|error| error.to_string())?;
        self.chat
            .submit_report(&self.session, text, mode.unwrap_or(ChatMode::All))
            .map_err(|error| error.to_string())
    }

    /// The agent's own id of a conversation this host has not kept yet, from whoever has it.
    fn take_up(&self, worktree: &str, agent_session: &str) -> Result<(), String> {
        let history = &self.chat.history;
        if history
            .agent_session(&self.session)
            .map_err(|error| error.to_string())?
            .is_some()
        {
            return Ok(());
        }
        history
            .database()
            .start_chat(&self.session, worktree, chat_history::now() / 1000)
            .and_then(|()| history.keep_agent_session(&self.session, agent_session))
            .map_err(|error| error.to_string())
    }

    fn close(&self) -> Result<(), String> {
        let text = |error: lynx_core::storage::DatabaseError| error.to_string();
        let history = &self.chat.history;
        for worker in self.workers() {
            self.chat.stop_worker(&worker);
            self.chat.queue.forget(&worker);
            history.delete(&worker).map_err(text)?;
        }
        self.chat.sessions.close(&self.session);
        self.chat.sessions.shutdown();
        self.chat.queue.forget(&self.session);
        history.delete(&self.session).map_err(text)
    }
}

impl Host {
    /// The first line is the last `seq` the client saw; every line after it is a command.
    fn client(
        &self,
        stream: UnixStream,
        reader: BufReader<UnixStream>,
        daemon: &Arc<Daemon>,
    ) -> io::Result<()> {
        let mut lines = reader.lines();
        let Some(first) = lines.next() else {
            return Ok(());
        };
        let after: u64 = first?.parse().map_err(|_| io::ErrorKind::InvalidData)?;
        let (sender, outgoing) = mpsc::channel::<String>();
        {
            // Replay and subscribe under one lock, so nothing falls between them.
            let mut log = lock(&self.log);
            for record in log.after(after)? {
                let _ = sender.send(serde_json::to_string(&record)?);
            }
            log.clients.push(sender);
        }
        let mut writer = stream;
        thread::spawn(move || {
            while let Ok(line) = outgoing.recv() {
                if writeln!(writer, "{line}").is_err() {
                    break;
                }
            }
            let _ = writer.shutdown(Shutdown::Both);
        });
        for line in lines {
            let command: ChatCommand = serde_json::from_str(&line?)?;
            self.apply(command, daemon);
        }
        Ok(())
    }

    fn apply(&self, command: ChatCommand, daemon: &Arc<Daemon>) {
        {
            // Kept before it runs: a crash in between loses the command, never repeats it.
            let mut log = lock(&self.log);
            if log.accepted.contains(&command.id) {
                return;
            }
            let opens_turn =
                command.target.is_none() && matches!(command.action, ChatAction::Send { .. });
            log.publish(ChatRecord {
                accepted: Some(command.id),
                opens_turn,
                ..ChatRecord::default()
            });
        }
        // A worker is answered and stopped through the conversation that started it.
        let session = command.target.as_deref().unwrap_or(&self.session);
        if let Some(worker) = command.target.as_deref() {
            if !self.workers().iter().any(|known| known == worker) {
                return;
            }
            match command.action {
                ChatAction::Cancel => return self.chat.stop_worker(worker),
                _ => self.chat.runs.resumed(worker),
            }
        }
        let sessions = &self.chat.sessions;
        let outcome = match command.action {
            ChatAction::Send {
                worktree,
                agent,
                orchestration,
                choice,
                resume,
                text,
                images,
                instructions,
            } => daemon
                .set_orchestration(orchestration)
                .and_then(|()| match &resume {
                    Some(resume) if session == self.session => self.take_up(&worktree, resume),
                    _ => Ok(()),
                })
                .and_then(|()| {
                    if let Some(instructions) = &instructions {
                        sessions.brief(session, instructions);
                    }
                    let message = Outgoing {
                        worktree,
                        agent,
                        choice,
                        text,
                        images,
                        to: None,
                        origin: Some(FROM_DESKTOP.to_owned()),
                    };
                    self.chat
                        .enqueue(session, &message)
                        .map_err(|error| error.to_string())
                }),
            ChatAction::End => {
                sessions.end(session);
                self.chat.queue.forget(session);
                lock(&self.log).publish(ChatRecord {
                    ended: true,
                    ..ChatRecord::default()
                });
                return;
            }
            ChatAction::Cancel => sessions.cancel(session).map_err(|error| error.to_string()),
            ChatAction::Answer { permission, choice } => {
                first_wins(sessions.answer(session, permission, choice))
            }
            ChatAction::Reply { question, answers } => {
                first_wins(sessions.reply(session, question, answers))
            }
            ChatAction::Close => {
                if let Err(error) = self.close() {
                    eprintln!("could not remove a closed chat's history: {error}");
                }
                if let Err(error) = std::fs::remove_dir_all(&self.dir) {
                    eprintln!("could not remove a closed chat: {error}");
                }
                daemon.projects.hosts().remove(&self.session);
                // The writers end once they have sent what was published, and hang up.
                lock(&self.log).clients.clear();
                return;
            }
        };
        if let Err(message) = outcome {
            lock(&self.log).publish(said(ChatEvent::Failed { message }));
        }
    }
}

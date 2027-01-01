//! The project conversations of this host, kept by its daemon so a turn outlives the SSH
//! connection and the desktop. Each runs the same chat registry as the app, numbers every event
//! into a log a client can resume from, and applies each command once.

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

use lynx_core::chat::chat_sessions::ChatSessions;
use lynx_core::chat::{ChatError, ChatEvent, Prompt};
use uuid::Uuid;

use crate::chat_workers::{HostTools, Note, Workers};
use crate::protocol::{ChatAction, ChatCommand, ChatRecord};

const LOG: &str = "events.jsonl";
/// Starts the one line that is not a record: why the conversation cannot open.
pub(crate) const UNAVAILABLE: char = '!';
/// How long a finished conversation with nobody watching keeps its agent process.
const IDLE: Duration = Duration::from_secs(30 * 60);
const INTERRUPTED: &str = "The host stopped this conversation's process during a turn. \
    Send a message to resume it.";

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
        // A worker's events say nothing of the conversation's own turn.
        if record.worker.is_some() || record.report.is_some() || record.started.is_some() {
            return;
        }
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

struct Host {
    dir: PathBuf,
    session: String,
    log: Arc<Mutex<Log>>,
    sessions: Arc<ChatSessions>,
    workers: Arc<Workers>,
}

/// The conversations in memory. One leaves when closed or left idle; its log stays on disk.
#[derive(Default)]
pub(crate) struct ProjectChats(Mutex<HashMap<String, Arc<Host>>>);

impl ProjectChats {
    fn hosts(&self) -> MutexGuard<'_, HashMap<String, Arc<Host>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Serves one client of `session` until it leaves.
    pub(crate) fn serve(
        &self,
        session: &str,
        mut stream: UnixStream,
        reader: BufReader<UnixStream>,
    ) -> io::Result<()> {
        let dir = dir(session).ok_or(io::ErrorKind::InvalidInput)?;
        let host = {
            let mut hosts = self.hosts();
            match hosts.get(session) {
                Some(host) => Arc::clone(host),
                None => {
                    let host = match Host::open(&dir, session) {
                        Ok(host) => host,
                        Err(error) => {
                            // Said, not just hung up on: the client would retry forever.
                            writeln!(stream, "{UNAVAILABLE}{error}")?;
                            return Err(error);
                        }
                    };
                    hosts.insert(session.to_owned(), Arc::clone(&host));
                    host
                }
            }
        };
        lock(&host.log).attached += 1;
        let served = host.client(stream, reader, self);
        lock(&host.log).attached -= 1;
        served
    }

    /// A turn, a background task or a worker is running.
    pub(crate) fn busy(&self) -> bool {
        self.hosts()
            .values()
            .any(|host| lock(&host.log).busy || host.workers.any_running())
    }

    pub(crate) fn attached(&self) -> bool {
        self.hosts()
            .values()
            .any(|host| lock(&host.log).attached > 0)
    }

    pub(crate) fn end_idle(&self) {
        self.hosts().retain(|_, host| {
            let log = lock(&host.log);
            let idle = log.attached == 0
                && !log.busy
                && !host.workers.any_running()
                && log.changed.elapsed() >= IDLE;
            if idle {
                host.sessions.shutdown();
            }
            !idle
        });
    }

    pub(crate) fn shutdown(&self) {
        for host in self.hosts().values() {
            host.sessions.shutdown();
        }
    }
}

impl Host {
    fn open(dir: &Path, session: &str) -> io::Result<Arc<Self>> {
        let session = session.to_owned();
        crate::stdio::private_directory(dir)?;
        let log = Arc::new(Mutex::new(Log::open(dir)?));
        let registry: Arc<OnceLock<Weak<ChatSessions>>> = Arc::default();
        let published = Arc::clone(&log);
        let workers = Workers::start(
            &session,
            dir.to_path_buf(),
            &crate::terminal_daemon::state_home().join("team.db"),
            Arc::clone(&registry),
            Box::new(move |note| {
                let record = match note {
                    Note::Started(started) => ChatRecord {
                        started: Some(started),
                        ..ChatRecord::default()
                    },
                    Note::Event {
                        worker,
                        event,
                        agent_session,
                    } => ChatRecord {
                        worker: Some(worker),
                        event: Some(event),
                        agent_session,
                        ..ChatRecord::default()
                    },
                    Note::Report(report) => ChatRecord {
                        report: Some(report),
                        ..ChatRecord::default()
                    },
                };
                lock(&published).publish(record);
            }),
        )
        .map_err(io::Error::other)?;
        let (events, seen, id, team) = (
            Arc::clone(&log),
            Arc::clone(&registry),
            session.clone(),
            Arc::clone(&workers),
        );
        let sessions = Arc::new(ChatSessions::new(dir.to_path_buf(), move |from, event| {
            if from != id {
                return team.observe(from, event);
            }
            let agent_session = seen
                .get()
                .and_then(Weak::upgrade)
                .and_then(|sessions| sessions.agent_session(&id));
            lock(&events).publish(ChatRecord {
                agent_session,
                ..said(event)
            });
        }));
        let _ = registry.set(Arc::downgrade(&sessions));
        sessions.connect(Arc::new(HostTools(Arc::clone(&workers))));
        Ok(Arc::new(Self {
            dir: dir.to_path_buf(),
            session,
            log,
            sessions,
            workers,
        }))
    }
}

impl Host {
    /// The first line is the last `seq` the client saw; every line after it is a command.
    fn client(
        &self,
        stream: UnixStream,
        reader: BufReader<UnixStream>,
        chats: &ProjectChats,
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
            self.apply(command, chats);
        }
        Ok(())
    }

    fn apply(&self, command: ChatCommand, chats: &ProjectChats) {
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
            match command.action {
                ChatAction::Cancel => return self.workers.stop(worker),
                _ => self.workers.resumed(worker),
            }
        }
        let outcome = match command.action {
            ChatAction::Send {
                worktree,
                agent,
                orchestration,
                choice,
                resume,
                text,
                images,
            } => {
                self.workers.configure(orchestration, choice.mode);
                self.sessions
                    .send(
                        session,
                        &worktree,
                        agent,
                        choice,
                        resume.as_deref(),
                        Prompt { text, images },
                    )
                    .map_err(|error| error.to_string())
            }
            ChatAction::Cancel => self
                .sessions
                .cancel(session)
                .map_err(|error| error.to_string()),
            ChatAction::Answer { permission, choice } => {
                first_wins(self.sessions.answer(session, permission, choice))
            }
            ChatAction::Reply { question, answers } => {
                first_wins(self.sessions.reply(session, question, answers))
            }
            ChatAction::Close => {
                self.sessions.close(&self.session);
                self.sessions.shutdown();
                if let Err(error) = std::fs::remove_dir_all(&self.dir) {
                    eprintln!("could not remove a closed chat: {error}");
                }
                chats.hosts().remove(&self.session);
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

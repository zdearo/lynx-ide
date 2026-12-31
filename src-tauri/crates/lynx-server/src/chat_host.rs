//! One process per conversation on this host, so a turn outlives the SSH connection and the
//! desktop. It runs the same chat registry as the app, numbers every event into a log a client
//! can resume from, and applies each command once.

use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use lynx_core::chat::chat_sessions::ChatSessions;
use lynx_core::chat::{ChatEvent, Prompt};
use uuid::Uuid;

use crate::chat_workers::{HostTools, Note, Workers};
use crate::protocol::{ChatAction, ChatCommand, ChatRecord};

const SOCKET: &str = "sock";
const LOG: &str = "events.jsonl";
/// How long a finished conversation with nobody watching keeps its agent process.
const IDLE: Duration = Duration::from_secs(30 * 60);
const LAUNCH_WAIT: Duration = Duration::from_secs(10);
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

/// Connects to the conversation's process, starting it detached when it is not running.
pub fn connect(session: &str) -> Result<UnixStream, String> {
    let dir = dir(session).ok_or("That conversation id is not valid.")?;
    let socket = dir.join(SOCKET);
    if let Ok(stream) = UnixStream::connect(&socket) {
        return Ok(stream);
    }
    crate::stdio::private_directory(&dir).map_err(|error| error.to_string())?;
    launch(&dir)?;
    let deadline = Instant::now() + LAUNCH_WAIT;
    loop {
        match UnixStream::connect(&socket) {
            Ok(stream) => return Ok(stream),
            Err(_) if Instant::now() < deadline => thread::sleep(Duration::from_millis(50)),
            Err(error) => return Err(format!("The chat process did not start: {error}")),
        }
    }
}

/// Through the account's shell, so the agents are found where its terminals find them.
fn launch(dir: &Path) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let shell = crate::terminal_daemon::host_shell();
    let posix = ["/bash", "/zsh"].iter().any(|name| shell.ends_with(name));
    let mut command = Command::new(if posix { shell.as_str() } else { "/bin/sh" });
    command
        .arg(if posix { "-lic" } else { "-lc" })
        .arg(r#"exec "$0" --chat-host "$1""#)
        .arg(executable)
        .arg(dir)
        .envs(crate::terminal_daemon::claude_token_env())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // SAFETY: setsid only affects the child being exec'd.
    unsafe {
        command.pre_exec(|| {
            rustix::process::setsid()
                .map(drop)
                .map_err(|error| io::Error::from_raw_os_error(error.raw_os_error()))
        });
    }
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

struct Log {
    path: PathBuf,
    file: File,
    seq: u64,
    accepted: HashSet<Uuid>,
    /// A turn or a background task is running.
    busy: bool,
    clients: Vec<mpsc::Sender<String>>,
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

struct Host {
    dir: PathBuf,
    session: String,
    log: Arc<Mutex<Log>>,
    sessions: Arc<ChatSessions>,
    workers: Arc<Workers>,
}

/// Runs the conversation kept in `dir` until it is closed or left idle.
pub fn serve(dir: &Path) -> io::Result<()> {
    let session = dir
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(io::ErrorKind::InvalidInput)?
        .to_owned();
    crate::stdio::private_directory(dir)?;
    let guard = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(dir.join("lock"))?;
    if rustix::fs::flock(&guard, rustix::fs::FlockOperation::NonBlockingLockExclusive).is_err() {
        return Ok(());
    }
    let socket = dir.join(SOCKET);
    let _ = std::fs::remove_file(&socket);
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
    let listener = UnixListener::bind(&socket)?;
    let host = Arc::new(Host {
        dir: dir.to_path_buf(),
        session,
        log: Arc::clone(&log),
        sessions: Arc::clone(&sessions),
        workers: Arc::clone(&workers),
    });
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let host = Arc::clone(&host);
            thread::spawn(move || {
                if let Err(error) = host.client(stream) {
                    eprintln!("chat client: {error}");
                }
            });
        }
    });
    loop {
        thread::sleep(Duration::from_secs(30));
        let log = lock(&log);
        if log.clients.is_empty()
            && !log.busy
            && !workers.any_running()
            && log.changed.elapsed() >= IDLE
        {
            break;
        }
    }
    let _ = std::fs::remove_file(socket);
    sessions.shutdown();
    Ok(())
}

impl Host {
    /// The first line is the last `seq` the client saw; every line after it is a command.
    fn client(&self, stream: UnixStream) -> io::Result<()> {
        let mut lines = BufReader::new(stream.try_clone()?).lines();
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
        });
        for line in lines {
            let command: ChatCommand = serde_json::from_str(&line?)?;
            self.apply(command);
        }
        Ok(())
    }

    fn apply(&self, command: ChatCommand) {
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
            ChatAction::Answer { permission, choice } => self
                .sessions
                .answer(session, permission, choice)
                .map_err(|error| error.to_string()),
            ChatAction::Reply { question, answers } => self
                .sessions
                .reply(session, question, answers)
                .map_err(|error| error.to_string()),
            ChatAction::Close => {
                self.sessions.close(&self.session);
                self.sessions.shutdown();
                if let Err(error) = std::fs::remove_dir_all(&self.dir) {
                    eprintln!("could not remove a closed chat: {error}");
                }
                std::process::exit(0);
            }
        };
        if let Err(message) = outcome {
            lock(&self.log).publish(said(ChatEvent::Failed { message }));
        }
    }
}

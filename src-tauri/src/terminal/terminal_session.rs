use crate::unix_secs::UnixSecs;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use lynx_pty_daemon::utf8_stream_decoder::Utf8StreamDecoder;
use portable_pty::{
    ChildKiller, CommandBuilder, ExitStatus, MasterPty, PtySize, native_pty_system,
};
use serde::Serialize;
use specta::Type;

use crate::agents::activity::AgentStatus;
use crate::agents::agent_monitor::{AgentInput, Foreground, ForegroundSource, MonitorLink};
use crate::agents::harness::HarnessId;
use crate::process::app_image_environment;
use crate::remote::persistent_terminal::{NO_SESSION, PersistentTerminal};

#[cfg(unix)]
use super::foreground_job::command_line;
use super::output_coalescer::coalesce;
use super::shell_resolution::Shell;
use super::terminal_error::TerminalError;
use super::terminal_events::TerminalEventSink;
#[cfg(unix)]
use lynx_pty_daemon::process_group::hang_up_and_reap;
use lynx_pty_daemon::scrollback_buffer::ScrollbackBuffer;

const READ_BUFFER_BYTES: usize = 16 * 1024;
/// Chunks the reader may get ahead of the thread that sends them on (about 4 MiB).
const READ_QUEUE_CHUNKS: usize = 256;
const SCROLLBACK_BYTES: usize = 1024 * 1024;
/// How long the exit notice waits for the reader to drain the last output.
const OUTPUT_DRAIN_GRACE: Duration = Duration::from_secs(1);

pub struct SpawnRequest<'a> {
    pub cwd: &'a Path,
    pub shell: &'a Shell,
    /// The requested command, kept as session metadata.
    pub command: Option<&'a str>,
    /// Typed into a new shell once it starts. An attached shell gets no input.
    pub initial_input: Option<&'a str>,
    pub cols: u16,
    pub rows: u16,
    /// Extra variables for the shell, such as the hook port of an agent session.
    pub env: &'a [(String, String)],
}

#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TerminalInfo {
    pub id: String,
    pub worktree_path: String,
    pub command: Option<String>,
    pub shell: String,
    pub running: bool,
    /// The daemon froze the session to save CPU. Typing into it runs it again.
    pub hibernated: bool,
    pub exit_code: Option<i32>,
    /// When the session started.
    pub started_at: UnixSecs,
    /// The agent CLI this session runs; None for a plain shell.
    pub harness: Option<HarnessId>,
    /// The agent's status while it runs; None for a plain shell or an exited session.
    pub agent_status: Option<AgentStatus>,
    /// A local program can restart, or an SSH transport can rejoin the still-running remote pane.
    pub restorable: bool,
    /// The name the agent keeps for its conversation, when it has one.
    pub title: Option<String>,
}

#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TerminalSnapshot {
    pub data: String,
    /// `seq` of the last chunk contained in `data`; 0 when there is no output yet.
    pub last_seq: u32,
    pub running: bool,
    pub exit_code: Option<i32>,
    /// The size the session runs at: the screen takes it before replaying `data`, which was drawn for it.
    pub cols: u16,
    pub rows: u16,
}

pub struct TerminalSession {
    id: String,
    worktree_path: String,
    command: Option<String>,
    shell_name: String,
    started_at: UnixSecs,
    shared: Arc<SessionShared>,
    /// Every session has one; it also knows whether the session currently runs an agent.
    monitor: MonitorLink,
    /// Shared with the monitor, which reads the foreground through it.
    pty: Arc<Mutex<PtyHandles>>,
    // Only the Unix hangup reads it; on Windows the foreground is found from it at attach time.
    #[cfg_attr(not(unix), allow(dead_code))]
    shell_pid: Option<u32>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    /// The daemon runs the process: ending it is a request to the daemon, not signals from here.
    daemon_owned: bool,
    ssh: Option<PersistentTerminal>,
    /// The daemon froze the session; typing into it runs it again.
    hibernated: AtomicBool,
}

struct PtyHandles {
    writer: Box<dyn Write + Send>,
    master: Box<dyn MasterPty + Send>,
}

/// State the reader and waiter threads share with the session.
struct SessionShared {
    output: Mutex<OutputState>,
    exit: Mutex<Option<Option<i32>>>,
    reader_done: Mutex<bool>,
    reader_done_signal: Condvar,
    ssh_disconnected: AtomicBool,
    ssh_closed: AtomicBool,
    /// The columns and rows the process was last given.
    size: Mutex<(u16, u16)>,
}

struct OutputState {
    scrollback: ScrollbackBuffer,
    seq: u32,
}

impl SessionShared {
    fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        // Every critical section here leaves the data consistent, so poisoning is harmless.
        mutex.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn mark_reader_done(&self) {
        *Self::lock(&self.reader_done) = true;
        self.reader_done_signal.notify_all();
    }

    fn wait_for_reader(&self, timeout: Duration) {
        let done = Self::lock(&self.reader_done);
        let _ = self
            .reader_done_signal
            .wait_timeout_while(done, timeout, |done| !*done);
    }
}

/// The process a session runs and the pieces it talks through: a local PTY, or the same reached
/// through the PTY daemon.
pub struct PtyProcess {
    pub master: Box<dyn MasterPty + Send>,
    pub reader: Box<dyn Read + Send>,
    pub writer: Box<dyn Write + Send>,
    pub killer: Box<dyn ChildKiller + Send + Sync>,
    pub wait: Box<dyn FnOnce() -> std::io::Result<ExitStatus> + Send>,
    pub shell_pid: Option<u32>,
    pub daemon_owned: bool,
}

/// Variables every session gets; the request's own variables are set after these and win.
pub const SESSION_VARIABLES: [(&str, &str); 2] =
    [("COLORTERM", "truecolor"), ("TERM_PROGRAM", "lynx-ide")];

/// Refuses a request that could not start, before anything is started.
pub fn check_request(request: &SpawnRequest<'_>) -> Result<(), TerminalError> {
    if request.cols == 0 || request.rows == 0 {
        return Err(TerminalError::InvalidSize);
    }
    if !request.cwd.is_dir() {
        return Err(TerminalError::InvalidWorkingDirectory(
            request.cwd.display().to_string(),
        ));
    }
    Ok(())
}

impl TerminalSession {
    pub fn spawn(
        id: String,
        request: &SpawnRequest<'_>,
        sink: Arc<dyn TerminalEventSink>,
        monitor: MonitorLink,
    ) -> Result<Self, TerminalError> {
        check_request(request)?;
        let process = local_pty(request, false)?;
        Self::start(id, request, sink, monitor, process)
    }

    /// Runs the same session and PTY UI, but with OpenSSH as its only local process.
    pub(super) fn spawn_ssh(
        id: String,
        worktree: &str,
        request: &SpawnRequest<'_>,
        sink: Arc<dyn TerminalEventSink>,
        monitor: MonitorLink,
        target: PersistentTerminal,
        lifecycle: Arc<Mutex<()>>,
    ) -> Result<Self, TerminalError> {
        check_request(request)?;
        let process = local_pty(request, true)?;
        Self::start_in(
            id,
            worktree.to_owned(),
            request,
            sink,
            monitor,
            process,
            Some((target, lifecycle)),
        )
    }

    /// Runs the session on a process that is already started: its command is typed into it, and
    /// its output and exit are followed from here on.
    pub fn start(
        id: String,
        request: &SpawnRequest<'_>,
        sink: Arc<dyn TerminalEventSink>,
        monitor: MonitorLink,
        process: PtyProcess,
    ) -> Result<Self, TerminalError> {
        Self::start_in(
            id,
            request.cwd.to_string_lossy().into_owned(),
            request,
            sink,
            monitor,
            process,
            None,
        )
    }

    fn start_in(
        id: String,
        worktree_path: String,
        request: &SpawnRequest<'_>,
        sink: Arc<dyn TerminalEventSink>,
        monitor: MonitorLink,
        process: PtyProcess,
        ssh: Option<(PersistentTerminal, Arc<Mutex<()>>)>,
    ) -> Result<Self, TerminalError> {
        let PtyProcess {
            master,
            reader,
            mut writer,
            killer,
            wait,
            shell_pid,
            daemon_owned,
        } = process;
        if let Some(command) = request.initial_input {
            // `\r` is what Enter sends, and works for line editors in raw mode too.
            writer.write_all(format!("{command}\r").as_bytes())?;
            writer.flush()?;
        }

        let shared = Arc::new(SessionShared {
            output: Mutex::new(OutputState {
                scrollback: ScrollbackBuffer::new(SCROLLBACK_BYTES),
                seq: 0,
            }),
            exit: Mutex::new(None),
            reader_done: Mutex::new(false),
            reader_done_signal: Condvar::new(),
            ssh_disconnected: AtomicBool::new(false),
            ssh_closed: AtomicBool::new(false),
            size: Mutex::new((request.cols, request.rows)),
        });

        let pty = Arc::new(Mutex::new(PtyHandles { writer, master }));
        if ssh.is_none() {
            attach_foreground(&monitor, &pty, shell_pid);
        }
        spawn_reader(
            &id,
            reader,
            Arc::clone(&shared),
            Arc::clone(&sink),
            monitor.input.clone(),
        )?;
        let (ssh, lifecycle) = ssh.unzip();
        spawn_waiter(&id, wait, Arc::clone(&shared), sink, lifecycle)?;

        Ok(Self {
            id,
            worktree_path,
            command: request.command.map(str::to_owned),
            shell_name: request.shell.display_name(),
            started_at: UnixSecs::now(),
            shared,
            monitor,
            pty,
            shell_pid,
            killer: Mutex::new(killer),
            daemon_owned,
            ssh,
            hibernated: AtomicBool::new(false),
        })
    }

    pub fn daemon_owned(&self) -> bool {
        self.daemon_owned
    }

    pub fn hibernated(&self) -> bool {
        self.hibernated.load(Ordering::SeqCst)
    }

    pub fn set_hibernated(&self, value: bool) {
        self.hibernated.store(value, Ordering::SeqCst);
    }

    pub fn info(&self) -> TerminalInfo {
        let exit = *SessionShared::lock(&self.shared.exit);
        let running = exit.is_none();
        let slot = *self
            .monitor
            .slot
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        TerminalInfo {
            id: self.id.clone(),
            worktree_path: self.worktree_path.clone(),
            command: self.command.clone(),
            shell: self.shell_name.clone(),
            running,
            hibernated: running && self.hibernated(),
            exit_code: exit.flatten(),
            started_at: self.started_at,
            harness: slot.harness,
            agent_status: if running && slot.harness.is_some() {
                Some(slot.status)
            } else {
                None
            },
            restorable: !running && self.shared.ssh_disconnected.load(Ordering::Acquire),
            // The manager reads the title from the session's record, which the session does not hold.
            title: None,
        }
    }

    pub(super) fn ssh_target(&self) -> Option<&PersistentTerminal> {
        self.ssh.as_ref()
    }

    pub(super) fn mark_ssh_closed(&self) {
        self.shared.ssh_closed.store(true, Ordering::Release);
    }

    pub(super) fn remote_agent_event(
        &self,
        harness: HarnessId,
        payload: serde_json::Value,
    ) -> Result<(), TerminalError> {
        if self.ssh.is_none() {
            return Err(TerminalError::Refused(
                "The terminal is not an SSH worker".to_owned(),
            ));
        }
        if SessionShared::lock(&self.shared.exit).is_some() {
            return Err(TerminalError::NotRunning);
        }
        self.monitor
            .input
            .send(AgentInput::Hook { harness, payload })
            .map_err(|_| TerminalError::NotRunning)
    }

    /// The user has looked at this session.
    pub fn mark_seen(&self) {
        // The monitor ends with the session, so a failed send means nobody is listening.
        let _ = self.monitor.input.send(AgentInput::Seen);
    }

    /// The whole buffered output, for reads that need all of it.
    pub fn snapshot(&self) -> TerminalSnapshot {
        self.capture(ScrollbackBuffer::contents)
    }

    /// What a view that attaches now is given: the state the dropped output left, then the output.
    /// See `ScrollbackBuffer::replay`.
    pub fn replay(&self) -> TerminalSnapshot {
        self.capture(ScrollbackBuffer::replay)
    }

    fn capture(&self, data: impl FnOnce(&ScrollbackBuffer) -> String) -> TerminalSnapshot {
        let exit = *SessionShared::lock(&self.shared.exit);
        let output = SessionShared::lock(&self.shared.output);
        let (cols, rows) = *SessionShared::lock(&self.shared.size);
        TerminalSnapshot {
            data: data(&output.scrollback),
            last_seq: output.seq,
            running: exit.is_none(),
            exit_code: exit.flatten(),
            cols,
            rows,
        }
    }

    pub fn write(&self, data: &str) -> Result<(), TerminalError> {
        if SessionShared::lock(&self.shared.exit).is_some() {
            return Err(TerminalError::NotRunning);
        }
        let mut pty = SessionShared::lock(&self.pty);
        pty.writer.write_all(data.as_bytes())?;
        pty.writer.flush()?;
        drop(pty);
        if matches!(data, "\u{3}" | "\u{4}") {
            let _ = self.monitor.input.send(AgentInput::JobControl);
        }
        Ok(())
    }

    pub fn resize(&self, cols: u16, rows: u16) -> Result<(), TerminalError> {
        if cols == 0 || rows == 0 {
            return Err(TerminalError::InvalidSize);
        }
        SessionShared::lock(&self.pty)
            .master
            .resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|error| TerminalError::Io(std::io::Error::other(error.to_string())))?;
        *SessionShared::lock(&self.shared.size) = (cols, rows);
        Ok(())
    }

    /// Hangs up the shell and whatever it is running in the foreground, then
    /// kills them if they ignore it. Returns without waiting.
    pub fn terminate(&self) {
        // Once the shell is reaped its pid can be reused, so signalling it would hit a stranger.
        if SessionShared::lock(&self.shared.exit).is_some() {
            return;
        }
        if self.daemon_owned {
            let _ = SessionShared::lock(&self.killer).kill();
        } else {
            self.hang_up_local();
        }
    }

    #[cfg(unix)]
    fn hang_up_local(&self) {
        let mut groups = Vec::new();
        // Interactive shells give each foreground job its own process group.
        if let Some(foreground) = SessionShared::lock(&self.pty).master.process_group_leader() {
            groups.push(foreground);
        }
        if let Some(pid) = self.shell_pid.and_then(|pid| i32::try_from(pid).ok()) {
            groups.push(pid);
        }
        hang_up_and_reap(groups);
    }

    #[cfg(not(unix))]
    fn hang_up_local(&self) {
        let _ = SessionShared::lock(&self.killer).kill();
    }
}

/// A local PTY running the request's shell, as a session holds it.
fn local_pty(request: &SpawnRequest<'_>, ssh: bool) -> Result<PtyProcess, TerminalError> {
    let spawn_error = |error: &dyn std::fmt::Display| TerminalError::Spawn(error.to_string());

    let pair = native_pty_system()
        .openpty(PtySize {
            rows: request.rows,
            cols: request.cols,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| spawn_error(&e))?;

    #[cfg(unix)]
    if ssh {
        super::ssh_workspace::prepare_pty(&*pair.master)?;
    }

    let mut command = CommandBuilder::new(&request.shell.program);
    command.args(&request.shell.args);
    command.cwd(request.cwd);
    if ssh {
        super::ssh_workspace::configure_client(&mut command);
    } else {
        // Before the session's own variables, so an explicit request still wins.
        app_image_environment::clean_terminal(&mut command);
        command.env("TERM", "xterm-256color");
        for (key, value) in SESSION_VARIABLES {
            command.env(key, value);
        }
        for (key, value) in request.env {
            command.env(key, value);
        }
    }

    let mut child = pair
        .slave
        .spawn_command(command)
        .map_err(|e| spawn_error(&e))?;
    // Only the child keeps the slave side; otherwise reads never see EOF.
    drop(pair.slave);

    let reader = pair
        .master
        .try_clone_reader()
        .map_err(|e| spawn_error(&e))?;
    let writer = pair.master.take_writer().map_err(|e| spawn_error(&e))?;
    Ok(PtyProcess {
        shell_pid: child.process_id(),
        killer: child.clone_killer(),
        master: pair.master,
        reader,
        writer,
        wait: Box::new(move || child.wait()),
        daemon_owned: false,
    })
}

/// Lets the monitor read this terminal's foreground, through the handle the session writes with.
#[cfg(unix)]
fn attach_foreground(monitor: &MonitorLink, pty: &Arc<Mutex<PtyHandles>>, shell_pid: Option<u32>) {
    let Some(shell_pid) = shell_pid.and_then(|pid| i32::try_from(pid).ok()) else {
        return;
    };
    let source = SessionForeground {
        pty: Arc::clone(pty),
        shell_pid,
    };
    let _ = monitor.input.send(AgentInput::Attach(Arc::new(source)));
}

/// Windows has no foreground group, so the foreground is what the shell has started.
#[cfg(windows)]
fn attach_foreground(monitor: &MonitorLink, _pty: &Arc<Mutex<PtyHandles>>, shell_pid: Option<u32>) {
    let Some(shell_pid) = shell_pid else {
        return;
    };
    let _ = monitor
        .input
        .send(AgentInput::Attach(Arc::new(ShellJobs { shell_pid })));
}

#[cfg(not(any(unix, windows)))]
fn attach_foreground(
    _monitor: &MonitorLink,
    _pty: &Arc<Mutex<PtyHandles>>,
    _shell_pid: Option<u32>,
) {
}

/// The foreground on Windows: the job found under the shell in the process table.
#[cfg(windows)]
struct ShellJobs {
    shell_pid: u32,
}

#[cfg(windows)]
impl ForegroundSource for ShellJobs {
    fn foreground(&self) -> Option<Foreground> {
        Some(super::foreground_job::shell_job(self.shell_pid))
    }
}

/// The foreground of a session's terminal: its shell, or the job the shell started.
#[cfg(unix)]
struct SessionForeground {
    pty: Arc<Mutex<PtyHandles>>,
    shell_pid: i32,
}

#[cfg(unix)]
impl ForegroundSource for SessionForeground {
    fn foreground(&self) -> Option<Foreground> {
        let group = SessionShared::lock(&self.pty)
            .master
            .process_group_leader()?;
        if group == self.shell_pid {
            return Some(Foreground::Shell);
        }
        // A job's group is led by the process that started it, so its pid is the group.
        command_line(group).map(Foreground::Job)
    }
}

fn spawn_reader(
    id: &str,
    mut reader: Box<dyn Read + Send>,
    shared: Arc<SessionShared>,
    sink: Arc<dyn TerminalEventSink>,
    input: Sender<AgentInput>,
) -> Result<(), TerminalError> {
    // Bounded, so a view that cannot keep up slows the program down instead of filling memory.
    let (chunks, queue) = std::sync::mpsc::sync_channel::<String>(READ_QUEUE_CHUNKS);
    std::thread::Builder::new()
        .name(format!("pty-reader-{id}"))
        .spawn(move || {
            let mut buffer = [0u8; READ_BUFFER_BYTES];
            let mut decoder = Utf8StreamDecoder::default();
            loop {
                let read = match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(read) => read,
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                    // Linux reports the closed slave side as EIO: that is the normal end.
                    Err(_) => break,
                };
                let text = decoder.push(&buffer[..read]);
                // The other side is gone when the send fails, and then nobody needs the output.
                if !text.is_empty() && chunks.send(text).is_err() {
                    break;
                }
            }
        })
        .map_err(TerminalError::Io)?;

    let id = id.to_owned();
    std::thread::Builder::new()
        .name(format!("pty-output-{id}"))
        .spawn(move || {
            coalesce(&queue, |text| {
                // The scrollback and the sequence number change together, so a snapshot
                // always matches the last chunk it claims to contain.
                let seq = {
                    let mut output = SessionShared::lock(&shared.output);
                    output.seq = output.seq.saturating_add(1);
                    output.scrollback.push(text.clone());
                    output.seq
                };
                // The monitor also watches a plain shell, for the line that starts a command.
                // It has ended if the send fails, and then nobody needs the output.
                let _ = input.send(AgentInput::Output(text.clone()));
                sink.output(&id, seq, text);
            });
            shared.mark_reader_done();
        })
        .map(|_| ())
        .map_err(TerminalError::Io)
}

fn spawn_waiter(
    id: &str,
    wait: impl FnOnce() -> std::io::Result<portable_pty::ExitStatus> + Send + 'static,
    shared: Arc<SessionShared>,
    sink: Arc<dyn TerminalEventSink>,
    lifecycle: Option<Arc<Mutex<()>>>,
) -> Result<(), TerminalError> {
    let id = id.to_owned();
    std::thread::Builder::new()
        .name(format!("pty-waiter-{id}"))
        .spawn(move || {
            let exit_code = wait()
                .ok()
                .map(|status| i32::try_from(status.exit_code()).unwrap_or(i32::MAX));
            // Let the reader deliver the tail of the output before announcing the exit.
            shared.wait_for_reader(OUTPUT_DRAIN_GRACE);
            // Publish only after the old transport has drained and after a
            // concurrent Close has either confirmed the remote kill or failed.
            let _lifecycle = lifecycle.as_ref().map(|gate| SessionShared::lock(gate));
            let disconnected = lifecycle.is_some() && !matches!(exit_code, Some(0 | NO_SESSION));
            shared
                .ssh_disconnected
                .store(disconnected, Ordering::Release);
            *SessionShared::lock(&shared.exit) = Some(exit_code);
            if shared.ssh_closed.load(Ordering::Acquire) {
                return;
            }
            if disconnected {
                sink.disconnected(&id, exit_code);
            } else {
                sink.exit(&id, exit_code);
            }
        })
        .map(|_| ())
        .map_err(TerminalError::Io)
}

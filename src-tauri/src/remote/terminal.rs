//! Local PTY transports for explicitly opened remote terminals, not local Team sessions.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::thread;
use std::time::{Duration, Instant};

use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde::Serialize;
use specta::Type;
use uuid::Uuid;

use crate::process::app_image_environment;
use crate::terminal::ssh_workspace;

use super::legacy_ssh::RemoteTerminalInvocation;

const MAX_ATTACHMENTS: usize = 16;
const MAX_DIMENSION: u16 = 4096;
const FRAME_BYTES: usize = 8192;
const OUTPUT_QUEUE_FRAMES: usize = 16;
const MAX_UNACKED: u32 = 8;
const ACK_TIMEOUT: Duration = Duration::from_secs(30);
const INPUT_QUEUE_CHUNKS: usize = 16;
const MAX_INPUT_BYTES: usize = 64 * 1024;
const POLL: Duration = Duration::from_millis(20);
const DRAIN_GRACE: Duration = Duration::from_secs(2);
const SHUTDOWN_GRACE: Duration = Duration::from_secs(1);

#[derive(Debug, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RemoteTerminalEvent {
    Data { seq: u32, bytes: Vec<u8> },
    // This is the local SSH exit status, not the status of the persistent remote shell or job.
    Exit { code: Option<u32> },
}

#[derive(Debug, thiserror::Error)]
pub enum RemoteTerminalError {
    #[error("This remote workspace already has an attached terminal")]
    AlreadyAttached,
    #[error("At most {MAX_ATTACHMENTS} remote terminals can be attached at once")]
    Limit,
    #[error("Terminal dimensions must be between 1 and {MAX_DIMENSION}")]
    InvalidSize,
    #[error("This remote terminal is no longer attached")]
    NotAttached,
    #[error("Lynx is closing its remote connections")]
    ShuttingDown,
    #[error("Send at most {MAX_INPUT_BYTES} bytes of terminal input at a time")]
    InputLimit,
    #[error("Remote terminal input is backed up. Try again shortly")]
    InputBusy,
    #[error("Unknown remote terminal output frame")]
    InvalidAck,
    #[error("Could not {operation} the remote terminal: {message}")]
    Transport {
        operation: &'static str,
        message: String,
    },
}

fn transport_error(operation: &'static str, error: impl std::fmt::Display) -> RemoteTerminalError {
    RemoteTerminalError::Transport {
        operation,
        message: error.to_string(),
    }
}

type Master = Box<dyn MasterPty + Send>;

#[derive(Default)]
pub struct RemoteTerminals {
    registry: Arc<Mutex<Registry>>,
}

#[derive(Default)]
struct Registry {
    by_workspace: HashMap<String, Arc<Attachment>>,
    // Detached transports stay here until reaped so reconnect storms and quit are bounded.
    in_flight: HashMap<String, Arc<Attachment>>,
    shutting_down: bool,
}

impl RemoteTerminals {
    pub fn open(
        &self,
        workspace_id: &str,
        invocation: RemoteTerminalInvocation,
        cols: u16,
        rows: u16,
        sink: impl Fn(RemoteTerminalEvent) -> bool + Send + 'static,
    ) -> Result<String, RemoteTerminalError> {
        let size = terminal_size(cols, rows)?;
        let attachment = Arc::new(Attachment::new());
        {
            let mut registry = lock(&self.registry);
            if registry.shutting_down {
                return Err(RemoteTerminalError::ShuttingDown);
            }
            if registry.by_workspace.contains_key(workspace_id) {
                return Err(RemoteTerminalError::AlreadyAttached);
            }
            if registry.in_flight.len() >= MAX_ATTACHMENTS {
                return Err(RemoteTerminalError::Limit);
            }
            registry
                .by_workspace
                .insert(workspace_id.to_owned(), Arc::clone(&attachment));
            registry
                .in_flight
                .insert(attachment.id.clone(), Arc::clone(&attachment));
        }

        let workspace = workspace_id.to_owned();
        let active = Arc::downgrade(&self.registry);
        let transport = Arc::clone(&attachment);
        let (ready, started) = mpsc::channel();
        let launch = thread::Builder::new()
            .name("remote-terminal".into())
            .spawn(move || {
                run_transport(
                    &transport, invocation, size, ready, &sink, active, &workspace,
                )
            })
            .map_err(|error| transport_error("start", error));

        let error = match launch {
            Ok(_) => match started.recv() {
                Ok(result) => return result.map(|()| attachment.id.clone()),
                Err(error) => transport_error("start", error),
            },
            Err(error) => error,
        };
        retire(&self.registry, workspace_id, &attachment.id);
        attachment.mark_finished();
        Err(error)
    }

    pub fn write(&self, id: &str, data: &str) -> Result<(), RemoteTerminalError> {
        if data.len() > MAX_INPUT_BYTES {
            return Err(RemoteTerminalError::InputLimit);
        }
        let active = self
            .attachment(id)
            .ok_or(RemoteTerminalError::NotAttached)?;
        let io = lock(&active.io);
        let io = io.as_ref().ok_or(RemoteTerminalError::NotAttached)?;
        if !active.is_writable() {
            return Err(RemoteTerminalError::NotAttached);
        }
        io.input
            .try_send(data.as_bytes().to_vec())
            .map_err(|error| match error {
                TrySendError::Full(_) => RemoteTerminalError::InputBusy,
                TrySendError::Disconnected(_) => RemoteTerminalError::NotAttached,
            })
    }

    pub fn resize(&self, id: &str, cols: u16, rows: u16) -> Result<(), RemoteTerminalError> {
        let size = terminal_size(cols, rows)?;
        let active = self
            .attachment(id)
            .ok_or(RemoteTerminalError::NotAttached)?;
        let io = lock(&active.io);
        let io = io.as_ref().ok_or(RemoteTerminalError::NotAttached)?;
        if !active.is_writable() {
            return Err(RemoteTerminalError::NotAttached);
        }
        io.master
            .resize(size)
            .map_err(|error| transport_error("resize", error))
    }

    /// The last frame xterm has fully consumed. An ACK racing with a close is harmless.
    pub fn ack(&self, id: &str, seq: u32) -> Result<(), RemoteTerminalError> {
        if let Some(active) = self.attachment(id) {
            lock(&active.flow).ack(seq)?;
        }
        Ok(())
    }

    pub fn close(&self, id: &str) -> Result<(), RemoteTerminalError> {
        lock(&self.registry).by_workspace.retain(|_, current| {
            if current.id == id {
                current.stop();
                false
            } else {
                true
            }
        });
        Ok(())
    }

    pub fn close_workspace(&self, workspace_id: &str) {
        if let Some(current) = lock(&self.registry).by_workspace.remove(workspace_id) {
            current.stop();
        }
    }

    pub fn close_all(&self) {
        let stopping: Vec<_> = {
            let mut registry = lock(&self.registry);
            registry.shutting_down = true;
            registry.by_workspace.clear();
            registry.in_flight.values().cloned().collect()
        };
        for attachment in &stopping {
            attachment.stop();
        }
        // App exit must give SSH a chance to disconnect before background threads are stopped.
        let deadline = Instant::now() + SHUTDOWN_GRACE;
        for attachment in stopping {
            let _ = attachment.finished_signal.wait_timeout_while(
                lock(&attachment.finished),
                deadline.saturating_duration_since(Instant::now()),
                |finished| !*finished,
            );
        }
    }

    fn attachment(&self, id: &str) -> Option<Arc<Attachment>> {
        lock(&self.registry)
            .by_workspace
            .values()
            .find(|current| current.id == id)
            .cloned()
    }
}

impl Drop for RemoteTerminals {
    fn drop(&mut self) {
        self.close_all();
    }
}

struct Attachment {
    id: String,
    stopped: Arc<AtomicBool>,
    exited: AtomicBool,
    io: Mutex<Option<TerminalIo>>,
    flow: Mutex<OutputWindow>,
    finished: Mutex<bool>,
    finished_signal: Condvar,
}

impl Attachment {
    fn new() -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            stopped: Arc::new(AtomicBool::new(false)),
            exited: AtomicBool::new(false),
            io: Mutex::new(None),
            flow: Mutex::new(OutputWindow::new()),
            finished: Mutex::new(false),
            finished_signal: Condvar::new(),
        }
    }

    fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
    }

    fn is_writable(&self) -> bool {
        !self.stopped.load(Ordering::Acquire) && !self.exited.load(Ordering::Acquire)
    }

    fn mark_finished(&self) {
        *lock(&self.finished) = true;
        self.finished_signal.notify_all();
    }
}

struct TerminalIo {
    master: Master,
    input: SyncSender<Vec<u8>>,
}

fn retire(registry: &Mutex<Registry>, workspace: &str, id: &str) -> bool {
    let mut registry = lock(registry);
    registry.in_flight.remove(id);
    if registry
        .by_workspace
        .get(workspace)
        .is_some_and(|current| current.id == id)
    {
        registry.by_workspace.remove(workspace);
        true
    } else {
        false
    }
}

struct OutputWindow {
    sent: u32,
    acked: u32,
    last_credit: Instant,
}

impl OutputWindow {
    fn new() -> Self {
        Self {
            sent: 0,
            acked: 0,
            last_credit: Instant::now(),
        }
    }

    fn full(&self) -> bool {
        self.sent - self.acked >= MAX_UNACKED
    }

    fn mark_sent(&mut self) -> Option<u32> {
        if self.sent == self.acked {
            self.last_credit = Instant::now();
        }
        self.sent = self.sent.checked_add(1)?;
        Some(self.sent)
    }

    fn ack(&mut self, seq: u32) -> Result<(), RemoteTerminalError> {
        if seq > self.sent {
            return Err(RemoteTerminalError::InvalidAck);
        }
        if seq > self.acked {
            self.last_credit = Instant::now();
            self.acked = seq;
        }
        Ok(())
    }
}

fn terminal_size(cols: u16, rows: u16) -> Result<PtySize, RemoteTerminalError> {
    if !(1..=MAX_DIMENSION).contains(&cols) || !(1..=MAX_DIMENSION).contains(&rows) {
        return Err(RemoteTerminalError::InvalidSize);
    }
    Ok(PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    })
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn run_transport(
    attachment: &Attachment,
    invocation: RemoteTerminalInvocation,
    size: PtySize,
    ready: mpsc::Sender<Result<(), RemoteTerminalError>>,
    sink: &dyn Fn(RemoteTerminalEvent) -> bool,
    active: Weak<Mutex<Registry>>,
    workspace: &str,
) {
    let result = launch_transport(invocation, size, Arc::clone(&attachment.stopped));
    let (mut process, io) = match result {
        Ok(result) => result,
        Err(error) => {
            // Release the reservation before allowing a retry from the caller.
            if let Some(active) = active.upgrade() {
                retire(&active, workspace, &attachment.id);
            }
            attachment.mark_finished();
            let _ = ready.send(Err(error));
            return;
        }
    };
    *lock(&attachment.io) = Some(io);
    let started = !attachment.stopped.load(Ordering::Acquire);
    let ready = ready.send(if started {
        Ok(())
    } else {
        Err(RemoteTerminalError::NotAttached)
    });
    let exit = if started && ready.is_ok() {
        process.forward_output(attachment, sink)
    } else {
        None
    };
    attachment.stop();
    process.finish(attachment);
    let current = active
        .upgrade()
        .is_some_and(|active| retire(&active, workspace, &attachment.id));
    attachment.mark_finished();
    if let Some(code) = exit.filter(|_| current) {
        let _ = sink(RemoteTerminalEvent::Exit { code });
    }
}

struct Transport {
    child: Box<dyn Child + Send + Sync>,
    output: Receiver<Vec<u8>>,
    reaped: bool,
    #[cfg(windows)]
    master_disposer: SyncSender<Master>,
}

impl Transport {
    // The outer None means the view detached; the inner None means the SSH wait failed.
    fn forward_output(
        &mut self,
        attachment: &Attachment,
        sink: &dyn Fn(RemoteTerminalEvent) -> bool,
    ) -> Option<Option<u32>> {
        let mut drained = false;
        let mut exited = None;
        while !attachment.stopped.load(Ordering::Acquire) {
            if exited.is_none() {
                match self.child.try_wait() {
                    Ok(Some(status)) => {
                        self.reaped = true;
                        exited = Some((Instant::now(), Some(status.exit_code())));
                        attachment.exited.store(true, Ordering::Release);
                        // Unix drops its writer by sending EOF. Wait until output is drained
                        // first so the terminal never receives synthetic echoed input.
                        #[cfg(windows)]
                        self.release_io(attachment);
                    }
                    Ok(None) => {}
                    Err(_) => return Some(None),
                }
            }
            if let Some((_, code)) = exited
                && drained
            {
                return Some(code);
            }

            let window = lock(&attachment.flow);
            let full = window.full();
            let expired = full && window.last_credit.elapsed() >= ACK_TIMEOUT;
            drop(window);
            if expired {
                return Some(None);
            }
            if full || drained {
                thread::sleep(POLL);
                continue;
            }
            match self.output.recv_timeout(POLL) {
                Ok(bytes) if !attachment.stopped.load(Ordering::Acquire) => {
                    let Some(seq) = lock(&attachment.flow).mark_sent() else {
                        return Some(None);
                    };
                    if !sink(RemoteTerminalEvent::Data { seq, bytes }) {
                        return None;
                    }
                    if let Some((last_output, _)) = &mut exited {
                        *last_output = Instant::now();
                    }
                }
                Ok(_) => return None,
                Err(RecvTimeoutError::Timeout) => {
                    // Don't discard buffered output just because the xterm ACK window was full.
                    if let Some((last_output, code)) = exited
                        && last_output.elapsed() >= DRAIN_GRACE
                    {
                        return Some(code);
                    }
                }
                Err(RecvTimeoutError::Disconnected) => drained = true,
            }
        }
        None
    }

    fn release_io(&self, attachment: &Attachment) {
        let io = lock(&attachment.io).take();
        #[cfg(windows)]
        if let Some(TerminalIo { master, .. }) = io {
            // Closing ConPTY can wait for output to drain; keep the supervisor and reader free.
            let _ = self.master_disposer.send(master);
        }
        #[cfg(not(windows))]
        drop(io);
    }

    fn finish(mut self, attachment: &Attachment) {
        // Wake a reader waiting on the bounded output queue while its console closes.
        self.release_io(attachment);
        drop(self.output);
        if !self.reaped {
            terminate_child(&mut *self.child);
        }
    }
}

fn launch_transport(
    invocation: RemoteTerminalInvocation,
    size: PtySize,
    stopped: Arc<AtomicBool>,
) -> Result<(Transport, TerminalIo), RemoteTerminalError> {
    #[cfg(windows)]
    let master_disposer = {
        let (send, receive) = mpsc::sync_channel::<Master>(1);
        thread::Builder::new()
            .name("remote-terminal-console".into())
            .spawn(move || drop(receive.recv()))
            .map_err(|error| transport_error("set up the console for", error))?;
        send
    };

    if stopped.load(Ordering::Acquire) {
        return Err(RemoteTerminalError::NotAttached);
    }
    let pair = native_pty_system()
        .openpty(size)
        .map_err(|error| transport_error("allocate a PTY for", error))?;
    let openssh = matches!(invocation.executable.as_str(), "ssh" | "ssh.exe");
    #[cfg(unix)]
    if openssh {
        ssh_workspace::prepare_pty(&*pair.master)
            .map_err(|error| transport_error("prepare the SSH PTY for", error))?;
    }
    let reader = pair
        .master
        .try_clone_reader()
        .map_err(|error| transport_error("read", error))?;
    let writer = pair
        .master
        .take_writer()
        .map_err(|error| transport_error("write to", error))?;

    let (output_feed, output) = mpsc::sync_channel(OUTPUT_QUEUE_FRAMES);
    thread::Builder::new()
        .name("remote-terminal-read".into())
        .spawn(move || read_output(reader, output_feed))
        .map_err(|error| transport_error("start reading", error))?;
    let (input, input_feed) = mpsc::sync_channel(INPUT_QUEUE_CHUNKS);
    thread::Builder::new()
        .name("remote-terminal-write".into())
        .spawn(move || write_input(writer, input_feed, &stopped))
        .map_err(|error| transport_error("start writing to", error))?;

    let mut command = CommandBuilder::new(invocation.executable);
    command.args(invocation.args);
    if openssh {
        ssh_workspace::configure_client(&mut command);
    } else {
        app_image_environment::clean_terminal(&mut command);
        command.env("TERM", "xterm-256color");
        command.env("SSH_ASKPASS_REQUIRE", "never");
    }
    let child = pair
        .slave
        .spawn_command(command)
        .map_err(|error| transport_error("start SSH for", error))?;
    drop(pair.slave);
    Ok((
        Transport {
            child,
            output,
            reaped: false,
            #[cfg(windows)]
            master_disposer,
        },
        TerminalIo {
            master: pair.master,
            input,
        },
    ))
}

fn read_output(mut reader: impl Read, sink: SyncSender<Vec<u8>>) {
    let mut bytes = [0; FRAME_BYTES];
    let mut sink = Some(sink);
    loop {
        match reader.read(&mut bytes) {
            Ok(0) => return,
            Ok(amount) => {
                if sink
                    .as_ref()
                    .is_some_and(|sink| sink.send(bytes[..amount].to_vec()).is_err())
                {
                    // On Windows ConPTY may still be flushing while its master is closing.
                    if !cfg!(windows) {
                        return;
                    }
                    sink = None;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return, // Closing the last Unix slave normally raises EIO.
        }
    }
}

fn write_input(mut writer: impl Write, feed: Receiver<Vec<u8>>, stopped: &AtomicBool) {
    while let Ok(bytes) = feed.recv() {
        if stopped.load(Ordering::Acquire)
            || writer
                .write_all(&bytes)
                .and_then(|()| writer.flush())
                .is_err()
        {
            break;
        }
    }
}

fn terminate_child(child: &mut dyn Child) {
    // Never signal a PID after try_wait reaped it; a different process may already have it.
    if matches!(child.try_wait(), Ok(None)) {
        let _ = child.kill();
        let _ = child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_pty_dimensions_and_output_credit() {
        assert!(terminal_size(80, 24).is_ok());
        assert!(terminal_size(0, 24).is_err());
        assert!(terminal_size(80, 0).is_err());
        assert!(terminal_size(80, MAX_DIMENSION + 1).is_err());

        let mut window = OutputWindow::new();
        for seq in 1..=MAX_UNACKED {
            assert!(!window.full());
            assert_eq!(window.mark_sent(), Some(seq));
        }
        assert!(window.full());
        assert!(window.ack(MAX_UNACKED + 1).is_err());
        assert!(window.full());
        window.ack(5).expect("valid cumulative acknowledgment");
        window.ack(2).expect("late acknowledgment is harmless");
        assert_eq!(window.acked, 5);
        assert!(!window.full());
    }

    #[test]
    fn late_retirement_does_not_remove_a_new_attachment() {
        let registry = Mutex::new(Registry::default());
        let old = Arc::new(Attachment::new());
        let replacement = Arc::new(Attachment::new());
        lock(&registry)
            .in_flight
            .insert(old.id.clone(), Arc::clone(&old));
        lock(&registry)
            .by_workspace
            .insert("same".into(), Arc::clone(&replacement));
        assert!(!retire(&registry, "same", &old.id));
        assert!(lock(&registry).in_flight.is_empty());
        assert!(Arc::ptr_eq(
            &lock(&registry).by_workspace["same"],
            &replacement
        ));
    }

    #[cfg(unix)]
    mod native_pty {
        use super::*;

        fn shell(program: &str) -> RemoteTerminalInvocation {
            RemoteTerminalInvocation {
                executable: "/bin/sh".to_owned(),
                args: vec!["-c".to_owned(), program.to_owned()],
            }
        }

        fn open(
            manager: &RemoteTerminals,
            workspace: &str,
            command: &str,
        ) -> (String, Receiver<RemoteTerminalEvent>) {
            let (send, events) = mpsc::channel();
            let id = manager
                .open(workspace, shell(command), 80, 24, move |event| {
                    send.send(event).is_ok()
                })
                .expect("open native PTY");
            (id, events)
        }

        fn events_until(
            manager: &RemoteTerminals,
            id: &str,
            events: &Receiver<RemoteTerminalEvent>,
            ready: impl Fn(&[u8]) -> bool,
        ) -> (Vec<u8>, Option<Option<u32>>) {
            let mut output = Vec::new();
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                match events.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                    Ok(RemoteTerminalEvent::Data { seq, bytes }) => {
                        assert!(bytes.len() <= FRAME_BYTES);
                        output.extend(bytes);
                        manager.ack(id, seq).expect("ACK output frame");
                        if ready(&output) {
                            return (output, None);
                        }
                    }
                    Ok(RemoteTerminalEvent::Exit { code }) => return (output, Some(code)),
                    Err(error) => panic!("Did not see expected terminal output: {error}"),
                }
            }
        }

        #[test]
        fn interactive_input_resize_ansi_utf8_and_exit_use_the_native_pty() {
            let manager = RemoteTerminals::default();
            let (id, events) = open(
                &manager,
                "checkout",
                "stty -echo; printf '\\033[31m\u{00e7} READY %s\\n' \"$TERM\"; IFS= read -r line; stty size; printf 'RESULT %s\\n' \"$line\"; exit 7",
            );
            let (ready, exit) = events_until(&manager, &id, &events, |bytes| {
                String::from_utf8_lossy(bytes).contains("READY xterm-256color")
            });
            assert!(ready.starts_with(b"\x1b[31m\xc3\xa7"));
            assert_eq!(exit, None);
            manager.resize(&id, 113, 37).expect("resize local PTY");
            manager.write(&id, "test input\n").expect("write prompt");
            let (output, exit) = events_until(&manager, &id, &events, |_| false);
            let output = String::from_utf8(output).expect("printable result");
            assert!(output.contains("37 113"));
            assert!(output.contains("RESULT test input"));
            assert_eq!(exit, Some(Some(7)));
            assert!(matches!(
                manager.write(&id, "stale"),
                Err(RemoteTerminalError::NotAttached)
            ));
        }

        #[test]
        fn detach_and_reopen_keep_old_ids_and_other_workspaces_isolated() {
            let manager = RemoteTerminals::default();
            let script = "printf 'READY\\n'; IFS= read -r line; printf 'RESULT %s\\n' \"$line\"";
            let (old, old_events) = open(&manager, "first", script);
            let (other, other_events) = open(&manager, "second", script);
            for (id, events) in [(&old, &old_events), (&other, &other_events)] {
                events_until(&manager, id, events, |bytes| bytes.ends_with(b"READY\r\n"));
            }
            assert!(matches!(
                manager.open("first", shell(script), 80, 24, |_| true),
                Err(RemoteTerminalError::AlreadyAttached)
            ));
            manager.close_workspace("first");
            let (replacement, replacement_events) = open(&manager, "first", script);
            assert_ne!(old, replacement);
            manager.close(&old).expect("repeat stale close");
            manager.ack(&old, 99).expect("stale ACK is harmless");
            assert!(manager.resize(&old, 100, 24).is_err());
            assert!(manager.write(&old, "do not send\n").is_err());

            for (id, events, token) in [
                (&replacement, &replacement_events, "first"),
                (&other, &other_events, "second"),
            ] {
                manager
                    .write(id, &format!("{token}\n"))
                    .expect("send to active terminal");
                let (output, exit) = events_until(&manager, id, events, |_| false);
                assert!(String::from_utf8_lossy(&output).contains(&format!("RESULT {token}")));
                assert_eq!(exit, Some(Some(0)));
            }
            assert!(matches!(
                old_events.recv_timeout(Duration::from_secs(1)),
                Err(RecvTimeoutError::Disconnected)
            ));
        }

        #[test]
        fn a_slow_view_applies_backpressure_without_losing_output() {
            let manager = RemoteTerminals::default();
            let expected = 512 * 1024;
            let (id, events) = open(
                &manager,
                "stream",
                &format!("head -c {expected} /dev/zero | tr '\\000' x"),
            );
            let mut received = 0;
            for seq in 1..=MAX_UNACKED {
                match events.recv_timeout(Duration::from_secs(5)).expect("output") {
                    RemoteTerminalEvent::Data { seq: actual, bytes } => {
                        assert_eq!(actual, seq);
                        assert!(bytes.len() <= FRAME_BYTES);
                        assert!(bytes.iter().all(|byte| *byte == b'x'));
                        received += bytes.len();
                    }
                    event => panic!("Unexpected event: {event:?}"),
                }
            }
            assert!(matches!(
                events.recv_timeout(Duration::from_millis(125)),
                Err(RecvTimeoutError::Timeout)
            ));
            assert!(manager.ack(&id, MAX_UNACKED + 1).is_err());
            manager.ack(&id, MAX_UNACKED).expect("release the window");
            let (remaining, exit) = events_until(&manager, &id, &events, |_| false);
            assert!(remaining.iter().all(|byte| *byte == b'x'));
            assert_eq!(received + remaining.len(), expected);
            assert_eq!(exit, Some(Some(0)));
        }

        #[test]
        fn failed_launch_and_lost_callback_do_not_keep_a_workspace_reserved() {
            let manager = RemoteTerminals::default();
            let invalid = RemoteTerminalInvocation {
                executable: "/no-such-lynx-terminal-test-program".into(),
                args: Vec::new(),
            };
            assert!(manager.open("checkout", invalid, 80, 24, |_| true).is_err());
            let (signal, lost) = mpsc::channel();
            manager
                .open(
                    "checkout",
                    shell("printf 'gone\\n'; IFS= read -r line"),
                    80,
                    24,
                    move |_| {
                        let _ = signal.send(());
                        false
                    },
                )
                .expect("opens after failed launch");
            lost.recv_timeout(Duration::from_secs(5))
                .expect("callback received the data");
            let deadline = Instant::now() + Duration::from_secs(5);
            while !lock(&manager.registry).in_flight.is_empty() {
                assert!(
                    Instant::now() < deadline,
                    "lost callback should reap the process"
                );
                thread::sleep(POLL);
            }
            let (id, events) = open(&manager, "checkout", "printf 'again\\n'");
            let (output, exit) = events_until(&manager, &id, &events, |_| false);
            assert_eq!(output, b"again\r\n");
            assert_eq!(exit, Some(Some(0)));
        }

        #[test]
        fn quit_reaps_both_attached_and_previously_detached_transports() {
            let manager = RemoteTerminals::default();
            let (detached, _) = open(&manager, "first", "IFS= read -r line");
            let (attached, _) = open(&manager, "second", "IFS= read -r line");
            manager.close(&detached).expect("detach locally");
            assert!(manager.ack(&detached, 2).is_ok());
            assert!(
                manager
                    .write(&attached, &"x".repeat(MAX_INPUT_BYTES + 1))
                    .is_err()
            );
            manager.close_all();
            assert!(lock(&manager.registry).in_flight.is_empty());
            assert!(manager.write(&attached, "closed").is_err());
            assert!(matches!(
                manager.open("third", shell("exit"), 80, 24, |_| true),
                Err(RemoteTerminalError::ShuttingDown)
            ));
        }

        #[test]
        fn simultaneous_open_reserves_the_workspace_before_starting_ssh() {
            let manager = RemoteTerminals::default();
            let barrier = std::sync::Barrier::new(3);
            let (first, second) = thread::scope(|scope| {
                let attempt = || {
                    barrier.wait();
                    manager.open("one", shell("IFS= read -r line"), 80, 24, |_| true)
                };
                let first = scope.spawn(attempt);
                let second = scope.spawn(attempt);
                barrier.wait();
                (
                    first.join().expect("first attempt"),
                    second.join().expect("second attempt"),
                )
            });
            assert!(matches!(
                (first, second),
                (Ok(_), Err(RemoteTerminalError::AlreadyAttached))
                    | (Err(RemoteTerminalError::AlreadyAttached), Ok(_))
            ));
        }
    }
}

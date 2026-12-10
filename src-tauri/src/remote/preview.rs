//! A preview owns a loopback listener, never a public proxy. OpenSSH forwards
//! each accepted stream to the selected host's loopback; a separate SSH lease
//! tells the UI whether that one host is still reachable.

use std::collections::BTreeMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::Serialize;
use specta::Type;
use uuid::Uuid;

use super::{hosts::RemoteHost, ssh};

const MAX_PREVIEWS: usize = 12;
const MAX_STREAMS: usize = 12;
const ACCEPT_BUDGET: usize = 8;
const TICK: Duration = Duration::from_millis(40);
const OFFLINE_TICK: Duration = Duration::from_millis(200);
const HANDSHAKE_DEADLINE: Duration = Duration::from_secs(10);
const DRAIN_GRACE: Duration = Duration::from_secs(2);
const READY_MARKER: &str = "lynx-preview-ready-v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum RemotePreviewState {
    Connecting,
    Ready,
    Disconnected,
}

#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RemotePreview {
    pub id: String,
    pub host_id: String,
    pub remote_port: u16,
    pub local_port: u16,
    pub url: String,
    pub state: RemotePreviewState,
    pub detail: Option<String>,
}

#[derive(Default)]
pub struct RemotePreviews {
    entries: Mutex<BTreeMap<String, PreviewEntry>>,
}

struct PreviewEntry {
    snapshot: Arc<Mutex<RemotePreview>>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Drop for PreviewEntry {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = &self.worker {
            worker.thread().unpark();
        }
        // The listener is owned by the worker. It wakes promptly to drop it and
        // reap its children; do not wait on the desktop event loop.
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

impl RemotePreviews {
    pub fn list(&self) -> Vec<RemotePreview> {
        lock(&self.entries)
            .values()
            .map(|entry| lock(&entry.snapshot).clone())
            .collect()
    }

    pub fn get(&self, id: &str) -> Result<RemotePreview, String> {
        lock(&self.entries)
            .get(id)
            .map(|entry| lock(&entry.snapshot).clone())
            .ok_or_else(|| "That preview is closed".to_owned())
    }

    pub fn stop(&self, id: &str) {
        lock(&self.entries).remove(id);
    }

    pub fn stop_host(&self, host_id: &str) {
        lock(&self.entries).retain(|_, entry| lock(&entry.snapshot).host_id != host_id);
    }

    pub fn shutdown(&self) {
        let entries = std::mem::take(&mut *lock(&self.entries));
        for entry in entries.values() {
            entry.stop.store(true, Ordering::Release);
            if let Some(worker) = &entry.worker {
                worker.thread().unpark();
            }
        }
        for (_, mut entry) in entries {
            if let Some(worker) = entry.worker.take() {
                let _ = worker.join();
            }
        }
    }

    pub fn start(&self, host: RemoteHost, remote_port: u16) -> Result<RemotePreview, String> {
        if remote_port == 0 {
            return Err("Choose a port from 1 to 65535".to_owned());
        }
        // Validate the transport before reserving a socket or publishing a row.
        ssh::command(&host.alias)?;
        let mut entries = lock(&self.entries);
        for entry in entries.values() {
            let mut preview = lock(&entry.snapshot);
            if preview.host_id == host.id && preview.remote_port == remote_port {
                if preview.state == RemotePreviewState::Disconnected {
                    // The same worker still holds the port. Waking it restarts
                    // only SSH, not the origin already open in a browser.
                    preview.state = RemotePreviewState::Connecting;
                    preview.detail = None;
                    if let Some(worker) = &entry.worker {
                        worker.thread().unpark();
                    }
                }
                return Ok(preview.clone());
            }
        }
        if entries.len() >= MAX_PREVIEWS {
            return Err("Close a preview before opening another".to_owned());
        }
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .map_err(|_| "Could not reserve a localhost port".to_owned())?;
        listener
            .set_nonblocking(true)
            .map_err(|_| "Could not prepare the localhost port".to_owned())?;
        let local_port = listener
            .local_addr()
            .map_err(|_| "Could not read the localhost port".to_owned())?
            .port();
        let snapshot = RemotePreview {
            id: Uuid::new_v4().to_string(),
            host_id: host.id,
            remote_port,
            local_port,
            url: format!("http://127.0.0.1:{local_port}/"),
            state: RemotePreviewState::Connecting,
            detail: None,
        };
        let state = Arc::new(Mutex::new(snapshot.clone()));
        let stop = Arc::new(AtomicBool::new(false));
        let (worker_state, worker_stop) = (Arc::clone(&state), Arc::clone(&stop));
        let worker = thread::Builder::new()
            .name("lynx-ssh-preview".to_owned())
            .spawn(move || {
                run(
                    listener,
                    &host.alias,
                    remote_port,
                    &worker_state,
                    &worker_stop,
                )
            })
            .map_err(|_| "Could not start the SSH preview".to_owned())?;
        entries.insert(
            snapshot.id.clone(),
            PreviewEntry {
                snapshot: state,
                stop,
                worker: Some(worker),
            },
        );
        Ok(snapshot)
    }
}

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Keep an authenticated SSH connection open while the preview exists.
/// No shell input from browser requests enters this lease.
fn lease(alias: &str) -> Result<(ChildGuard, ChildStdin, mpsc::Receiver<bool>), String> {
    let mut command = ssh::command(alias)?;
    let command_line = format!("printf '%s\\n' {READY_MARKER}; exec cat >/dev/null");
    let mut child = ChildGuard(
        command
            .args(["-o", "ClearAllForwardings=yes", "-T", "--", alias])
            .arg(command_line)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "Could not launch OpenSSH".to_owned())?,
    );
    let input = child.0.stdin.take().ok_or("SSH did not open stdin")?;
    let output = child.0.stdout.take().ok_or("SSH did not open stdout")?;
    let (send, receive) = mpsc::sync_channel(1);
    thread::Builder::new()
        .name("lynx-ssh-preview-handshake".to_owned())
        .spawn(move || {
            let reader = BufReader::new(output.take(4096));
            let matched = reader
                .lines()
                .map_while(Result::ok)
                .any(|line| line == READY_MARKER);
            let _ = send.send(matched);
        })
        .map_err(|_| "Could not start the SSH handshake".to_owned())?;
    Ok((child, input, receive))
}

fn run(
    listener: TcpListener,
    alias: &str,
    remote_port: u16,
    snapshot: &Mutex<RemotePreview>,
    stop: &AtomicBool,
) {
    while !stop.load(Ordering::Acquire) {
        let result = serve(&listener, alias, remote_port, snapshot, stop);
        if stop.load(Ordering::Acquire) {
            break;
        }
        {
            let mut state = lock(snapshot);
            state.state = RemotePreviewState::Disconnected;
            state.detail = result.err();
        }
        // Hold on to the listener while offline, but never queue requests for
        // a future connection. Explicit Close drops the listener and origin.
        while !stop.load(Ordering::Acquire)
            && lock(snapshot).state == RemotePreviewState::Disconnected
        {
            let _ = reject_waiting(&listener);
            thread::park_timeout(OFFLINE_TICK);
        }
    }
}

/// Reject connections which arrived while SSH was not ready. Always bounded:
/// even a busy local client must not prevent closing or cancelling the tunnel.
fn reject_waiting(listener: &TcpListener) -> Result<bool, String> {
    for _ in 0..ACCEPT_BUDGET {
        match listener.accept() {
            Ok((socket, _)) => {
                let _ = socket.shutdown(Shutdown::Both);
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(true),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err("The preview listener closed".to_owned()),
        }
    }
    Ok(false)
}

fn serve(
    listener: &TcpListener,
    alias: &str,
    remote_port: u16,
    snapshot: &Mutex<RemotePreview>,
    stop: &AtomicBool,
) -> Result<(), String> {
    let (mut lease, _keep_open, ready) = lease(alias)?;
    let deadline = Instant::now() + HANDSHAKE_DEADLINE;
    loop {
        if stop.load(Ordering::Acquire) {
            return Ok(());
        }
        reject_waiting(listener)?;
        match ready.recv_timeout(TICK) {
            Ok(true) => break,
            Ok(false) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err("SSH did not connect. Check the host and its SSH trust.".to_owned());
            }
            Err(mpsc::RecvTimeoutError::Timeout) if Instant::now() >= deadline => {
                return Err("SSH connection timed out".to_owned());
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
    // Also discard socket attempts made during the authentication round trip.
    // Fail closed if the queue cannot be cleared instead of forwarding it.
    while !reject_waiting(listener)? {
        if stop.load(Ordering::Acquire) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err("Could not clear pending preview connections".to_owned());
        }
        thread::park_timeout(TICK);
    }
    lock(snapshot).state = RemotePreviewState::Ready;
    let mut streams = Vec::<Bridge>::with_capacity(MAX_STREAMS);
    while !stop.load(Ordering::Acquire) {
        if !matches!(lease.0.try_wait(), Ok(None)) {
            return Err("SSH disconnected. Reconnect to resume this preview.".to_owned());
        }
        streams.retain_mut(Bridge::pending);
        for _ in 0..ACCEPT_BUDGET {
            let (socket, from) = match listener.accept() {
                Ok(stream) => stream,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return Err("The preview listener closed".to_owned()),
            };
            if from.ip().is_loopback()
                && streams.len() < MAX_STREAMS
                && let Ok(bridge) = Bridge::start(socket, alias, remote_port)
            {
                streams.push(bridge);
            }
        }
        thread::park_timeout(TICK);
    }
    Ok(())
}

// Child pipes are blocking, while OpenSSH may set its end to nonblocking.
// Relay promptly in bounded chunks rather than asking the kernel to splice
// socket/pipe pairs (which can wait on more bytes on some hosts).
fn relay(reader: &mut impl Read, writer: &mut impl Write) -> io::Result<()> {
    let mut buffer = [0; 16 * 1024];
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(count) => writer.write_all(&buffer[..count])?,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
}

struct Bridge {
    child: ChildGuard,
    socket: TcpStream,
    stdout_done: Arc<AtomicBool>,
    exited_at: Option<Instant>,
}

impl Bridge {
    fn start(socket: TcpStream, alias: &str, remote_port: u16) -> Result<Self, String> {
        socket
            .set_nonblocking(false)
            .map_err(|error| error.to_string())?;
        let mut upload = socket.try_clone().map_err(|error| error.to_string())?;
        let mut download = socket.try_clone().map_err(|error| error.to_string())?;
        let mut command = ssh::command(alias)?;
        let endpoint = format!("127.0.0.1:{remote_port}");
        let child = command
            // -W sends only the byte stream (including WebSocket upgrades).
            // It does not read a shell or inherit the user's configured forwards.
            .args([
                "-o",
                "ClearAllForwardings=yes",
                "-W",
                &endpoint,
                "--",
                alias,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| error.to_string())?;
        let mut bridge = Self {
            child: ChildGuard(child),
            socket,
            stdout_done: Arc::new(AtomicBool::new(false)),
            exited_at: None,
        };
        let mut input = bridge
            .child
            .0
            .stdin
            .take()
            .ok_or("SSH did not open stdin")?;
        let mut output = bridge
            .child
            .0
            .stdout
            .take()
            .ok_or("SSH did not open stdout")?;
        thread::Builder::new()
            .name("lynx-ssh-preview-upstream".to_owned())
            .spawn(move || {
                let _ = relay(&mut upload, &mut input);
            })
            .map_err(|error| error.to_string())?;
        let done = Arc::clone(&bridge.stdout_done);
        thread::Builder::new()
            .name("lynx-ssh-preview-downstream".to_owned())
            .spawn(move || {
                let _ = relay(&mut output, &mut download);
                let _ = download.shutdown(Shutdown::Write);
                done.store(true, Ordering::Release);
            })
            .map_err(|error| error.to_string())?;
        Ok(bridge)
    }

    fn pending(&mut self) -> bool {
        if self.stdout_done.load(Ordering::Acquire) {
            return false;
        }
        // EOF from the child doesn't mean its pipe has been drained yet. A
        // short HTTP response must still reach the browser before we close TCP.
        if !matches!(self.child.0.try_wait(), Ok(None)) {
            return self.exited_at.get_or_insert_with(Instant::now).elapsed() < DRAIN_GRACE;
        }
        true
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        let _ = self.socket.shutdown(Shutdown::Both);
    }
}

#[cfg(test)]
#[path = "preview_test.rs"]
mod tests;

//! A preview owns a loopback listener, never a public proxy. Each accepted stream rides
//! a tunnel channel of the host's multiplexed connection to the server, which dials its
//! own loopback; losing that connection marks the preview disconnected until it returns.

use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use lynx_server::protocol::{Message, STREAM_WINDOW, ServerEvent};
use serde::Serialize;
use socket2::SockRef;
use specta::Type;
use uuid::Uuid;

use super::hosts::RemoteHost;
use super::server_connection::Endpoint;

const MAX_PREVIEWS: usize = 12;
const MAX_STREAMS: usize = 12;
const ACCEPT_BUDGET: usize = 8;
const TICK: Duration = Duration::from_millis(40);
const OFFLINE_TICK: Duration = Duration::from_millis(100);
const RETRY_AFTER: Duration = Duration::from_secs(2);
const CHUNK: usize = 16 * 1024;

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

/// One opened tunnel: bytes written go to the host port, events come back from it.
pub(crate) struct TunnelStream {
    to_host: mpsc::SyncSender<Vec<u8>>,
    from_host: mpsc::Receiver<TunnelEvent>,
}

#[derive(Debug)]
pub(crate) enum TunnelEvent {
    Data(Vec<u8>),
    Closed,
    Error,
}

/// How previews reach a host port. The endpoint opener rides the multiplexed connection;
/// tests substitute a loopback one.
pub(crate) trait TunnelOpener: Send + Sync {
    /// Establishes the host connection if needed (this may wait on SSH).
    fn ensure_connected(&self) -> Result<(), String>;
    /// Whether the host connection is up right now, without opening anything.
    fn connected(&self) -> bool;
    /// Opens one byte stream to the host's loopback `port`.
    fn open(&self, port: u16) -> Result<TunnelStream, String>;
}

/// The preview opener over a host's multiplexed server connection.
pub(crate) struct EndpointOpener(pub Arc<Endpoint>);

impl TunnelOpener for EndpointOpener {
    fn ensure_connected(&self) -> Result<(), String> {
        self.0.connect().map_err(|error| error.to_string())
    }

    fn connected(&self) -> bool {
        self.0.is_connected()
    }

    fn open(&self, port: u16) -> Result<TunnelStream, String> {
        let connection = self
            .0
            .connection(false)
            .map_err(|error| error.to_string())?;
        let (events, incoming) = mpsc::sync_channel(STREAM_WINDOW);
        let (channel, upload_credit) = connection
            .register_tunnel(events)
            .map_err(|error| error.to_string())?;
        if connection
            .send_on(channel, Message::TunnelOpen { port })
            .is_err()
        {
            connection.unregister_stream(channel);
            return Err("The connection to the host was lost.".to_owned());
        }
        let (to_host, upload) = mpsc::sync_channel::<Vec<u8>>(64);
        let (download, from_host) = mpsc::sync_channel(64);
        let upload_connection = Arc::clone(&connection);
        if thread::Builder::new()
            .name("lynx-preview-tunnel-up".to_owned())
            .spawn(move || {
                while let Ok(data) = upload.recv() {
                    if !upload_credit.take(Duration::from_secs(5))
                        || upload_connection
                            .send_on_wait(channel, || Message::TunnelData { data: data.clone() })
                            .is_err()
                    {
                        upload_connection.close_stream(channel);
                        return;
                    }
                }
                // EOF from the browser only closes the upload side.
                if upload_connection
                    .send_on_wait(channel, || Message::TunnelClose)
                    .is_err()
                {
                    upload_connection.close_stream(channel);
                }
            })
            .is_err()
        {
            connection.close_stream(channel);
            return Err("Could not start the preview tunnel".to_owned());
        }
        let download_connection = Arc::clone(&connection);
        if thread::Builder::new()
            .name("lynx-preview-tunnel-down".to_owned())
            .spawn(move || {
                let end = loop {
                    match incoming.recv() {
                        Ok(ServerEvent::TunnelData { data }) => {
                            if download.send(TunnelEvent::Data(data)).is_err()
                                || download_connection
                                    .send_on_wait(channel, || Message::StreamCredit)
                                    .is_err()
                            {
                                break TunnelEvent::Error;
                            }
                        }
                        Ok(ServerEvent::TunnelClosed) => break TunnelEvent::Closed,
                        Ok(ServerEvent::TunnelError { .. }) | Err(_) => break TunnelEvent::Error,
                        Ok(_) => {}
                    }
                };
                download_connection.close_stream(channel);
                let _ = download.send(end);
            })
            .is_err()
        {
            connection.close_stream(channel);
            return Err("Could not start the preview tunnel".to_owned());
        }

        Ok(TunnelStream { to_host, from_host })
    }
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
        // The listener is owned by the worker. It wakes promptly to drop it;
        // do not wait on the desktop event loop.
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

    pub fn start(
        &self,
        host: RemoteHost,
        opener: Arc<dyn TunnelOpener>,
        remote_port: u16,
    ) -> Result<RemotePreview, String> {
        if remote_port == 0 {
            return Err("Choose a port from 1 to 65535".to_owned());
        }
        let mut entries = lock(&self.entries);
        for entry in entries.values() {
            let mut preview = lock(&entry.snapshot);
            if preview.host_id == host.id && preview.remote_port == remote_port {
                if preview.state == RemotePreviewState::Disconnected {
                    // The same worker still holds the port. Waking it reconnects
                    // the tunnel, not the origin already open in a browser.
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
            .name("lynx-preview".to_owned())
            .spawn(move || run(listener, opener, remote_port, &worker_state, &worker_stop))
            .map_err(|_| "Could not start the preview".to_owned())?;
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

fn run(
    listener: TcpListener,
    opener: Arc<dyn TunnelOpener>,
    remote_port: u16,
    snapshot: &Mutex<RemotePreview>,
    stop: &AtomicBool,
) {
    while !stop.load(Ordering::Acquire) {
        let result = serve(&listener, &opener, remote_port, snapshot, stop);
        if stop.load(Ordering::Acquire) {
            break;
        }
        {
            let mut state = lock(snapshot);
            state.state = RemotePreviewState::Disconnected;
            state.detail = result.err();
        }
        // Hold on to the listener while offline, but never queue requests for
        // a future connection. The tunnel retries on its own; an explicit
        // start wakes it sooner.
        let retry_at = Instant::now() + RETRY_AFTER;
        while !stop.load(Ordering::Acquire)
            && lock(snapshot).state == RemotePreviewState::Disconnected
            && Instant::now() < retry_at
        {
            let _ = reject_waiting(&listener);
            thread::park_timeout(OFFLINE_TICK);
        }
        if !stop.load(Ordering::Acquire) {
            let mut state = lock(snapshot);
            if state.state == RemotePreviewState::Disconnected {
                state.state = RemotePreviewState::Connecting;
                state.detail = None;
            }
        }
    }
}

/// Reject connections which arrived while the host was not connected. Always bounded:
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
    opener: &Arc<dyn TunnelOpener>,
    remote_port: u16,
    snapshot: &Mutex<RemotePreview>,
    stop: &AtomicBool,
) -> Result<(), String> {
    opener.ensure_connected()?;
    {
        let mut state = lock(snapshot);
        state.state = RemotePreviewState::Ready;
        state.detail = None;
    }
    let mut bridges = Vec::<Bridge>::with_capacity(MAX_STREAMS);
    while !stop.load(Ordering::Acquire) {
        if !opener.connected() {
            return Err("The connection to the host was lost.".to_owned());
        }
        bridges.retain(|bridge| !bridge.done.load(Ordering::Acquire));
        for _ in 0..ACCEPT_BUDGET {
            let (socket, from) = match listener.accept() {
                Ok(stream) => stream,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return Err("The preview listener closed".to_owned()),
            };
            if from.ip().is_loopback()
                && bridges.len() < MAX_STREAMS
                && let Ok(bridge) = Bridge::start(socket, opener, remote_port)
            {
                bridges.push(bridge);
            }
        }
        thread::park_timeout(TICK);
    }
    Ok(())
}

struct Bridge {
    done: Arc<AtomicBool>,
}

impl Bridge {
    fn start(
        socket: TcpStream,
        opener: &Arc<dyn TunnelOpener>,
        remote_port: u16,
    ) -> Result<Self, String> {
        socket
            .set_nonblocking(false)
            .map_err(|error| error.to_string())?;
        let mut upload_socket = socket.try_clone().map_err(|error| error.to_string())?;
        let mut download_socket = socket.try_clone().map_err(|error| error.to_string())?;
        download_socket
            .set_write_timeout(Some(Duration::from_secs(5)))
            .map_err(|error| error.to_string())?;
        let TunnelStream { to_host, from_host } = opener.open(remote_port)?;
        let done = Arc::new(AtomicBool::new(false));
        thread::Builder::new()
            .name("lynx-preview-upstream".to_owned())
            .spawn(move || {
                let mut buffer = [0u8; CHUNK];
                loop {
                    match upload_socket.read(&mut buffer) {
                        Ok(0) => break,
                        Ok(count) => {
                            if to_host.send(buffer[..count].to_vec()).is_err() {
                                break;
                            }
                        }
                        Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                        Err(_) => break,
                    }
                }
                // Dropping the sender half-closes the tunnel; the reply still
                // arrives on the download thread.
            })
            .map_err(|_| "Could not start the preview stream".to_owned())?;
        let download_done = Arc::clone(&done);
        thread::Builder::new()
            .name("lynx-preview-downstream".to_owned())
            .spawn(move || {
                let complete = loop {
                    match from_host.recv() {
                        Ok(TunnelEvent::Data(data)) => {
                            if download_socket.write_all(&data).is_err() {
                                break false;
                            }
                        }
                        Ok(TunnelEvent::Closed) => break true,
                        Ok(TunnelEvent::Error) | Err(_) => break false,
                    }
                };
                if complete {
                    let _ = download_socket.shutdown(Shutdown::Both);
                } else {
                    // A reset tells the browser that a close-delimited response was truncated.
                    let _ = SockRef::from(&download_socket).set_linger(Some(Duration::ZERO));
                    let _ = download_socket.shutdown(Shutdown::Read);
                }
                download_done.store(true, Ordering::Release);
            })
            .map_err(|_| "Could not start the preview stream".to_owned())?;
        Ok(Self { done })
    }
}

#[cfg(test)]
#[path = "preview_test.rs"]
mod tests;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use lynx_server::protocol::{self, EventCredit, Frame, Message, ProtocolError, ServerEvent};
use lynx_server::rpc::{Request, RpcFailure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use super::server_install::{self, InstallError};
use super::ssh;

const HEARTBEAT: Duration = Duration::from_secs(5);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(12);
const RPC_TIMEOUT: Duration = Duration::from_secs(260);
const MAX_PENDING: usize = 8;
const MAX_STREAMS: usize = 64;
const RETRY_DELAY: Duration = Duration::from_secs(2);
const RECOVERY_TIME: Duration = Duration::from_secs(30);
const SEND_RETRY: Duration = Duration::from_millis(5);

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ConnectionStatus {
    Connecting,
    Connected,
    Reconnecting,
    #[default]
    Offline,
    Unsupported,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Status {
    pub state: ConnectionStatus,
    pub detail: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum ConnectionError {
    #[error(transparent)]
    Install(#[from] InstallError),
    #[error(transparent)]
    Protocol(#[from] ProtocolError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Rpc(#[from] RpcFailure),
    #[error("Invalid Lynx Server response: {0}")]
    Response(#[from] serde_json::Error),
    #[error(
        "SSH disconnected before Lynx Server confirmed the operation. Refresh before retrying."
    )]
    Disconnected,
    #[error("Lynx Server did not confirm the operation in time. Refresh before retrying.")]
    Timeout,
    #[error("Lynx Server has too many requests in progress. Try again shortly.")]
    Busy,
    #[error("{0}")]
    Backoff(String),
    #[error("The connection to Lynx Server is unavailable.")]
    Unavailable,
}

pub(super) struct Servers {
    resources: Option<PathBuf>,
    endpoints: Mutex<BTreeMap<String, Arc<Endpoint>>>,
}

impl Servers {
    pub(super) fn new(resources: Option<PathBuf>) -> Self {
        Self {
            resources,
            endpoints: Mutex::new(BTreeMap::new()),
        }
    }

    pub(super) fn endpoint(
        &self,
        host: &super::hosts::RemoteHost,
    ) -> Result<Arc<Endpoint>, String> {
        let mut endpoints = self
            .endpoints
            .lock()
            .map_err(|_| "The remote connection registry is unavailable")?;
        Ok(Arc::clone(endpoints.entry(host.id.clone()).or_insert_with(
            || {
                Arc::new(Endpoint {
                    id: host.id.clone(),
                    alias: host.alias.clone(),
                    directory: host.server_directory.clone(),
                    resources: self.resources.clone(),
                    slot: Mutex::default(),
                    bulk: Mutex::default(),
                    status: Arc::default(),
                    closed: AtomicBool::new(false),
                })
            },
        )))
    }

    pub(super) fn status(&self, id: &str) -> Status {
        self.endpoints
            .lock()
            .ok()
            .and_then(|endpoints| {
                endpoints
                    .get(id)
                    .and_then(|endpoint| endpoint.status.lock().ok().map(|status| status.clone()))
            })
            .unwrap_or_default()
    }

    pub(super) fn remove(&self, id: &str) {
        if let Ok(mut endpoints) = self.endpoints.lock()
            && let Some(endpoint) = endpoints.remove(id)
        {
            endpoint.close();
        }
    }

    pub(super) fn close(&self) {
        if let Ok(mut endpoints) = self.endpoints.lock() {
            for (_, endpoint) in std::mem::take(&mut *endpoints) {
                endpoint.close();
            }
        }
    }
}

#[derive(Default)]
struct Slot {
    installed: Option<String>,
    retry_after: Option<(Instant, String)>,
    connection: Option<Arc<Connection>>,
}

pub(crate) struct Endpoint {
    id: String,
    alias: String,
    directory: Option<String>,
    resources: Option<PathBuf>,
    slot: Mutex<Slot>,
    bulk: Mutex<Option<Arc<Connection>>>,
    status: Arc<Mutex<Status>>,
    closed: AtomicBool,
}

fn set_status(status: &Mutex<Status>, state: ConnectionStatus, detail: Option<String>) {
    if let Ok(mut status) = status.lock() {
        *status = Status { state, detail };
    }
}

impl Endpoint {
    fn close(&self) {
        // Shut down existing pipes even if an older WorktreeTarget still holds this endpoint.
        self.closed.store(true, Ordering::Release);
        if let Ok(mut slot) = self.slot.try_lock()
            && let Some(connection) = slot.connection.take()
        {
            connection.disconnect();
        }
        if let Ok(mut bulk) = self.bulk.try_lock()
            && let Some(connection) = bulk.take()
        {
            connection.disconnect();
        }
    }

    /// The transfer connection, opened on first use once the main one is up. Losing it does
    /// not change the host's status.
    pub(crate) fn bulk(&self) -> Result<Arc<Connection>, ConnectionError> {
        self.connection(false)?;
        let path = self
            .slot
            .lock()
            .map_err(|_| ConnectionError::Unavailable)?
            .installed
            .clone()
            .ok_or(ConnectionError::Unavailable)?;
        let mut bulk = self.bulk.lock().map_err(|_| ConnectionError::Unavailable)?;
        if self.is_closed() {
            return Err(ConnectionError::Unavailable);
        }
        if let Some(connection) = &*bulk
            && connection.is_live()
        {
            return Ok(Arc::clone(connection));
        }
        let connection = Arc::new(Connection::start(
            &self.alias,
            &path,
            &self.id,
            &Arc::default(),
            Lane::Bulk,
        )?);
        *bulk = Some(Arc::clone(&connection));
        Ok(connection)
    }

    pub(crate) fn connect(&self) -> Result<(), ConnectionError> {
        self.connection(true).map(|_| ())
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    /// Whether a live multiplexed connection already exists, without opening one.
    pub(crate) fn is_connected(&self) -> bool {
        self.slot
            .try_lock()
            .ok()
            .and_then(|slot| slot.connection.clone())
            .is_some_and(|connection| connection.is_live())
    }

    /// Subscribes to the host watcher's events for one worktree. The subscription survives
    /// reconnects: the supervisor re-subscribes on the new connection by itself. Dropping the
    /// returned handle unsubscribes.
    pub(crate) fn watch(
        self: &Arc<Self>,
        path: String,
        sink: Arc<dyn Fn(ServerEvent) + Send + Sync>,
    ) -> Arc<WatchHandle> {
        let handle = Arc::new(WatchHandle);
        let endpoint = Arc::clone(self);
        let supervisor_handle = Arc::downgrade(&handle);
        thread::spawn(move || {
            watch_supervisor(endpoint, path, sink, supervisor_handle);
        });
        handle
    }

    pub(crate) fn connection(&self, explicit: bool) -> Result<Arc<Connection>, ConnectionError> {
        let mut slot = self.slot.lock().map_err(|_| ConnectionError::Unavailable)?;
        if self.closed.load(Ordering::Acquire) {
            return Err(ConnectionError::Unavailable);
        }
        if let Some(connection) = &slot.connection
            && connection.is_live()
        {
            return Ok(Arc::clone(connection));
        }
        if !explicit
            && let Some((when, message)) = &slot.retry_after
            && Instant::now() < *when
        {
            return Err(ConnectionError::Backoff(message.clone()));
        }
        slot.connection = None;
        set_status(
            &self.status,
            if slot.installed.is_some() {
                ConnectionStatus::Reconnecting
            } else {
                ConnectionStatus::Connecting
            },
            None,
        );
        let result = self.open(&mut slot);
        match result {
            Ok(connection) if !self.closed.load(Ordering::Acquire) => {
                let connection = Arc::new(connection);
                slot.retry_after = None;
                slot.connection = Some(Arc::clone(&connection));
                set_status(&self.status, ConnectionStatus::Connected, None);
                Ok(connection)
            }
            Ok(_) => Err(ConnectionError::Unavailable),
            Err(error) => {
                let status = match &error {
                    ConnectionError::Install(InstallError::Unsupported(_))
                    | ConnectionError::Protocol(ProtocolError::Version { .. }) => {
                        ConnectionStatus::Unsupported
                    }
                    _ => ConnectionStatus::Offline,
                };
                let delay = if status == ConnectionStatus::Unsupported {
                    Duration::from_secs(60)
                } else {
                    RETRY_DELAY
                };
                let detail = error.to_string();
                slot.retry_after = Some((Instant::now() + delay, detail.clone()));
                set_status(&self.status, status, Some(detail));
                Err(error)
            }
        }
    }

    fn open(&self, slot: &mut Slot) -> Result<Connection, ConnectionError> {
        if let Some(path) = &slot.installed {
            match Connection::start(&self.alias, path, &self.id, &self.status, Lane::Interactive) {
                Ok(connection) => return Ok(connection),
                // A server from an older protocol: install this build's instead of
                // reporting the host unsupported until the app restarts.
                Err(ConnectionError::Protocol(ProtocolError::Version { .. })) => {
                    slot.installed = None;
                }
                // Nothing to install while SSH itself cannot get there: trying would add two
                // more handshakes to each retry and delay the one that finds the network back.
                Err(error @ ConnectionError::Install(InstallError::Offline(_))) => {
                    return Err(error);
                }
                Err(_) => {}
            }
        }
        let path = server_install::install(
            &self.alias,
            self.directory.as_deref(),
            self.resources.as_deref(),
        )?;
        let connection = Connection::start(
            &self.alias,
            &path,
            &self.id,
            &self.status,
            Lane::Interactive,
        )?;
        slot.installed = Some(path);
        Ok(connection)
    }

    pub(crate) fn call<T: DeserializeOwned>(&self, request: Request) -> Result<T, ConnectionError> {
        let id = uuid::Uuid::new_v4();
        let deadline = Instant::now() + RPC_TIMEOUT;
        let first = self.connection(false)?;
        let response = match first.call(id, request.clone(), deadline) {
            Err(ConnectionError::Disconnected) => {
                first.disconnect();
                self.resume(first.journal, id, request, deadline)?
            }
            result => result?,
        };
        Ok(serde_json::from_value(response)?)
    }

    fn resume(
        &self,
        journal: uuid::Uuid,
        id: uuid::Uuid,
        request: Request,
        deadline: Instant,
    ) -> Result<serde_json::Value, ConnectionError> {
        let recover_until = deadline.min(Instant::now() + RECOVERY_TIME);
        loop {
            match self.connection(false) {
                Ok(connection) if connection.journal != journal => {
                    return Err(ConnectionError::Disconnected);
                }
                Ok(connection) => match connection.call(id, request.clone(), deadline) {
                    Err(ConnectionError::Disconnected) => connection.disconnect(),
                    result => return result,
                },
                Err(
                    ConnectionError::Install(InstallError::Offline(_))
                    | ConnectionError::Backoff(_)
                    | ConnectionError::Disconnected
                    | ConnectionError::Timeout
                    | ConnectionError::Io(_),
                ) => {}
                Err(error) => return Err(error),
            }
            let delay = recover_until.saturating_duration_since(Instant::now());
            if delay <= RETRY_DELAY {
                return Err(ConnectionError::Disconnected);
            }
            thread::sleep(RETRY_DELAY);
        }
    }
}

type Response = Result<serde_json::Value, RpcFailure>;

struct Pending {
    replies: BTreeMap<u32, mpsc::Sender<Response>>,
    streams: BTreeMap<u32, Stream>,
    received: u64,
    acknowledged: u64,
    last_frame: Instant,
    live: bool,
}

struct Stream {
    events: mpsc::SyncSender<ServerEvent>,
    watch_resync: Option<bool>,
    upload_credit: Option<Arc<EventCredit>>,
}

impl Drop for Stream {
    fn drop(&mut self) {
        if let Some(credit) = &self.upload_credit {
            credit.close();
        }
    }
}

fn route_event(streams: &mut BTreeMap<u32, Stream>, channel: u32, event: ServerEvent) {
    let Some(stream) = streams.get_mut(&channel) else {
        // A late event may arrive after its stream was detached.
        return;
    };
    match stream.events.try_send(event) {
        Ok(()) => {}
        Err(mpsc::TrySendError::Full(ServerEvent::WatchChanged { .. }))
            if stream.watch_resync.is_some() =>
        {
            // The queued wakeup and the resync flag are observed under the same lock.
            stream.watch_resync = Some(true);
        }
        Err(mpsc::TrySendError::Full(_)) => {
            // A peer that exceeds its credit invalidates only this stream.
            log::warn!("remote stream {channel} exceeded its event queue");
            streams.remove(&channel);
        }
        Err(mpsc::TrySendError::Disconnected(_)) => {
            streams.remove(&channel);
        }
    }
}

fn watch_event(
    streams: &mut BTreeMap<u32, Stream>,
    channel: u32,
    event: ServerEvent,
) -> ServerEvent {
    if matches!(event, ServerEvent::WatchChanged { .. })
        && let Some(stream) = streams.get_mut(&channel)
        && let Some(resync) = stream.watch_resync.as_mut()
        && std::mem::take(resync)
    {
        full_watch_refresh()
    } else {
        event
    }
}

fn full_watch_refresh() -> ServerEvent {
    ServerEvent::WatchChanged {
        directories: Vec::new(),
        everything: true,
        git: true,
    }
}

/// A host has two SSH connections, so a large transfer cannot hold back typing, not even in TCP.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Lane {
    Interactive,
    /// Port previews.
    Bulk,
}

pub(crate) struct Connection {
    journal: uuid::Uuid,
    pending: Arc<Mutex<Pending>>,
    outgoing: Arc<Mutex<Outgoing>>,
}

struct Outgoing {
    pipe: mpsc::SyncSender<Vec<u8>>,
    sent: u64,
    channel: u32,
}

impl Connection {
    fn start(
        alias: &str,
        path: &str,
        host_id: &str,
        status: &Arc<Mutex<Status>>,
        lane: Lane,
    ) -> Result<Self, ConnectionError> {
        let mut launch = format!(
            "exec env -u GIT_DIR -u GIT_WORK_TREE -u GIT_COMMON_DIR -u GIT_INDEX_FILE -u GIT_CONFIG_COUNT -u GIT_CONFIG_PARAMETERS -u GH_REPO -u GH_HOST -u GH_DEBUG -u GH_FORCE_TTY -u GH_PAGER -u PAGER {} --stdio {}",
            ssh::shell_word(path),
            ssh::shell_word(host_id),
        );
        if lane == Lane::Bulk {
            launch.push_str(" bulk");
        }
        let mut command = server_install::server_command(alias, &launch, lane == Lane::Bulk)
            .map_err(InstallError::Offline)?;
        let mut child = SshChild(
            command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()?,
        );
        let mut input = child.0.stdin.take().ok_or(ConnectionError::Unavailable)?;
        let mut output = child.0.stdout.take().ok_or(ConnectionError::Unavailable)?;
        let (frames, incoming) = mpsc::sync_channel(1);
        let (pipe, outgoing) = mpsc::sync_channel::<Vec<u8>>(MAX_PENDING + 1);
        thread::spawn(move || {
            use std::io::Write;
            while let Ok(bytes) = outgoing.recv() {
                if input.write_all(&bytes).is_err() {
                    break;
                }
            }
        });
        thread::spawn(move || {
            loop {
                let frame = protocol::read(&mut output);
                let finished = !matches!(frame, Ok(Some(_)));
                if frames.send(frame).is_err() || finished {
                    break;
                }
            }
        });
        pipe.try_send(protocol::encode(&Frame::hello())?)
            .map_err(|_| ConnectionError::Disconnected)?;
        let journal = incoming
            .recv_timeout(HANDSHAKE_TIMEOUT)
            .map_err(|error| match error {
                mpsc::RecvTimeoutError::Timeout => ConnectionError::Timeout,
                mpsc::RecvTimeoutError::Disconnected => ConnectionError::Disconnected,
            })??
            .ok_or_else(|| child.ended())?
            .check_hello()?
            .ok_or(ProtocolError::InvalidFrame)?;

        let connection = Self {
            journal,
            pending: Arc::new(Mutex::new(Pending {
                replies: BTreeMap::new(),
                streams: BTreeMap::new(),
                received: 0,
                acknowledged: 0,
                last_frame: Instant::now(),
                live: true,
            })),
            outgoing: Arc::new(Mutex::new(Outgoing {
                pipe,
                sent: 0,
                channel: 0,
            })),
        };
        connection.watch(child, incoming, Arc::clone(status));
        Ok(connection)
    }

    fn disconnect(&self) {
        if let Ok(mut pending) = self.pending.lock() {
            pending.live = false;
            pending.replies.clear();
            pending.streams.clear();
        }
    }

    /// Registers a stream (watch or terminal) on this connection and returns its channel.
    /// The registration dies with the connection: the owner re-registers after a reconnect.
    pub(crate) fn register_stream(
        &self,
        events: mpsc::SyncSender<ServerEvent>,
    ) -> Result<u32, ConnectionError> {
        self.register(events, None, None)
    }

    pub(crate) fn register_tunnel(
        &self,
        events: mpsc::SyncSender<ServerEvent>,
    ) -> Result<(u32, Arc<EventCredit>), ConnectionError> {
        let credit = Arc::new(EventCredit::default());
        let channel = self.register(events, None, Some(Arc::clone(&credit)))?;
        Ok((channel, credit))
    }

    fn register(
        &self,
        events: mpsc::SyncSender<ServerEvent>,
        watch_resync: Option<bool>,
        upload_credit: Option<Arc<EventCredit>>,
    ) -> Result<u32, ConnectionError> {
        let mut outgoing = self
            .outgoing
            .lock()
            .map_err(|_| ConnectionError::Unavailable)?;
        let mut pending = self
            .pending
            .lock()
            .map_err(|_| ConnectionError::Unavailable)?;
        if !pending.live {
            return Err(ConnectionError::Disconnected);
        }
        if pending.streams.len() >= MAX_STREAMS {
            return Err(ConnectionError::Busy);
        }
        let channel = outgoing
            .channel
            .checked_add(1)
            .ok_or(ConnectionError::Unavailable)?;
        outgoing.channel = channel;
        pending.streams.insert(
            channel,
            Stream {
                events,
                watch_resync,
                upload_credit,
            },
        );
        Ok(channel)
    }

    pub(crate) fn unregister_stream(&self, channel: u32) {
        if let Ok(mut pending) = self.pending.lock() {
            pending.streams.remove(&channel);
        }
    }

    /// Sends one stream frame (subscribe, attach, input) on a registered channel.
    pub(crate) fn send_on(&self, channel: u32, body: Message) -> Result<(), ConnectionError> {
        let mut outgoing = self
            .outgoing
            .lock()
            .map_err(|_| ConnectionError::Unavailable)?;
        let pending = self
            .pending
            .lock()
            .map_err(|_| ConnectionError::Unavailable)?;
        if !pending.live
            || (!matches!(body, Message::StreamAbort) && !pending.streams.contains_key(&channel))
        {
            return Err(ConnectionError::Disconnected);
        }
        outgoing.send(channel, pending.received, body)
    }

    pub(crate) fn send_on_wait(
        &self,
        channel: u32,
        body: impl Fn() -> Message,
    ) -> Result<(), ConnectionError> {
        let deadline = Instant::now() + HEARTBEAT;
        loop {
            match self.send_on(channel, body()) {
                Err(ConnectionError::Busy) if Instant::now() < deadline => {
                    thread::sleep(SEND_RETRY);
                }
                result => return result,
            }
        }
    }

    pub(crate) fn close_stream(&self, channel: u32) {
        self.unregister_stream(channel);
        let _ = self.send_on_wait(channel, || Message::StreamAbort);
    }

    fn is_live(&self) -> bool {
        self.pending.lock().is_ok_and(|pending| pending.live)
    }

    fn call(
        &self,
        id: uuid::Uuid,
        request: Request,
        deadline: Instant,
    ) -> Result<serde_json::Value, ConnectionError> {
        if deadline <= Instant::now() {
            return Err(ConnectionError::Timeout);
        }
        let (reply, response) = mpsc::channel();
        let channel = loop {
            let mut outgoing = self
                .outgoing
                .lock()
                .map_err(|_| ConnectionError::Unavailable)?;
            let mut pending = self
                .pending
                .lock()
                .map_err(|_| ConnectionError::Unavailable)?;
            if !pending.live {
                return Err(ConnectionError::Disconnected);
            }
            // A screen asks for many things at once: the extra ones wait their turn.
            if pending.replies.len() >= MAX_PENDING {
                drop((pending, outgoing));
                if Instant::now() >= deadline {
                    return Err(ConnectionError::Busy);
                }
                thread::sleep(SEND_RETRY);
                continue;
            }
            let channel = outgoing
                .channel
                .checked_add(1)
                .ok_or(ConnectionError::Unavailable)?;
            outgoing.send(
                channel,
                pending.received,
                Message::Request {
                    id,
                    request: Box::new(request),
                },
            )?;
            outgoing.channel = channel;
            pending.replies.insert(channel, reply);
            break channel;
        };
        match response.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(result) => Ok(result?),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(ConnectionError::Disconnected),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if let Ok(mut pending) = self.pending.lock() {
                    pending.replies.remove(&channel);
                }
                Err(ConnectionError::Timeout)
            }
        }
    }

    fn watch(
        &self,
        child: SshChild,
        incoming: mpsc::Receiver<Result<Option<Frame>, ProtocolError>>,
        status: Arc<Mutex<Status>>,
    ) {
        // Storing just a Weak reference here lets dropping the endpoint shut down SSH.
        let weak = Arc::downgrade(&self.pending);
        let outgoing = Arc::downgrade(&self.outgoing);
        thread::spawn(move || {
            let _child = child;
            let mut next_ping = Instant::now() + HEARTBEAT;
            loop {
                match incoming.recv_timeout(next_ping.saturating_duration_since(Instant::now())) {
                    Ok(Ok(Some(frame))) => {
                        let Some(pending) = weak.upgrade() else { break };
                        let Some(outgoing) = outgoing.upgrade() else {
                            break;
                        };
                        let Ok(outgoing) = outgoing.lock() else { break };
                        let Ok(mut pending) = pending.lock() else {
                            break;
                        };
                        if !pending.live
                            || frame.seq != pending.received + 1
                            || frame.ack < pending.acknowledged
                            || frame.ack > outgoing.sent
                        {
                            break;
                        }
                        pending.received = frame.seq;
                        pending.acknowledged = frame.ack;
                        pending.last_frame = Instant::now();
                        match (frame.channel, frame.body) {
                            (0, Message::Pong) => {}
                            (channel, Message::Response(response)) if channel != 0 => {
                                if let Some(reply) = pending.replies.remove(&channel) {
                                    // Removing the sender makes this a one-shot reply. A failed
                                    // send means the caller already timed out.
                                    let _ = reply.send(response);
                                }
                            }
                            (channel, Message::Event(event)) if channel != 0 => {
                                route_event(&mut pending.streams, channel, event);
                            }
                            (channel, Message::TunnelCredit) if channel != 0 => {
                                if let Some(credit) = pending
                                    .streams
                                    .get(&channel)
                                    .and_then(|stream| stream.upload_credit.as_ref())
                                {
                                    credit.release();
                                }
                            }
                            (channel, Message::StreamFailed) if channel != 0 => {
                                log::warn!("remote stream {channel} was closed by the server");
                                pending.streams.remove(&channel);
                            }
                            _ => break,
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    _ => break,
                }
                if Instant::now() >= next_ping {
                    next_ping = Instant::now() + HEARTBEAT;
                    let Some(outgoing) = outgoing.upgrade() else {
                        break;
                    };
                    let Some(pending) = weak.upgrade() else { break };
                    let Ok(mut outgoing) = outgoing.lock() else {
                        break;
                    };
                    let Ok(pending) = pending.lock() else { break };
                    if !pending.live || pending.last_frame.elapsed() >= HEARTBEAT * 3 {
                        break;
                    }
                    match outgoing.send(0, pending.received, Message::Ping) {
                        Ok(()) => {}
                        Err(ConnectionError::Busy) => next_ping = Instant::now() + SEND_RETRY,
                        Err(_) => break,
                    }
                }
            }
            if let Some(pending) = weak.upgrade()
                && let Ok(mut pending) = pending.lock()
                && pending.live
            {
                set_status(
                    &status,
                    ConnectionStatus::Offline,
                    Some(ConnectionError::Disconnected.to_string()),
                );
                pending.live = false;
                pending.replies.clear();
                pending.streams.clear();
            }
        });
    }
}

impl Outgoing {
    fn send(&mut self, channel: u32, ack: u64, body: Message) -> Result<(), ConnectionError> {
        let seq = self.sent + 1;
        let frame = protocol::encode(&Frame {
            channel,
            seq,
            ack,
            body,
        })?;
        self.pipe.try_send(frame).map_err(|error| match error {
            mpsc::TrySendError::Full(_) => ConnectionError::Busy,
            mpsc::TrySendError::Disconnected(_) => ConnectionError::Disconnected,
        })?;
        self.sent = seq;
        Ok(())
    }
}

struct SshChild(Child);

impl SshChild {
    /// Why it hung up before the handshake: OpenSSH exits with 255 when it is the one that failed.
    fn ended(&mut self) -> ConnectionError {
        match self.0.wait().ok().and_then(|status| status.code()) {
            Some(255) => ConnectionError::Install(InstallError::Offline(
                "Could not reach the host over SSH.".into(),
            )),
            _ => ConnectionError::Disconnected,
        }
    }
}

impl Drop for SshChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// One worktree subscription. Dropping it unsubscribes on the host.
pub(crate) struct WatchHandle;

fn watch_supervisor(
    endpoint: Arc<Endpoint>,
    path: String,
    sink: Arc<dyn Fn(ServerEvent) + Send + Sync>,
    handle: Weak<WatchHandle>,
) {
    let mut subscribed = false;
    loop {
        if handle.strong_count() == 0 || endpoint.is_closed() {
            return;
        }
        let connection = match endpoint.connection(false) {
            Ok(connection) => connection,
            Err(_) => {
                thread::sleep(Duration::from_secs(1));
                continue;
            }
        };
        let (events, incoming) = mpsc::sync_channel(64);
        let channel = match connection.register(events, Some(false), None) {
            Ok(channel) => channel,
            Err(_) => {
                thread::sleep(Duration::from_millis(250));
                continue;
            }
        };
        if connection
            .send_on(channel, Message::WatchSubscribe { path: path.clone() })
            .is_err()
        {
            connection.unregister_stream(channel);
            thread::sleep(Duration::from_millis(250));
            continue;
        }
        if subscribed {
            sink(full_watch_refresh());
        }
        subscribed = true;
        let mut failed = false;
        loop {
            if handle.strong_count() == 0 || endpoint.is_closed() {
                break;
            }
            match incoming.recv_timeout(Duration::from_millis(500)) {
                Ok(event) => {
                    failed = matches!(event, ServerEvent::WatchError { .. });
                    let event = match connection.pending.lock() {
                        Ok(mut pending) => watch_event(&mut pending.streams, channel, event),
                        Err(_) => break,
                    };
                    sink(event);
                    if failed {
                        break;
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        connection.close_stream(channel);
        // A watcher the host could not start stays stopped; the caller's slow read covers it.
        if failed || handle.strong_count() == 0 {
            return;
        }
        thread::sleep(Duration::from_millis(250));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add_stream(
        streams: &mut BTreeMap<u32, Stream>,
        channel: u32,
        watch_resync: Option<bool>,
    ) -> mpsc::Receiver<ServerEvent> {
        let (events, incoming) = mpsc::sync_channel(1);
        streams.insert(
            channel,
            Stream {
                events,
                watch_resync,
                upload_credit: None,
            },
        );
        incoming
    }

    #[test]
    fn overflowing_watch_refreshes_the_entire_worktree_and_git() {
        let mut streams = BTreeMap::new();
        let incoming = add_stream(&mut streams, 1, Some(false));
        for dir in ["first", "second", "third"] {
            route_event(
                &mut streams,
                1,
                ServerEvent::WatchChanged {
                    directories: vec![dir.into()],
                    everything: false,
                    git: false,
                },
            );
        }

        assert!(matches!(
            watch_event(&mut streams, 1, incoming.try_recv().unwrap()),
            ServerEvent::WatchChanged {
                everything: true,
                git: true,
                ..
            }
        ));
        assert_eq!(streams[&1].watch_resync, Some(false));

        route_event(
            &mut streams,
            1,
            ServerEvent::WatchChanged {
                directories: vec!["new".into()],
                everything: false,
                git: false,
            },
        );
        assert!(matches!(
            watch_event(&mut streams, 1, incoming.try_recv().unwrap()),
            ServerEvent::WatchChanged { directories, everything: false, git: false }
                if directories == vec!["new".to_owned()]
        ));
    }

    #[test]
    fn exceeding_a_data_stream_window_closes_only_that_channel() {
        let mut streams = BTreeMap::new();
        let slow = add_stream(&mut streams, 1, None);
        let fast = add_stream(&mut streams, 2, None);
        for (channel, byte) in [(1, 10), (1, 11), (2, 12)] {
            route_event(
                &mut streams,
                channel,
                ServerEvent::TunnelData { data: vec![byte] },
            );
        }
        assert!(matches!(slow.try_recv(), Ok(ServerEvent::TunnelData { data }) if data == [10]));
        assert!(matches!(
            slow.try_recv(),
            Err(mpsc::TryRecvError::Disconnected)
        ));
        assert!(matches!(fast.try_recv(), Ok(ServerEvent::TunnelData { data }) if data == [12]));
        assert!(matches!(fast.try_recv(), Err(mpsc::TryRecvError::Empty)));
    }

    #[test]
    fn requests_over_the_limit_wait_for_a_slot() {
        let (pipe, sent) = mpsc::sync_channel(MAX_PENDING + 1);
        let pending = Arc::new(Mutex::new(Pending {
            replies: BTreeMap::new(),
            streams: BTreeMap::new(),
            received: 0,
            acknowledged: 0,
            last_frame: Instant::now(),
            live: true,
        }));
        let connection = Connection {
            journal: uuid::Uuid::nil(),
            pending: Arc::clone(&pending),
            outgoing: Arc::new(Mutex::new(Outgoing {
                pipe,
                sent: 0,
                channel: 0,
            })),
        };
        let calls = MAX_PENDING * 3;
        let deadline = Instant::now() + Duration::from_secs(10);
        thread::scope(|scope| {
            let pending = &pending;
            scope.spawn(move || {
                for _ in 0..calls {
                    sent.recv().unwrap();
                    thread::sleep(Duration::from_millis(2));
                    let reply = pending.lock().unwrap().replies.pop_first().unwrap().1;
                    reply.send(Ok(serde_json::Value::Null)).unwrap();
                }
            });
            let waiting: Vec<_> = (0..calls)
                .map(|_| {
                    scope.spawn(|| {
                        let request = Request::Bot {
                            bot: Box::new(lynx_server::bot_rpc::BotRequest::List),
                        };
                        connection.call(uuid::Uuid::new_v4(), request, deadline)
                    })
                })
                .collect();
            for call in waiting {
                assert!(call.join().unwrap().is_ok());
            }
        });
    }
}

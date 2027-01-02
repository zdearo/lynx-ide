use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use lynx_browser_protocol::remote::{ClientMessage, DaemonMessage as BrowserMessage};
use lynx_core::watching::{WorktreeChange, WorktreeWatcher};
use lynx_pty_daemon::client::write_request;
use lynx_pty_daemon::message::{CLIENT_LAGGED, Message as DaemonMessage, Request as DaemonRequest};

use crate::checkout;
use crate::protocol::{self, ChatCommand, EventCredit, Frame, Message, ProtocolError, ServerEvent};
use crate::rpc::{FailureKind, RpcFailure};
use crate::terminal_daemon;

mod agent_bridge;
mod journal;
use agent_bridge::AgentBridge;
use journal::Journal;

const MAX_IN_FLIGHT: usize = 8;
const STREAM_STALL: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Output {
    sequence: u64,
    event_credit: BTreeMap<u32, Arc<EventCredit>>,
    failed_streams: BTreeSet<u32>,
    received: u64,
    unacknowledged: VecDeque<(u64, uuid::Uuid)>,
}

impl Output {
    fn close_stream(&mut self, channel: u32) -> bool {
        if let Some(credit) = self.event_credit.remove(&channel) {
            credit.close();
            true
        } else {
            false
        }
    }

    fn fail_stream(&mut self, channel: u32) {
        if self.close_stream(channel) {
            self.failed_streams.insert(channel);
        }
    }

    fn finish_stream(&mut self, channel: u32) {
        self.close_stream(channel);
        if self.failed_streams.remove(&channel) {
            let _ = self.send(channel, Message::StreamFailed);
        }
    }

    fn send(&mut self, channel: u32, body: Message) -> Result<(), ProtocolError> {
        let seq = self.sequence + 1;
        let frame = Frame {
            channel,
            seq,
            ack: self.received,
            body,
        };
        let mut stdout = io::stdout().lock();
        match protocol::write(&mut stdout, &frame) {
            Err(ProtocolError::Size) if matches!(frame.body, Message::Response(_)) => {
                protocol::write(
                    &mut stdout,
                    &Frame {
                        body: Message::Response(Err(RpcFailure {
                            kind: FailureKind::Internal,
                            message: "The remote response exceeds the frame limit.".into(),
                        })),
                        ..frame
                    },
                )?
            }
            other => other?,
        }
        self.sequence = seq;
        Ok(())
    }
}

pub(crate) fn private_directory(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)?;
    let metadata = path.symlink_metadata()?;
    if !metadata.is_dir()
        || metadata.uid() != rustix::process::geteuid().as_raw()
        || metadata.mode() & 0o077 != 0
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the server state directory must be private",
        ));
    }
    Ok(())
}

/// `bulk` serves only tunnels: it has no hub, so it can run beside the host's main connection.
pub fn serve(mut input: impl Read, host: Option<&str>, bulk: bool) -> Result<(), ProtocolError> {
    let hello = protocol::read(&mut input)?.ok_or(ProtocolError::InvalidFrame)?;
    match hello.check_hello() {
        Ok(None) => {}
        Ok(Some(_)) => return Err(ProtocolError::InvalidFrame),
        Err(error) => {
            protocol::write(io::stdout().lock(), &Frame::hello())?;
            return Err(error);
        }
    }
    let journal = Journal::open()?;
    protocol::write(io::stdout().lock(), &Frame::server_hello(Some(journal.id)))?;
    let output = Arc::new(Mutex::new(Output::default()));
    let hub_home = match host {
        Some(host) => {
            let id = uuid::Uuid::parse_str(host).map_err(|_| ProtocolError::InvalidFrame)?;
            terminal_daemon::state_home().join(format!("h-{}", id.simple()))
        }
        None => journal.root.clone(),
    };
    private_directory(&hub_home)?;
    let agents = (!bulk).then(|| AgentBridge::new(&hub_home, &output));
    let in_flight = AtomicUsize::new(0);
    thread::scope(|workers| {
        let streams: Mutex<BTreeMap<u32, mpsc::Sender<StreamCommand>>> =
            Mutex::new(BTreeMap::new());
        let _cleanup = CloseEventWindows(&output);
        let mut last_ack = 0;
        while let Some(frame) = protocol::read(&mut input)? {
            let mut writer = output.lock().map_err(|_| ProtocolError::InvalidFrame)?;
            if frame.seq != writer.received + 1
                || frame.ack < last_ack
                || frame.ack > writer.sequence
            {
                return Err(ProtocolError::InvalidFrame);
            }
            writer.received = frame.seq;
            last_ack = frame.ack;
            while let Some(&(seq, id)) = writer.unacknowledged.front() {
                if seq > frame.ack {
                    break;
                }
                writer.unacknowledged.pop_front();
                journal.acknowledge(id);
            }
            match (frame.channel, frame.body) {
                (
                    _,
                    Message::Request { .. }
                    | Message::TerminalAttach { .. }
                    | Message::ChatAttach { .. }
                    | Message::WatchSubscribe { .. }
                    | Message::AgentToolReply { .. },
                ) if bulk => return Err(ProtocolError::InvalidFrame),
                (0, Message::Ping) => writer.send(0, Message::Pong)?,
                (channel, Message::StreamCredit) if channel != 0 => {
                    if let Some(credit) = writer.event_credit.get(&channel) {
                        credit.release();
                    }
                }
                (channel, Message::Request { id, request }) if channel != 0 => {
                    if in_flight.fetch_add(1, Ordering::AcqRel) >= MAX_IN_FLIGHT
                        || writer.unacknowledged.len() >= MAX_IN_FLIGHT * 2
                    {
                        in_flight.fetch_sub(1, Ordering::AcqRel);
                        writer.send(
                            channel,
                            Message::Response(Err(RpcFailure {
                                kind: FailureKind::Internal,
                                message: "The remote host has too many requests in progress."
                                    .into(),
                            })),
                        )?;
                        continue;
                    }
                    let Some(agents) = &agents else {
                        return Err(ProtocolError::InvalidFrame);
                    };
                    let journal = &journal;
                    let output = &output;
                    let in_flight = &in_flight;
                    let hub = &agents.hub;
                    workers.spawn(move || {
                        let (result, retained) = journal.run(id, *request, hub);
                        in_flight.fetch_sub(1, Ordering::AcqRel);
                        if let Ok(mut writer) = output.lock()
                            && writer.send(channel, Message::Response(result)).is_ok()
                            && retained
                        {
                            let sequence = writer.sequence;
                            writer.unacknowledged.push_back((sequence, id));
                        }
                    });
                }
                (channel, Message::WatchSubscribe { path }) if channel != 0 => {
                    let (sender, receiver) = mpsc::channel();
                    streams
                        .lock()
                        .map_err(|_| ProtocolError::InvalidFrame)?
                        .insert(channel, sender);
                    let output = Arc::clone(&output);
                    workers.spawn(move || watch_proxy(receiver, output, channel, path));
                }
                (
                    channel,
                    Message::TerminalAttach {
                        session,
                        after_seq,
                        cols,
                        rows,
                    },
                ) if channel != 0 => {
                    let (sender, receiver) = mpsc::channel();
                    streams
                        .lock()
                        .map_err(|_| ProtocolError::InvalidFrame)?
                        .insert(channel, sender);
                    let output = Arc::clone(&output);
                    writer.event_credit.insert(channel, Arc::default());
                    let Some(agents) = &agents else {
                        return Err(ProtocolError::InvalidFrame);
                    };
                    workers.spawn(move || {
                        terminal_proxy(
                            receiver,
                            Arc::clone(&output),
                            channel,
                            session,
                            after_seq,
                            (cols, rows),
                            agents,
                        );
                        if let Ok(mut writer) = output.lock() {
                            writer.finish_stream(channel);
                        }
                    });
                }
                (channel, Message::ChatAttach { session, after_seq }) if channel != 0 => {
                    let (sender, receiver) = mpsc::channel();
                    streams
                        .lock()
                        .map_err(|_| ProtocolError::InvalidFrame)?
                        .insert(channel, sender);
                    let output = Arc::clone(&output);
                    writer.event_credit.insert(channel, Arc::default());
                    workers.spawn(move || {
                        chat_proxy(receiver, Arc::clone(&output), channel, session, after_seq);
                        if let Ok(mut writer) = output.lock() {
                            writer.finish_stream(channel);
                        }
                    });
                }
                (channel, Message::BrowserAttach) if channel != 0 => {
                    let (sender, receiver) = mpsc::channel();
                    streams
                        .lock()
                        .map_err(|_| ProtocolError::InvalidFrame)?
                        .insert(channel, sender);
                    let output = Arc::clone(&output);
                    writer.event_credit.insert(channel, Arc::default());
                    workers.spawn(move || {
                        browser_proxy(receiver, Arc::clone(&output), channel);
                        if let Ok(mut writer) = output.lock() {
                            writer.finish_stream(channel);
                        }
                    });
                }
                (channel, Message::Browser(message)) if channel != 0 => {
                    stream_command(&streams, channel, StreamCommand::Browser(message))?;
                }
                (channel, Message::ChatCommand(command)) if channel != 0 => {
                    stream_command(&streams, channel, StreamCommand::Chat(command))?;
                }
                (channel, Message::WatchStop | Message::TerminalDetach | Message::StreamAbort)
                    if channel != 0 =>
                {
                    writer.close_stream(channel);
                    writer.failed_streams.remove(&channel);
                    if let Some(sender) = streams
                        .lock()
                        .map_err(|_| ProtocolError::InvalidFrame)?
                        .remove(&channel)
                    {
                        let _ = sender.send(StreamCommand::Stop);
                    }
                }
                (channel, Message::TerminalWrite { data }) if channel != 0 => {
                    stream_command(&streams, channel, StreamCommand::Write(data))?;
                }
                (channel, Message::TerminalResize { cols, rows }) if channel != 0 => {
                    stream_command(&streams, channel, StreamCommand::Resize(cols, rows))?;
                }
                (channel, Message::AgentToolReply { id, result }) if channel != 0 => {
                    if let Some(agents) = &agents {
                        agents.reply(channel, id, result);
                    }
                }
                (channel, Message::TerminalKill) if channel != 0 => {
                    stream_command(&streams, channel, StreamCommand::Kill)?;
                }
                (channel, Message::TunnelOpen { port }) if channel != 0 => {
                    let (sender, receiver) = mpsc::channel();
                    streams
                        .lock()
                        .map_err(|_| ProtocolError::InvalidFrame)?
                        .insert(channel, sender);
                    let output = Arc::clone(&output);
                    writer.event_credit.insert(channel, Arc::default());
                    workers.spawn(move || {
                        tunnel_proxy(receiver, Arc::clone(&output), channel, port);
                        if let Ok(mut writer) = output.lock() {
                            writer.finish_stream(channel);
                        }
                    });
                }
                (channel, Message::TunnelData { data }) if channel != 0 => {
                    stream_command(&streams, channel, StreamCommand::Data(data))?;
                }
                (channel, Message::TunnelClose) if channel != 0 => {
                    stream_command(&streams, channel, StreamCommand::Close)?;
                }
                _ => return Err(ProtocolError::InvalidFrame),
            }
        }
        Ok(())
    })
}

struct CloseEventWindows<'a>(&'a Mutex<Output>);

impl Drop for CloseEventWindows<'_> {
    fn drop(&mut self) {
        if let Ok(mut writer) = self.0.lock() {
            writer.failed_streams.clear();
            for credit in std::mem::take(&mut writer.event_credit).into_values() {
                credit.close();
            }
        }
    }
}

enum StreamCommand {
    Write(String),
    Resize(u16, u16),
    Kill,
    Data(Vec<u8>),
    Close,
    Stop,
    Chat(Box<ChatCommand>),
    Browser(Box<ClientMessage>),
}

fn stream_command(
    streams: &Mutex<BTreeMap<u32, mpsc::Sender<StreamCommand>>>,
    channel: u32,
    command: StreamCommand,
) -> Result<(), ProtocolError> {
    let streams = streams.lock().map_err(|_| ProtocolError::InvalidFrame)?;
    if let Some(sender) = streams.get(&channel) {
        let _ = sender.send(command);
    }
    Ok(())
}

fn send_event(output: &Mutex<Output>, channel: u32, event: ServerEvent) -> bool {
    if matches!(
        event,
        ServerEvent::WatchChanged { .. } | ServerEvent::WatchError { .. }
    ) {
        return output
            .lock()
            .is_ok_and(|mut writer| writer.send(channel, Message::Event(event)).is_ok());
    }
    let Some(credit) = output
        .lock()
        .ok()
        .and_then(|writer| writer.event_credit.get(&channel).cloned())
    else {
        return false;
    };
    let ready = credit.take(STREAM_STALL);
    let Ok(mut writer) = output.lock() else {
        return false;
    };
    if !writer.event_credit.contains_key(&channel) {
        return false;
    }
    if ready && writer.send(channel, Message::Event(event)).is_ok() {
        return true;
    }
    writer.fail_stream(channel);
    false
}

/// Carries one desktop's line to the host's browser process.
fn browser_proxy(input: mpsc::Receiver<StreamCommand>, output: Arc<Mutex<Output>>, channel: u32) {
    let failed = |message: String| {
        send_event(
            &output,
            channel,
            ServerEvent::Browser(Box::new(BrowserMessage::Failed { message })),
        );
    };
    let connected = crate::browser_daemon::connect().and_then(|daemon| {
        let reader = daemon.try_clone().map_err(|error| error.to_string())?;
        Ok((daemon, reader))
    });
    let (mut daemon, reader) = match connected {
        Ok(streams) => streams,
        Err(message) => return failed(message),
    };
    let events = {
        let output = Arc::clone(&output);
        thread::spawn(move || {
            let mut reader = BufReader::new(reader);
            while let Ok(Some(frame)) = protocol::read(&mut reader) {
                let Message::Event(event) = frame.body else {
                    break;
                };
                if !send_event(&output, channel, event) {
                    break;
                }
            }
        })
    };
    let lost = loop {
        match input.recv_timeout(Duration::from_millis(200)) {
            Ok(StreamCommand::Browser(message)) => {
                let frame = Frame {
                    channel: 1,
                    seq: 0,
                    ack: 0,
                    body: Message::Browser(message),
                };
                if protocol::write(&mut daemon, &frame).is_err() {
                    break true;
                }
            }
            Ok(StreamCommand::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => break false,
            Ok(_) => {}
            Err(mpsc::RecvTimeoutError::Timeout) if events.is_finished() => break true,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    };
    if lost && let Ok(mut writer) = output.lock() {
        writer.fail_stream(channel);
    }
    // The browser and its pages stay; only this view of them ends.
    let _ = daemon.shutdown(Shutdown::Both);
}

/// Carries one conversation between its channel and the process that runs it.
fn chat_proxy(
    input: mpsc::Receiver<StreamCommand>,
    output: Arc<Mutex<Output>>,
    channel: u32,
    session: String,
    after_seq: u64,
) {
    let unavailable = |message: String| {
        send_event(&output, channel, ServerEvent::ChatUnavailable { message });
    };
    let connected = crate::chat_host::connect(&session).and_then(|mut host| {
        writeln!(host, "{after_seq}").map_err(|error| error.to_string())?;
        let reader = host.try_clone().map_err(|error| error.to_string())?;
        Ok((host, reader))
    });
    let (mut host, reader) = match connected {
        Ok(streams) => streams,
        Err(message) => return unavailable(message),
    };
    let records = {
        let output = Arc::clone(&output);
        thread::spawn(move || {
            for line in BufReader::new(reader).lines().map_while(Result::ok) {
                let event = match line.strip_prefix(crate::chat_host::UNAVAILABLE) {
                    Some(message) => ServerEvent::ChatUnavailable {
                        message: message.to_owned(),
                    },
                    None => match serde_json::from_str(&line) {
                        Ok(record) => ServerEvent::Chat {
                            record: Box::new(record),
                        },
                        Err(_) => break,
                    },
                };
                if !send_event(&output, channel, event) {
                    break;
                }
            }
        })
    };
    let lost = loop {
        match input.recv_timeout(Duration::from_millis(200)) {
            Ok(StreamCommand::Chat(command)) => {
                let written = serde_json::to_string(&command)
                    .map_err(io::Error::from)
                    .and_then(|line| writeln!(host, "{line}"));
                if written.is_err() {
                    break true;
                }
            }
            Ok(StreamCommand::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => break false,
            Ok(_) => {}
            Err(mpsc::RecvTimeoutError::Timeout) if records.is_finished() => break true,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    };
    // The host's process is gone: the client attaches again, and the next one says what was lost.
    if lost && let Ok(mut writer) = output.lock() {
        writer.fail_stream(channel);
    }
    // The process and its turn stay; only this view of them ends.
    let _ = host.shutdown(Shutdown::Both);
}

/// Connects to this host's loopback on `port`, IPv4 first, then IPv6: dev servers bind either.
fn connect_loopback(port: u16) -> io::Result<TcpStream> {
    let mut last = None;
    let loopback6 = IpAddr::from([0, 0, 0, 0, 0, 0, 0, 1]);
    for ip in [IpAddr::from([127, 0, 0, 1]), loopback6] {
        match TcpStream::connect_timeout(&SocketAddr::new(ip, port), Duration::from_secs(5)) {
            Ok(stream) => return Ok(stream),
            Err(error) => last = Some(error),
        }
    }
    Err(last.unwrap_or_else(|| io::Error::other("no loopback addresses")))
}

/// Proxies one preview stream between its channel and this host's loopback server.
fn tunnel_proxy(
    input: mpsc::Receiver<StreamCommand>,
    output: Arc<Mutex<Output>>,
    channel: u32,
    port: u16,
) {
    let mut upstream = match connect_loopback(port) {
        Ok(stream) => stream,
        Err(error) => {
            send_event(
                &output,
                channel,
                ServerEvent::TunnelError {
                    message: format!("Nothing is listening on port {port} on this host: {error}"),
                },
            );
            return;
        }
    };
    if upstream.set_write_timeout(Some(STREAM_STALL)).is_err() {
        send_event(
            &output,
            channel,
            ServerEvent::TunnelError {
                message: "Could not set the tunnel write timeout.".into(),
            },
        );
        return;
    }
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut reader_stream = match upstream.try_clone() {
        Ok(stream) => stream,
        Err(error) => {
            send_event(
                &output,
                channel,
                ServerEvent::TunnelError {
                    message: error.to_string(),
                },
            );
            return;
        }
    };
    {
        let output = Arc::clone(&output);
        let done = Arc::clone(&done);
        thread::spawn(move || {
            let mut buffer = [0u8; 16 * 1024];
            loop {
                match reader_stream.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(count) => {
                        if !send_event(
                            &output,
                            channel,
                            ServerEvent::TunnelData {
                                data: buffer[..count].to_vec(),
                            },
                        ) {
                            break;
                        }
                    }
                    Err(error) => {
                        send_event(
                            &output,
                            channel,
                            ServerEvent::TunnelError {
                                message: error.to_string(),
                            },
                        );
                        done.store(true, Ordering::Release);
                        return;
                    }
                }
            }
            send_event(&output, channel, ServerEvent::TunnelClosed);
            done.store(true, std::sync::atomic::Ordering::Release);
        });
    }
    loop {
        if done.load(std::sync::atomic::Ordering::Acquire) {
            return;
        }
        match input.recv_timeout(Duration::from_millis(50)) {
            Ok(StreamCommand::Data(data)) => {
                if !output
                    .lock()
                    .is_ok_and(|writer| writer.event_credit.contains_key(&channel))
                {
                    let _ = upstream.shutdown(Shutdown::Both);
                    return;
                }
                if upstream.write_all(&data).is_err() {
                    if let Ok(mut writer) = output.lock() {
                        writer.fail_stream(channel);
                    }
                    let _ = upstream.shutdown(Shutdown::Both);
                    return;
                }
                if !output.lock().is_ok_and(|mut writer| {
                    writer.event_credit.contains_key(&channel)
                        && writer.send(channel, Message::TunnelCredit).is_ok()
                }) {
                    let _ = upstream.shutdown(Shutdown::Both);
                    return;
                }
            }
            Ok(StreamCommand::Close) => {
                let _ = upstream.shutdown(Shutdown::Write);
            }
            Ok(StreamCommand::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                let _ = upstream.shutdown(Shutdown::Both);
                return;
            }
            Ok(_) => {}
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

/// Watches one worktree on this host and forwards each settled burst on its channel.
fn watch_proxy(
    input: mpsc::Receiver<StreamCommand>,
    output: Arc<Mutex<Output>>,
    channel: u32,
    path: String,
) {
    let checkout = match checkout::inspect(&path) {
        Ok(checkout) => checkout,
        Err(error) => {
            send_event(
                &output,
                channel,
                ServerEvent::WatchError {
                    message: error.to_string(),
                },
            );
            return;
        }
    };
    let root = Path::new(&checkout.path).to_path_buf();
    let reported = checkout.path.clone();
    let (sender, changes) = mpsc::sync_channel::<WorktreeChange>(64);
    let sink: lynx_core::watching::ChangeSink = Arc::new(move |change| {
        let _ = sender.send(change);
    });
    let _watcher = match WorktreeWatcher::start(&root, reported, sink) {
        Ok(watcher) => watcher,
        Err(error) => {
            send_event(
                &output,
                channel,
                ServerEvent::WatchError {
                    message: error.to_string(),
                },
            );
            return;
        }
    };
    loop {
        match input.try_recv() {
            Ok(StreamCommand::Stop) | Err(mpsc::TryRecvError::Disconnected) => break,
            Ok(_) | Err(mpsc::TryRecvError::Empty) => {}
        }
        match changes.recv_timeout(Duration::from_millis(100)) {
            Ok(change) => {
                if !send_event(
                    &output,
                    channel,
                    ServerEvent::WatchChanged {
                        directories: change.directories,
                        everything: change.everything,
                        git: change.git,
                    },
                ) {
                    break;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    // Wake a watcher waiting to enqueue before its destructor joins it.
    drop(changes);
}

fn break_stream(output: &Mutex<Output>, channel: u32) {
    if let Ok(mut output) = output.lock() {
        output.fail_stream(channel);
    }
}

/// Proxies one attached terminal between its channel and the host's PTY daemon.
fn terminal_proxy(
    input: mpsc::Receiver<StreamCommand>,
    output: Arc<Mutex<Output>>,
    channel: u32,
    session: String,
    after_seq: u32,
    (cols, rows): (u16, u16),
    agents: &AgentBridge,
) {
    let send_error = |output: &Mutex<Output>, message: String| {
        send_event(
            output,
            channel,
            ServerEvent::TerminalError {
                session: session.clone(),
                message,
            },
        );
    };
    let mut client = match terminal_daemon::attach_client() {
        Ok(client) => client,
        Err(error) => {
            send_error(&output, format!("no session {session}: {error}"));
            return;
        }
    };
    let fail = || {
        if let Ok(mut writer) = output.lock() {
            writer.fail_stream(channel);
        }
    };
    let agent = agents.attach(channel, &session);
    if !agent_bridge::replay_hooks(&mut client, &session, &output, channel) {
        fail();
        return;
    }
    if cols > 0 && rows > 0 {
        let _ = client.send(&DaemonRequest::Resize {
            id: session.clone(),
            cols,
            rows,
        });
    }
    if client
        .send(&DaemonRequest::AttachAfter {
            id: session.clone(),
            after_seq,
        })
        .is_err()
    {
        send_error(&output, format!("no session {session}"));
        return;
    }
    // Input has a thread of its own: a keystroke must not wait for the daemon to have output.
    let stopped = Arc::new(AtomicBool::new(false));
    {
        let (stopped, output, session) = (stopped.clone(), output.clone(), session.clone());
        let mut writer = client.writer();
        // Another desktop may have sized the terminal since: it takes the size of who is typing.
        // Asking for the size it already has changes nothing and signals nobody.
        let mut size = (cols > 0 && rows > 0).then_some((cols, rows));
        thread::spawn(move || {
            let resize = |(cols, rows)| DaemonRequest::Resize {
                id: session.clone(),
                cols,
                rows,
            };
            for command in input {
                let request = match command {
                    StreamCommand::Write(data) => {
                        if let Some(size) = size
                            && write_request(&mut writer, &resize(size)).is_err()
                        {
                            break_stream(&output, channel);
                            return;
                        }
                        DaemonRequest::Write {
                            id: session.clone(),
                            data,
                        }
                    }
                    StreamCommand::Resize(cols, rows) => {
                        size = Some((cols, rows));
                        resize((cols, rows))
                    }
                    StreamCommand::Kill => DaemonRequest::Kill {
                        id: session.clone(),
                    },
                    StreamCommand::Stop => break,
                    _ => continue,
                };
                if write_request(&mut writer, &request).is_err() {
                    break_stream(&output, channel);
                    return;
                }
            }
            stopped.store(true, Ordering::Release);
        });
    }
    let mut plain_attach_tried = false;
    loop {
        if !output
            .lock()
            .is_ok_and(|writer| writer.event_credit.contains_key(&channel))
        {
            return;
        }
        if !agent.forward_hooks(&output) {
            fail();
            return;
        }
        if stopped.load(Ordering::Acquire) {
            return;
        }
        match client.recv_timeout(Duration::from_millis(50)) {
            Ok(DaemonMessage::Events { events }) => {
                if !agent_bridge::forward_replayed_hooks(events, &output, channel, &session) {
                    fail();
                    return;
                }
            }
            Ok(DaemonMessage::Snapshot {
                data,
                last_seq,
                pid,
                ..
            }) => {
                if !send_event(
                    &output,
                    channel,
                    ServerEvent::TerminalSnapshot {
                        session: session.clone(),
                        data,
                        last_seq,
                        pid,
                    },
                ) {
                    return;
                }
            }
            Ok(DaemonMessage::Output { seq, data, .. }) => {
                if !send_event(
                    &output,
                    channel,
                    ServerEvent::TerminalOutput {
                        session: session.clone(),
                        seq,
                        data,
                    },
                ) {
                    return;
                }
            }
            Ok(DaemonMessage::Exit { code, .. }) => {
                if !agent.forward_hooks(&output) {
                    fail();
                    return;
                }
                send_event(
                    &output,
                    channel,
                    ServerEvent::TerminalExit {
                        session: session.clone(),
                        code,
                    },
                );
                return;
            }
            Ok(DaemonMessage::Error { message }) => {
                if message == CLIENT_LAGGED {
                    fail();
                    return;
                }
                if !plain_attach_tried {
                    // A daemon from before AttachAfter existed: the plain attach still replays.
                    plain_attach_tried = true;
                    if client
                        .send(&DaemonRequest::Attach {
                            id: session.clone(),
                        })
                        .is_err()
                    {
                        send_error(&output, message);
                        return;
                    }
                } else {
                    send_error(&output, message);
                    return;
                }
            }
            Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                fail();
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::connect_loopback;
    use std::net::{Ipv4Addr, Ipv6Addr, TcpListener};

    #[test]
    fn loopback_dial_reaches_ipv4_and_ipv6_only_servers() {
        let v4 = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let stream = connect_loopback(v4.local_addr().unwrap().port()).unwrap();
        drop(stream);
        let v6 = TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).unwrap();
        let stream = connect_loopback(v6.local_addr().unwrap().port()).unwrap();
        drop(stream);
        let closed = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = closed.local_addr().unwrap().port();
        drop(closed);
        assert!(connect_loopback(port).is_err());
    }
}

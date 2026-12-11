use std::collections::{BTreeMap, VecDeque};
use std::io::{self, Read};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use lynx_core::watching::{WorktreeChange, WorktreeWatcher};
use lynx_pty_daemon::message::{Message as DaemonMessage, Request as DaemonRequest};

use crate::checkout;
use crate::protocol::{self, Frame, Message, ProtocolError, ServerEvent};
use crate::rpc::{FailureKind, RpcFailure};
use crate::terminal_daemon;

mod journal;
use journal::Journal;

const MAX_IN_FLIGHT: usize = 8;

#[derive(Default)]
struct Output {
    sequence: u64,
    received: u64,
    unacknowledged: VecDeque<(u64, uuid::Uuid)>,
}

impl Output {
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
            Err(ProtocolError::Size) => protocol::write(
                &mut stdout,
                &Frame {
                    body: Message::Response(Err(RpcFailure {
                        kind: FailureKind::Internal,
                        message: "The remote response exceeds the frame limit.".into(),
                    })),
                    ..frame
                },
            )?,
            other => other?,
        }
        self.sequence = seq;
        Ok(())
    }
}

pub fn serve(mut input: impl Read) -> Result<(), ProtocolError> {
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
    let streams: Arc<Mutex<BTreeMap<u32, mpsc::Sender<StreamCommand>>>> =
        Arc::new(Mutex::new(BTreeMap::new()));
    let in_flight = AtomicUsize::new(0);
    thread::scope(|workers| {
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
                (0, Message::Ping) => writer.send(0, Message::Pong)?,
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
                    let journal = &journal;
                    let output = &output;
                    let in_flight = &in_flight;
                    workers.spawn(move || {
                        let (result, retained) = journal.run(id, *request);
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
                    workers.spawn(move || {
                        terminal_proxy(receiver, output, channel, session, after_seq, cols, rows)
                    });
                }
                (channel, Message::WatchStop) | (channel, Message::TerminalDetach)
                    if channel != 0 =>
                {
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
                (channel, Message::TerminalKill) if channel != 0 => {
                    stream_command(&streams, channel, StreamCommand::Kill)?;
                }
                _ => return Err(ProtocolError::InvalidFrame),
            }
        }
        // Dropping the registry closes every proxy's input, so their threads leave.
        drop(streams);
        Ok(())
    })
}

enum StreamCommand {
    Write(String),
    Resize(u16, u16),
    Kill,
    Stop,
}

fn stream_command(
    streams: &Mutex<BTreeMap<u32, mpsc::Sender<StreamCommand>>>,
    channel: u32,
    command: StreamCommand,
) -> Result<(), ProtocolError> {
    let streams = streams.lock().map_err(|_| ProtocolError::InvalidFrame)?;
    match streams.get(&channel) {
        Some(sender) => sender
            .send(command)
            .map_err(|_| ProtocolError::InvalidFrame),
        None => Err(ProtocolError::InvalidFrame),
    }
}

fn send_event(output: &Mutex<Output>, channel: u32, event: ServerEvent) -> bool {
    output
        .lock()
        .is_ok_and(|mut writer| writer.send(channel, Message::Event(event)).is_ok())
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
            Ok(StreamCommand::Stop) | Err(mpsc::TryRecvError::Disconnected) => return,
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
                    return;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Proxies one attached terminal between its channel and the host's PTY daemon.
fn terminal_proxy(
    input: mpsc::Receiver<StreamCommand>,
    output: Arc<Mutex<Output>>,
    channel: u32,
    session: String,
    after_seq: u32,
    cols: u16,
    rows: u16,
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
    let mut plain_attach_tried = false;
    loop {
        match input.try_recv() {
            Ok(StreamCommand::Stop) | Err(mpsc::TryRecvError::Disconnected) => return,
            Ok(StreamCommand::Write(data)) => {
                let _ = client.send(&DaemonRequest::Write {
                    id: session.clone(),
                    data,
                });
            }
            Ok(StreamCommand::Resize(cols, rows)) => {
                let _ = client.send(&DaemonRequest::Resize {
                    id: session.clone(),
                    cols,
                    rows,
                });
            }
            Ok(StreamCommand::Kill) => {
                let _ = client.send(&DaemonRequest::Kill {
                    id: session.clone(),
                });
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }
        let started = std::time::Instant::now();
        match client.next(Duration::from_millis(50)) {
            Some(DaemonMessage::Snapshot {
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
            Some(DaemonMessage::Output { seq, data, .. }) => {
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
            Some(DaemonMessage::Exit { code, .. }) => {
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
            Some(DaemonMessage::Error { message }) => {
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
            Some(_) => {}
            None => {
                // `next` cannot tell a timeout from the daemon going away; a reply that
                // comes back far sooner than the wait means the channel closed.
                if started.elapsed() < Duration::from_millis(40) {
                    send_error(&output, format!("no session {session}"));
                    return;
                }
            }
        }
    }
}

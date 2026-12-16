//! A remote terminal's process as the host's PTY daemon runs it, in the pieces a local PTY
//! gives a session. The link survives the SSH connection dropping: the supervisor reattaches
//! to the daemon session on the new connection and replays only the output batches after the
//! last sequence it forwarded.

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, SyncSender, channel, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use anyhow::Error;
use lynx_core::agents::{hook_hub::HookHub, startup_context::StartupContext};
use lynx_server::protocol::{Message, STREAM_WINDOW, ServerEvent};
use lynx_server::rpc::Request;
use portable_pty::{ChildKiller, ExitStatus, MasterPty, PtySize};
use serde::Deserialize;

use super::terminal_session::{PtyProcess, SESSION_VARIABLES};
use crate::remote::server_connection::Endpoint;

const RETRY_DELAY: Duration = Duration::from_millis(500);
const POLL: Duration = Duration::from_millis(250);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Deserialize)]
struct Created {
    pid: Option<u32>,
}

/// Starts a session in the host daemon under `id`. `program` empty means the host account's
/// own shell, chosen on the host.
pub fn spawn(
    endpoint: &Arc<Endpoint>,
    id: &str,
    cwd: &str,
    (cols, rows): (u16, u16),
    hub: &HookHub,
    startup: Option<StartupContext>,
) -> Result<PtyProcess, String> {
    let env: Vec<(String, String)> = SESSION_VARIABLES
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect();
    let created: Created = endpoint
        .call(Request::TerminalCreate {
            session: id.to_owned(),
            cwd: cwd.to_owned(),
            program: String::new(),
            args: Vec::new(),
            env,
            startup,
            cols,
            rows,
        })
        .map_err(|error| error.to_string())?;
    attach(endpoint, id, (cols, rows), created.pid, hub)
}

/// Joins a session the host daemon already runs under `id`. Nothing is started: a session the
/// daemon does not hold is an error, so a reconnect can never launch a shell by surprise.
pub fn attach_existing(
    endpoint: &Arc<Endpoint>,
    id: &str,
    size: (u16, u16),
    hub: &HookHub,
) -> Result<PtyProcess, String> {
    let ids: Vec<String> = endpoint
        .call(Request::TerminalList)
        .map_err(|error| error.to_string())?;
    if !ids.iter().any(|held| held == id) {
        return Err(format!("no session {id}"));
    }
    attach(endpoint, id, size, None, hub)
}

fn attach(
    endpoint: &Arc<Endpoint>,
    id: &str,
    (cols, rows): (u16, u16),
    pid: Option<u32>,
    hub: &HookHub,
) -> Result<PtyProcess, String> {
    let link = Arc::new(Link {
        id: id.to_owned(),
        endpoint: Arc::clone(endpoint),
        stopped: AtomicBool::new(false),
        hub: hub.clone(),
        tools: Arc::default(),
        shared: Mutex::new(Shared {
            attached: None,
            pending: VecDeque::new(),
            size: (cols, rows),
            last_seq: 0,
            kill_requested: false,
        }),
    });
    let (output_sender, output) = sync_channel(STREAM_WINDOW);
    let (exit_sender, exit) = channel();
    let supervisor = Arc::clone(&link);
    std::thread::Builder::new()
        .name(format!("remote-pty-{id}"))
        .spawn(move || supervisor.run(output_sender, exit_sender))
        .map_err(|error| error.to_string())?;
    Ok(PtyProcess {
        master: Box::new(Master {
            link: Arc::clone(&link),
            size: Mutex::new(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            }),
        }),
        reader: Box::new(Output {
            chunks: output,
            chunk: Vec::new(),
            at: 0,
        }),
        writer: Box::new(Input(Arc::clone(&link))),
        killer: Box::new(Killer(Arc::clone(&link))),
        wait: Box::new(move || match exit.recv() {
            Ok(Some(code)) => Ok(ExitStatus::with_exit_code(u32::try_from(code).unwrap_or(0))),
            _ => Err(io::Error::other(
                "the remote terminal ended without an exit code",
            )),
        }),
        shell_pid: pid,
        daemon_owned: true,
    })
}

struct Shared {
    attached: Option<(Arc<crate::remote::server_connection::Connection>, u32)>,
    pending: VecDeque<String>,
    size: (u16, u16),
    last_seq: u32,
    kill_requested: bool,
}

struct Link {
    id: String,
    endpoint: Arc<Endpoint>,
    stopped: AtomicBool,
    hub: HookHub,
    tools: Arc<AtomicUsize>,
    shared: Mutex<Shared>,
}

impl Link {
    fn write(&self, data: &str) -> io::Result<()> {
        if self.stopped.load(Ordering::Acquire) {
            return Err(io::Error::other("the remote terminal has ended"));
        }
        let mut shared = lock(&self.shared);
        if shared.kill_requested {
            return Err(io::Error::other("the remote terminal has ended"));
        }
        if let Some((connection, channel)) = &shared.attached
            && connection
                .send_on(
                    *channel,
                    Message::TerminalWrite {
                        data: data.to_owned(),
                    },
                )
                .is_ok()
        {
            return Ok(());
        }
        // Offline: the supervisor types this once it reattaches, in order.
        shared.pending.push_back(data.to_owned());
        Ok(())
    }

    fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
        let mut shared = lock(&self.shared);
        shared.size = (cols, rows);
        if let Some((connection, channel)) = &shared.attached {
            let _ = connection.send_on(*channel, Message::TerminalResize { cols, rows });
        }
        Ok(())
    }

    fn kill(&self) -> io::Result<()> {
        let mut shared = lock(&self.shared);
        shared.kill_requested = true;
        if let Some((connection, channel)) = &shared.attached {
            let _ = connection.send_on(*channel, Message::TerminalKill);
        }
        Ok(())
    }

    fn call_tool(
        &self,
        connection: &Arc<crate::remote::server_connection::Connection>,
        channel: u32,
        id: uuid::Uuid,
        tool: String,
        arguments: serde_json::Value,
    ) {
        fn error(text: &str) -> serde_json::Value {
            serde_json::json!({"isError": true, "content": [{"type": "text", "text": text}]})
        }

        const MAX_TOOLS: usize = 8;
        if self.tools.fetch_add(1, Ordering::AcqRel) >= MAX_TOOLS {
            self.tools.fetch_sub(1, Ordering::AcqRel);
            let _ = connection.send_on_wait(channel, || Message::AgentToolReply {
                id,
                result: error("Too many Lynx tools are in progress."),
            });
            return;
        }
        let tools = Arc::clone(&self.tools);
        let hub = self.hub.clone();
        let session = self.id.clone();
        let connection = Arc::downgrade(connection);
        std::thread::spawn(move || {
            let result = if tool.starts_with("lynx_") || tool.starts_with("browser_") {
                hub.call_registered_tool(&session, &tool, arguments)
                    .unwrap_or_else(error)
            } else if tool.starts_with("emulator_") {
                error(
                    "Android emulator tools are available only on the computer running the worktree, not in a remote SSH terminal.",
                )
            } else {
                error("This tool is unavailable to agent terminals.")
            };
            tools.fetch_sub(1, Ordering::AcqRel);
            if let Some(connection) = connection.upgrade() {
                let _ = connection.send_on_wait(channel, || Message::AgentToolReply {
                    id,
                    result: result.clone(),
                });
            }
        });
    }

    fn run(&self, output: SyncSender<Vec<u8>>, exit: Sender<Option<i32>>) {
        'reconnect: loop {
            if self.endpoint.is_closed() {
                break;
            }
            let connection = match self.endpoint.connection(false) {
                Ok(connection) => connection,
                Err(_) => {
                    std::thread::sleep(RETRY_DELAY);
                    continue;
                }
            };
            let (events, incoming) = sync_channel(STREAM_WINDOW);
            let channel = match connection.register_stream(events) {
                Ok(channel) => channel,
                Err(_) => {
                    std::thread::sleep(RETRY_DELAY);
                    continue;
                }
            };
            {
                let mut shared = lock(&self.shared);
                shared.attached = Some((Arc::clone(&connection), channel));
            }
            let (cols, rows) = lock(&self.shared).size;
            let attached_now = connection.send_on(
                channel,
                Message::TerminalAttach {
                    session: self.id.clone(),
                    after_seq: lock(&self.shared).last_seq,
                    cols,
                    rows,
                },
            );
            if attached_now.is_err() {
                connection.unregister_stream(channel);
                lock(&self.shared).attached = None;
                std::thread::sleep(RETRY_DELAY);
                continue;
            }
            // Everything typed while offline goes in now, in the order it was typed.
            loop {
                let next = lock(&self.shared).pending.pop_front();
                let Some(data) = next else { break };
                if connection
                    .send_on(channel, Message::TerminalWrite { data: data.clone() })
                    .is_err()
                {
                    lock(&self.shared).pending.push_front(data);
                    break;
                }
            }
            if lock(&self.shared).kill_requested {
                let _ = connection.send_on(channel, Message::TerminalKill);
            }
            let mut return_credit = true;
            loop {
                let event = match incoming.recv_timeout(POLL) {
                    Ok(event) => event,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                        if self.endpoint.is_closed() {
                            break;
                        }
                        continue;
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                };
                match event {
                    ServerEvent::AgentHook { session, report } if session == self.id => {
                        self.hub.deliver_hook(&self.id, report);
                    }
                    ServerEvent::AgentTool {
                        session,
                        id,
                        tool,
                        arguments,
                    } if session == self.id => {
                        self.call_tool(&connection, channel, id, tool, arguments);
                    }
                    ServerEvent::TerminalSnapshot { data, last_seq, .. } => {
                        let previous = lock(&self.shared).last_seq;
                        if last_seq > previous {
                            let mut bytes = Vec::new();
                            if previous > 0 {
                                // The daemon's replay window expired. Repaint from the snapshot.
                                bytes.extend_from_slice(b"\x1bc");
                            }
                            bytes.extend(data.into_bytes());
                            if output.send(bytes).is_err() {
                                connection.close_stream(channel);
                                break 'reconnect;
                            }
                            lock(&self.shared).last_seq = last_seq;
                        }
                    }
                    ServerEvent::TerminalOutput { seq, data, .. } => {
                        let previous = lock(&self.shared).last_seq;
                        if seq > previous.saturating_add(1) {
                            log::warn!(
                                "remote terminal output skipped a sequence; requesting replay"
                            );
                            break;
                        }
                        if seq > previous {
                            if output.send(data.into_bytes()).is_err() {
                                connection.close_stream(channel);
                                break 'reconnect;
                            }
                            lock(&self.shared).last_seq = seq;
                        }
                    }
                    ServerEvent::TerminalExit { code, .. } => {
                        connection.close_stream(channel);
                        self.stopped.store(true, Ordering::Release);
                        let _ = exit.send(code);
                        return;
                    }
                    ServerEvent::TerminalError { .. } => {
                        // The daemon no longer holds this session. Ending the wait marks the
                        // session disconnected, as a lost transport did before.
                        connection.close_stream(channel);
                        self.stopped.store(true, Ordering::Release);
                        let _ = exit.send(None);
                        return;
                    }
                    _ => {}
                }
                if return_credit
                    && connection
                        .send_on_wait(channel, || Message::StreamCredit)
                        .is_err()
                {
                    connection.close_stream(channel);
                    // Events accepted before the failure can still be consumed in order.
                    return_credit = false;
                }
            }
            if return_credit {
                connection.close_stream(channel);
            }
            lock(&self.shared).attached = None;
            if self.endpoint.is_closed() {
                break;
            }
            std::thread::sleep(RETRY_DELAY);
        }
        lock(&self.shared).attached = None;
        self.stopped.store(true, Ordering::Release);
        let _ = exit.send(None);
    }
}

/// The session's output as a byte stream. It ends when the link ends for good.
struct Output {
    chunks: Receiver<Vec<u8>>,
    chunk: Vec<u8>,
    at: usize,
}

impl Read for Output {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        while self.at == self.chunk.len() {
            self.chunk = match self.chunks.recv() {
                Ok(chunk) => chunk,
                Err(_) => return Ok(0),
            };
            self.at = 0;
        }
        let count = buffer.len().min(self.chunk.len() - self.at);
        buffer[..count].copy_from_slice(&self.chunk[self.at..self.at + count]);
        self.at += count;
        Ok(count)
    }
}

struct Input(Arc<Link>);

impl Write for Input {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let data = std::str::from_utf8(buffer)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        self.0.write(data)?;
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Master {
    link: Arc<Link>,
    size: Mutex<PtySize>,
}

impl MasterPty for Master {
    fn resize(&self, size: PtySize) -> Result<(), Error> {
        self.link.resize(size.cols, size.rows)?;
        *lock(&self.size) = size;
        Ok(())
    }

    fn get_size(&self) -> Result<PtySize, Error> {
        Ok(*lock(&self.size))
    }

    fn try_clone_reader(&self) -> Result<Box<dyn Read + Send>, Error> {
        Err(Error::msg("the remote daemon owns the session's output"))
    }

    fn take_writer(&self) -> Result<Box<dyn Write + Send>, Error> {
        Ok(Box::new(Input(Arc::clone(&self.link))))
    }

    #[cfg(unix)]
    fn process_group_leader(&self) -> Option<i32> {
        None
    }

    #[cfg(unix)]
    fn as_raw_fd(&self) -> Option<std::os::unix::io::RawFd> {
        None
    }

    #[cfg(unix)]
    fn tty_name(&self) -> Option<std::path::PathBuf> {
        None
    }
}

struct Killer(Arc<Link>);

impl std::fmt::Debug for Killer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Killer")
    }
}

impl ChildKiller for Killer {
    fn kill(&mut self) -> io::Result<()> {
        self.0.kill()
    }

    fn clone_killer(&self) -> Box<dyn ChildKiller + Send + Sync> {
        Box::new(Killer(Arc::clone(&self.0)))
    }
}

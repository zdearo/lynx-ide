//! The app's side: connects to a running daemon and receives its messages on a channel, so a
//! caller can wait for one with a deadline.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel, sync_channel};
use std::time::{Duration, Instant};

use lynx_browser_protocol::transport::Connection;

use crate::message::{CLIENT_LAGGED, Message, Request, SessionUsage};
use crate::server::{ADDRESS_FILE, TOKEN_FILE};

/// The variable a session's process gets with the folder of the daemon that runs it, so an agent's
/// hook can leave its event there when the app is closed.
pub const DIR_ENV: &str = "LYNX_PTY_DAEMON_DIR";

/// Writes one request as a JSON line.
pub fn write_request(writer: &mut impl Write, request: &Request) -> io::Result<()> {
    writeln!(writer, "{}", serde_json::to_string(request)?)?;
    writer.flush()
}

/// The daemon's messages, read on their own thread.
pub fn receive(connection: Connection) -> Receiver<Message> {
    let (sender, messages) = channel();
    read_messages(connection, move |message| sender.send(message).is_ok());
    messages
}

fn read_messages(connection: Connection, send: impl Fn(Message) -> bool + Send + 'static) {
    std::thread::spawn(move || {
        for line in BufReader::new(connection).lines() {
            let Ok(line) = line else { return };
            let Ok(message) = serde_json::from_str::<Message>(&line) else {
                continue;
            };
            let lagged = matches!(&message, Message::Error { message } if message == CLIENT_LAGGED);
            if !send(message) || lagged {
                return;
            }
        }
    });
}

/// Connects to the daemon running in `dir` and proves it may use it. An error when none runs, or
/// when the daemon does not take the token this folder holds.
pub fn connect(dir: &Path) -> io::Result<Connection> {
    let address = std::fs::read_to_string(dir.join(ADDRESS_FILE))?;
    let token = std::fs::read_to_string(dir.join(TOKEN_FILE))?;
    let mut connection = Connection::connect(address.trim())?;
    write_request(
        &mut connection,
        &Request::Hello {
            token: token.trim().to_owned(),
        },
    )?;
    match serde_json::from_str::<Message>(&read_line(&mut connection)?)? {
        Message::Ok => Ok(connection),
        other => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("the daemon refused this connection: {other:?}"),
        )),
    }
}

/// Aggregate of the currently live terminal trees. RSS includes shared pages per process;
/// cumulative CPU time may fall when a session or one of its children exits.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct SessionUsageTotals {
    pub running_sessions: usize,
    pub rss_kib: u64,
    pub live_process_cpu_time_ms: u64,
}

impl SessionUsageTotals {
    fn from_sessions(sessions: &[SessionUsage]) -> Self {
        sessions.iter().fold(
            Self {
                running_sessions: sessions.len(),
                rss_kib: 0,
                live_process_cpu_time_ms: 0,
            },
            |mut total, session| {
                total.rss_kib = total.rss_kib.saturating_add(session.memory_kib);
                total.live_process_cpu_time_ms = total
                    .live_process_cpu_time_ms
                    .saturating_add(session.cpu_millis);
                total
            },
        )
    }
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinuxDaemonPeer {
    pub pid: u32,
    pub start_ticks: u64,
}

#[cfg(target_os = "linux")]
impl LinuxDaemonPeer {
    fn from_connection(connection: &Connection) -> Option<Self> {
        let pid = connection.peer_pid()?;
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let (_, fields) = stat.rsplit_once(')')?;
        let start_ticks = fields.split_whitespace().nth(19)?.parse().ok()?;
        Some(Self { pid, start_ticks })
    }
}

pub struct UsageSnapshot {
    pub totals: SessionUsageTotals,
    #[cfg(target_os = "linux")]
    pub linux_peer: Option<LinuxDaemonPeer>,
}

/// Samples the existing Usage protocol without a background reader or a daemon restart.
/// A previous release answers the same Request::Usage; Linux identifies it by the socket peer.
pub fn request_usage(dir: &Path, timeout: Duration) -> io::Result<UsageSnapshot> {
    let deadline = Instant::now() + timeout;
    let address = std::fs::read_to_string(dir.join(ADDRESS_FILE))?;
    let token = std::fs::read_to_string(dir.join(TOKEN_FILE))?;
    let connection = Connection::connect_nonblocking(
        address.trim(),
        deadline.saturating_duration_since(Instant::now()),
    )?;
    #[cfg(target_os = "linux")]
    let linux_peer = LinuxDaemonPeer::from_connection(&connection);
    let io = BufReader::new(DeadlineIo {
        connection,
        deadline,
    });
    Ok(UsageSnapshot {
        totals: usage_exchange(io, token.trim())?,
        #[cfg(target_os = "linux")]
        linux_peer,
    })
}

fn usage_exchange<T: Read + Write>(
    mut io: BufReader<T>,
    token: &str,
) -> io::Result<SessionUsageTotals> {
    write_request(
        io.get_mut(),
        &Request::Hello {
            token: token.to_owned(),
        },
    )?;
    if !matches!(read_usage_message(&mut io)?, Message::Ok) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    write_request(io.get_mut(), &Request::Usage)?;
    let Message::Usage { sessions } = read_usage_message(&mut io)? else {
        return Err(io::ErrorKind::InvalidData.into());
    };
    Ok(SessionUsageTotals::from_sessions(&sessions))
}

const MAX_USAGE_REPLY_BYTES: u64 = 1024 * 1024;

fn read_usage_message(reader: &mut impl BufRead) -> io::Result<Message> {
    let mut response = String::new();
    let size = reader
        .take(MAX_USAGE_REPLY_BYTES + 1)
        .read_line(&mut response)?;
    if size as u64 > MAX_USAGE_REPLY_BYTES {
        return Err(io::ErrorKind::InvalidData.into());
    }
    if !response.ends_with('\n') {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(serde_json::from_str(&response)?)
}

struct DeadlineIo {
    connection: Connection,
    deadline: Instant,
}

fn until<T>(deadline: Instant, mut operation: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        match operation() {
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                std::thread::sleep(remaining.min(Duration::from_millis(4)));
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            result => return result,
        }
    }
}

impl Read for DeadlineIo {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        if bytes.is_empty() {
            return Ok(0);
        }
        until(self.deadline, || {
            self.connection
                .read(bytes)
                .and_then(|read| nonblocking_read_result(read, cfg!(windows)))
        })
    }
}

fn nonblocking_read_result(read: usize, named_pipe: bool) -> io::Result<usize> {
    // On PIPE_NOWAIT, interprocess folds ERROR_NO_DATA into a zero-byte read.
    // An empty or closed pipe is indistinguishable here; the existing deadline bounds both.
    if named_pipe && read == 0 {
        Err(io::ErrorKind::WouldBlock.into())
    } else {
        Ok(read)
    }
}

impl Write for DeadlineIo {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        until(self.deadline, || self.connection.write(bytes))
    }

    fn flush(&mut self) -> io::Result<()> {
        until(self.deadline, || self.connection.flush())
    }
}

/// One line, read a byte at a time so nothing after it is taken. The daemon sends nothing more
/// until it is asked, so no byte is lost by stopping at the line's end.
fn read_line(connection: &mut Connection) -> io::Result<String> {
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        if connection.read(&mut byte)? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if byte[0] == b'\n' {
            break;
        }
        line.push(byte[0]);
    }
    String::from_utf8(line).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

/// A connection to a daemon, for tests and tools that read everything in order.
pub struct Client {
    writer: Connection,
    messages: Receiver<Message>,
    #[cfg(unix)]
    bounded: bool,
}

impl Client {
    pub fn connect(dir: &Path) -> io::Result<Self> {
        let connection = connect(dir)?;
        Ok(Self {
            messages: receive(connection.clone()),
            writer: connection,
            #[cfg(unix)]
            bounded: false,
        })
    }

    /// The streaming proxy bounds read-ahead so it can propagate backpressure to the daemon.
    pub fn connect_bounded(dir: &Path, capacity: usize) -> io::Result<Self> {
        let connection = connect(dir)?;
        #[cfg(unix)]
        connection.set_send_timeout(Duration::from_secs(5))?;
        let (sender, messages) = sync_channel(capacity);
        read_messages(connection.clone(), move |message| {
            sender.send(message).is_ok()
        });
        Ok(Self {
            writer: connection,
            messages,
            #[cfg(unix)]
            bounded: true,
        })
    }

    /// A second writing end, for a thread that sends while this one waits for messages.
    pub fn writer(&self) -> Connection {
        self.writer.clone()
    }

    pub fn send(&mut self, request: &Request) -> io::Result<()> {
        write_request(&mut self.writer, request)
    }

    /// The next message, or None when none came in time or the daemon went away.
    pub fn next(&self, within: Duration) -> Option<Message> {
        self.recv_timeout(within).ok()
    }

    pub fn recv_timeout(&self, within: Duration) -> Result<Message, RecvTimeoutError> {
        self.messages.recv_timeout(within)
    }
}

#[cfg(unix)]
impl Drop for Client {
    fn drop(&mut self) {
        if self.bounded {
            let _ = self.writer.shutdown();
        }
    }
}

#[cfg(test)]
mod usage_tests {
    use super::*;

    #[test]
    fn an_empty_nonblocking_named_pipe_retries_within_the_deadline() {
        let mut reads = [0, 0, 9].into_iter();
        let result = until(Instant::now() + Duration::from_secs(1), || {
            nonblocking_read_result(reads.next().expect("a bounded sequence"), true)
        });
        assert_eq!(result.unwrap(), 9);
        assert_eq!(nonblocking_read_result(0, false).unwrap(), 0);
        assert_eq!(
            until(Instant::now() + Duration::from_millis(8), || {
                nonblocking_read_result(0, true)
            })
            .unwrap_err()
            .kind(),
            io::ErrorKind::TimedOut
        );
    }

    #[test]
    fn reads_existing_wire_format_without_reporting_ids_and_drops_connection() {
        struct ConnectionFixture<'a> {
            replies: io::Cursor<&'static [u8]>,
            requests: &'a mut Vec<u8>,
            dropped: &'a mut bool,
        }

        impl Read for ConnectionFixture<'_> {
            fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
                self.replies.read(bytes)
            }
        }

        impl Write for ConnectionFixture<'_> {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                self.requests.write(bytes)
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        impl Drop for ConnectionFixture<'_> {
            fn drop(&mut self) {
                *self.dropped = true;
            }
        }

        let mut requests = Vec::new();
        let mut dropped = false;
        let connection = ConnectionFixture {
            // This is the unchanged Usage protocol an already running daemon knows.
            replies: io::Cursor::new(
                br#"{"type":"ok"}
{"type":"usage","sessions":[{"id":"private-1","memory_kib":1024,"cpu_millis":110},{"id":"private-2","memory_kib":2048,"cpu_millis":220}]}
"#,
            ),
            requests: &mut requests,
            dropped: &mut dropped,
        };
        let totals = usage_exchange(BufReader::new(connection), "test-token").unwrap();
        assert!(dropped);
        let requests: Vec<Request> = BufReader::new(requests.as_slice())
            .lines()
            .map(|line| serde_json::from_str(&line.unwrap()).unwrap())
            .collect();
        assert_eq!(
            requests,
            [
                Request::Hello {
                    token: "test-token".into()
                },
                Request::Usage
            ]
        );
        assert_eq!(
            serde_json::to_value(totals).unwrap(),
            serde_json::json!({
                "running_sessions": 2,
                "rss_kib": 3072,
                "live_process_cpu_time_ms": 330
            })
        );
    }

    #[test]
    fn a_partial_reply_and_an_expired_io_deadline_fail_closed() {
        let mut partial = BufReader::new(br#"{"type":"ok"}"#.as_slice());
        assert_eq!(
            read_usage_message(&mut partial).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
        assert_eq!(
            until::<()>(Instant::now(), || panic!(
                "expired request must not try I/O"
            ))
            .unwrap_err()
            .kind(),
            io::ErrorKind::TimedOut
        );
    }
}

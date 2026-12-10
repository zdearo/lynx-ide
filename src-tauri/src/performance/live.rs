//! Read-only, local SSE for one recording. The recorder supplies already
//! redacted samples; this listener cannot read files or perform app actions.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::Serialize;
use specta::Type;
use uuid::Uuid;

const PATH: &str = "/v1/live";
const MAX_CLIENTS: usize = 2;
const MAX_ACCEPTS_PER_TICK: usize = 8;
const MAX_REQUEST: usize = 4 * 1024;
const MAX_EVENT: usize = 16 * 1024;
const TICK: Duration = Duration::from_millis(100);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(2);
const WRITE_TIMEOUT: Duration = Duration::from_secs(1);
const KEEPALIVE: Duration = Duration::from_secs(15);
const STREAM_HEADERS: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n: ready\n\n";
const REJECT: &[u8] = b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n";
const BUSY: &[u8] = b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n";

/// This token is capability material and intentionally not printable with Debug.
#[derive(Clone, Serialize, Type)]
pub struct LiveCredentials {
    pub url: String,
    pub token: String,
}

struct Sample {
    sequence: u64,
    frame: Arc<[u8]>,
}

#[derive(Default)]
struct Shared {
    stopping: AtomicBool,
    latest: Mutex<Option<Sample>>,
}

pub(super) struct LiveServer {
    credentials: LiveCredentials,
    shared: Arc<Shared>,
    listener: Option<JoinHandle<()>>,
}

impl LiveServer {
    pub(super) fn start() -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let addr = listener.local_addr()?;
        let credentials = LiveCredentials {
            url: format!("http://{addr}{PATH}"),
            token: format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple()),
        };
        let token = credentials.token.clone();
        let shared = Arc::new(Shared::default());
        let server_state = Arc::clone(&shared);
        let listener = thread::Builder::new()
            .name("lynx-performance-live".into())
            .spawn(move || serve(listener, addr, &token, &server_state))?;
        Ok(Self {
            credentials,
            shared,
            listener: Some(listener),
        })
    }

    pub(super) fn credentials(&self) -> LiveCredentials {
        self.credentials.clone()
    }

    /// Keep only the newest event. A slow receiver misses old events rather
    /// than building a queue or blocking the app's capture thread.
    pub(super) fn publish<T: Serialize>(&self, sample: &T) {
        let Some(frame) = event_frame(sample) else {
            return;
        };
        let mut latest = self
            .shared
            .latest
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        let sequence = latest
            .as_ref()
            .map_or(0, |sample| sample.sequence.wrapping_add(1));
        *latest = Some(Sample { sequence, frame });
        // Deliberately do not wake for every observation. The listener checks
        // the newest event on its next bounded tick.
    }
}

impl Drop for LiveServer {
    fn drop(&mut self) {
        self.shared.stopping.store(true, Ordering::Release);
        if let Some(listener) = self.listener.take() {
            listener.thread().unpark();
            let _ = listener.join();
        }
    }
}

fn event_frame<T: Serialize>(sample: &T) -> Option<Arc<[u8]>> {
    struct Limited(Vec<u8>);
    impl Write for Limited {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if bytes.len() > MAX_EVENT.saturating_sub(self.0.len()) {
                return Err(io::ErrorKind::InvalidData.into());
            }
            self.0.extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    const PREFIX: &[u8] = b"event: metrics\ndata: ";
    let mut frame = Limited(PREFIX.to_vec());
    serde_json::to_writer(&mut frame, sample).ok()?;
    // Do not allow even a custom raw JSON serializer to inject SSE syntax.
    if frame.0[PREFIX.len()..]
        .iter()
        .any(|b| matches!(b, b'\r' | b'\n'))
    {
        return None;
    }
    frame.write_all(b"\n\n").ok()?;
    Some(frame.0.into())
}

fn serve(listener: TcpListener, addr: SocketAddr, token: &str, shared: &Shared) {
    let host = addr.to_string();
    let mut clients = Vec::with_capacity(MAX_CLIENTS);
    // One bounded extra socket can read a complete request before returning
    // 503. Closing a socket with unread request bytes can reset it on Windows.
    let mut overflow: Option<Client> = None;
    while !shared.stopping.load(Ordering::Acquire) {
        let now = Instant::now();
        for _ in 0..MAX_ACCEPTS_PER_TICK {
            let (socket, peer) = match listener.accept() {
                Ok(connection) => connection,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            };
            if !peer.ip().is_loopback() || socket.set_nonblocking(true).is_err() {
                continue;
            }
            if clients.len() < MAX_CLIENTS {
                clients.push(Client::new(socket, now));
            } else if overflow.is_none() {
                overflow = Some(Client::new(socket, now));
            } // Drop excess immediately; no waiting queue or streaming slot.
        }

        if !clients.is_empty() {
            let latest = shared
                .latest
                .lock()
                .unwrap_or_else(|err| err.into_inner())
                .as_ref()
                .map(|sample| (sample.sequence, Arc::clone(&sample.frame)));
            clients.retain_mut(|client| client.tick(now, &host, token, latest.as_ref(), true));
        }
        if let Some(client) = &mut overflow
            && !client.tick(now, &host, token, None, false)
        {
            overflow = None;
        }
        thread::park_timeout(TICK);
    }
}

struct Client {
    socket: TcpStream,
    state: Connection,
}

enum Connection {
    Request { bytes: Vec<u8>, expires: Instant },
    Stream(Stream),
    Refusal(WriteFrame),
}

struct Stream {
    output: Option<WriteFrame>,
    last_seen: Option<u64>,
    last_written: Instant,
}

enum Payload {
    Static(&'static [u8]),
    Sample(Arc<[u8]>),
}

impl Payload {
    fn bytes(&self) -> &[u8] {
        match self {
            Self::Static(bytes) => bytes,
            Self::Sample(bytes) => bytes,
        }
    }
}

struct WriteFrame {
    payload: Payload,
    offset: usize,
    expires: Instant,
}

impl WriteFrame {
    fn new(payload: Payload, now: Instant) -> Self {
        Self {
            payload,
            offset: 0,
            expires: now + WRITE_TIMEOUT,
        }
    }

    fn write(&mut self, socket: &mut TcpStream, now: Instant) -> io::Result<bool> {
        if now >= self.expires {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let bytes = self.payload.bytes();
        match socket.write(&bytes[self.offset..]) {
            Ok(0) => Err(io::ErrorKind::WriteZero.into()),
            Ok(written) => {
                self.offset += written;
                Ok(self.offset == bytes.len())
            }
            Err(error) if is_pending(&error) => Ok(false),
            Err(error) => Err(error),
        }
    }
}

impl Client {
    fn new(socket: TcpStream, now: Instant) -> Self {
        let _ = socket.set_nodelay(true);
        Self {
            socket,
            state: Connection::Request {
                bytes: Vec::new(),
                expires: now + REQUEST_TIMEOUT,
            },
        }
    }

    fn tick(
        &mut self,
        now: Instant,
        host: &str,
        token: &str,
        latest: Option<&(u64, Arc<[u8]>)>,
        may_stream: bool,
    ) -> bool {
        if let Connection::Request { bytes, expires } = &mut self.state {
            if now >= *expires || bytes.len() >= MAX_REQUEST {
                self.state = Connection::Refusal(WriteFrame::new(Payload::Static(REJECT), now));
            } else {
                let mut chunk = [0; MAX_REQUEST];
                match self.socket.read(&mut chunk[..MAX_REQUEST - bytes.len()]) {
                    Ok(0) => return false,
                    Ok(n) => bytes.extend_from_slice(&chunk[..n]),
                    Err(err) if is_pending(&err) => return true,
                    Err(_) => return false,
                }
                let Some(end) = bytes.windows(4).position(|part| part == b"\r\n\r\n") else {
                    return true;
                };
                self.state = if end + 4 != bytes.len() || !authorized(&bytes[..end], host, token) {
                    Connection::Refusal(WriteFrame::new(Payload::Static(REJECT), now))
                } else if !may_stream {
                    Connection::Refusal(WriteFrame::new(Payload::Static(BUSY), now))
                } else {
                    Connection::Stream(Stream {
                        output: Some(WriteFrame::new(Payload::Static(STREAM_HEADERS), now)),
                        last_seen: None,
                        last_written: now,
                    })
                };
            }
        }
        if let Connection::Refusal(frame) = &mut self.state {
            return match frame.write(&mut self.socket, now) {
                Ok(false) => true,
                Ok(true) => {
                    let _ = self.socket.shutdown(Shutdown::Write);
                    false
                }
                Err(_) => false,
            };
        }

        let Connection::Stream(stream) = &mut self.state else {
            return false;
        };
        // There is no more inbound data after a request. EOF lets a new
        // observer use this slot without waiting for the next outbound sample.
        match self.socket.peek(&mut [0]) {
            Ok(_) => return false,
            Err(err) if is_pending(&err) => {}
            Err(_) => return false,
        }
        if stream.output.is_none() {
            let payload = if let Some((sequence, bytes)) = latest
                && stream.last_seen != Some(*sequence)
            {
                stream.last_seen = Some(*sequence);
                Payload::Sample(Arc::clone(bytes))
            } else if now.duration_since(stream.last_written) >= KEEPALIVE {
                Payload::Static(b": keepalive\n\n")
            } else {
                return true;
            };
            stream.output = Some(WriteFrame::new(payload, now));
        }
        let Some(frame) = &mut stream.output else {
            return true;
        };
        match frame.write(&mut self.socket, now) {
            Ok(true) => {
                stream.output = None;
                stream.last_written = now;
                true
            }
            Ok(false) => true,
            Err(_) => false,
        }
    }
}

fn is_pending(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
    )
}

fn authorized(bytes: &[u8], expected_host: &str, token: &str) -> bool {
    let Ok(raw) = std::str::from_utf8(bytes) else {
        return false;
    };
    let mut lines = raw.split("\r\n");
    if lines.next() != Some("GET /v1/live HTTP/1.1") {
        return false;
    }
    let mut seen_host = false;
    let mut seen_token = false;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            return false;
        };
        if name.is_empty()
            || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            || value.bytes().any(|b| b.is_ascii_control() && b != b'\t')
        {
            return false;
        }
        let value = value.trim_matches([' ', '\t']);
        if name.eq_ignore_ascii_case("host") {
            if seen_host || value != expected_host {
                return false;
            }
            seen_host = true;
        } else if name.eq_ignore_ascii_case("authorization") {
            if seen_token
                || !value
                    .strip_prefix("Bearer ")
                    .is_some_and(|actual| same_token(actual.as_bytes(), token.as_bytes()))
            {
                return false;
            }
            seen_token = true;
        } else if name.eq_ignore_ascii_case("origin")
            || name.eq_ignore_ascii_case("transfer-encoding")
            || name.eq_ignore_ascii_case("content-length")
        {
            return false;
        }
    }
    seen_host && seen_token
}

fn same_token(received: &[u8], expected: &[u8]) -> bool {
    received.len() == expected.len()
        && received
            .iter()
            .zip(expected)
            .fold(0, |difference, (a, b)| difference | (a ^ b))
            == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn address(credentials: &LiveCredentials) -> SocketAddr {
        let addr = credentials
            .url
            .strip_prefix("http://")
            .unwrap()
            .strip_suffix(PATH)
            .unwrap()
            .parse::<SocketAddr>()
            .unwrap();
        assert!(addr.ip().is_loopback());
        addr
    }

    fn open(credentials: &LiveCredentials, extra: &str) -> TcpStream {
        let addr = address(credentials);
        let mut socket = TcpStream::connect(addr).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        write!(
            socket,
            "GET {PATH} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {}\r\n{extra}\r\n",
            credentials.token
        )
        .unwrap();
        socket
    }

    fn through(socket: &mut TcpStream, suffix: &[u8]) -> String {
        let mut bytes = Vec::new();
        while !bytes.ends_with(suffix) {
            let mut byte = [0];
            socket.read_exact(&mut byte).unwrap();
            bytes.push(byte[0]);
            assert!(bytes.len() <= 2 * MAX_EVENT);
        }
        String::from_utf8(bytes).unwrap()
    }

    #[test]
    fn read_only_agent_sees_latest_and_new_samples_and_disconnects_on_stop() {
        let server = LiveServer::start().unwrap();
        let credentials = server.credentials();
        assert_eq!(credentials.token.len(), 64);
        server.publish(&json!({"latency_ms": 10}));
        server.publish(&json!({"latency_ms": 15}));
        let mut agent = open(&credentials, "");
        let headers = through(&mut agent, b": ready\n\n");
        assert!(headers.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(headers.contains("Content-Type: text/event-stream\r\n"));
        assert!(!headers.contains(&credentials.token));
        assert_eq!(
            through(&mut agent, b"\n\n"),
            "event: metrics\ndata: {\"latency_ms\":15}\n\n",
        );
        server.publish(&json!({"latency_ms": 42}));
        assert_eq!(
            through(&mut agent, b"\n\n"),
            "event: metrics\ndata: {\"latency_ms\":42}\n\n",
        );
        drop(server);
        assert_eq!(agent.read(&mut [0]).unwrap(), 0);
        assert!(TcpStream::connect(address(&credentials)).is_err());
        let next = LiveServer::start().unwrap();
        assert_ne!(next.credentials().token, credentials.token);
    }

    #[test]
    fn rejects_browser_origin_and_wrong_token() {
        let server = LiveServer::start().unwrap();
        let credentials = server.credentials();
        let mut wrong = credentials.clone();
        wrong.token = "0".repeat(64);
        let failure = through(&mut open(&wrong, ""), b"\r\n\r\n");
        assert!(failure.starts_with("HTTP/1.1 403"));
        let failure = through(
            &mut open(&credentials, "Origin: http://127.0.0.1\r\n"),
            b"\r\n\r\n",
        );
        assert!(failure.starts_with("HTTP/1.1 403"));
    }

    #[test]
    fn a_third_reader_receives_503_after_its_complete_request() {
        let server = LiveServer::start().unwrap();
        let credentials = server.credentials();
        let mut first = open(&credentials, "");
        let mut second = open(&credentials, "");
        through(&mut first, b": ready\n\n");
        through(&mut second, b": ready\n\n");
        let addr = address(&credentials);
        let mut third = TcpStream::connect(addr).unwrap();
        third.set_read_timeout(Some(TICK * 3)).unwrap();
        write!(third, "GET {PATH} HTTP/1.1\r\nHost: {addr}\r\n").unwrap();
        let error = third.read(&mut [0]).expect_err("request is not complete");
        assert!(matches!(
            error.kind(),
            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
        ));
        third
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        write!(third, "Authorization: Bearer {}\r\n\r\n", credentials.token).unwrap();
        let failure = through(&mut third, b"\r\n\r\n");
        assert!(failure.starts_with("HTTP/1.1 503"));
        assert_eq!(third.read(&mut [0]).unwrap(), 0);
    }

    #[test]
    fn incomplete_and_oversized_requests_cannot_keep_slots() {
        let server = LiveServer::start().unwrap();
        let credentials = server.credentials();
        let addr = address(&credentials);
        let mut stalled = TcpStream::connect(addr).unwrap();
        stalled
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        stalled.write_all(b"GET /v1/live HTTP/1.1\r\n").unwrap();
        let mut oversized = TcpStream::connect(addr).unwrap();
        oversized
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        oversized.write_all(&[b'X'; MAX_REQUEST]).unwrap();
        assert!(through(&mut oversized, b"\r\n\r\n").starts_with("HTTP/1.1 403"));
        assert!(through(&mut stalled, b"\r\n\r\n").starts_with("HTTP/1.1 403"));
        assert!(through(&mut open(&credentials, ""), b": ready\n\n").starts_with("HTTP/1.1 200"));
    }

    #[test]
    fn rejects_other_methods_paths_hosts_and_body_framing() {
        let host = "127.0.0.1:8123";
        let token = "diagnostic-fixture";
        let valid = format!("GET {PATH} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}");
        assert!(authorized(valid.as_bytes(), host, token));
        for bad in [
            valid.replacen("GET ", "POST ", 1),
            valid.replacen(PATH, "/report", 1),
            valid.replacen(PATH, &format!("{PATH}?token={token}"), 1),
            valid.replacen(host, "external.invalid:8123", 1),
            format!("{valid}\r\nHost: {host}"),
            format!("{valid}\r\nAuthorization: Bearer {token}"),
            format!("{valid}\r\nTransfer-Encoding: chunked"),
            format!("{valid}\r\nContent-Length: 0"),
            format!("{valid}\r\nOrigin: null"),
        ] {
            assert!(!authorized(bad.as_bytes(), host, token));
        }
        assert!(event_frame(&json!({ "discard": "Z".repeat(MAX_EVENT) })).is_none());
    }
}

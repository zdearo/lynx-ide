//! One authenticated event stream per registered SSH host. Reports are
//! acknowledged only after the orchestration layer has handled them.

use std::collections::{BTreeMap, HashMap};
use std::future::{Future, poll_fn};
use std::io;
use std::pin::pin;
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::task::Poll;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader};
use tokio::process::{ChildStdin, Command};
use tokio::sync::Notify;
use tokio::time::{sleep, timeout};

use super::legacy_ssh::RemoteCheckout;
use super::ssh;
use super::worker::Sequenced;

const CODE: &str = concat!(
    include_str!("worker.py"),
    "\n",
    include_str!("legacy_checkout.py"),
    "\n",
    include_str!("worker_stream.py"),
    "\nrun_worker_stream()\n",
);
// Startup source comes from the embedded files above, not the project. Only
// the fixed loader goes on the SSH command line (including on Windows).
const LOADER: &str = "import json,sys; code=json.loads(sys.stdin.buffer.readline(262145)); exec(compile(code,\"<lynx-worker-events>\",\"exec\"),{\"__name__\":\"lynx_worker_stream\"})";
const INBOUND_LIMIT: usize = 1024 * 1024;
const OUTBOUND_LIMIT: usize = 65536;
const HANDSHAKE: Duration = Duration::from_secs(12);
const WATCHDOG: Duration = Duration::from_secs(28);
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_RUNS: usize = 256;

type HostKey = (String, String);

#[derive(Default)]
pub(crate) struct WorkerStreams {
    hosts: Mutex<HashMap<HostKey, Arc<HostInbox>>>,
}

#[derive(Default)]
struct Routes {
    subscriptions: BTreeMap<String, Arc<Route>>,
    retired: bool,
}

#[derive(Default)]
struct HostInbox {
    routes: Mutex<Routes>,
    changed: Notify,
    #[cfg(test)]
    connections: std::sync::atomic::AtomicUsize,
}

struct Route {
    run: String,
    checkout: RemoteCheckout,
    state: Mutex<Cursor>,
    mailbox: mpsc::SyncSender<Update>,
}

#[derive(Default, Clone, Copy)]
struct Cursor {
    ack: u64,
    in_flight: bool,
    revision: u64,
}

pub(crate) enum Update {
    Batch(Delivery),
    Rejected,
}

pub(crate) struct Delivery {
    pub events: Vec<Sequenced>,
    pub latest_hook: Option<Value>,
    route: Arc<Route>,
    inbox: Arc<HostInbox>,
    end: u64,
}

impl Delivery {
    pub(crate) fn acknowledge(&self, id: u64) {
        let mut cursor = lock(&self.route.state);
        if id <= self.end && id <= i64::MAX as u64 {
            cursor.ack = cursor.ack.max(id);
        }
    }
}

impl Drop for Delivery {
    fn drop(&mut self) {
        let mut cursor = lock(&self.route.state);
        cursor.in_flight = false;
        cursor.revision = cursor.revision.wrapping_add(1);
        drop(cursor);
        self.inbox.changed.notify_one();
    }
}

pub(crate) struct Subscription {
    key: String,
    inbox: Arc<HostInbox>,
    mailbox: mpsc::Receiver<Update>,
}

impl Subscription {
    pub(crate) fn recv_timeout(
        &self,
        duration: Duration,
    ) -> Result<Update, mpsc::RecvTimeoutError> {
        self.mailbox.recv_timeout(duration)
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        lock(&self.inbox.routes).subscriptions.remove(&self.key);
        self.inbox.changed.notify_one();
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl WorkerStreams {
    pub(crate) fn subscribe(
        &self,
        host_id: &str,
        alias: &str,
        run: &str,
        checkout: RemoteCheckout,
    ) -> Result<Subscription, String> {
        let mut hosts = lock(&self.hosts);
        hosts.retain(|_, inbox| !lock(&inbox.routes).retired);
        let id = (host_id.to_owned(), alias.to_owned());
        let (mailbox, receiver) = mpsc::sync_channel(1);
        let key = uuid::Uuid::new_v4().simple().to_string();
        let route = Arc::new(Route {
            run: run.to_owned(),
            checkout,
            state: Mutex::default(),
            mailbox,
        });
        let existing = hosts.get(&id).cloned();
        let inbox = if let Some(existing) = existing {
            let mut routes = lock(&existing.routes);
            if routes.retired {
                None
            } else {
                if routes.subscriptions.len() >= MAX_RUNS
                    || routes
                        .subscriptions
                        .values()
                        .any(|existing| existing.run == run)
                {
                    return Err(
                        "Too many or duplicate SSH worker subscriptions on this host.".into(),
                    );
                }
                routes.subscriptions.insert(key.clone(), Arc::clone(&route));
                Some(Arc::clone(&existing))
            }
        } else {
            None
        };
        let inbox = inbox.unwrap_or_else(|| {
            let fresh = Arc::new(HostInbox::default());
            lock(&fresh.routes).subscriptions.insert(key.clone(), route);
            hosts.insert(id, Arc::clone(&fresh));
            tauri::async_runtime::spawn(host_loop(alias.to_owned(), Arc::clone(&fresh)));
            fresh
        });
        inbox.changed.notify_one();
        Ok(Subscription {
            key,
            inbox,
            mailbox: receiver,
        })
    }

    #[cfg(test)]
    pub(super) fn starts_for(&self, host_id: &str, alias: &str) -> usize {
        lock(&self.hosts)
            .get(&(host_id.to_owned(), alias.to_owned()))
            .map_or(0, |inbox| {
                inbox.connections.load(std::sync::atomic::Ordering::Relaxed)
            })
    }
}

async fn host_loop(alias: String, inbox: Arc<HostInbox>) {
    let mut backoff = Duration::from_millis(200);
    loop {
        {
            let mut routes = lock(&inbox.routes);
            if routes.subscriptions.is_empty() {
                routes.retired = true;
                break;
            }
        }
        let began = tokio::time::Instant::now();
        let _ = connect(&alias, &inbox).await;
        if lock(&inbox.routes).subscriptions.is_empty() {
            continue;
        }
        // Healthy streams that eventually disconnect should reconnect quickly.
        if began.elapsed() > Duration::from_secs(5) {
            backoff = Duration::from_millis(200);
        }
        sleep(backoff).await;
        backoff = (backoff * 2).min(Duration::from_secs(5));
    }
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum ClientFrame<'a> {
    Subscribe {
        key: &'a str,
        run: &'a str,
        checkout: &'a RemoteCheckout,
        ack: u64,
    },
    Advance {
        key: &'a str,
        ack: u64,
    },
    Unsubscribe {
        key: &'a str,
    },
}

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum ServerFrame {
    Ready {
        version: u16,
    },
    Heartbeat,
    Batch {
        key: String,
        events: Vec<Sequenced>,
        latest_hook: Option<Value>,
    },
    Rejected {
        key: String,
    },
}

async fn connect(alias: &str, inbox: &Arc<HostInbox>) -> io::Result<()> {
    let command = ssh::command(alias).map_err(io::Error::other)?;
    let mut child = Command::from(command)
        .args([
            "-T",
            "-o",
            "ClearAllForwardings=yes",
            "--",
            alias,
            &format!("exec python3 -I -u -c '{LOADER}'"),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    #[cfg(test)]
    inbox
        .connections
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut writer = child.stdin.take().expect("piped SSH stdin");
    let reader = child.stdout.take().expect("piped SSH stdout");
    let result = channel(&mut writer, reader, inbox).await;
    drop(writer);
    // Reap the previous client before reconnecting to this host.
    let _ = child.kill().await;
    result
}

async fn channel(
    writer: &mut ChildStdin,
    reader: impl AsyncRead + Unpin,
    inbox: &Arc<HostInbox>,
) -> io::Result<()> {
    let mut reader = FrameReader {
        input: BufReader::new(reader),
        line: Vec::new(),
    };
    write_line(writer, &CODE, 262144).await?;
    match timeout(HANDSHAKE, reader.next()).await {
        Ok(Ok(ServerFrame::Ready { version: 1 })) => {}
        _ => {
            return Err(io::Error::other(
                "Invalid SSH worker event stream handshake.",
            ));
        }
    }
    let mut sent = BTreeMap::new();
    let mut watchdog = tokio::time::Instant::now() + WATCHDOG;
    loop {
        if !sync_routes(writer, inbox, &mut sent).await? {
            return Ok(());
        }
        let frame = {
            let mut changed = pin!(inbox.changed.notified());
            let mut deadline = pin!(tokio::time::sleep_until(watchdog));
            let mut frame = pin!(reader.next());
            poll_fn(|cx| {
                if changed.as_mut().poll(cx).is_ready() {
                    return Poll::Ready(Ok(None));
                }
                if deadline.as_mut().poll(cx).is_ready() {
                    return Poll::Ready(Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "SSH worker stream stopped responding.",
                    )));
                }
                frame.as_mut().poll(cx).map(|result| result.map(Some))
            })
            .await?
        };
        let Some(frame) = frame else {
            continue;
        };
        watchdog = tokio::time::Instant::now() + WATCHDOG;
        match frame {
            ServerFrame::Heartbeat => {}
            ServerFrame::Ready { .. } => {
                return Err(io::Error::other("Unexpected SSH worker stream handshake."));
            }
            ServerFrame::Rejected { key } => {
                if let Some(route) = remove_route(inbox, &key) {
                    let _ = route.mailbox.try_send(Update::Rejected);
                }
            }
            ServerFrame::Batch {
                key,
                events,
                latest_hook,
            } => {
                // A frame already in flight at unsubscribe can be ignored.
                if sent.contains_key(&key) {
                    dispatch(inbox, &key, events, latest_hook)?;
                }
            }
        }
    }
}

fn remove_route(inbox: &HostInbox, key: &str) -> Option<Arc<Route>> {
    lock(&inbox.routes).subscriptions.remove(key)
}

async fn sync_routes(
    writer: &mut ChildStdin,
    inbox: &HostInbox,
    sent: &mut BTreeMap<String, u64>,
) -> io::Result<bool> {
    let routes = lock(&inbox.routes).subscriptions.clone();
    if routes.is_empty() {
        return Ok(false);
    }
    let gone: Vec<_> = sent
        .keys()
        .filter(|key| !routes.contains_key(*key))
        .cloned()
        .collect();
    for key in gone {
        write_line(
            writer,
            &ClientFrame::Unsubscribe { key: &key },
            OUTBOUND_LIMIT,
        )
        .await?;
        sent.remove(&key);
    }
    for (key, route) in routes {
        let cursor = *lock(&route.state);
        if cursor.in_flight {
            // If SSH disconnected during delivery, wait for its durable result
            // before issuing a replay subscription on the new connection.
            continue;
        }
        match sent.get(&key) {
            None => {
                write_line(
                    writer,
                    &ClientFrame::Subscribe {
                        key: &key,
                        run: &route.run,
                        checkout: &route.checkout,
                        ack: cursor.ack,
                    },
                    OUTBOUND_LIMIT,
                )
                .await?;
            }
            Some(revision) if *revision != cursor.revision => {
                write_line(
                    writer,
                    &ClientFrame::Advance {
                        key: &key,
                        ack: cursor.ack,
                    },
                    OUTBOUND_LIMIT,
                )
                .await?;
            }
            Some(_) => continue,
        }
        sent.insert(key, cursor.revision);
    }
    Ok(true)
}

fn dispatch(
    inbox: &Arc<HostInbox>,
    key: &str,
    events: Vec<Sequenced>,
    latest_hook: Option<Value>,
) -> io::Result<()> {
    let Some(route) = lock(&inbox.routes).subscriptions.get(key).cloned() else {
        return Ok(());
    };
    let mut cursor = lock(&route.state);
    let mut end = cursor.ack;
    if cursor.in_flight
        || events.len() > 32
        || (events.is_empty() && latest_hook.is_none())
        || events.iter().any(|event| {
            let invalid = event.id <= end || event.id > i64::MAX as u64;
            end = event.id;
            invalid
        })
    {
        return Err(io::Error::other(
            "Invalid SSH worker stream event sequence.",
        ));
    }
    cursor.in_flight = true;
    drop(cursor);
    let delivery = Delivery {
        events,
        latest_hook,
        route: Arc::clone(&route),
        inbox: Arc::clone(inbox),
        end,
    };
    match route.mailbox.try_send(Update::Batch(delivery)) {
        Ok(()) => Ok(()),
        Err(mpsc::TrySendError::Disconnected(_)) => {
            remove_route(inbox, key);
            Ok(())
        }
        Err(mpsc::TrySendError::Full(_)) => Err(io::Error::other(
            "SSH worker stream exceeded delivery capacity.",
        )),
    }
}

async fn write_line(
    writer: &mut ChildStdin,
    frame: &impl Serialize,
    limit: usize,
) -> io::Result<()> {
    let mut bytes = serde_json::to_vec(frame)?;
    if bytes.len() > limit {
        return Err(io::Error::other(
            "SSH worker stream exceeded control frame size.",
        ));
    }
    bytes.push(b'\n');
    timeout(WRITE_TIMEOUT, writer.write_all(&bytes))
        .await
        .map_err(|_| {
            io::Error::new(
                io::ErrorKind::TimedOut,
                "Could not write to SSH worker stream.",
            )
        })?
}

struct FrameReader<R> {
    input: BufReader<R>,
    line: Vec<u8>,
}

impl<R: AsyncRead + Unpin> FrameReader<R> {
    // Retains the partial line if a subscription update wins select!.
    async fn next(&mut self) -> io::Result<ServerFrame> {
        loop {
            let bytes = self.input.fill_buf().await?;
            if bytes.is_empty() {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "SSH worker stream closed.",
                ));
            }
            let end = bytes.iter().position(|byte| *byte == b'\n');
            let length = end.unwrap_or(bytes.len());
            if self.line.len() + length > INBOUND_LIMIT {
                return Err(io::Error::other(
                    "SSH worker stream exceeded event frame size.",
                ));
            }
            self.line.extend_from_slice(&bytes[..length]);
            self.input.consume(length + usize::from(end.is_some()));
            if end.is_some() {
                let result = serde_json::from_slice(&self.line).map_err(io::Error::other);
                self.line.clear();
                return result;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_survive_cancelled_reads_and_reject_overflow() {
        tauri::async_runtime::block_on(async {
            let (mut writer, reader) = tokio::io::duplex(8192);
            let mut reader = FrameReader {
                input: BufReader::new(reader),
                line: vec![],
            };
            writer.write_all(br#"{"type":"hear"#).await.unwrap();
            assert!(
                timeout(Duration::from_millis(10), reader.next())
                    .await
                    .is_err()
            );
            writer
                .write_all(b"tbeat\"}\n{\"type\":\"ready\",\"version\":1}\n")
                .await
                .unwrap();
            assert!(matches!(
                reader.next().await.unwrap(),
                ServerFrame::Heartbeat
            ));
            assert!(matches!(
                reader.next().await.unwrap(),
                ServerFrame::Ready { version: 1 }
            ));
            let oversized = tokio::spawn(async move {
                let _ = writer.write_all(&vec![b'a'; INBOUND_LIMIT + 1]).await;
            });
            assert!(
                reader
                    .next()
                    .await
                    .err()
                    .unwrap()
                    .to_string()
                    .contains("frame size")
            );
            oversized.abort();
        });
    }
}

//! Listener for hook reports and CLI tool calls. Each agent session gets its id, the hub's endpoint and a token
//! in its environment; the relay and the CLI post with them, and they reach that session's monitor. On Unix the
//! endpoint is a socket file in the app's home folder, the same after every restart.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;
#[cfg(windows)]
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use specta::Type;

use super::harness::{HarnessId, harness_named};
#[cfg(any(unix, test))]
use super::hub_address;
use super::hub_link::{Endpoint, Listener, Stream};

pub const HOOK_PATH: &str = "/agent-hook";
pub const TOOL_PATH: &str = "/agent-tool";
/// Asks whether a tool call may run. Only the gate hook of a bot's turn posts here.
pub const GATE_PATH: &str = "/agent-gate";
pub const TOKEN_HEADER: &str = "X-Lynx-Token";
pub const SESSION_ENV: &str = "LYNX_SESSION_ID";
pub const TOKEN_ENV: &str = "LYNX_HOOK_TOKEN";
/// The socket file the hub listens on: the same path after every restart of the app.
#[cfg(unix)]
pub const SOCKET_ENV: &str = "LYNX_HOOK_SOCKET";
#[cfg(windows)]
pub const PORT_ENV: &str = "LYNX_HOOK_PORT";
/// Where the app writes the hub's current port and token; see `hub_file`.
#[cfg(windows)]
pub const FILE_ENV: &str = "LYNX_HUB_FILE";

const IO_TIMEOUT: Duration = Duration::from_secs(2);
const STARTUP_TTL: Duration = Duration::from_secs(10 * 60);
const MAX_HEAD_BYTES: usize = 16 * 1024;
const MAX_BODY_BYTES: usize = 1024 * 1024;
/// Requests served at once; a tool call can hold one for many seconds.
const MAX_CONNECTIONS: usize = 64;

/// Runs the tools an agent calls through its MCP process. The hub only authenticates the call and
/// finds the session it came from; what the tool does is up to the handler.
pub trait ToolHandler: Send + Sync + 'static {
    /// Returns the MCP `tools/call` result. Blocks while the tool works.
    /// `agent` is the harness the CLI call was started for (`claude`, `codex`...), or empty.
    fn call(&self, session_id: &str, agent: &str, tool: &str, arguments: Value) -> Value;
}

/// The answer on a tool call before it runs. Only an explicit allow lets the call through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateVerdict {
    pub allow: bool,
    pub reason: String,
}

impl GateVerdict {
    pub fn allow(reason: &str) -> Self {
        Self {
            allow: true,
            reason: reason.to_owned(),
        }
    }

    pub fn deny(reason: &str) -> Self {
        Self {
            allow: false,
            reason: reason.to_owned(),
        }
    }
}

/// Decides whether a session's tool call may run. The hub has already checked the token and that the
/// session is open; the handler checks the rest, and an error in it must come back as a deny.
pub trait GateHandler: Send + Sync + 'static {
    fn decide(&self, session_id: &str, payload: &Value) -> GateVerdict;
}

/// Clones share one listener, so every session in the app reports through the same endpoint.
#[derive(Clone)]
pub struct HookHub {
    endpoint: Option<Endpoint>,
    /// Why the listener did not start, for the person to see once.
    listen_error: Option<String>,
    routes: Arc<Routes>,
}

/// Whether the hub listens, and the reason when it does not.
#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HubStatus {
    pub listening: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HookReport {
    pub harness: HarnessId,
    pub payload: Value,
}

pub type HookSink = Arc<dyn Fn(HookReport) -> bool + Send + Sync>;

struct Routes {
    token: String,
    sessions: Mutex<HashMap<String, HookSink>>,
    /// Short-lived, one reply per launched terminal, not part of the persisted transcript or PTY.
    startup: Mutex<HashMap<String, (Instant, HarnessId, String)>>,
    tools: Mutex<Option<Arc<dyn ToolHandler>>>,
    gate: Mutex<Option<Arc<dyn GateHandler>>>,
    /// Browser tool calls running per session, so a session in the middle of one is not frozen.
    tools_running: Mutex<HashMap<String, u32>>,
    /// Windows only: set once the address is published, so sessions can be told where to read it.
    #[cfg(windows)]
    address_file: Mutex<Option<PathBuf>>,
}

/// An answer to a request: the status line, and a JSON body when there is one.
struct Reply {
    status: &'static str,
    body: Option<String>,
}

impl Reply {
    fn status(status: &'static str) -> Self {
        Self { status, body: None }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ToolCall {
    session_id: String,
    #[serde(default)]
    agent: Option<String>,
    tool: String,
    #[serde(default)]
    arguments: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Envelope {
    session_id: String,
    harness: String,
    payload: Value,
}

impl HookHub {
    /// Opens the hub's listener for the app's `home` folder. If that fails, hooks are off and status
    /// comes from the terminal alone.
    pub fn start(home: &Path) -> Self {
        #[cfg(unix)]
        let token = hub_address::token_for(home);
        #[cfg(windows)]
        let token = uuid::Uuid::new_v4().to_string();
        let routes = Arc::new(Routes {
            token,
            sessions: Mutex::new(HashMap::new()),
            startup: Mutex::new(HashMap::new()),
            tools: Mutex::new(None),
            gate: Mutex::new(None),
            tools_running: Mutex::new(HashMap::new()),
            #[cfg(windows)]
            address_file: Mutex::new(None),
        });
        let opened = Listener::open(home).and_then(|(listener, endpoint)| {
            let served = Arc::clone(&routes);
            std::thread::Builder::new()
                .name("agent-hook-listener".to_owned())
                .spawn(move || accept_loop(&listener, &served))
                .map(|_| endpoint)
        });
        let (endpoint, listen_error) = match opened {
            Ok(endpoint) => (Some(endpoint), None),
            Err(error) => {
                log::error!("the hub could not listen, so hooks and CLI tools are off: {error}");
                (None, Some(error.to_string()))
            }
        };
        Self {
            endpoint,
            listen_error,
            routes,
        }
    }

    pub fn status(&self) -> HubStatus {
        HubStatus {
            listening: self.endpoint.is_some(),
            reason: self.listen_error.clone(),
        }
    }

    pub fn disabled() -> Self {
        Self {
            endpoint: None,
            listen_error: None,
            routes: Arc::new(Routes {
                token: String::new(),
                sessions: Mutex::new(HashMap::new()),
                startup: Mutex::new(HashMap::new()),
                tools: Mutex::new(None),
                gate: Mutex::new(None),
                tools_running: Mutex::new(HashMap::new()),
                #[cfg(windows)]
                address_file: Mutex::new(None),
            }),
        }
    }

    /// Whether a browser tool is running for the session right now.
    pub fn tool_running(&self, session_id: &str) -> bool {
        self.routes
            .tools_running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains_key(session_id)
    }

    /// The variables a session's shell gets. Empty when the listener is off.
    pub fn session_env(&self, session_id: &str) -> Vec<(String, String)> {
        let Some(endpoint) = &self.endpoint else {
            return Vec::new();
        };
        let mut env = vec![
            (SESSION_ENV.to_owned(), session_id.to_owned()),
            (TOKEN_ENV.to_owned(), self.routes.token.clone()),
        ];
        match endpoint {
            #[cfg(unix)]
            Endpoint::Socket(path) => {
                env.push((SOCKET_ENV.to_owned(), path.to_string_lossy().into_owned()));
            }
            #[cfg(windows)]
            Endpoint::Port(port) => {
                env.push((PORT_ENV.to_owned(), port.to_string()));
                // Always set, even empty: a hub file inherited from another app's session would otherwise be read
                // first, and this session would talk to that hub instead of the one that registered it.
                let file = self
                    .routes
                    .address_file
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .as_ref()
                    .map(|file| file.to_string_lossy().into_owned())
                    .unwrap_or_default();
                env.push((FILE_ENV.to_owned(), file));
            }
        }
        env
    }

    /// Windows only: writes the hub's port and token to `file` and tells later sessions where it is.
    /// Without it, an agent that outlives this run keeps a port nobody listens on. A failure leaves
    /// sessions on their variables, which work for as long as this run does.
    #[cfg(windows)]
    pub fn publish_address(&self, file: &Path) -> std::io::Result<()> {
        let Some(Endpoint::Port(port)) = &self.endpoint else {
            return Ok(());
        };
        super::hub_file::publish(file, *port, &self.routes.token)?;
        *self
            .routes
            .address_file
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(file.to_path_buf());
        Ok(())
    }

    /// Sets who answers an agent's tool calls. Until then they get "service unavailable".
    pub fn set_tool_handler(&self, handler: Arc<dyn ToolHandler>) {
        *self
            .routes
            .tools
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(handler);
    }

    /// An in-process caller already owns the live session, so no socket token is involved.
    pub fn call_registered_tool(
        &self,
        session: &str,
        tool: &str,
        arguments: Value,
    ) -> Result<Value, &'static str> {
        call_registered_tool(&self.routes, session, "", tool, arguments)
    }

    /// Sets who decides the gated tool calls. Until then every gate request is refused.
    pub fn set_gate_handler(&self, handler: Arc<dyn GateHandler>) {
        *self
            .routes
            .gate
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(handler);
    }

    pub fn register_sink(&self, session_id: &str, sink: HookSink) {
        self.sessions().insert(session_id.to_owned(), sink);
    }

    #[cfg(test)]
    pub fn register(&self, session_id: &str, input: std::sync::mpsc::Sender<HookReport>) {
        self.register_sink(
            session_id,
            Arc::new(move |report| input.send(report).is_ok()),
        );
    }

    pub fn deliver_hook(&self, session_id: &str, report: HookReport) -> bool {
        deliver_hook(&self.routes, session_id, report)
    }

    pub fn prepare_startup(&self, session: &str, harness: HarnessId, context: String) {
        let mut pending = self
            .routes
            .startup
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        pending.retain(|_, (at, _, _)| at.elapsed() < STARTUP_TTL);
        // A live daemon or SSH server should not hold unbounded launch context.
        if pending.len() < 256 {
            pending.insert(session.to_owned(), (Instant::now(), harness, context));
        }
    }

    pub fn cancel_startup(&self, session: &str) {
        self.routes
            .startup
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(session);
    }

    pub fn unregister(&self, session_id: &str) {
        self.sessions().remove(session_id);
        self.cancel_startup(session_id);
    }

    fn sessions(&self) -> std::sync::MutexGuard<'_, HashMap<String, HookSink>> {
        self.routes
            .sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

fn accept_loop(listener: &Listener, routes: &Arc<Routes>) {
    let open = Arc::new(AtomicUsize::new(0));
    loop {
        let Ok(stream) = listener.accept() else {
            continue;
        };
        if open.fetch_add(1, Ordering::AcqRel) >= MAX_CONNECTIONS {
            open.fetch_sub(1, Ordering::AcqRel);
            continue;
        }
        let routes = Arc::clone(routes);
        let slot = Arc::clone(&open);
        // A thread per request keeps one slow client from holding up the others.
        let spawned = std::thread::Builder::new()
            .name("agent-hook-request".to_owned())
            .spawn(move || {
                handle(stream, &routes);
                slot.fetch_sub(1, Ordering::AcqRel);
            });
        if spawned.is_err() {
            open.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

fn handle(mut stream: Stream, routes: &Routes) {
    stream.set_read_timeout(IO_TIMEOUT);
    stream.set_write_timeout(IO_TIMEOUT);
    let reply = match read_request(&mut stream) {
        Some(request) => route(&request, routes),
        None => Reply::status("400 Bad Request"),
    };
    let body = reply.body.unwrap_or_default();
    let response = format!(
        "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        reply.status,
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
}

struct Request {
    method: String,
    path: String,
    token: Option<String>,
    body: Vec<u8>,
}

fn read_request(stream: &mut Stream) -> Option<Request> {
    let mut buffer = Vec::new();
    let head_end = loop {
        if let Some(end) = find(&buffer, b"\r\n\r\n") {
            break end + 4;
        }
        if buffer.len() > MAX_HEAD_BYTES {
            return None;
        }
        read_more(stream, &mut buffer)?;
    };

    let head = std::str::from_utf8(&buffer[..head_end]).ok()?;
    let mut lines = head.split("\r\n");
    let mut parts = lines.next()?.split_whitespace();
    let method = parts.next()?.to_owned();
    let path = parts.next()?.to_owned();

    let mut length = 0;
    let mut token = None;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match name.trim().to_ascii_lowercase().as_str() {
            "content-length" => length = value.parse::<usize>().ok()?,
            "x-lynx-token" => token = Some(value.to_owned()),
            _ => {}
        }
    }
    if length > MAX_BODY_BYTES {
        return None;
    }
    while buffer.len() < head_end + length {
        read_more(stream, &mut buffer)?;
    }
    let body = buffer[head_end..head_end + length].to_vec();
    Some(Request {
        method,
        path,
        token,
        body,
    })
}

fn read_more(stream: &mut Stream, buffer: &mut Vec<u8>) -> Option<()> {
    let mut chunk = [0u8; 4096];
    let read = stream.read(&mut chunk).ok()?;
    if read == 0 {
        return None;
    }
    buffer.extend_from_slice(&chunk[..read]);
    Some(())
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn route(request: &Request, routes: &Routes) -> Reply {
    let known_path = [HOOK_PATH, TOOL_PATH, GATE_PATH].contains(&request.path.as_str());
    if request.method != "POST" || !known_path {
        return Reply::status("404 Not Found");
    }
    if !token_matches(request.token.as_deref(), &routes.token) {
        return Reply::status("401 Unauthorized");
    }
    if request.path == TOOL_PATH {
        return route_tool(&request.body, routes);
    }
    if request.path == GATE_PATH {
        return route_gate(&request.body, routes);
    }
    route_hook(&request.body, routes)
}

/// A gate request from a tool hook of a session. Only a Claude session that is open gets a verdict;
/// anything else, or no handler, is refused, and the relay then denies the call.
fn route_gate(body: &[u8], routes: &Routes) -> Reply {
    let Ok(envelope) = serde_json::from_slice::<Envelope>(body) else {
        return Reply::status("400 Bad Request");
    };
    if harness_named(&envelope.harness) != Some(HarnessId::Claude) {
        return Reply::status("400 Bad Request");
    }
    let known = routes
        .sessions
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .contains_key(&envelope.session_id);
    if !known {
        return Reply::status("404 Not Found");
    }
    let handler = routes
        .gate
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let Some(handler) = handler else {
        return Reply::status("503 Service Unavailable");
    };
    let verdict = handler.decide(&envelope.session_id, &envelope.payload);
    Reply {
        status: "200 OK",
        body: Some(
            serde_json::json!({ "allow": verdict.allow, "reason": verdict.reason }).to_string(),
        ),
    }
}

/// Compares without stopping at the first differing byte, so timing does not leak the token.
fn token_matches(given: Option<&str>, expected: &str) -> bool {
    let Some(given) = given else {
        return false;
    };
    let (given, expected) = (given.as_bytes(), expected.as_bytes());
    let mut diff = given.len() ^ expected.len();
    for (index, byte) in expected.iter().enumerate() {
        diff |= usize::from(byte ^ given.get(index).copied().unwrap_or(0));
    }
    diff == 0
}

fn route_hook(body: &[u8], routes: &Routes) -> Reply {
    let Ok(envelope) = serde_json::from_slice::<Envelope>(body) else {
        return Reply::status("400 Bad Request");
    };
    let Some(harness) = harness_named(&envelope.harness) else {
        return Reply::status("400 Bad Request");
    };
    let context = take_startup(routes, &envelope, harness);
    let report = HookReport {
        harness,
        payload: envelope.payload,
    };
    let delivered = deliver_hook(routes, &envelope.session_id, report);
    if let Some(context) = context {
        Reply {
            status: "200 OK",
            // Only the hook-specific response is emitted to the provider.
            body: Some(
                serde_json::json!({
                    "delivered": delivered,
                    "hookSpecificOutput": {
                        "hookEventName": "SessionStart",
                        "additionalContext": context,
                    },
                })
                .to_string(),
            ),
        }
    } else {
        Reply::status(if delivered {
            "204 No Content"
        } else {
            "404 Not Found"
        })
    }
}

fn take_startup(routes: &Routes, envelope: &Envelope, harness: HarnessId) -> Option<String> {
    if envelope.payload.get("hook_event_name")?.as_str()? != "SessionStart"
        || envelope.payload.get("source")?.as_str()? != "startup"
    {
        return None;
    }
    let mut pending = routes
        .startup
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    pending.retain(|_, (at, _, _)| at.elapsed() < STARTUP_TTL);
    if pending.get(&envelope.session_id)?.1 != harness {
        return None;
    }
    pending
        .remove(&envelope.session_id)
        .map(|(_, _, context)| context)
}

fn deliver_hook(routes: &Routes, session: &str, report: HookReport) -> bool {
    let sink = routes
        .sessions
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(session)
        .cloned();
    sink.is_some_and(|sink| sink(report))
}

/// A tool call from a session's MCP process. Only a session that is open in Lynx may call.
/// Adds or removes one running tool call for the session; a count, since calls can overlap.
fn count_tool(routes: &Routes, session_id: &str, change: i32) {
    let mut running = routes
        .tools_running
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let count = running.entry(session_id.to_owned()).or_insert(0);
    *count = count.saturating_add_signed(change);
    if *count == 0 {
        running.remove(session_id);
    }
}

struct ToolRun<'a> {
    routes: &'a Routes,
    session_id: &'a str,
}

impl<'a> ToolRun<'a> {
    fn start(routes: &'a Routes, session_id: &'a str) -> Self {
        count_tool(routes, session_id, 1);
        Self { routes, session_id }
    }
}

impl Drop for ToolRun<'_> {
    fn drop(&mut self) {
        count_tool(self.routes, self.session_id, -1);
    }
}

fn route_tool(body: &[u8], routes: &Routes) -> Reply {
    let Ok(call) = serde_json::from_slice::<ToolCall>(body) else {
        return Reply::status("400 Bad Request");
    };
    match call_registered_tool(
        routes,
        &call.session_id,
        call.agent.as_deref().unwrap_or_default(),
        &call.tool,
        call.arguments,
    ) {
        Ok(result) => Reply {
            status: "200 OK",
            body: Some(result.to_string()),
        },
        Err(status) => Reply::status(status),
    }
}

fn call_registered_tool(
    routes: &Routes,
    session: &str,
    agent: &str,
    tool: &str,
    arguments: Value,
) -> Result<Value, &'static str> {
    let known = routes
        .sessions
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .contains_key(session);
    if !known {
        return Err("404 Not Found");
    }
    let handler = routes
        .tools
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let Some(handler) = handler else {
        return Err("503 Service Unavailable");
    };
    // The lock is released: a tool can take many seconds, and other sessions keep reporting.
    // Dropped even if the tool panics, so the session is never left marked busy.
    let _running = ToolRun::start(routes, session);
    Ok(handler.call(session, agent, tool, arguments))
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;
    use crate::agents::harness::HarnessId;

    /// A hub in a folder that lives as long as the returned guard: the socket file goes with it.
    fn hub_in_temp() -> (tempfile::TempDir, HookHub) {
        let home = tempfile::tempdir().expect("temp dir");
        let hub = HookHub::start(home.path());
        (home, hub)
    }

    /// The address a session was given, read the way a relay reads it.
    fn address_of(hub: &HookHub, session: &str) -> hub_address::HubAddress {
        hub_address::address_in(&hub.session_env(session))
    }

    /// Sends raw HTTP to the hub with `token` and returns the status line and the body it answered.
    fn exchange(
        address: &hub_address::HubAddress,
        token: &str,
        path: &str,
        body: &str,
    ) -> (String, String) {
        let mut stream =
            Stream::connect(&address.endpoint, Duration::from_secs(2)).expect("connect");
        let request = format!(
            "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n{TOKEN_HEADER}: {token}\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(request.as_bytes()).expect("write");
        let mut answer = String::new();
        stream.read_to_string(&mut answer).expect("read");
        let (head, body) = answer.split_once("\r\n\r\n").unwrap_or((&answer, ""));
        (
            head.lines().next().unwrap_or_default().to_owned(),
            body.to_owned(),
        )
    }

    fn env_value(env: &[(String, String)], key: &str) -> String {
        env.iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.clone())
            .expect("variable is set")
    }

    // Windows listens on a port, which has no path length to run into.
    #[cfg(unix)]
    #[test]
    fn a_data_folder_too_long_for_the_socket_leaves_the_hub_off_and_says_why() {
        let home = tempfile::tempdir().expect("temp dir");
        let long = home.path().join("x".repeat(120));

        let hub = HookHub::start(&long);

        let status = hub.status();
        assert!(!status.listening);
        assert!(
            status
                .reason
                .is_some_and(|reason| reason.contains("longer than the system allows"))
        );
        assert!(hub.session_env("s1").is_empty());
    }

    #[test]
    fn a_report_with_the_token_reaches_its_session() {
        let (_home, hub) = hub_in_temp();
        let (input, inbox) = mpsc::channel();
        hub.register("s1", input);
        let address = address_of(&hub, "s1");

        let (status, _) = exchange(
            &address,
            &address.token,
            HOOK_PATH,
            r#"{"sessionId":"s1","harness":"claude","payload":{"hook_event_name":"Stop"}}"#,
        );

        assert_eq!(status, "HTTP/1.1 204 No Content");
        match inbox.recv_timeout(Duration::from_secs(2)) {
            Ok(HookReport { harness, payload }) => {
                assert_eq!(harness, HarnessId::Claude);
                assert_eq!(payload["hook_event_name"], "Stop");
            }
            _ => panic!("the report did not reach the session"),
        }
    }

    #[test]
    fn a_wrong_token_is_refused_and_nothing_is_delivered() {
        let (_home, hub) = hub_in_temp();
        let (input, inbox) = mpsc::channel();
        hub.register("s1", input);
        let address = address_of(&hub, "s1");

        let (status, _) = exchange(
            &address,
            "not-the-token",
            HOOK_PATH,
            r#"{"sessionId":"s1","harness":"claude","payload":{}}"#,
        );

        assert_eq!(status, "HTTP/1.1 401 Unauthorized");
        assert!(inbox.recv_timeout(Duration::from_millis(100)).is_err());
    }

    #[test]
    fn a_report_for_an_unknown_session_is_not_found() {
        let (_home, hub) = hub_in_temp();
        let address = address_of(&hub, "nobody");

        let (status, _) = exchange(
            &address,
            &address.token,
            HOOK_PATH,
            r#"{"sessionId":"nobody","harness":"claude","payload":{}}"#,
        );

        assert_eq!(status, "HTTP/1.1 404 Not Found");
    }

    #[test]
    fn a_session_that_is_unregistered_stops_receiving_reports() {
        let (_home, hub) = hub_in_temp();
        let (input, _inbox) = mpsc::channel();
        hub.register("s1", input);
        hub.unregister("s1");
        let address = address_of(&hub, "s1");

        let (status, _) = exchange(
            &address,
            &address.token,
            HOOK_PATH,
            r#"{"sessionId":"s1","harness":"claude","payload":{}}"#,
        );

        assert_eq!(status, "HTTP/1.1 404 Not Found");
    }

    #[test]
    fn a_report_from_an_unknown_harness_is_refused() {
        let (_home, hub) = hub_in_temp();
        let (input, inbox) = mpsc::channel();
        hub.register("s1", input);
        let address = address_of(&hub, "s1");

        let (status, _) = exchange(
            &address,
            &address.token,
            HOOK_PATH,
            r#"{"sessionId":"s1","harness":"mystery","payload":{}}"#,
        );

        assert_eq!(status, "HTTP/1.1 400 Bad Request");
        assert!(inbox.recv_timeout(Duration::from_millis(100)).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_session_is_told_the_fixed_socket_and_the_token() {
        let (home, hub) = hub_in_temp();

        let env = hub.session_env("s1");

        let names: Vec<&str> = env.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, [SESSION_ENV, TOKEN_ENV, SOCKET_ENV]);
        assert_eq!(
            env_value(&env, SOCKET_ENV),
            home.path()
                .join(crate::agents::hub_link::SOCKET_FILE)
                .to_string_lossy()
                .into_owned()
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_published_address_matches_the_hub_and_sessions_are_told_where_it_is() {
        let (home, hub) = hub_in_temp();
        assert_eq!(
            env_value(&hub.session_env("s1"), FILE_ENV),
            "",
            "nothing is published, and an empty file name stops an inherited one being read"
        );
        let file = home.path().join("hub.json");

        hub.publish_address(&file).expect("publish");

        let env = hub.session_env("s1");
        let address = super::super::hub_file::read(&file).expect("address");
        let Endpoint::Port(port) = address.endpoint;
        assert_eq!(env_value(&env, FILE_ENV), file.to_string_lossy());
        assert_eq!(env_value(&env, PORT_ENV), port.to_string());
        assert_eq!(env_value(&env, TOKEN_ENV), address.token);
    }

    #[cfg(windows)]
    #[test]
    fn a_disabled_hub_publishes_nothing() {
        let dir = tempfile::tempdir().expect("temp dir");
        let file = dir.path().join("hub.json");

        HookHub::disabled().publish_address(&file).expect("publish");

        assert!(!file.exists());
    }

    #[test]
    fn a_disabled_hub_gives_sessions_no_hook_variables() {
        assert!(HookHub::disabled().session_env("s1").is_empty());
    }

    struct Echo;

    impl ToolHandler for Echo {
        fn call(&self, session_id: &str, agent: &str, tool: &str, arguments: Value) -> Value {
            serde_json::json!({ "session": session_id, "agent": agent, "tool": tool, "arguments": arguments })
        }
    }

    /// Posts to the tool path and returns the status line and the body.
    fn post_tool(address: &hub_address::HubAddress, token: &str, body: &str) -> (String, String) {
        exchange(address, token, TOOL_PATH, body)
    }

    fn hub_with_session(handler: bool) -> (tempfile::TempDir, HookHub, hub_address::HubAddress) {
        let (home, hub) = hub_in_temp();
        let (input, _inbox) = mpsc::channel();
        hub.register("s1", input);
        if handler {
            hub.set_tool_handler(Arc::new(Echo));
        }
        let address = address_of(&hub, "s1");
        (home, hub, address)
    }

    #[test]
    fn a_tool_call_from_a_known_session_reaches_the_handler_and_gets_its_answer() {
        let (_home, _hub, address) = hub_with_session(true);

        let (status, body) = post_tool(
            &address,
            &address.token,
            r#"{"sessionId":"s1","agent":"claude","tool":"browser_click","arguments":{"ref":"e1"}}"#,
        );

        assert_eq!(status, "HTTP/1.1 200 OK");
        let answer: Value = serde_json::from_str(&body).expect("json body");
        assert_eq!(answer["session"], "s1");
        assert_eq!(answer["agent"], "claude");
        assert_eq!(answer["tool"], "browser_click");
        assert_eq!(answer["arguments"]["ref"], "e1");
    }

    #[test]
    fn a_tool_call_needs_the_token_and_a_session_that_is_open() {
        let (_home, _hub, address) = hub_with_session(true);

        let (wrong, _) = post_tool(&address, "nope", r#"{"sessionId":"s1","tool":"t"}"#);
        let (stranger, _) = post_tool(
            &address,
            &address.token,
            r#"{"sessionId":"other","tool":"t"}"#,
        );
        let (malformed, _) = post_tool(&address, &address.token, "not json");

        assert_eq!(wrong, "HTTP/1.1 401 Unauthorized");
        assert_eq!(stranger, "HTTP/1.1 404 Not Found");
        assert_eq!(malformed, "HTTP/1.1 400 Bad Request");
    }

    #[test]
    fn a_tool_call_before_a_handler_is_set_is_unavailable() {
        let (_home, _hub, address) = hub_with_session(false);

        let (status, _) = post_tool(&address, &address.token, r#"{"sessionId":"s1","tool":"t"}"#);

        assert_eq!(status, "HTTP/1.1 503 Service Unavailable");
    }
}

#[cfg(test)]
mod gate_tests {
    use std::sync::Mutex as StdMutex;
    use std::sync::mpsc;

    use super::*;
    use crate::agents::hub_address::{HubAddress, address_in};

    /// Records each call it is asked about, and answers with the verdict it was given.
    struct Recording {
        seen: StdMutex<Vec<(String, String)>>,
        verdict: GateVerdict,
    }

    impl GateHandler for Recording {
        fn decide(&self, session_id: &str, payload: &Value) -> GateVerdict {
            let tool = payload["tool_name"].as_str().unwrap_or_default().to_owned();
            self.seen
                .lock()
                .expect("the record is not poisoned")
                .push((session_id.to_owned(), tool));
            self.verdict.clone()
        }
    }

    fn recording(allow: bool) -> Arc<Recording> {
        Arc::new(Recording {
            seen: StdMutex::new(Vec::new()),
            verdict: if allow {
                GateVerdict::allow("read-only")
            } else {
                GateVerdict::deny("needs approval")
            },
        })
    }

    /// A hub in a folder that lives as long as the returned guard, with its bot session's address.
    fn hub_with(handler: Option<Arc<dyn GateHandler>>) -> (tempfile::TempDir, HookHub, HubAddress) {
        let home = tempfile::tempdir().expect("temp dir");
        let hub = HookHub::start(home.path());
        let (input, _inbox) = mpsc::channel();
        hub.register("bot:ada:t1", input);
        if let Some(handler) = handler {
            hub.set_gate_handler(handler);
        }
        let address = address_in(&hub.session_env("bot:ada:t1"));
        (home, hub, address)
    }

    /// Posts to the gate path and returns the status line and the body.
    fn post_gate(address: &HubAddress, token: &str, body: &str) -> (String, String) {
        let mut stream =
            Stream::connect(&address.endpoint, Duration::from_secs(2)).expect("connect");
        let request = format!(
            "POST {GATE_PATH} HTTP/1.1\r\nHost: 127.0.0.1\r\n{TOKEN_HEADER}: {token}\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(request.as_bytes()).expect("write");
        let mut answer = String::new();
        stream.read_to_string(&mut answer).expect("read");
        let (head, body) = answer.split_once("\r\n\r\n").unwrap_or((&answer, ""));
        (
            head.lines().next().unwrap_or_default().to_owned(),
            body.to_owned(),
        )
    }

    #[test]
    fn a_gate_request_from_an_open_session_gets_the_handlers_verdict() {
        let handler = recording(false);
        let (_home, _hub, address) = hub_with(Some(handler.clone()));

        let (status, body) = post_gate(
            &address,
            &address.token,
            r#"{"sessionId":"bot:ada:t1","harness":"claude","payload":{"tool_name":"mcp__crm__send_email"}}"#,
        );

        assert_eq!(status, "HTTP/1.1 200 OK");
        let verdict: Value = serde_json::from_str(&body).expect("json body");
        assert_eq!(verdict["allow"], false);
        assert_eq!(verdict["reason"], "needs approval");
        assert_eq!(
            handler.seen.lock().expect("the record").as_slice(),
            [("bot:ada:t1".to_owned(), "mcp__crm__send_email".to_owned())]
        );
    }

    #[test]
    fn a_gate_request_needs_the_token_and_a_session_that_is_open() {
        let (_home, _hub, address) = hub_with(Some(recording(true)));

        let (wrong, _) = post_gate(
            &address,
            "nope",
            r#"{"sessionId":"bot:ada:t1","harness":"claude","payload":{}}"#,
        );
        let (stranger, _) = post_gate(
            &address,
            &address.token,
            r#"{"sessionId":"bot:ada:other","harness":"claude","payload":{}}"#,
        );

        assert_eq!(wrong, "HTTP/1.1 401 Unauthorized");
        assert_eq!(stranger, "HTTP/1.1 404 Not Found");
    }

    #[test]
    fn a_gate_request_without_a_handler_or_from_another_harness_is_refused() {
        let (_unset_home, _unset_hub, unset_address) = hub_with(None);
        let (unset, _) = post_gate(
            &unset_address,
            &unset_address.token,
            r#"{"sessionId":"bot:ada:t1","harness":"claude","payload":{}}"#,
        );
        let (_home, _hub, address) = hub_with(Some(recording(true)));
        let (codex, _) = post_gate(
            &address,
            &address.token,
            r#"{"sessionId":"bot:ada:t1","harness":"codex","payload":{}}"#,
        );
        let (malformed, _) = post_gate(&address, &address.token, "not json");

        assert_eq!(unset, "HTTP/1.1 503 Service Unavailable");
        assert_eq!(codex, "HTTP/1.1 400 Bad Request");
        assert_eq!(malformed, "HTTP/1.1 400 Bad Request");
    }
}

#[cfg(test)]
mod tool_count_tests {
    use super::*;

    /// A session counts as busy while any of its tool calls runs, however they overlap.
    #[test]
    fn a_tool_that_panics_does_not_leave_the_session_busy() {
        let home = tempfile::tempdir().expect("temp dir");
        let hub = HookHub::start(home.path());
        let routes = Arc::clone(&hub.routes);
        let result = std::thread::spawn(move || {
            let _running = ToolRun::start(&routes, "s1");
            panic!("tool failed");
        })
        .join();
        assert!(result.is_err());
        assert!(!hub.tool_running("s1"));
    }

    #[test]
    fn only_the_exact_token_matches() {
        assert!(token_matches(Some("abc"), "abc"));
        assert!(!token_matches(Some("abd"), "abc"));
        assert!(!token_matches(Some("ab"), "abc"));
        assert!(!token_matches(Some("abcd"), "abc"));
        assert!(!token_matches(None, "abc"));
    }

    #[test]
    fn connections_past_the_limit_are_dropped_and_slots_come_back() {
        let home = tempfile::tempdir().expect("temp dir");
        let hub = HookHub::start(home.path());
        let endpoint = hub_address::address_in(&hub.session_env("s1")).endpoint;
        // Silent clients hold their slots until the read timeout.
        let held: Vec<_> = (0..MAX_CONNECTIONS)
            .map(|_| Stream::connect(&endpoint, Duration::from_secs(1)).expect("connect"))
            .collect();
        std::thread::sleep(Duration::from_millis(200));
        let mut extra = Stream::connect(&endpoint, Duration::from_secs(1)).expect("connect");
        extra.set_read_timeout(Duration::from_secs(1));
        let mut answer = String::new();
        // Closed without a reply.
        assert!(matches!(extra.read_to_string(&mut answer), Ok(0)));
        drop(held);
    }

    #[test]
    fn a_session_is_busy_until_its_last_tool_call_ends() {
        let home = tempfile::tempdir().expect("temp dir");
        let hub = HookHub::start(home.path());
        assert!(!hub.tool_running("s1"));

        count_tool(&hub.routes, "s1", 1);
        count_tool(&hub.routes, "s1", 1);
        count_tool(&hub.routes, "s1", -1);
        assert!(hub.tool_running("s1"));

        count_tool(&hub.routes, "s1", -1);
        assert!(!hub.tool_running("s1"));
        assert!(!hub.tool_running("other"));
    }
}

#[cfg(test)]
mod startup_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn native_startup_answer_is_one_shot_and_bound_to_the_harness_and_terminal() {
        let hub = HookHub::disabled();
        hub.prepare_startup("a", HarnessId::Claude, "facts A".to_owned());
        hub.prepare_startup("b", HarnessId::Claude, "facts B".to_owned());
        let post = |session, harness, source, token: &str| {
            route(
                &Request {
                    method: "POST".to_owned(),
                    path: HOOK_PATH.to_owned(),
                    token: Some(token.to_owned()),
                    body: serde_json::to_vec(&json!({
                        "sessionId": session,
                        "harness": harness,
                        "payload": { "hook_event_name": "SessionStart", "source": source },
                    }))
                    .unwrap(),
                },
                &hub.routes,
            )
        };
        let token = &hub.routes.token;
        assert_eq!(post("a", "claude", "resume", token).status, "404 Not Found");
        assert_eq!(post("a", "codex", "startup", token).status, "404 Not Found");
        assert_eq!(
            post("a", "claude", "startup", "wrong").status,
            "401 Unauthorized"
        );
        for (session, facts) in [("a", "facts A"), ("b", "facts B")] {
            let reply = post(session, "claude", "startup", token);
            assert_eq!(reply.status, "200 OK");
            let answer: Value = serde_json::from_str(&reply.body.unwrap()).unwrap();
            assert_eq!(
                answer,
                json!({
                    "delivered": false,
                    "hookSpecificOutput": {
                        "hookEventName": "SessionStart",
                        "additionalContext": facts,
                    }
                })
            );
            assert_eq!(
                post(session, "claude", "startup", token).status,
                "404 Not Found"
            );
        }
    }
}

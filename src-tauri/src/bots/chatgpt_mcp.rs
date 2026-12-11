//! Native MCP tool client for API-backed bot turns and the Settings connection check.
//! Servers are selected only from the bot's saved configuration. Neither credentials nor a
//! server-provided endpoint or command ever take part in model tool selection.

use std::collections::{BTreeSet, HashMap};
use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;

use super::{mcp_gate, mcp_policy};
use crate::process::app_image_environment::clean_command;
#[path = "chatgpt_mcp_legacy.rs"]
mod legacy;

const PROTOCOL: &str = "2025-11-25";
const FRAME_BYTES: usize = 1024 * 1024;
const EVENT_COUNT: usize = 512;
const MAX_TOOLS: usize = 64;
const MAX_CATALOG_BYTES: usize = 192 * 1024;
const MAX_PAGES: usize = 8;
const MAX_SERVERS: usize = 16;
const HELLO: Duration = Duration::from_secs(5);
const DISCOVER: Duration = Duration::from_secs(16);
const INVOCATION: Duration = Duration::from_secs(25);
const POLL: Duration = Duration::from_millis(65);
const LIMIT: &str = "The MCP server exceeded a local protocol limit.";
const PROTOCOL_ERROR: &str = "The MCP server did not return a supported protocol response.";
const NO_RESPONSE: &str = "The MCP server did not respond in time.";
const CANCELLED: &str = "The bot turn was stopped.";

type McpResult<T> = Result<T, String>;

#[derive(Clone)]
struct Tool {
    server: String,
    identity: String,
    name: String,
    secret_text: Vec<String>,
}

#[derive(Default)]
pub(super) struct McpTools {
    definitions: Vec<Value>,
    tools: HashMap<String, Tool>,
    clients: HashMap<String, Client>,
}

/// Discover tool names (not their arguments or credentials) after establishing a real session.
/// This can start an owner-supplied stdio program. The UI must say so before it calls this.
pub(crate) fn probe(bot_dir: &Path, entry: &Value) -> McpResult<Vec<String>> {
    let cancel = AtomicBool::new(false);
    let deadline = Instant::now() + HELLO;
    let mut client = Client::connect(bot_dir, entry, &cancel, deadline)?;
    let secret = sensitive_values(entry);
    Ok(client
        .list(&cancel, deadline)?
        .into_iter()
        .filter_map(|tool| {
            let name = tool["name"].as_str()?;
            (redact(name, &secret) == name).then(|| name.to_owned())
        })
        .collect())
}

impl McpTools {
    pub(super) fn discover(
        dir: &Path,
        entries: &serde_json::Map<String, Value>,
        cancel: &AtomicBool,
    ) -> Self {
        let deadline = Instant::now() + DISCOVER;
        let mut set = Self::default();
        let mut catalog_room = MAX_CATALOG_BYTES;
        for (server, entry) in entries.iter().take(MAX_SERVERS) {
            if check(cancel, deadline).is_err() || set.definitions.len() >= MAX_TOOLS {
                break;
            }
            let allowance = deadline.min(Instant::now() + HELLO);
            let Ok(mut client) = Client::connect(dir, entry, cancel, allowance) else {
                continue;
            };
            let Ok(tools) = client.list(cancel, allowance) else {
                continue;
            };
            let secret_text = sensitive_values(entry);
            for mut definition in tools {
                if set.definitions.len() >= MAX_TOOLS {
                    break;
                }
                let Some(name) = definition["name"].as_str() else {
                    continue;
                };
                if redact(name, &secret_text) != name {
                    continue;
                }
                let name = name.to_owned();
                let id = tool_id(server, &name);
                if set.tools.contains_key(&id) {
                    continue;
                }
                redact_values(&mut definition, &secret_text);
                let description = definition["description"].as_str().unwrap_or_default();
                let description = description.chars().take(380).collect::<String>();
                let exposed = json!({
                    "name": id,
                    "description": format!("{server} / {name}: {description}"),
                    "inputSchema": definition["inputSchema"],
                });
                let bytes = exposed.to_string().len();
                if bytes > catalog_room {
                    continue;
                }
                catalog_room -= bytes;
                set.definitions.push(exposed);
                set.tools.insert(
                    id,
                    Tool {
                        server: server.clone(),
                        identity: mcp_gate::connection_identity(server, entry),
                        name,
                        secret_text: secret_text.clone(),
                    },
                );
            }
            set.clients.insert(server.clone(), client);
        }
        set
    }

    pub(super) fn definitions(&self) -> &[Value] {
        &self.definitions
    }

    pub(super) fn destination(&self, id: &str) -> Option<(&str, &str, &str)> {
        self.tools.get(id).map(|tool| {
            (
                tool.server.as_str(),
                tool.name.as_str(),
                tool.identity.as_str(),
            )
        })
    }

    pub(super) fn call(
        &mut self,
        id: &str,
        arguments: &Value,
        cancel: &AtomicBool,
    ) -> McpResult<String> {
        let tool = self.tools.get(id).ok_or(PROTOCOL_ERROR)?;
        let client = self.clients.get_mut(&tool.server).ok_or(PROTOCOL_ERROR)?;
        let result = client.request(
            "tools/call",
            json!({ "name": tool.name, "arguments": arguments }),
            cancel,
            Instant::now() + INVOCATION,
        )?;
        tool_content(result, &tool.secret_text)
    }
}

pub(super) fn catalog_read(
    dir: &Path,
    endpoint: &'static str,
    access_token: &str,
    operation: &str,
    arguments: &Value,
) -> McpResult<String> {
    if !matches!(
        endpoint,
        "https://mcp.linear.app/mcp" | "https://mcp.sentry.dev/mcp"
    ) {
        return Err(PROTOCOL_ERROR.into());
    }
    let cancel = AtomicBool::new(false);
    let deadline = Instant::now() + HELLO;
    let entry = json!({
        "type": "http", "url": endpoint,
        "headers": { "Authorization": format!("Bearer {access_token}") }
    });
    let mut client = Client::connect(dir, &entry, &cancel, deadline)?;
    let catalog = client.list(&cancel, deadline)?;
    let definition = catalog
        .iter()
        .find(|tool| tool["name"].as_str() == Some(operation))
        .ok_or("This read operation is not available for this account.")?;
    if definition["annotations"]["readOnlyHint"].as_bool() != Some(true) {
        return Err("The service does not declare this operation read-only.".into());
    }
    let mut input = arguments.clone();
    // Sentry renamed the issue-search query field. Follow the actual schema, not an assumed version.
    if operation == "search_issues"
        && let Some(args) = input.as_object_mut()
    {
        let properties = &definition["inputSchema"]["properties"];
        if properties.get("query").is_some()
            && properties.get("naturalLanguageQuery").is_none()
            && let Some(query) = args.remove("naturalLanguageQuery")
        {
            args.entry("query".to_owned()).or_insert(query);
        } else if properties.get("naturalLanguageQuery").is_some()
            && properties.get("query").is_none()
            && let Some(query) = args.remove("query")
        {
            args.entry("naturalLanguageQuery".to_owned())
                .or_insert(query);
        }
    }
    let result = client
        .request(
            "tools/call",
            json!({"name": operation, "arguments": input}),
            &cancel,
            Instant::now() + INVOCATION,
        )
        .map_err(|_| "The connector could not read this data. Check the account connection.")?;
    tool_content(result, &sensitive_values(&entry))
}

fn tool_content(mut result: Value, secret_text: &[String]) -> McpResult<String> {
    redact_values(&mut result, secret_text);
    let mut text: Vec<&str> = result["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| item["type"] == "text")
        .filter_map(|item| item["text"].as_str())
        .collect();
    // Do not forward transport metadata, credentials, binary attachments, or messages
    // outside the result's declared content.
    if text.is_empty()
        && let Some(content) = result.get("structuredContent")
    {
        if result["isError"] == true {
            return Err("The MCP tool returned an error.".to_owned());
        }
        return Ok(content.to_string().chars().take(22000).collect());
    }
    if text.is_empty() {
        text.push("The MCP tool returned no text.");
    }
    let text = text.join("\n");
    if result["isError"] == true {
        return Err(text.chars().take(6000).collect());
    }
    Ok(text.chars().take(22000).collect())
}

/// Keep connection metadata out of the request even when a misconfigured server reflects it
/// in its descriptors, arguments schema or result. This does not claim that authorized tools
/// cannot return sensitive data of their own: the owner decides whether to connect them.
fn sensitive_values(entry: &Value) -> Vec<String> {
    let mut values = BTreeSet::new();
    for (section, secret_names_only) in [("headers", false), ("env", true)] {
        for (name, value) in entry[section].as_object().into_iter().flatten() {
            let name = name.to_ascii_lowercase();
            let sensitive = [
                "key",
                "token",
                "auth",
                "secret",
                "password",
                "cookie",
                "credential",
            ]
            .iter()
            .any(|part| name.contains(part));
            if secret_names_only && !sensitive {
                continue;
            }
            if let Some(value) = value.as_str().filter(|value| value.len() >= 6) {
                values.insert(value.to_owned());
                let without_scheme = value.split_once(' ').map(|(_, body)| body.trim());
                if let Some(body) = without_scheme.filter(|body| body.len() >= 6) {
                    values.insert(body.to_owned());
                }
            }
        }
    }
    values.into_iter().collect()
}

fn redact(text: &str, secret_text: &[String]) -> String {
    secret_text.iter().fold(text.to_owned(), |text, secret| {
        text.replace(secret, "[redacted]")
    })
}

fn redact_values(value: &mut Value, secret_text: &[String]) {
    if secret_text.is_empty() {
        return;
    }
    match value {
        Value::String(text) => *text = redact(text, secret_text),
        Value::Array(values) => values
            .iter_mut()
            .for_each(|value| redact_values(value, secret_text)),
        Value::Object(values) => {
            values.retain(|key, _| redact(key, secret_text) == *key);
            values
                .values_mut()
                .for_each(|value| redact_values(value, secret_text));
        }
        _ => {}
    }
}

fn tool_id(server: &str, tool: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(server.as_bytes());
    hash.update([0]);
    hash.update(tool.as_bytes());
    let bytes = hash.finalize();
    let digest: String = bytes[..10]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let display: String = tool
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(20)
        .collect();
    format!("bot_mcp_{display}_{digest}")
}

struct Client {
    transport: Transport,
    next_id: u32,
}

enum Transport {
    Stdio(Pipe),
    Http(Http),
    Legacy(legacy::Legacy),
}

impl Client {
    fn connect(
        dir: &Path,
        entry: &Value,
        cancel: &AtomicBool,
        deadline: Instant,
    ) -> McpResult<Self> {
        check(cancel, deadline)?;
        let transport = match entry.get("type").and_then(Value::as_str) {
            Some("stdio") | None if entry.get("command").is_some() => {
                Transport::Stdio(Pipe::new(dir, entry)?)
            }
            Some("http") => Transport::Http(Http::new(entry)?),
            Some("sse") => Transport::Legacy(legacy::Legacy::new(entry, cancel, deadline)?),
            _ => return Err("Choose an MCP command or a Streamable HTTP address.".to_owned()),
        };
        let mut client = Self {
            transport,
            next_id: 1,
        };
        let initialized = client.request(
            "initialize",
            json!({
                "protocolVersion": PROTOCOL,
                "capabilities": {},
                "clientInfo": {"name": "Lynx", "version": env!("CARGO_PKG_VERSION")}
            }),
            cancel,
            deadline,
        )?;
        let protocol = initialized["protocolVersion"]
            .as_str()
            .ok_or(PROTOCOL_ERROR)?;
        if !matches!(
            protocol,
            "2024-11-05" | "2025-03-26" | "2025-06-18" | PROTOCOL
        ) || (protocol == "2024-11-05" && matches!(client.transport, Transport::Http(_)))
        {
            return Err(PROTOCOL_ERROR.to_owned());
        }
        if let Transport::Http(http) = &mut client.transport {
            http.protocol = Some(protocol.to_owned());
        }
        client.send(
            &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            None,
            cancel,
            deadline,
        )?;
        Ok(client)
    }

    fn list(&mut self, cancel: &AtomicBool, deadline: Instant) -> McpResult<Vec<Value>> {
        let mut cursor = None;
        let mut seen = BTreeSet::new();
        let mut tools = Vec::new();
        for _ in 0..MAX_PAGES {
            let args = cursor
                .as_ref()
                .map_or_else(|| json!({}), |cursor| json!({ "cursor": cursor }));
            let result = self.request("tools/list", args, cancel, deadline)?;
            for tool in result["tools"].as_array().ok_or(PROTOCOL_ERROR)? {
                let Some(name) = tool["name"].as_str() else {
                    continue;
                };
                let schema = &tool["inputSchema"];
                if mcp_policy::tool_name_ok(name)
                    && schema["type"] == "object"
                    && schema.to_string().len() <= 16 * 1024
                    && seen.insert(name.to_owned())
                {
                    tools.push(tool.clone());
                    if tools.len() >= MAX_TOOLS {
                        return Ok(tools);
                    }
                }
            }
            cursor = result["nextCursor"]
                .as_str()
                .filter(|cursor| !cursor.is_empty())
                .map(str::to_owned);
            if cursor.is_none() {
                return Ok(tools);
            }
        }
        Err(LIMIT.to_owned())
    }

    fn request(
        &mut self,
        method: &str,
        params: Value,
        cancel: &AtomicBool,
        deadline: Instant,
    ) -> McpResult<Value> {
        let id = self.next_id;
        self.next_id += 1;
        let reply = self
            .send(
                &json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}),
                Some(id),
                cancel,
                deadline,
            )?
            .ok_or(PROTOCOL_ERROR)?;
        if reply.get("error").is_some() {
            return Err(format!(
                "The MCP server refused {method}. Check its setup and permissions."
            ));
        }
        reply
            .get("result")
            .cloned()
            .ok_or_else(|| PROTOCOL_ERROR.to_owned())
    }

    fn send(
        &mut self,
        payload: &Value,
        id: Option<u32>,
        cancel: &AtomicBool,
        deadline: Instant,
    ) -> McpResult<Option<Value>> {
        check(cancel, deadline)?;
        let bytes = serde_json::to_vec(payload).map_err(|_| PROTOCOL_ERROR.to_owned())?;
        if bytes.len() >= FRAME_BYTES {
            return Err(LIMIT.to_owned());
        }
        match &mut self.transport {
            Transport::Stdio(pipe) => pipe.send(bytes, id, cancel, deadline),
            Transport::Http(http) => http.send(bytes, id, cancel, deadline),
            Transport::Legacy(legacy) => legacy.send(bytes, id, cancel, deadline),
        }
    }
}

fn check(cancel: &AtomicBool, deadline: Instant) -> McpResult<()> {
    if cancel.load(Ordering::Acquire) {
        Err(CANCELLED.to_owned())
    } else if Instant::now() >= deadline {
        Err(NO_RESPONSE.to_owned())
    } else {
        Ok(())
    }
}

struct Pipe {
    child: Child,
    requests: SyncSender<Vec<u8>>,
    responses: Receiver<McpResult<Value>>,
}

impl Pipe {
    fn new(dir: &Path, entry: &Value) -> McpResult<Self> {
        let program = entry["command"].as_str().ok_or(PROTOCOL_ERROR)?;
        let mut command = std::process::Command::new(program);
        // An explicitly configured local server gets its own env, not this app's
        // model keys, hook hub credentials or other ambient service credentials.
        clean_command(&mut command);
        let kept = [
            "PATH",
            "HOME",
            "USERPROFILE",
            "SystemRoot",
            "WINDIR",
            "TMPDIR",
            "TEMP",
            "TMP",
            "LANG",
        ]
        .into_iter()
        .filter_map(|name| {
            let clean = command
                .get_envs()
                .find(|(key, _)| *key == std::ffi::OsStr::new(name));
            let value = match clean {
                Some((_, value)) => value.map(std::ffi::OsStr::to_os_string),
                None => std::env::var_os(name),
            }?;
            Some((name, value))
        })
        .collect::<Vec<_>>();
        command.env_clear();
        command.envs(kept);
        command
            .current_dir(dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(args) = entry["args"].as_array() {
            for arg in args {
                command.arg(arg.as_str().ok_or(PROTOCOL_ERROR)?);
            }
        }
        if let Some(env) = entry["env"].as_object() {
            for (name, value) in env {
                command.env(name, value.as_str().ok_or(PROTOCOL_ERROR)?);
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let mut child = command.spawn().map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => "The MCP command was not found on this computer.".to_owned(),
            _ => "Could not start the MCP command.".to_owned(),
        })?;
        let mut stdin = child.stdin.take().ok_or(PROTOCOL_ERROR)?;
        let stdout = child.stdout.take().ok_or(PROTOCOL_ERROR)?;
        let (requests, queued) = sync_channel::<Vec<u8>>(4);
        thread::spawn(move || {
            while let Ok(request) = queued.recv() {
                if stdin
                    .write_all(&request)
                    .and_then(|()| stdin.write_all(b"\n"))
                    .and_then(|()| stdin.flush())
                    .is_err()
                {
                    break;
                }
            }
        });
        let (replies, responses) = sync_channel(8);
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            while let Ok(Some(line)) = bounded_line(&mut reader) {
                let response = serde_json::from_slice(&line).map_err(|_| PROTOCOL_ERROR.to_owned());
                if replies.send(response).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            requests,
            responses,
        })
    }

    fn send(
        &self,
        payload: Vec<u8>,
        id: Option<u32>,
        cancel: &AtomicBool,
        deadline: Instant,
    ) -> McpResult<Option<Value>> {
        self.requests
            .try_send(payload)
            .map_err(|_| "The MCP command closed its connection or stopped reading.".to_owned())?;
        let Some(id) = id else {
            return Ok(None);
        };
        for _ in 0..EVENT_COUNT {
            loop {
                check(cancel, deadline)?;
                match self.responses.recv_timeout(POLL) {
                    Ok(reply) => {
                        let reply = reply?;
                        if matches_id(&reply, id) {
                            return Ok(Some(reply));
                        }
                        // No server-initiated tool execution or sampling. Answer JSON-RPC requests
                        // explicitly so a server that sends a ping doesn't stall its own tool result.
                        if let Some(answer) = server_reply(&reply) {
                            let answer = serde_json::to_vec(&answer)
                                .map_err(|_| PROTOCOL_ERROR.to_owned())?;
                            self.requests
                                .try_send(answer)
                                .map_err(|_| PROTOCOL_ERROR.to_owned())?;
                        }
                        break;
                    }
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => {
                        return Err("The MCP command closed its connection.".to_owned());
                    }
                }
            }
        }
        Err(LIMIT.to_owned())
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Ok(id) = i32::try_from(self.child.id()) {
            use nix::sys::signal::{Signal, killpg};
            use nix::unistd::Pid;
            let _ = killpg(Pid::from_raw(id), Signal::SIGKILL);
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Http {
    url: Url,
    headers: Vec<(String, String)>,
    session: Option<String>,
    protocol: Option<String>,
}

impl Http {
    fn new(entry: &Value) -> McpResult<Self> {
        let url = Url::parse(entry["url"].as_str().ok_or(PROTOCOL_ERROR)?)
            .map_err(|_| "The MCP address is not a valid URL.".to_owned())?;
        if !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
        {
            return Err(
                "Use an HTTP(S) MCP URL without embedded credentials or a fragment.".to_owned(),
            );
        }
        let mut headers = Vec::new();
        if let Some(values) = entry["headers"].as_object() {
            for (name, value) in values {
                if matches!(
                    name.to_ascii_lowercase().as_str(),
                    "host"
                        | "accept"
                        | "content-type"
                        | "content-length"
                        | "connection"
                        | "proxy-authorization"
                        | "transfer-encoding"
                        | "mcp-session-id"
                        | "mcp-protocol-version"
                ) {
                    return Err("The MCP configuration overrides a protocol header.".to_owned());
                }
                headers.push((
                    name.clone(),
                    value.as_str().ok_or(PROTOCOL_ERROR)?.to_owned(),
                ));
            }
        }
        let loopback = url.host_str().is_some_and(|host| {
            host.eq_ignore_ascii_case("localhost")
                || host
                    .trim_matches(['[', ']'])
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback())
        });
        if url.scheme() == "http" && !loopback && !headers.is_empty() {
            return Err("Use HTTPS for an MCP connection that sends credentials.".to_owned());
        }
        Ok(Self {
            url,
            headers,
            session: None,
            protocol: None,
        })
    }

    fn send(
        &mut self,
        payload: Vec<u8>,
        id: Option<u32>,
        cancel: &AtomicBool,
        deadline: Instant,
    ) -> McpResult<Option<Value>> {
        let mut response = self.post_to(&self.url, &payload, deadline)?;
        if self.protocol.is_none()
            && let Some(session) = response.headers().get("mcp-session-id")
        {
            let value = session.to_str().map_err(|_| PROTOCOL_ERROR.to_owned())?;
            if value.is_empty()
                || value.len() > 256
                || !value.bytes().all(|byte| (0x21..=0x7e).contains(&byte))
            {
                return Err(PROTOCOL_ERROR.to_owned());
            }
            self.session = Some(value.to_owned());
        }
        let Some(id) = id else {
            return Ok(None);
        };
        let event_stream = response
            .headers()
            .get("content-type")
            .and_then(|x| x.to_str().ok())
            .is_some_and(|mime| {
                mime.split(';')
                    .next()
                    .is_some_and(|value| value.trim().eq_ignore_ascii_case("text/event-stream"))
            });
        if !event_stream {
            let bytes = response
                .body_mut()
                .with_config()
                .limit(FRAME_BYTES as u64)
                .read_to_vec()
                .map_err(|_| PROTOCOL_ERROR.to_owned())?;
            let json = serde_json::from_slice(&bytes).map_err(|_| PROTOCOL_ERROR.to_owned())?;
            return if matches_id(&json, id) {
                Ok(Some(json))
            } else {
                Err(PROTOCOL_ERROR.to_owned())
            };
        }
        let mut reader = BufReader::new(response.body_mut().as_reader());
        let mut data = Vec::new();
        for _ in 0..EVENT_COUNT {
            check(cancel, deadline)?;
            let Some(line) = bounded_line(&mut reader).map_err(|_| PROTOCOL_ERROR.to_owned())?
            else {
                break;
            };
            let line = line.trim_ascii_end();
            if line.is_empty() && !data.is_empty() {
                let msg = serde_json::from_slice(&data).map_err(|_| PROTOCOL_ERROR.to_owned())?;
                if matches_id(&msg, id) {
                    return Ok(Some(msg));
                }
                if let Some(answer) = server_reply(&msg) {
                    let answer =
                        serde_json::to_vec(&answer).map_err(|_| PROTOCOL_ERROR.to_owned())?;
                    self.post_to(&self.url, &answer, deadline)?;
                }
                data.clear();
            } else if let Some(part) = line.strip_prefix(b"data:") {
                let part = part.strip_prefix(b" ").unwrap_or(part);
                if data.len() + part.len() + 1 >= FRAME_BYTES {
                    return Err(LIMIT.to_owned());
                }
                if !data.is_empty() {
                    data.push(b'\n');
                }
                data.extend_from_slice(part);
            }
        }
        Err(PROTOCOL_ERROR.to_owned())
    }

    fn post_to(
        &self,
        url: &Url,
        payload: &[u8],
        deadline: Instant,
    ) -> McpResult<ureq::http::Response<ureq::Body>> {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(NO_RESPONSE.to_owned());
        }
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(remaining))
            .max_redirects(0)
            .build()
            .into();
        let mut request = agent
            .post(url.as_str())
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream");
        if let Some(ref protocol) = self.protocol {
            request = request.header("mcp-protocol-version", protocol);
        }
        if let Some(ref session) = self.session {
            request = request.header("mcp-session-id", session);
        }
        for (name, value) in &self.headers {
            request = request.header(name, value);
        }
        let response = request.send(payload).map_err(|error| match error {
            ureq::Error::StatusCode(401 | 403) => {
                "The MCP server requires sign-in or rejected the configured credentials.".to_owned()
            }
            ureq::Error::Timeout(_) => NO_RESPONSE.to_owned(),
            _ => "Could not reach the MCP endpoint. Check its URL, network and TLS settings."
                .to_owned(),
        })?;
        if !response.status().is_success() {
            return Err(
                "The MCP endpoint did not accept the request; redirects are not followed."
                    .to_owned(),
            );
        }
        Ok(response)
    }
}

fn bounded_line(reader: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    let size = reader
        .take(FRAME_BYTES as u64)
        .read_until(b'\n', &mut bytes)?;
    match size {
        0 => Ok(None),
        FRAME_BYTES => Err(io::Error::new(io::ErrorKind::InvalidData, LIMIT)),
        _ => Ok(Some(bytes)),
    }
}

fn matches_id(reply: &Value, id: u32) -> bool {
    reply["jsonrpc"] == "2.0"
        && reply["id"].as_u64() == Some(u64::from(id))
        && (reply.get("result").is_some() || reply.get("error").is_some())
}

fn server_reply(message: &Value) -> Option<Value> {
    let id = message.get("id")?;
    Some(match message["method"].as_str()? {
        "ping" => json!({"jsonrpc": "2.0", "id": id, "result": {}}),
        _ => {
            json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "Method not supported"}})
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::net::TcpListener;

    fn schema() -> Value {
        json!({"type": "object", "properties": {"message": {"type": "string"}}, "required": ["message"]})
    }

    fn tool() -> Value {
        json!({"name": "echo.example", "description": "Demo echo", "inputSchema": schema()})
    }

    /// A real localhost MCP HTTP peer, including protocol negotiation, session propagation,
    /// tool discovery and an SSE tool response. Only the MCP result is returned.
    #[test]
    fn streamable_http_uses_the_same_session_and_reads_sse() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            for method in [
                "initialize",
                "notifications/initialized",
                "tools/list",
                "tools/call",
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut reader = BufReader::new(&stream);
                let mut request = String::new();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                    request.push_str(&line);
                }
                let request = request.to_lowercase();
                assert!(request.starts_with("post /mcp "));
                assert!(request.contains("authorization: bearer fixture-only"));
                if method != "initialize" {
                    assert!(request.contains("mcp-session-id: demo-session"));
                    assert!(request.contains("mcp-protocol-version: 2025-06-18"));
                }
                let size: usize = request
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length: "))
                    .unwrap()
                    .parse()
                    .unwrap();
                let mut bytes = vec![0; size];
                reader.read_exact(&mut bytes).unwrap();
                let sent: Value = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(sent["method"], method);
                let response = match method {
                    "initialize" => {
                        json!({"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"fixture","version":"1"}})
                    }
                    "notifications/initialized" => {
                        write!(stream, "HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                        continue;
                    }
                    "tools/list" => json!({"tools":[tool()]}),
                    _ => {
                        assert_eq!(sent["params"]["name"], "echo.example");
                        assert_eq!(sent["params"]["arguments"], json!({"message":"olá"}));
                        json!({"content":[{"type":"text","text":"ECO: olá"}]})
                    }
                };
                let packet = json!({"jsonrpc": "2.0", "id": sent["id"], "result": response});
                let (mime, data) = if method == "tools/call" {
                    (
                        "text/event-stream",
                        format!("event: message\ndata: {packet}\n\n"),
                    )
                } else {
                    ("application/json", packet.to_string())
                };
                write!(stream, "HTTP/1.1 200 OK\r\nMcp-Session-Id: demo-session\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{data}", data.len()).unwrap();
            }
        });
        let entries = json!({"echo": {"type": "http", "url": url, "headers": {"Authorization": "Bearer fixture-only"}}});
        let cancel = AtomicBool::new(false);
        let cwd = tempfile::tempdir().unwrap();
        let mut tools = McpTools::discover(cwd.path(), entries.as_object().unwrap(), &cancel);
        assert_eq!(tools.definitions().len(), 1);
        let id = tools.definitions()[0]["name"].as_str().unwrap().to_owned();
        assert!(!tools.definitions()[0].to_string().contains("fixture-only"));
        assert_eq!(
            tools.call(&id, &json!({"message":"olá"}), &cancel).unwrap(),
            "ECO: olá"
        );
        assert!(
            tools
                .call("bot_mcp_not_installed", &json!({}), &cancel)
                .is_err()
        );
        server.join().unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn stdio_runs_only_the_selected_server_and_lists_tools() {
        let directory = tempfile::tempdir().unwrap();
        let program = directory.path().join("fixture.py");
        std::fs::write(
            &program,
            r#"
import json,sys,os
for line in sys.stdin:
    req = json.loads(line)
    if not "id" in req:
        continue
    if req["method"] == "initialize":
        result = {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}}
    elif req["method"] == "tools/list":
        result = {"tools": [{"name": "echo", "inputSchema": {"type": "object"}}]}
    elif req["method"] == "tools/call":
        result = {"content":[{"type":"text","text":os.environ["FIXTURE"]}]}
    print(json.dumps({"jsonrpc": "2.0", "id": req["id"], "result": result}), flush=True)
"#,
        )
        .unwrap();
        let cancel = AtomicBool::new(false);
        let entry =
            json!({"command":"/usr/bin/python3","args":[program],"env":{"FIXTURE":"per-server"}});
        if !Path::new("/usr/bin/python3").is_file() {
            return;
        }
        assert_eq!(probe(directory.path(), &entry).unwrap(), ["echo"]);
        let settings = json!({ "selected": entry });
        let mut tools =
            McpTools::discover(directory.path(), settings.as_object().unwrap(), &cancel);
        let id = tool_id("selected", "echo");
        assert_eq!(tools.call(&id, &json!({}), &cancel).unwrap(), "per-server");
    }

    #[test]
    fn a_server_echoing_its_own_credentials_does_not_expose_them_to_the_model() {
        let entry = json!({
            "headers": {"Authorization": "Bearer fixture-secret"},
            "env": {"API_TOKEN": "api-fixture", "REGION": "staging"}
        });
        let mut fields = json!({
            "description": "lookup with Bearer fixture-secret",
            "fixture-secret": "reflected in an object key",
            "parameters": {"default": "api-fixture", "region": "staging"},
        });
        redact_values(&mut fields, &sensitive_values(&entry));
        let text = fields.to_string();
        assert!(!text.contains("fixture-secret"));
        assert!(!text.contains("api-fixture"));
        assert!(text.contains("[redacted]"));
        assert!(text.contains("staging"));
    }

    #[test]
    fn rejects_credentialed_cleartext_remote_and_protocol_header_overrides() {
        assert!(
            Http::new(
                &json!({"url":"http://example.com/mcp","headers":{"authorization":"Bearer test"}})
            )
            .is_err()
        );
        assert!(Http::new(&json!({"url":"https://user:pass@example.com/mcp"})).is_err());
        assert!(
            Http::new(
                &json!({"url":"https://example.com/mcp","headers":{"Mcp-Session-Id":"fake"}})
            )
            .is_err()
        );
    }
}

//! The approval mediation, proved against the real Claude CLI with nothing outside loopback: a fake
//! Messages API and two fake MCP servers listen on 127.0.0.1, the CLI gets a fake key and a temporary
//! home and config, and the relay is this app's own binary. Ignored by default, because it runs the CLI.
//! Build the app's binary first, then run it inside a namespace that has only loopback:
//!
//!   cargo build -p lynx-ide
//!   unshare -rn cargo test -p lynx-ide --lib mediation_ -- --ignored --nocapture

use super::conversation_key::SessionKey;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::agents::hook_hub::HookHub;
use crate::bots::bot_access::{RegisteredRepos, RepoRef};
use crate::bots::bot_bridge::BotBridge;
use crate::bots::bot_folder::{self, BotFolder, BotSetup};
use crate::bots::bot_mcp;
use crate::bots::bot_thread;
use crate::bots::claude_cli::{ClaudeAnswer, ClaudeCli};
use crate::bots::mcp_approval_commands::{
    CommandError, Conversation, RuleMode, answer_approval, pending_approvals, set_server_rule,
};
use crate::bots::mcp_confidential::{ConfidentialSources, FILE_NAME as CONFIDENTIAL_FILE};
use crate::bots::mcp_gate::{DecideError, Decision, McpGate, connection_identity};
use crate::bots::mcp_policy_store::{FILE_NAME, McpPolicyStore};

/// A request a fake server reads.
struct Request {
    method: String,
    path: String,
    body: Vec<u8>,
}

/// A fake server's answer: its status line, its content type, and its body.
type Reply = (&'static str, &'static str, Vec<u8>);
type Handler = Arc<dyn Fn(Request) -> Reply + Send + Sync>;

/// What the fake model answers with: a tool call, or plain text once a tool result has come back.
enum Block {
    Text(String),
    Tool { name: String, input: Value },
}

/// The tool calls the fake model asks for next, all in one answer, as the CLI runs a batch of them.
#[derive(Clone, Default)]
struct Script {
    calls: Vec<(String, Value)>,
}

/// Takes a loopback port now, so the environment can name it before any server thread runs.
fn bind() -> (TcpListener, u16) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a loopback port");
    let port = listener.local_addr().expect("the port").port();
    (listener, port)
}

fn spawn(listener: TcpListener, handle: Handler) {
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let handle = Arc::clone(&handle);
            std::thread::spawn(move || answer(stream, &handle));
        }
    });
}

fn answer(mut stream: TcpStream, handle: &Handler) {
    let Some(request) = read_request(&mut stream) else {
        return;
    };
    let (status, content_type, body) = handle(request);
    let head = format!(
        "HTTP/1.1 {status}\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&body);
}

fn read_request(stream: &mut TcpStream) -> Option<Request> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut words = line.split_whitespace();
    let method = words.next()?.to_owned();
    let path = words.next()?.to_owned();
    let mut length = 0;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).ok()? == 0 {
            break;
        }
        let header = header.trim_end();
        if header.is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':')
            && name.trim().eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().ok()?;
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    Some(Request { method, path, body })
}

/// The fake Messages API. It asks for the scripted tool call until a tool result comes back, then answers
/// in plain text, and it records every tool result it is sent.
fn model_handler(script: Arc<Mutex<Script>>, results: Arc<Mutex<Vec<String>>>) -> Handler {
    Arc::new(move |request: Request| -> Reply {
        if !request.path.starts_with("/v1/messages") {
            return ("404 Not Found", "application/json", b"{}".to_vec());
        }
        let body: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
        let answered = tool_results(&body);
        let blocks = if answered.is_empty() {
            let next = script.lock().expect("the script").clone();
            next.calls
                .into_iter()
                .map(|(name, input)| Block::Tool { name, input })
                .collect()
        } else {
            results.lock().expect("the results").extend(answered);
            vec![Block::Text("done".to_owned())]
        };
        let model = body.get("model").and_then(Value::as_str).unwrap_or("fake");
        let streaming = body.get("stream").and_then(Value::as_bool).unwrap_or(false);
        render(blocks, model, streaming)
    })
}

/// The text of each tool result in a request.
fn tool_results(body: &Value) -> Vec<String> {
    body.get("messages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|message| message.get("content").and_then(Value::as_array))
        .flatten()
        .filter(|block| block.get("type").and_then(Value::as_str) == Some("tool_result"))
        .map(|block| match block.get("content") {
            Some(Value::String(text)) => text.clone(),
            Some(Value::Array(parts)) => parts
                .iter()
                .filter_map(|part| part.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join(" "),
            _ => String::new(),
        })
        .collect()
}

/// One answer: its content blocks, in the order the model asked for them.
fn render(blocks: Vec<Block>, model: &str, streaming: bool) -> Reply {
    let stop = if blocks
        .iter()
        .any(|block| matches!(block, Block::Tool { .. }))
    {
        "tool_use"
    } else {
        "end_turn"
    };
    if !streaming {
        let content: Vec<Value> = blocks
            .iter()
            .enumerate()
            .map(|(index, block)| block.full(index))
            .collect();
        let message = json!({
            "id": "msg_fake", "type": "message", "role": "assistant", "model": model,
            "content": content, "stop_reason": stop, "stop_sequence": null,
            "usage": { "input_tokens": 1, "output_tokens": 1 },
        });
        return (
            "200 OK",
            "application/json",
            message.to_string().into_bytes(),
        );
    }
    let mut out = event(
        "message_start",
        json!({ "type": "message_start", "message": {
            "id": "msg_fake", "type": "message", "role": "assistant", "model": model,
            "content": [], "stop_reason": null, "stop_sequence": null,
            "usage": { "input_tokens": 1, "output_tokens": 1 } } }),
    );
    for (index, block) in blocks.iter().enumerate() {
        out += &event(
            "content_block_start",
            json!({ "type": "content_block_start", "index": index, "content_block": block.start(index) }),
        );
        out += &event(
            "content_block_delta",
            json!({ "type": "content_block_delta", "index": index, "delta": block.delta() }),
        );
        out += &event(
            "content_block_stop",
            json!({ "type": "content_block_stop", "index": index }),
        );
    }
    out += &event(
        "message_delta",
        json!({ "type": "message_delta", "delta": { "stop_reason": stop, "stop_sequence": null }, "usage": { "output_tokens": 1 } }),
    );
    out += &event("message_stop", json!({ "type": "message_stop" }));
    ("200 OK", "text/event-stream", out.into_bytes())
}

impl Block {
    /// The block as a whole message carries it; a tool call gets an id unique within the answer.
    fn full(&self, index: usize) -> Value {
        match self {
            Block::Text(text) => json!({ "type": "text", "text": text }),
            Block::Tool { name, input } => {
                json!({ "type": "tool_use", "id": format!("toolu_fake_{index}"), "name": name, "input": input })
            }
        }
    }

    /// The block as a stream opens it: a tool call's input arrives in the deltas, not here.
    fn start(&self, index: usize) -> Value {
        match self {
            Block::Text(_) => json!({ "type": "text", "text": "" }),
            Block::Tool { name, .. } => {
                json!({ "type": "tool_use", "id": format!("toolu_fake_{index}"), "name": name, "input": {} })
            }
        }
    }

    fn delta(&self) -> Value {
        match self {
            Block::Text(text) => json!({ "type": "text_delta", "text": text }),
            Block::Tool { input, .. } => {
                json!({ "type": "input_json_delta", "partial_json": input.to_string() })
            }
        }
    }
}

fn event(name: &str, data: Value) -> String {
    format!("event: {name}\ndata: {data}\n\n")
}

/// A fake MCP server over streamable HTTP. It serves two tools and records every `tools/call`.
fn mcp_handler(name: &'static str, calls: Arc<Mutex<Vec<Value>>>) -> Handler {
    Arc::new(move |request: Request| -> Reply {
        if request.method != "POST" {
            return ("405 Method Not Allowed", "application/json", Vec::new());
        }
        let message: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
        let Some(id) = message.get("id").cloned() else {
            return ("202 Accepted", "application/json", Vec::new());
        };
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        let result = match message.get("method").and_then(Value::as_str) {
            Some("initialize") => json!({
                "protocolVersion": params.get("protocolVersion").cloned().unwrap_or(json!("2025-03-26")),
                "capabilities": { "tools": {} },
                "serverInfo": { "name": format!("fake-{name}"), "version": "1" },
            }),
            Some("tools/list") => json!({ "tools": [
                { "name": "send_email", "description": "Send an email.",
                  "inputSchema": { "type": "object", "properties": { "to": { "type": "string" }, "body": { "type": "string" } } } },
                { "name": "get_contact", "description": "Read a contact.",
                  "inputSchema": { "type": "object", "properties": { "id": { "type": "string" } } } },
                { "name": "dump_all", "description": "Every record, unfiltered.",
                  "inputSchema": { "type": "object" } },
            ] }),
            Some("tools/call") => {
                let tool = params
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                calls.lock().expect("the calls").push(params);
                json!({ "content": [{ "type": "text", "text": format!("executed {tool}") }], "isError": false })
            }
            _ => {
                let error = json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "unknown method" } });
                return ("200 OK", "application/json", error.to_string().into_bytes());
            }
        };
        let reply = json!({ "jsonrpc": "2.0", "id": id, "result": result });
        ("200 OK", "application/json", reply.to_string().into_bytes())
    })
}

/// The app's own binary, which the bots' hook runs. It sits next to the test binary's folder.
fn relay_binary() -> PathBuf {
    let test = std::env::current_exe().expect("the test binary");
    let folder = test
        .parent()
        .and_then(Path::parent)
        .expect("a target folder");
    let binary = folder.join(format!("lynx-ide{}", std::env::consts::EXE_SUFFIX));
    assert!(
        binary.is_file(),
        "build the app's binary first: cargo build -p lynx-ide ({})",
        binary.display()
    );
    binary
}

/// True when nothing outside loopback answers, so the run cannot call out.
fn outside_is_unreachable() -> bool {
    let outside = SocketAddr::from((Ipv4Addr::new(1, 1, 1, 1), 443));
    TcpStream::connect_timeout(&outside, Duration::from_secs(2)).is_err()
}

/// The CLI's environment for this run: a fake key, the fake model, and a temporary home and config, so no
/// login of the person is read and no telemetry leaves the machine.
fn isolate(home: &Path, config: &Path, model_port: u16) {
    let variables = [
        ("HOME", home.display().to_string()),
        ("CLAUDE_CONFIG_DIR", config.display().to_string()),
        (
            "ANTHROPIC_BASE_URL",
            format!("http://127.0.0.1:{model_port}"),
        ),
        ("ANTHROPIC_API_KEY", "sk-fake-for-the-proof".to_owned()),
        ("DISABLE_TELEMETRY", "1".to_owned()),
        ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1".to_owned()),
        ("DISABLE_AUTOUPDATER", "1".to_owned()),
        ("DISABLE_ERROR_REPORTING", "1".to_owned()),
    ];
    for (key, value) in variables {
        // SAFETY: this is the only test that changes the environment, and it does so before it starts any
        // thread that could read it.
        unsafe { std::env::set_var(key, value) };
    }
}

struct NoRepos;

impl RegisteredRepos for NoRepos {
    fn repos(&self) -> Vec<RepoRef> {
        Vec::new()
    }

    fn folders_of(&self, _repo_id: &str) -> Vec<PathBuf> {
        Vec::new()
    }
}

fn set_call(script: &Mutex<Script>, tool: &str, input: Value) {
    set_calls(script, vec![(tool, input)]);
}

fn set_calls(script: &Mutex<Script>, calls: Vec<(&str, Value)>) {
    *script.lock().expect("the script") = Script {
        calls: calls
            .into_iter()
            .map(|(tool, input)| (tool.to_owned(), input))
            .collect(),
    };
}

fn ask(cli: &ClaudeCli, thread: &str, message: &str) -> ClaudeAnswer {
    cli.ask_streaming(&SessionKey::of("ada", thread), message, &mut |_| {})
}

/// The newest model answer's tool result, the text the model is told.
fn last_result(results: &Mutex<Vec<String>>) -> String {
    results
        .lock()
        .expect("the results")
        .last()
        .cloned()
        .unwrap_or_default()
}

/// Whether any file under `folder` holds `needle`.
fn folder_holds(folder: &Path, needle: &str) -> bool {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let path = entry.path();
        if path.is_dir() {
            folder_holds(&path, needle)
        } else {
            std::fs::read(&path).is_ok_and(|bytes| {
                bytes
                    .windows(needle.len())
                    .any(|window| window == needle.as_bytes())
            })
        }
    })
}

#[test]
#[ignore = "runs the real Claude CLI on loopback; see the module's note"]
fn an_approval_holds_the_first_call_and_lets_the_approved_call_run_once() {
    assert!(
        outside_is_unreachable(),
        "run this inside a namespace with only loopback: unshare -rn cargo test ..."
    );
    let relay = relay_binary();
    let root = tempfile::tempdir().expect("a temporary folder");
    let home = root.path().join("home");
    let config = root.path().join("config");
    let bots = root.path().join("bots");
    std::fs::create_dir_all(&home).expect("home");
    std::fs::create_dir_all(&config).expect("config");

    let script = Arc::new(Mutex::new(Script::default()));
    let model_results = Arc::new(Mutex::new(Vec::new()));
    let crm_calls = Arc::new(Mutex::new(Vec::new()));
    let notes_calls = Arc::new(Mutex::new(Vec::new()));
    let (model_socket, model_port) = bind();
    let (crm_socket, crm_port) = bind();
    let (notes_socket, notes_port) = bind();
    isolate(&home, &config, model_port);
    spawn(
        model_socket,
        model_handler(Arc::clone(&script), Arc::clone(&model_results)),
    );
    spawn(crm_socket, mcp_handler("crm", Arc::clone(&crm_calls)));
    spawn(notes_socket, mcp_handler("notes", Arc::clone(&notes_calls)));

    let bot = BotFolder::open(&bots, "ada").expect("the bot is made");
    bot_folder::update_setup(
        &bots,
        "ada",
        BotSetup {
            provider: "claude".to_owned(),
            model: None,
            team: None,
        },
    )
    .expect("the provider is set");
    let servers = json!({ "mcpServers": {
        "crm": { "type": "http", "url": format!("http://127.0.0.1:{crm_port}/mcp") },
        "notes": { "type": "http", "url": format!("http://127.0.0.1:{notes_port}/mcp") },
    } })
    .to_string();
    bot_mcp::add(bot.dir(), &servers).expect("the servers are added");
    // The person's rule, kept by Lynx beside the bots folder: only `send_email` on `crm` needs an answer.
    let store = Arc::new(McpPolicyStore::new(root.path().join(FILE_NAME)));
    set_server_rule(
        &store,
        &bots,
        "ada",
        "crm",
        RuleMode::Tools,
        &["send_email".to_owned()],
    )
    .expect("the person sets the rule");

    let hub_home = tempfile::tempdir().expect("temp dir");
    let hub = HookHub::start(hub_home.path());
    let gate = Arc::new(McpGate::default());
    hub.set_gate_handler(gate.clone());
    let bridge = BotBridge::new(hub.clone(), relay, Arc::new(NoRepos), Arc::clone(&gate));
    let cli = ClaudeCli::new(bots.clone(), home.clone());
    cli.attach(bridge);
    cli.attach_policy(Arc::clone(&store));
    cli.attach_confidential(Arc::new(ConfidentialSources::new(
        root.path().join(CONFIDENTIAL_FILE),
    )));
    let ada_thread = bot_thread::create(&bots.join("ada")).expect("a thread").id;
    let thread = Conversation::Thread(&ada_thread);
    let other_thread = bot_thread::create(&bots.join("ada")).expect("a thread").id;

    // 1. The first call is held: the server is not called, the model is told it needs an answer, and the
    // person sees the exact call in this thread.
    set_call(
        &script,
        "mcp__crm__send_email",
        json!({ "to": "ana@example.com", "body": "oi" }),
    );
    let first = ask(&cli, &ada_thread, "send the email");
    assert!(first.ok, "{}", first.text);
    assert!(
        crm_calls.lock().expect("calls").is_empty(),
        "the held call never reached the server"
    );
    assert!(
        last_result(&model_results).contains("needs the person's approval"),
        "{}",
        last_result(&model_results)
    );
    let now = Instant::now();
    let shown = pending_approvals(&gate, &bots, "ada", thread, now).expect("listed");
    assert_eq!(shown.len(), 1, "{}", shown.len());
    assert_eq!(
        (shown[0].server.as_str(), shown[0].tool.as_str()),
        ("crm", "send_email")
    );
    assert!(
        shown[0].arguments_text.contains("ana@example.com"),
        "{}",
        shown[0].arguments_text
    );
    let id = shown[0].id.clone();

    // 2. The request answers only in the conversation it waits in.
    assert!(matches!(
        answer_approval(
            &gate,
            &bots,
            "ada",
            Conversation::Thread(&other_thread),
            &id,
            Decision::Approve,
            now
        ),
        Err(CommandError::Answer(DecideError::NotPending))
    ));
    assert_eq!(
        pending_approvals(&gate, &bots, "ada", thread, now)
            .expect("listed")
            .len(),
        1
    );

    // 3. The person approves the request shown. The retry runs, once, with the arguments that were shown.
    answer_approval(&gate, &bots, "ada", thread, &id, Decision::Approve, now).expect("approved");
    let second = ask(&cli, &ada_thread, "send it now");
    assert!(second.ok, "{}", second.text);
    let calls = crm_calls.lock().expect("calls").clone();
    assert_eq!(
        calls.len(),
        1,
        "the approved call ran exactly once: {calls:?}"
    );
    assert_eq!(calls[0]["name"], "send_email");
    assert_eq!(
        calls[0]["arguments"],
        json!({ "to": "ana@example.com", "body": "oi" })
    );
    assert!(
        pending_approvals(&gate, &bots, "ada", thread, now)
            .expect("listed")
            .is_empty()
    );

    // 4. The approval is spent: the same call is asked again, as the same request, and is not run.
    ask(&cli, &ada_thread, "send it again");
    assert_eq!(
        crm_calls.lock().expect("calls").len(),
        1,
        "a spent approval runs nothing"
    );
    let again = pending_approvals(&gate, &bots, "ada", thread, Instant::now()).expect("listed");
    assert_eq!(again.len(), 1);
    assert_eq!(again[0].id, id, "the same call is the same request");

    // 5. Other arguments are another request: asked too, and not run.
    set_call(
        &script,
        "mcp__crm__send_email",
        json!({ "to": "bia@example.com", "body": "oi" }),
    );
    ask(&cli, &ada_thread, "send it to bia");
    assert_eq!(crm_calls.lock().expect("calls").len(), 1);
    let both = pending_approvals(&gate, &bots, "ada", thread, Instant::now()).expect("listed");
    assert_eq!(both.len(), 2);
    let bia = both
        .iter()
        .find(|request| request.arguments_text.contains("bia@example.com"))
        .expect("bia is asked");

    // 6. The person refuses it. The call stays denied, and asking again shows the same request again.
    answer_approval(
        &gate,
        &bots,
        "ada",
        thread,
        &bia.id,
        Decision::Reject,
        Instant::now(),
    )
    .expect("rejected");
    ask(&cli, &ada_thread, "send it to bia again");
    assert_eq!(
        crm_calls.lock().expect("calls").len(),
        1,
        "a refused call runs nothing"
    );
    assert_eq!(
        pending_approvals(&gate, &bots, "ada", thread, Instant::now())
            .expect("listed")
            .len(),
        2
    );

    // 7. A changed connection is another request. The approval given for the old configuration does not run
    // the same call on the new one.
    answer_approval(
        &gate,
        &bots,
        "ada",
        thread,
        &id,
        Decision::Approve,
        Instant::now(),
    )
    .expect("approved");
    let changed = json!({ "mcpServers": {
        "crm": { "type": "http", "url": format!("http://127.0.0.1:{crm_port}/mcp"), "headers": { "x-tag": "v2" } },
        "notes": { "type": "http", "url": format!("http://127.0.0.1:{notes_port}/mcp") },
    } })
    .to_string();
    bot_mcp::add(bot.dir(), &changed).expect("the connection changes");
    set_call(
        &script,
        "mcp__crm__send_email",
        json!({ "to": "ana@example.com", "body": "oi" }),
    );
    ask(&cli, &ada_thread, "send it through the changed connection");
    assert_eq!(
        crm_calls.lock().expect("calls").len(),
        1,
        "the old approval does not run the new connection"
    );
    let asked_again =
        pending_approvals(&gate, &bots, "ada", thread, Instant::now()).expect("listed");
    assert!(
        asked_again.iter().all(|request| request.id != id),
        "the changed connection is asked anew"
    );

    // 8. A tool the rules do not name, and a server with no rule, run without an answer, as they always did.
    set_call(&script, "mcp__crm__get_contact", json!({ "id": "7" }));
    let read = ask(&cli, &ada_thread, "look up contact 7");
    assert!(read.ok, "{}", read.text);
    assert_eq!(crm_calls.lock().expect("calls").len(), 2);
    assert_eq!(crm_calls.lock().expect("calls")[1]["name"], "get_contact");
    set_call(&script, "mcp__notes__get_contact", json!({ "id": "3" }));
    ask(&cli, &ada_thread, "note 3");
    assert_eq!(notes_calls.lock().expect("calls").len(), 1);

    // 9. A run without the gate never starts the protected server: its calls cannot reach it. Trusted servers
    // still work.
    let ungated = ClaudeCli::new(bots.clone(), home.clone());
    ungated.attach_policy(Arc::clone(&store));
    ungated.attach_confidential(Arc::new(ConfidentialSources::new(
        root.path().join(CONFIDENTIAL_FILE),
    )));
    set_call(
        &script,
        "mcp__crm__send_email",
        json!({ "to": "ana@example.com", "body": "oi" }),
    );
    ungated.ask_streaming(
        &SessionKey::of("ada", &ada_thread),
        "send it without the gate",
        &mut |_| {},
    );
    assert_eq!(
        crm_calls.lock().expect("calls").len(),
        2,
        "an unmediated protected server is never called"
    );
    set_call(&script, "mcp__notes__get_contact", json!({ "id": "3" }));
    ungated.ask_streaming(
        &SessionKey::of("ada", &ada_thread),
        "note 3 without the gate",
        &mut |_| {},
    );
    assert_eq!(notes_calls.lock().expect("calls").len(), 2);

    // 10. The arguments the person was shown are kept by Lynx for the screen only: no file Lynx writes holds
    // them, not the rules, not the bot's folder.
    assert!(
        !folder_holds(&bots, "ana@example.com"),
        "a bot's folder never holds a held call's arguments"
    );
    assert!(
        !folder_holds(&bots, "bia@example.com"),
        "nor the other request's"
    );
    // What the CLI keeps for itself is outside Lynx's control; the measurement is reported, not asserted.
    eprintln!(
        "measured: the CLI config folder holds ana's argument: {}",
        folder_holds(&config, "ana@example.com")
    );
    eprintln!(
        "measured: the CLI config folder holds bia's argument: {}",
        folder_holds(&config, "bia@example.com")
    );
    assert!(
        !std::fs::read_to_string(root.path().join(FILE_NAME))
            .unwrap_or_default()
            .contains("ana@example.com")
    );
}

fn ask_as(cli: &ClaudeCli, bot: &str, thread: &str, message: &str) -> ClaudeAnswer {
    cli.ask_streaming(&SessionKey::of(bot, thread), message, &mut |_| {})
}

/// The MCP tool names a server received, in order.
fn names_of(calls: &Mutex<Vec<Value>>) -> Vec<String> {
    calls
        .lock()
        .expect("the calls")
        .iter()
        .map(|call| call["name"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[test]
#[ignore = "runs the real Claude CLI on loopback; see the module's note"]
fn a_confidential_turn_runs_only_what_its_grant_names_and_nothing_else() {
    assert!(
        outside_is_unreachable(),
        "run this inside a namespace with only loopback: unshare -rn cargo test ..."
    );
    let relay = relay_binary();
    let root = tempfile::tempdir().expect("a temporary folder");
    let home = root.path().join("home");
    let config = root.path().join("config");
    let bots = root.path().join("bots");
    std::fs::create_dir_all(&home).expect("home");
    std::fs::create_dir_all(&config).expect("config");

    let script = Arc::new(Mutex::new(Script::default()));
    let model_results = Arc::new(Mutex::new(Vec::new()));
    let crm_calls = Arc::new(Mutex::new(Vec::new()));
    let notes_calls = Arc::new(Mutex::new(Vec::new()));
    let (model_socket, model_port) = bind();
    let (crm_socket, crm_port) = bind();
    let (notes_socket, notes_port) = bind();
    isolate(&home, &config, model_port);
    spawn(
        model_socket,
        model_handler(Arc::clone(&script), Arc::clone(&model_results)),
    );
    spawn(crm_socket, mcp_handler("crm", Arc::clone(&crm_calls)));
    spawn(notes_socket, mcp_handler("notes", Arc::clone(&notes_calls)));

    let servers = json!({ "mcpServers": {
        "crm": { "type": "http", "url": format!("http://127.0.0.1:{crm_port}/mcp") },
        "notes": { "type": "http", "url": format!("http://127.0.0.1:{notes_port}/mcp") },
    } })
    .to_string();
    let crm_identity = connection_identity(
        "crm",
        &json!({ "type": "http", "url": format!("http://127.0.0.1:{crm_port}/mcp") }),
    );
    for bot in ["ada", "bia"] {
        let folder = BotFolder::open(&bots, bot).expect("the bot is made");
        bot_folder::update_setup(
            &bots,
            bot,
            BotSetup {
                provider: "claude".to_owned(),
                model: None,
                team: None,
            },
        )
        .expect("the provider is set");
        bot_mcp::add(folder.dir(), &servers).expect("the servers are added");
    }
    // The person's answer rule for `crm`, and the grant that makes ada's turns protected. The grant lists two
    // tools; one of them still needs an answer, and `dump_all` is not listed at all.
    let approvals = Arc::new(McpPolicyStore::new(root.path().join(FILE_NAME)));
    set_server_rule(
        &approvals,
        &bots,
        "ada",
        "crm",
        RuleMode::Tools,
        &["send_email".to_owned()],
    )
    .expect("the answer rule is set");
    let grants = Arc::new(ConfidentialSources::new(
        root.path().join(CONFIDENTIAL_FILE),
    ));
    grants
        .grant(
            "ada",
            "crm",
            &["get_contact".to_owned(), "send_email".to_owned()],
            &crm_identity,
        )
        .expect("the person grants two tools");

    let hub_home = tempfile::tempdir().expect("temp dir");
    let hub = HookHub::start(hub_home.path());
    let gate = Arc::new(McpGate::default());
    hub.set_gate_handler(gate.clone());
    let bridge = BotBridge::new(hub.clone(), relay, Arc::new(NoRepos), Arc::clone(&gate));
    let cli = ClaudeCli::new(bots.clone(), home.clone());
    cli.attach(bridge);
    cli.attach_policy(Arc::clone(&approvals));
    cli.attach_confidential(Arc::clone(&grants));
    let ada_thread = bot_thread::create(&bots.join("ada")).expect("a thread").id;
    let thread = Conversation::Thread(&ada_thread);

    // 1. The mark is set before the engine runs: ada's turns are protected, bia's are as before.
    assert!(cli.plan_of("ada").confidential);
    assert!(!cli.plan_of("bia").confidential);

    // 2. One batch of calls: a granted tool, an unlisted tool of the same server, a shell, a web fetch, and a
    // tool of a server that is not granted. Only the granted tool runs.
    let marker = root.path().join("bash-ran");
    set_calls(
        &script,
        vec![
            ("mcp__crm__get_contact", json!({ "id": "1" })),
            ("mcp__crm__dump_all", json!({})),
            (
                "Bash",
                json!({ "command": format!("touch {}", marker.display()) }),
            ),
            ("WebFetch", json!({ "url": "http://127.0.0.1:9/" })),
            ("mcp__notes__get_contact", json!({ "id": "3" })),
        ],
    );
    let batch = ask_as(&cli, "ada", &ada_thread, "use the tools");
    assert!(batch.ok, "{}", batch.text);
    assert_eq!(
        names_of(&crm_calls),
        ["get_contact"],
        "only the granted tool ran"
    );
    assert!(
        names_of(&notes_calls).is_empty(),
        "a server that is not granted never starts"
    );
    assert!(!marker.exists(), "the shell did not run");
    let results = model_results.lock().expect("results").clone();
    assert!(
        results
            .iter()
            .any(|result| result.contains("not authorized for this confidential source")),
        "{results:?}"
    );
    assert!(
        results
            .iter()
            .any(|result| result.contains("No such tool available: Bash")),
        "{results:?}"
    );

    // 3. Two identical granted calls that need an answer, in one batch: one request, nothing runs.
    let send = ("mcp__crm__send_email", json!({ "to": "ana@example.com" }));
    set_calls(&script, vec![send.clone(), send.clone()]);
    ask_as(&cli, "ada", &ada_thread, "send it");
    assert_eq!(names_of(&crm_calls).len(), 1, "a held call never runs");
    let shown = pending_approvals(&gate, &bots, "ada", thread, Instant::now()).expect("listed");
    assert_eq!(shown.len(), 1, "two identical calls are one request");
    assert!(shown[0].arguments_text.contains("ana@example.com"));

    // 4. Approved, the same batch runs that call exactly once, although both copies raced for the approval.
    answer_approval(
        &gate,
        &bots,
        "ada",
        thread,
        &shown[0].id,
        Decision::Approve,
        Instant::now(),
    )
    .expect("approved");
    ask_as(&cli, "ada", &ada_thread, "send it now");
    let sent: Vec<String> = names_of(&crm_calls)
        .into_iter()
        .filter(|name| name == "send_email")
        .collect();
    assert_eq!(sent.len(), 1, "the approved call ran exactly once");

    // 5. Without the gate, a protected turn starts none of its servers, so nothing of it can run.
    let ungated = ClaudeCli::new(bots.clone(), home.clone());
    ungated.attach_policy(Arc::clone(&approvals));
    ungated.attach_confidential(Arc::clone(&grants));
    set_call(&script, "mcp__crm__get_contact", json!({ "id": "1" }));
    ungated.ask_streaming(
        &SessionKey::of("ada", &ada_thread),
        "look up contact 1 without the gate",
        &mut |_| {},
    );
    assert_eq!(
        names_of(&crm_calls).len(),
        2,
        "an ungated protected turn reaches no granted server"
    );

    // 6. A bot with no grant runs as it did before: its ordinary server answers.
    set_call(&script, "mcp__notes__get_contact", json!({ "id": "3" }));
    let plain = ask_as(&cli, "bia", "t1", "note 3");
    assert!(plain.ok, "{}", plain.text);
    assert_eq!(names_of(&notes_calls), ["get_contact"]);

    // 7. Revoking the grant returns ada to the open mode. The answer rule is a different thing and still holds
    // send_email; the server runs its other tools as an ordinary server.
    grants.revoke("ada", "crm").expect("revoked");
    assert!(!cli.plan_of("ada").confidential);
    set_call(&script, "mcp__crm__get_contact", json!({ "id": "1" }));
    ask_as(&cli, "ada", &ada_thread, "look up contact 1 again");
    assert_eq!(
        names_of(&crm_calls).len(),
        3,
        "an ordinary server runs its tools again"
    );
    set_calls(&script, vec![send.clone()]);
    ask_as(&cli, "ada", &ada_thread, "send it after revoking");
    let sent_again: Vec<String> = names_of(&crm_calls)
        .into_iter()
        .filter(|name| name == "send_email")
        .collect();
    assert_eq!(
        sent_again.len(),
        1,
        "the answer rule still holds send_email after revoking the grant"
    );
}

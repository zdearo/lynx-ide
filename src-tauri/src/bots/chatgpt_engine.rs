//! ChatGPT plan models and replies through the public Sign in with ChatGPT endpoints.
//! The caller owns the OAuth session and the only local functions the bot may invoke.

use std::collections::HashSet;
use std::io::{self, BufRead, BufReader, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::claude_cli::ClaudeAnswer;
use super::model_catalog::ModelOption;

const MODELS_URL: &str = "https://api.openai.com/v1/models";
const RESPONSES_URL: &str = "https://api.openai.com/v1/responses";
const MODELS_TIMEOUT: Duration = Duration::from_secs(15);
const TURN_TIMEOUT: Duration = Duration::from_secs(180);
const CANCEL_POLL: Duration = Duration::from_millis(50);
// The account catalog can include large per-model metadata even though Lynx
// displays only the slug, name and description. Still bound decompressed bytes.
const MAX_CATALOG_BYTES: usize = 4 * 1024 * 1024;
const MAX_ERROR_BYTES: usize = 8 * 1024;
const MAX_STREAM_BYTES: usize = 8 * 1024 * 1024;
const MAX_EVENT_BYTES: usize = 2 * 1024 * 1024;
const MAX_REPLAY_BYTES: usize = 1024 * 1024;
const MAX_REPLY_BYTES: usize = 256 * 1024;
const MAX_TOOL_OUTPUT_BYTES: usize = 32 * 1024;
const MAX_TOOL_ARGUMENT_BYTES: usize = 32 * 1024;
const MAX_TOOL_ROUNDS: usize = 8;
const MAX_TOOL_CALLS: usize = 16;
const TOOL_NAMESPACE: &str = "lynx";

type InvokeTool<'a> = dyn FnMut(&str, &Value) -> Result<String, String> + 'a;
type Stream = Receiver<Result<Event, String>>;

pub(super) struct ResponseTools<'a> {
    pub definitions: Vec<Value>,
    pub invoke: &'a mut InvokeTool<'a>,
}

pub(super) fn list_models(access_token: &str) -> Result<Vec<ModelOption>, String> {
    list_models_at(MODELS_URL, access_token)
}

fn list_models_at(url: &str, access_token: &str) -> Result<Vec<ModelOption>, String> {
    let response = agent(MODELS_TIMEOUT)
        .get(url)
        .header("Authorization", format!("Bearer {access_token}").as_str())
        .header("Accept", "application/json")
        .call()
        .map_err(network_error)?;
    let mut response = checked(response)?;
    let request_id = safe_request_id(response.headers()).map(str::to_owned);
    read_model_catalog(response.body_mut().as_reader()).map_err(|error| match request_id {
        Some(id) => format!("{error} (request {id})"),
        None => error,
    })
}

fn read_model_catalog(reader: impl Read) -> Result<Vec<ModelOption>, String> {
    let bytes = read_limited(reader, MAX_CATALOG_BYTES).map_err(catalog_read_error)?;
    let payload = serde_json::from_slice(&bytes)
        .map_err(|_| "ChatGPT returned an unreadable model catalog.".to_owned())?;
    parse_models(&payload)
}

fn parse_models(payload: &Value) -> Result<Vec<ModelOption>, String> {
    let rows = payload["models"]
        .as_array()
        .ok_or_else(|| "ChatGPT did not return the account's model catalog.".to_owned())?;
    let mut seen = HashSet::new();
    Ok(rows
        .iter()
        .filter_map(|row| {
            if row["visibility"].as_str() != Some("list") {
                return None;
            }
            let id = row["slug"].as_str()?.trim();
            let name = row["display_name"].as_str()?.trim();
            if id.is_empty() || name.is_empty() || !seen.insert(id) {
                return None;
            }
            Some(ModelOption {
                id: id.to_owned(),
                name: name.to_owned(),
                description: row["description"]
                    .as_str()
                    .map(str::trim)
                    .filter(|text| !text.is_empty())
                    .map(str::to_owned),
                efforts: Vec::new(),
            })
        })
        .collect())
}

pub(super) fn answer(
    access_token: &str,
    model: &str,
    instructions: &str,
    content: (&str, Option<&str>),
    cancel: &AtomicBool,
    on_text: &mut dyn FnMut(&str),
    tools: Option<&mut ResponseTools<'_>>,
) -> ClaudeAnswer {
    let mut reply = Reply::new(on_text);
    let result = run_turn(
        &Turn {
            model,
            instructions,
            message: content.0,
            image: content.1,
            cancel,
        },
        &mut reply,
        tools,
        |request, timeout| start_stream(RESPONSES_URL, access_token, request, timeout),
    );
    match result {
        Ok(()) => ClaudeAnswer {
            ok: true,
            text: reply.text,
            stopped: false,
        },
        Err(TurnError::Stopped) => ClaudeAnswer {
            ok: true,
            text: reply.text,
            stopped: true,
        },
        Err(TurnError::Failed(text)) => ClaudeAnswer {
            ok: false,
            text,
            stopped: false,
        },
    }
}

struct Turn<'a> {
    model: &'a str,
    instructions: &'a str,
    message: &'a str,
    image: Option<&'a str>,
    cancel: &'a AtomicBool,
}

enum TurnError {
    Stopped,
    Failed(String),
}

impl From<String> for TurnError {
    fn from(value: String) -> Self {
        Self::Failed(value)
    }
}

fn stopped(flag: &AtomicBool) -> Result<(), TurnError> {
    if flag.load(Ordering::Acquire) {
        Err(TurnError::Stopped)
    } else {
        Ok(())
    }
}

struct Reply<'a> {
    text: String,
    on_text: &'a mut dyn FnMut(&str),
}

impl<'a> Reply<'a> {
    fn new(on_text: &'a mut dyn FnMut(&str)) -> Self {
        Self {
            text: String::new(),
            on_text,
        }
    }

    fn push(&mut self, delta: &str) -> Result<(), TurnError> {
        if self.text.len() + delta.len() > MAX_REPLY_BYTES {
            return Err("The ChatGPT reply exceeded the local size limit."
                .to_owned()
                .into());
        }
        self.text.push_str(delta);
        (self.on_text)(delta);
        Ok(())
    }
}

fn run_turn(
    turn: &Turn<'_>,
    reply: &mut Reply<'_>,
    mut tools: Option<&mut ResponseTools<'_>>,
    start: impl Fn(Vec<u8>, Duration) -> Result<Stream, String>,
) -> Result<(), TurnError> {
    let available = tools
        .as_ref()
        .map_or_else(Vec::new, |tools| namespaced_tools(&tools.definitions));
    let mut input = vec![user_message(turn.message, turn.image)];
    let mut invoked = HashSet::new();
    let deadline = Instant::now() + TURN_TIMEOUT;

    for round in 0..=MAX_TOOL_ROUNDS {
        stopped(turn.cancel)?;
        let timeout = deadline.saturating_duration_since(Instant::now());
        if timeout.is_zero() {
            return Err("ChatGPT did not answer in time.".to_owned().into());
        }

        let body = request_body(turn, &input, &available);
        let payload = serde_json::to_vec(&body)
            .map_err(|_| "Could not prepare the ChatGPT request.".to_owned())?;
        if payload.len().saturating_sub(turn.image.map_or(0, str::len)) > MAX_REPLAY_BYTES {
            return Err("The ChatGPT turn exceeded the local context limit."
                .to_owned()
                .into());
        }

        let stream = start(payload, timeout)?;
        let output = collect(&stream, deadline, turn.cancel, reply)?;
        stopped(turn.cancel)?;
        let calls = output
            .iter()
            .filter(|item| item["type"].as_str() == Some("function_call"))
            .collect::<Vec<_>>();
        if calls.is_empty() {
            return if reply.text.trim().is_empty() {
                Err("ChatGPT did not return a reply.".to_owned().into())
            } else {
                Ok(())
            };
        }
        if round == MAX_TOOL_ROUNDS || invoked.len() + calls.len() > MAX_TOOL_CALLS {
            return Err("The ChatGPT turn reached its local tool-call limit."
                .to_owned()
                .into());
        }
        let tools = tools
            .as_deref_mut()
            .ok_or_else(|| "ChatGPT requested a tool this bot does not have.".to_owned())?;

        // Check the entire batch before invoking a tool. Unfinished streams never get this far.
        let calls = calls
            .into_iter()
            .map(|call| validated_call(call, &available, &mut invoked))
            .collect::<Result<Vec<_>, _>>()?;
        let mut results = Vec::new();
        for (name, call_id, arguments) in calls {
            stopped(turn.cancel)?;
            if Instant::now() >= deadline {
                return Err("ChatGPT did not finish the tool round in time."
                    .to_owned()
                    .into());
            }
            let step = super::bot_activity::tool_started(name);
            let result = (tools.invoke)(name, &arguments);
            let ok = result.as_ref().is_ok_and(|text| {
                serde_json::from_str::<Value>(text).map_or(true, |value| {
                    value.get("ok").and_then(Value::as_bool) != Some(false)
                        && value.get("isError").and_then(Value::as_bool) != Some(true)
                })
            });
            super::bot_activity::tool_finished(step, ok);
            let result =
                result.unwrap_or_else(|error| json!({"ok": false, "error": error}).to_string());
            results.push(json!({
                "type": "function_call_output",
                "call_id": call_id,
                "output": limited_tool_output(result),
            }));
        }
        stopped(turn.cancel)?;
        input.extend(output.into_iter().filter_map(replay_item));
        input.extend(results);
    }
    Err("The ChatGPT turn reached its local tool-call limit."
        .to_owned()
        .into())
}

fn user_message(text: &str, image: Option<&str>) -> Value {
    match image {
        Some(data) => json!({
            "role": "user",
            "content": [
                { "type": "input_text", "text": text },
                { "type": "input_image", "image_url": format!("data:image/png;base64,{data}"), "detail": "auto" }
            ],
        }),
        None => json!({"role": "user", "content": text}),
    }
}

fn request_body(turn: &Turn<'_>, input: &[Value], tools: &[Value]) -> Value {
    let mut body = json!({
        "model": turn.model,
        "instructions": turn.instructions,
        "input": input,
        "store": false,
        "stream": true,
    });
    if !tools.is_empty() {
        body["tools"] = json!([{
            "type": "namespace",
            "name": TOOL_NAMESPACE,
            "description": "Lynx bot tools. The app enforces the bot's existing permissions.",
            "tools": tools,
        }]);
        body["parallel_tool_calls"] = json!(false);
    }
    body
}

fn namespaced_tools(definitions: &[Value]) -> Vec<Value> {
    let mut seen = HashSet::new();
    definitions
        .iter()
        .filter_map(|definition| {
            let name = definition["name"].as_str()?;
            if !(name.starts_with("bot_")
                || name.starts_with("lynx_")
                || name.starts_with("browser_"))
                || !name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
                || !seen.insert(name)
                || !definition["inputSchema"].is_object()
            {
                return None;
            }
            Some(json!({
                "type": "function",
                "name": name,
                "description": definition["description"].as_str().unwrap_or(""),
                "parameters": definition["inputSchema"],
                "strict": false,
            }))
        })
        .collect()
}

fn validated_call<'a>(
    call: &'a Value,
    available: &[Value],
    invoked: &mut HashSet<String>,
) -> Result<(&'a str, &'a str, Value), String> {
    let name = call["name"]
        .as_str()
        .ok_or_else(|| "ChatGPT sent an unnamed function call.".to_owned())?;
    if call["namespace"].as_str() != Some(TOOL_NAMESPACE)
        || (!call["caller"].is_null() && call["caller"]["type"].as_str() != Some("direct"))
        || !available
            .iter()
            .any(|tool| tool["name"].as_str() == Some(name))
    {
        return Err("ChatGPT requested a tool this bot does not have.".to_owned());
    }
    if !call["status"].is_null() && call["status"].as_str() != Some("completed") {
        return Err("ChatGPT returned an unfinished function call.".to_owned());
    }
    let call_id = call["call_id"]
        .as_str()
        .filter(|id| !id.is_empty() && id.len() <= 128)
        .ok_or_else(|| "ChatGPT returned a function call without a valid ID.".to_owned())?;
    if !invoked.insert(call_id.to_owned()) {
        return Err("ChatGPT repeated a function call ID.".to_owned());
    }
    let arguments = call["arguments"]
        .as_str()
        .filter(|raw| raw.len() <= MAX_TOOL_ARGUMENT_BYTES)
        .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
        .filter(Value::is_object)
        .ok_or_else(|| "ChatGPT sent invalid function arguments.".to_owned())?;
    Ok((name, call_id, arguments))
}

fn replay_item(mut item: Value) -> Option<Value> {
    match item["type"].as_str()? {
        "message" | "function_call" => {}
        "reasoning" if item["encrypted_content"].as_str().is_some() => {}
        _ => return None,
    }
    item.as_object_mut()?.remove("created_by");
    Some(item)
}

fn limited_tool_output(mut text: String) -> String {
    if text.len() > MAX_TOOL_OUTPUT_BYTES {
        let mut end = MAX_TOOL_OUTPUT_BYTES;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push_str("\n[Lynx truncated this tool result.]");
    }
    text
}

enum Event {
    Delta(String),
    Completed(Vec<Value>),
}

fn collect(
    stream: &Stream,
    deadline: Instant,
    cancel: &AtomicBool,
    reply: &mut Reply<'_>,
) -> Result<Vec<Value>, TurnError> {
    let round_start = reply.text.len();
    let mut streamed = String::new();
    loop {
        stopped(cancel)?;
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err("ChatGPT did not answer in time.".to_owned().into());
        }
        let event = match stream.recv_timeout(remaining.min(CANCEL_POLL)) {
            Ok(event) => event?,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => {
                return Err("The ChatGPT response ended before it completed."
                    .to_owned()
                    .into());
            }
        };
        stopped(cancel)?;
        match event {
            Event::Delta(delta) => {
                reply.push(&delta)?;
                streamed.push_str(&delta);
            }
            Event::Completed(output) => {
                let final_text = completed_text(&output);
                match final_text.strip_prefix(&streamed) {
                    Some(rest) if !rest.is_empty() => reply.push(rest)?,
                    None if !final_text.is_empty() => {
                        // The completed response replaces the live preview if it differs.
                        if round_start + final_text.len() > MAX_REPLY_BYTES {
                            return Err("The ChatGPT reply exceeded the local size limit."
                                .to_owned()
                                .into());
                        }
                        reply.text.truncate(round_start);
                        reply.text.push_str(&final_text);
                    }
                    _ => {}
                }
                return Ok(output);
            }
        }
    }
}

fn completed_text(output: &[Value]) -> String {
    output
        .iter()
        .filter(|item| item["type"].as_str() == Some("message"))
        .flat_map(|item| item["content"].as_array().into_iter().flatten())
        .filter_map(|part| match part["type"].as_str() {
            Some("output_text") => part["text"].as_str(),
            Some("refusal") => part["refusal"].as_str(),
            _ => None,
        })
        .collect()
}

fn start_stream(
    url: &str,
    access_token: &str,
    request: Vec<u8>,
    timeout: Duration,
) -> Result<Stream, String> {
    let (send, receive) = mpsc::sync_channel(8);
    let url = url.to_owned();
    let access_token = access_token.to_owned();
    // The worker owns the socket so Stop can detach from a quiet stream without waiting on I/O.
    std::thread::Builder::new()
        .name("chatgpt-response".to_owned())
        .spawn(move || {
            let result = open_stream(&url, &access_token, &request, timeout, |event| {
                send.send(Ok(event)).is_ok()
            });
            if let Err(error) = result {
                let _ = send.send(Err(error));
            }
        })
        .map_err(|_| "Could not start the ChatGPT response stream.".to_owned())?;
    Ok(receive)
}

fn open_stream(
    url: &str,
    access_token: &str,
    request: &[u8],
    timeout: Duration,
    emit: impl FnMut(Event) -> bool,
) -> Result<(), String> {
    let response = agent(timeout)
        .post(url)
        .header("Authorization", format!("Bearer {access_token}").as_str())
        .header("Content-Type", "application/json")
        .header("Accept", "text/event-stream")
        .send(request)
        .map_err(network_error)?;
    let mut response = checked(response)?;
    stream_sse(response.body_mut().as_reader(), emit)
}

fn stream_sse(reader: impl Read, mut emit: impl FnMut(Event) -> bool) -> Result<(), String> {
    let mut input = BufReader::new(reader.take((MAX_STREAM_BYTES + 1) as u64));
    let mut line = Vec::new();
    let mut data = Vec::new();
    let mut read = 0;
    loop {
        line.clear();
        let length = input
            .read_until(b'\n', &mut line)
            .map_err(|_| "Could not read the ChatGPT response stream.".to_owned())?;
        if length == 0 {
            return Err("The ChatGPT response ended before it completed.".to_owned());
        }
        read += length;
        if read > MAX_STREAM_BYTES || length > MAX_EVENT_BYTES {
            return Err("The ChatGPT response stream exceeded the local size limit.".to_owned());
        }
        let line = line.strip_suffix(b"\n").unwrap_or(&line);
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() {
            if !data.is_empty() {
                let parsed = parse_event(&data)?;
                data.clear();
                if let Some(event) = parsed {
                    let final_event = matches!(&event, Event::Completed(_));
                    if !emit(event) || final_event {
                        return Ok(());
                    }
                }
            }
        } else if let Some(field) = line.strip_prefix(b"data:") {
            let field = field.strip_prefix(b" ").unwrap_or(field);
            if data.len() + field.len() + 1 > MAX_EVENT_BYTES {
                return Err("A ChatGPT stream event exceeded the local size limit.".to_owned());
            }
            if !data.is_empty() {
                data.push(b'\n');
            }
            data.extend_from_slice(field);
        }
    }
}

fn parse_event(data: &[u8]) -> Result<Option<Event>, String> {
    if data == b"[DONE]" {
        return Err("The ChatGPT response ended before it completed.".to_owned());
    }
    let mut value = serde_json::from_slice::<Value>(data)
        .map_err(|_| "ChatGPT returned an unreadable stream event.".to_owned())?;
    match value["type"].as_str() {
        Some("response.output_text.delta" | "response.refusal.delta") => {
            let delta = value["delta"]
                .as_str()
                .ok_or_else(|| "ChatGPT returned a stream event without text.".to_owned())?;
            Ok(Some(Event::Delta(delta.to_owned())))
        }
        Some("response.completed") => {
            if let Some(status) = value["response"]["status"].as_str()
                && status != "completed"
            {
                return Err("ChatGPT did not complete the response.".to_owned());
            }
            match value["response"]["output"].take() {
                Value::Array(output) => Ok(Some(Event::Completed(output))),
                _ => Err("ChatGPT completed the response without output.".to_owned()),
            }
        }
        Some("response.failed" | "response.incomplete" | "error") => {
            let code = value["response"]["error"]["code"]
                .as_str()
                .or_else(|| value["error"]["code"].as_str())
                .or_else(|| value["code"].as_str());
            Err(plan_error(code, None).to_owned())
        }
        // Inputs, reasoning and partial function-call arguments are never dispatched or displayed.
        _ => Ok(None),
    }
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .timeout_connect(Some(timeout.min(Duration::from_secs(8))))
        .timeout_recv_response(Some(timeout.min(Duration::from_secs(35))))
        .max_redirects(0)
        .http_status_as_error(false)
        .build()
        .new_agent()
}

fn checked(
    mut response: ureq::http::Response<ureq::Body>,
) -> Result<ureq::http::Response<ureq::Body>, String> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let request_id = safe_request_id(response.headers()).map(str::to_owned);
    let payload = read_limited(response.body_mut().as_reader(), MAX_ERROR_BYTES)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    // Do not use arbitrary error bodies/messages: they could repeat prompts, paths or credentials.
    let code = payload
        .as_ref()
        .and_then(|body| body["error"]["code"].as_str());
    let message = plan_error(code, Some(status.as_u16()));
    let details = request_id.map_or_else(String::new, |id| format!(", request {id}"));
    Err(format!("{message} (HTTP {status}{details})"))
}

fn safe_request_id(headers: &ureq::http::HeaderMap) -> Option<&str> {
    headers
        .get("x-request-id")
        .and_then(|header| header.to_str().ok())
        .filter(|id| {
            id.starts_with("req_")
                && id.len() <= 96
                && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        })
}

#[derive(Debug)]
enum BodyReadError {
    TooLarge,
    Read(io::ErrorKind),
}

fn read_limited(reader: impl Read, limit: usize) -> Result<Vec<u8>, BodyReadError> {
    let mut bytes = Vec::new();
    reader
        .take((limit + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|error| BodyReadError::Read(error.kind()))?;
    if bytes.len() > limit {
        return Err(BodyReadError::TooLarge);
    }
    Ok(bytes)
}

fn catalog_read_error(error: BodyReadError) -> String {
    match error {
        BodyReadError::TooLarge => "The ChatGPT model catalog exceeded Lynx's 4 MiB limit.",
        BodyReadError::Read(io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => {
            "The ChatGPT model catalog download timed out. Try Refresh models."
        }
        BodyReadError::Read(
            io::ErrorKind::UnexpectedEof
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionAborted,
        ) => "The ChatGPT model catalog download was interrupted. Try Refresh models.",
        BodyReadError::Read(_) => "Lynx could not finish reading the ChatGPT model catalog.",
    }
    .to_owned()
}

fn network_error(error: ureq::Error) -> String {
    match error {
        ureq::Error::Timeout(_) => "ChatGPT did not answer in time.",
        _ => "Could not connect to ChatGPT.",
    }
    .to_owned()
}

fn plan_error(code: Option<&str>, status: Option<u16>) -> &'static str {
    match (code, status) {
        (Some("subscription_sharing_user_not_eligible"), _) => {
            "This ChatGPT account or workspace cannot use its plan in Lynx."
        }
        (Some("subscription_sharing_usage_limit_exceeded"), _) => {
            "ChatGPT plan usage for Lynx is limited. Check Usage in ChatGPT settings."
        }
        (Some("subscription_sharing_usage_unavailable"), _) => {
            "ChatGPT could not check plan usage. Try again later."
        }
        (Some("subscription_sharing_unsupported_capability"), _) => {
            "This ChatGPT plan or model does not support something the bot requested."
        }
        (Some("model_not_found"), _) => {
            "This model is not available on the connected ChatGPT account. Refresh the bot's models."
        }
        (_, Some(401)) => {
            "The ChatGPT account no longer authorizes Lynx. Sign in again in Settings."
        }
        (_, Some(403)) => "ChatGPT did not allow this account or request.",
        (_, Some(429)) => "ChatGPT is limiting requests. Try again later.",
        (_, Some(500..=599)) => "ChatGPT is temporarily unavailable. Try again later.",
        _ => "ChatGPT could not complete the request.",
    }
}

#[cfg(test)]
#[path = "chatgpt_engine_tests.rs"]
mod tests;

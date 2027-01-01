//! A conversation with Codex over `codex app-server`, the protocol its own clients speak: JSON-RPC,
//! one message per line. One thread reads the process; requests and answers are written to its input.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread;

use serde_json::{Value, json};

use super::chat_session::{START_TIMEOUT, Sink, stop};
use super::claude_session::questions_of;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;

use super::ContextUsage;
use super::chat_session::{percent, tokens, tool_images};
use super::{ChatError, ChatEvent, FileChange, PermissionChoice, PromptImage, ToolActivity};
use super::{ChatMode, Prompt};
use crate::process::app_image_environment::clean_command;

const STDERR_LINES: usize = 5;
const INITIALIZE: u64 = 1;
const THREAD: u64 = 2;

/// A request of Codex waiting for the person.
struct Ask {
    id: Value,
    method: String,
    /// The permissions asked for, which allowing sends back.
    permissions: Value,
    /// The ids of a question's parts, which its answers are keyed by.
    questions: Vec<String>,
}

#[derive(Default)]
struct Shared {
    stdin: Mutex<Option<ChildStdin>>,
    pending: Mutex<HashMap<u32, Ask>>,
    busy: AtomicBool,
    cancelled: AtomicBool,
    thread_id: Mutex<String>,
    turn_id: Mutex<Option<String>>,
    model: Mutex<Option<String>>,
    effort: Mutex<Option<String>>,
    mode: Mutex<Option<ChatMode>>,
    requests: Mutex<u64>,
}

/// What the reading thread alone keeps.
#[derive(Default)]
struct Reading {
    next_permission: u32,
    /// Tools by item id: an approval names only the item.
    tools: HashMap<String, ToolActivity>,
}

pub struct CodexSession {
    shared: Arc<Shared>,
    child: Child,
}

impl CodexSession {
    /// Starts `command` (`codex app-server`) and opens a thread in `directory`, or takes up `resume`.
    pub fn start(
        mut command: Command,
        directory: PathBuf,
        resume: Option<String>,
        context: String,
        sink: impl Fn(ChatEvent) + Send + Sync + 'static,
    ) -> Result<Self, ChatError> {
        clean_command(&mut command);
        command
            .current_dir(&directory)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child = command.spawn()?;
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            stop(&mut child);
            return Err(ChatError::Start("no standard streams".to_owned()));
        };
        let shared = Arc::new(Shared {
            stdin: Mutex::new(Some(stdin)),
            requests: Mutex::new(THREAD),
            ..Shared::default()
        });
        // From here on, dropping the session stops the process.
        let session = Self {
            shared: shared.clone(),
            child,
        };

        let errors = Arc::new(Mutex::new(VecDeque::new()));
        let tail = errors.clone();
        let errors_reader = thread::Builder::new()
            .name("codex-chat-errors".to_owned())
            .spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    let mut tail = lock(&tail);
                    tail.push_back(line);
                    if tail.len() > STDERR_LINES {
                        tail.pop_front();
                    }
                }
            })?;

        // The user's own approval and sandbox settings apply; delegating is Lynx's job.
        // shortcut: the Lynx context replaces `developer_instructions` of the user's config.
        let mut open = json!({
            "cwd": directory,
            "developerInstructions": context,
            // `multi_agent` alone does not reach a model that names its own subagent version.
            "config": {
                "agents.enabled": false,
                "features.multi_agent": false,
                "features.multi_agent_v2": false,
            },
        });
        let open_method = match resume {
            Some(id) => {
                open["threadId"] = id.into();
                "thread/resume"
            }
            None => "thread/start",
        };

        let (ready, started) = mpsc::channel();
        let sink: Sink = Arc::new(sink);
        thread::Builder::new()
            .name("codex-chat".to_owned())
            .spawn(move || {
                let mut reading = Reading::default();
                let mut running = false;
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    let Ok(message) = serde_json::from_str::<Value>(&line) else {
                        continue;
                    };
                    if running {
                        shared.receive(&message, &mut reading, &sink);
                        continue;
                    }
                    let Some(id) = message["id"].as_u64() else {
                        continue;
                    };
                    if let Some(error) = message["error"]["message"].as_str() {
                        let _ = ready.send(Err(error.to_owned()));
                        return;
                    }
                    let asked = if id == INITIALIZE {
                        shared
                            .write(&json!({ "method": "initialized" }))
                            .and_then(|()| {
                                shared.write(
                                    &json!({ "id": THREAD, "method": open_method, "params": open }),
                                )
                            })
                    } else {
                        *lock(&shared.thread_id) = message["result"]["thread"]["id"]
                            .as_str()
                            .unwrap_or_default()
                            .to_owned();
                        running = true;
                        let _ = ready.send(Ok(()));
                        Ok(())
                    };
                    if asked.is_err() {
                        break;
                    }
                }
                let said = || lock(&errors).iter().cloned().collect::<Vec<_>>().join("\n");
                if !running {
                    // Stderr may still be unread when stdout closes.
                    let _ = errors_reader.join();
                    let _ = ready.send(Err(said()));
                } else if shared.busy.swap(false, Ordering::SeqCst) {
                    sink(ChatEvent::Failed { message: said() });
                }
                sink(ChatEvent::Closed);
            })?;

        session.shared.write(&json!({
            "id": INITIALIZE,
            "method": "initialize",
            "params": { "clientInfo": {
                "name": "lynx", "title": "Lynx", "version": env!("CARGO_PKG_VERSION"),
            } },
        }))?;
        match started.recv_timeout(START_TIMEOUT) {
            Ok(Ok(())) => Ok(session),
            Ok(Err(message)) => Err(ChatError::Start(message)),
            Err(error) => Err(ChatError::Start(error.to_string())),
        }
    }

    /// The thread's id, which resuming takes.
    pub fn session_id(&self) -> Option<String> {
        Some(lock(&self.shared.thread_id).clone()).filter(|id| !id.is_empty())
    }

    /// Model, effort and mode of the next turns; `None` keeps Codex's own.
    pub fn configure(&self, model: Option<&str>, effort: Option<&str>, mode: Option<ChatMode>) {
        *lock(&self.shared.mode) = mode;
        *lock(&self.shared.model) = model.map(str::to_owned);
        *lock(&self.shared.effort) = effort.map(str::to_owned);
    }

    pub fn prompt(&self, prompt: impl Into<Prompt>) -> Result<(), ChatError> {
        let prompt = prompt.into();
        if self.shared.busy.swap(true, Ordering::SeqCst) {
            return Err(ChatError::Busy);
        }
        self.shared.cancelled.store(false, Ordering::SeqCst);
        lock(&self.shared.turn_id).take();
        // Typed or from the context meter; Codex has a request of its own for it, run as a turn.
        if prompt.text.trim() == "/compact" && prompt.images.is_empty() {
            let thread = lock(&self.shared.thread_id).clone();
            return self
                .shared
                .request("thread/compact/start", json!({ "threadId": thread }));
        }
        let input: Vec<Value> = std::iter::once(
            json!({ "type": "text", "text": prompt.text, "text_elements": [] }),
        )
        .chain(prompt.images.into_iter().map(|image| {
            json!({ "type": "image", "url": format!("data:{};base64,{}", image.mime, image.data) })
        }))
        .collect();
        let mut turn = json!({
            "threadId": *lock(&self.shared.thread_id),
            "input": input,
            "model": *lock(&self.shared.model),
            "effort": *lock(&self.shared.effort),
        });
        if let Some(mode) = *lock(&self.shared.mode) {
            let (approval, sandbox) = match mode {
                ChatMode::All => ("never", json!({ "type": "dangerFullAccess" })),
                ChatMode::Ask => (
                    "untrusted",
                    json!({ "type": "readOnly", "networkAccess": false }),
                ),
                ChatMode::Plan => (
                    "never",
                    json!({ "type": "readOnly", "networkAccess": false }),
                ),
            };
            turn["approvalPolicy"] = approval.into();
            turn["sandboxPolicy"] = sandbox;
        }
        self.shared.request("turn/start", turn)
    }

    pub fn cancel(&self) -> Result<(), ChatError> {
        if !self.shared.busy.load(Ordering::SeqCst) {
            return Ok(());
        }
        self.shared.cancelled.store(true, Ordering::SeqCst);
        let open: Vec<Ask> = lock(&self.shared.pending)
            .drain()
            .map(|(_, ask)| ask)
            .collect();
        for ask in open {
            self.shared.decide(&ask, "cancel")?;
        }
        self.shared.interrupt()
    }

    /// Answers a question: the picks for each of its parts, in the order asked.
    pub fn reply(&self, question: u32, answers: Vec<Vec<String>>) -> Result<(), ChatError> {
        let ask = lock(&self.shared.pending)
            .remove(&question)
            .ok_or(ChatError::UnknownPermission)?;
        let answers: serde_json::Map<String, Value> = ask
            .questions
            .into_iter()
            .zip(answers)
            .map(|(id, picks)| (id, json!({ "answers": picks })))
            .collect();
        self.shared
            .write(&json!({ "id": ask.id, "result": { "answers": answers } }))
    }

    pub fn answer(&self, permission: u32, choice: String) -> Result<(), ChatError> {
        let ask = lock(&self.shared.pending)
            .remove(&permission)
            .ok_or(ChatError::UnknownPermission)?;
        self.shared.decide(&ask, &choice)
    }
}

impl Drop for CodexSession {
    fn drop(&mut self) {
        lock(&self.shared.stdin).take();
        stop(&mut self.child);
    }
}

impl Shared {
    fn write(&self, message: &Value) -> Result<(), ChatError> {
        let mut stdin = lock(&self.stdin);
        let stdin = stdin.as_mut().ok_or(ChatError::Closed)?;
        writeln!(stdin, "{message}")
            .and_then(|()| stdin.flush())
            .map_err(|_| ChatError::Closed)
    }

    fn request(&self, method: &str, params: Value) -> Result<(), ChatError> {
        let id = {
            let mut requests = lock(&self.requests);
            *requests += 1;
            *requests
        };
        self.write(&json!({ "id": id, "method": method, "params": params }))
    }

    /// Stops the running turn; before Codex names it, `turn/started` calls this again.
    fn interrupt(&self) -> Result<(), ChatError> {
        let Some(turn) = lock(&self.turn_id).clone() else {
            return Ok(());
        };
        let thread = lock(&self.thread_id).clone();
        self.request(
            "turn/interrupt",
            json!({ "threadId": thread, "turnId": turn }),
        )
    }

    /// `choice` is one of the ids offered with the request, or "cancel".
    fn decide(&self, ask: &Ask, choice: &str) -> Result<(), ChatError> {
        let allowed = matches!(choice, "allow" | "always");
        let result = match ask.method.as_str() {
            "item/permissions/requestApproval" => json!({
                "permissions": if allowed { ask.permissions.clone() } else { json!({}) },
                "scope": if choice == "always" { "session" } else { "turn" },
            }),
            "mcpServer/elicitation/request" => json!({
                "action": if allowed { "accept" } else { "decline" },
                "content": if allowed { json!({}) } else { Value::Null },
            }),
            _ => json!({ "decision": match choice {
                "allow" => "accept",
                "always" => "acceptForSession",
                "cancel" => "cancel",
                _ => "decline",
            } }),
        };
        self.write(&json!({ "id": ask.id, "result": result }))
    }

    fn receive(&self, message: &Value, reading: &mut Reading, sink: &Sink) {
        let method = message["method"].as_str();
        let params = &message["params"];
        // Threads of its own that Codex may open stay out of the conversation.
        if params["threadId"]
            .as_str()
            .is_some_and(|id| id != lock(&self.thread_id).as_str())
        {
            return;
        }
        match (method, message.get("id")) {
            (Some(method), Some(id)) => self.ask(method, id, params, reading, sink),
            (Some(method), None) => self.notice(method, params, reading, sink),
            (None, _) => {
                // Of the answers, only a refused turn matters.
                if let Some(error) = message["error"]["message"].as_str()
                    && lock(&self.turn_id).is_none()
                    && self.busy.swap(false, Ordering::SeqCst)
                {
                    sink(ChatEvent::Failed {
                        message: error.to_owned(),
                    });
                }
            }
        }
    }

    fn ask(&self, method: &str, id: &Value, params: &Value, reading: &mut Reading, sink: &Sink) {
        let item = params["itemId"].as_str().unwrap_or_default();
        let known = reading.tools.get(item).cloned();
        let named = |title: String| ToolActivity {
            id: item.to_owned(),
            title: Some(title),
            status: Some("pending".to_owned()),
            ..ToolActivity::default()
        };
        if method == "item/tool/requestUserInput" {
            let asked = &params["questions"];
            let questions = questions_of(asked);
            reading.next_permission += 1;
            lock(&self.pending).insert(
                reading.next_permission,
                Ask {
                    id: id.clone(),
                    method: method.to_owned(),
                    permissions: Value::Null,
                    questions: asked
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|q| q["id"].as_str().unwrap_or_default().to_owned())
                        .collect(),
                },
            );
            sink(ChatEvent::Question {
                id: reading.next_permission,
                questions,
            });
            return;
        }
        let reason = params["reason"].as_str().unwrap_or_default();
        let tool = match method {
            "item/commandExecution/requestApproval" => known.unwrap_or_else(|| {
                named(format!(
                    "shell: {}",
                    params["command"].as_str().unwrap_or(reason)
                ))
            }),
            "item/fileChange/requestApproval" => {
                known.unwrap_or_else(|| named(format!("edit: {reason}")))
            }
            "item/permissions/requestApproval" => named(format!("permissions: {reason}")),
            "mcpServer/elicitation/request" => named(format!(
                "{}: {}",
                params["serverName"].as_str().unwrap_or_default(),
                params["message"].as_str().unwrap_or_default()
            )),
            _ => {
                // Anything unanswered would hang the turn.
                let _ = self.write(&json!({
                    "id": id,
                    "error": { "code": -32601, "message": "not supported" },
                }));
                return;
            }
        };
        reading.next_permission += 1;
        let mut choices = vec![choice("allow", "Allow", "allow_once")];
        if method != "mcpServer/elicitation/request" {
            choices.push(choice("always", "Allow for this session", "allow_always"));
        }
        choices.push(choice("deny", "Deny", "reject_once"));
        lock(&self.pending).insert(
            reading.next_permission,
            Ask {
                id: id.clone(),
                method: method.to_owned(),
                permissions: params["permissions"].clone(),
                questions: Vec::new(),
            },
        );
        sink(ChatEvent::Permission {
            id: reading.next_permission,
            tool,
            choices,
        });
    }

    fn notice(&self, method: &str, params: &Value, reading: &mut Reading, sink: &Sink) {
        let delta = || params["delta"].as_str().filter(|text| !text.is_empty());
        match method {
            "item/agentMessage/delta" => {
                if let Some(text) = delta() {
                    sink(ChatEvent::Message {
                        text: text.to_owned(),
                    });
                }
            }
            "item/reasoning/summaryTextDelta" | "item/reasoning/textDelta" => {
                if let Some(text) = delta() {
                    sink(ChatEvent::Thought {
                        text: text.to_owned(),
                    });
                }
            }
            "item/reasoning/summaryPartAdded" => sink(ChatEvent::Thought {
                text: "\n\n".to_owned(),
            }),
            "item/started" | "item/completed" => {
                if let Some(tool) = tool_call(&params["item"]) {
                    reading.tools.insert(tool.id.clone(), tool.clone());
                    sink(ChatEvent::Tool(tool));
                }
            }
            "thread/tokenUsage/updated" => {
                if let Some(usage) = usage_of(&params["tokenUsage"]) {
                    sink(ChatEvent::Usage(usage));
                }
            }
            "turn/started" => {
                *lock(&self.turn_id) = params["turn"]["id"].as_str().map(str::to_owned);
                if self.cancelled.load(Ordering::SeqCst) {
                    let _ = self.interrupt();
                }
            }
            "turn/completed" => {
                self.busy.store(false, Ordering::SeqCst);
                lock(&self.pending).clear();
                reading.tools.clear();
                let cancelled = self.cancelled.swap(false, Ordering::SeqCst);
                let turn = &params["turn"];
                sink(match turn["status"].as_str() {
                    Some("failed") if !cancelled => ChatEvent::Failed {
                        message: turn["error"]["message"]
                            .as_str()
                            .unwrap_or_default()
                            .to_owned(),
                    },
                    status => ChatEvent::TurnEnded {
                        stop_reason: if cancelled || status == Some("interrupted") {
                            "cancelled"
                        } else {
                            "end_turn"
                        }
                        .to_owned(),
                    },
                });
            }
            _ => {}
        }
    }
}

/// What the last request held is what the context holds now.
fn usage_of(usage: &Value) -> Option<ContextUsage> {
    let last = &usage["last"];
    let count = |key: &str| last[key].as_u64().unwrap_or_default();
    Some(ContextUsage {
        used: tokens(last["totalTokens"].as_u64()?),
        size: tokens(usage["modelContextWindow"].as_u64()?),
        cache_hit: percent(count("cachedInputTokens"), count("inputTokens")),
        categories: Vec::new(),
    })
}

/// The items of a turn that are tool calls; text and reasoning arrive as deltas.
fn tool_call(item: &Value) -> Option<ToolActivity> {
    let text = |key: &str| item[key].as_str().unwrap_or_default();
    let mut diffs = Vec::new();
    let mut images = Vec::new();
    let title = match text("type") {
        "commandExecution" => format!("shell: {}", text("command")),
        "fileChange" => {
            diffs = item["changes"]
                .as_array()
                .into_iter()
                .flatten()
                .map(file_change)
                .collect();
            let paths: Vec<_> = diffs.iter().map(|change| change.path.as_str()).collect();
            format!("edit: {}", paths.join(", "))
        }
        "mcpToolCall" => {
            images = tool_images(
                item["result"]["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|part| {
                        (part["type"] == "image")
                            .then(|| part["mimeType"].as_str().zip(part["data"].as_str()))
                            .flatten()
                    }),
            );
            format!("{}: {}", text("server"), text("tool"))
        }
        "imageView" => {
            images = viewed_image(text("path")).into_iter().collect();
            format!("view: {}", text("path"))
        }
        "dynamicToolCall" => text("tool").to_owned(),
        "webSearch" => format!("web search: {}", text("query")),
        _ => return None,
    };
    let status = match text("status") {
        _ if text("type") == "imageView" => "completed",
        "completed" => "completed",
        "failed" | "declined" => "failed",
        _ => "in_progress",
    };
    Some(ToolActivity {
        id: text("id").to_owned(),
        title: Some(title),
        kind: None,
        status: Some(status.to_owned()),
        diffs,
        images,
    })
}

/// The file Codex opened to look at, which it names without sending.
fn viewed_image(path: &str) -> Option<PromptImage> {
    let path = std::path::Path::new(path);
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    let mime = match extension.as_str() {
        "jpg" | "jpeg" => "image/jpeg".to_owned(),
        other => format!("image/{other}"),
    };
    let small = std::fs::metadata(path).is_ok_and(|file| file.is_file() && file.len() <= 5_000_000);
    let data = STANDARD.encode(small.then(|| std::fs::read(path).ok()).flatten()?);
    PromptImage::accepted(&mime, &data)
}

/// Codex gives a new or deleted file whole, and an edited one as a unified diff.
fn file_change(change: &Value) -> FileChange {
    let path = change["path"].as_str().unwrap_or_default().to_owned();
    let diff = change["diff"].as_str().unwrap_or_default();
    let (old_text, new_text) = match change["kind"]["type"].as_str() {
        Some("add") => (None, diff.to_owned()),
        Some("delete") => (Some(diff.to_owned()), String::new()),
        _ => {
            let side = |mark: char| {
                diff.lines()
                    .filter(|line| !line.starts_with("@@"))
                    .filter_map(|line| line.strip_prefix(mark).or(line.strip_prefix(' ')))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            (Some(side('-')), side('+'))
        }
    };
    FileChange {
        path,
        old_text,
        new_text,
    }
}

fn choice(id: &str, name: &str, kind: &str) -> PermissionChoice {
    PermissionChoice {
        id: id.to_owned(),
        name: name.to_owned(),
        kind: kind.to_owned(),
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(all(test, unix))]
mod tests {
    use std::time::Duration;

    use super::*;

    /// Opens a thread, then edits a file after asking, and ends the turn with what it was answered.
    const FAKE: &str = r#"
        read -r initialize
        echo '{"id":1,"result":{}}'
        read -r initialized
        read -r thread
        case "$thread" in *'"agents.enabled":false'*) ;; *) exit 1 ;; esac
        echo '{"id":2,"result":{"thread":{"id":"th"}}}'
        read -r turn
        echo '{"method":"turn/started","params":{"threadId":"th","turn":{"id":"tu"}}}'
        echo '{"method":"item/agentMessage/delta","params":{"threadId":"other","delta":"not ours"}}'
        echo '{"method":"item/agentMessage/delta","params":{"threadId":"th","delta":"hi"}}'
        printf '%s\n' '{"method":"item/started","params":{"threadId":"th","item":{"type":"fileChange","id":"f","status":"inProgress","changes":[{"path":"a.rs","kind":{"type":"update"},"diff":"@@ -1 +1 @@\n keep\n-a\n+b\n"}]}}}'
        echo '{"id":"r1","method":"item/fileChange/requestApproval","params":{"threadId":"th","itemId":"f"}}'
        read -r answer
        case "$answer" in *'"decision":"accept"'*) status=completed ;; *) status=failed ;; esac
        echo "{\"method\":\"turn/completed\",\"params\":{\"threadId\":\"th\",\"turn\":{\"status\":\"$status\",\"error\":{\"message\":\"denied\"}}}}"
        read -r rest
    "#;

    #[test]
    fn streams_asks_and_ends_the_turn_with_the_answer() {
        let (sent, events) = mpsc::channel();
        let mut command = Command::new("sh");
        command.args(["-c", FAKE]);
        let session = CodexSession::start(
            command,
            PathBuf::from("/"),
            None,
            String::new(),
            move |event| {
                let _ = sent.send(event);
            },
        )
        .unwrap();
        assert_eq!(session.session_id().as_deref(), Some("th"));
        let next = || events.recv_timeout(Duration::from_secs(5)).unwrap();

        session.prompt("go".to_owned()).unwrap();
        assert!(matches!(
            session.prompt("again".to_owned()),
            Err(ChatError::Busy)
        ));
        assert_eq!(
            next(),
            ChatEvent::Message {
                text: "hi".to_owned()
            }
        );
        let ChatEvent::Tool(tool) = next() else {
            panic!("no tool");
        };
        assert_eq!(tool.diffs[0].old_text.as_deref(), Some("keep\na"));
        assert_eq!(tool.diffs[0].new_text, "keep\nb");
        let ChatEvent::Permission { id, tool, choices } = next() else {
            panic!("no permission");
        };
        assert_eq!(tool.title.as_deref(), Some("edit: a.rs"));
        assert_eq!(choices.len(), 3);
        session.answer(id, "allow".to_owned()).unwrap();
        assert_eq!(
            next(),
            ChatEvent::TurnEnded {
                stop_reason: "end_turn".to_owned()
            }
        );
    }

    /// Needs a logged-in `codex`: `cargo test -p lynx-core real_codex -- --ignored --nocapture`.
    #[test]
    #[ignore = "uses the user's Codex plan"]
    fn real_codex_edits_and_resumes() {
        let folder = tempfile::tempdir().unwrap();
        let (sent, events) = mpsc::channel();
        let start = |resume: Option<String>| {
            let sent = sent.clone();
            let mut command = Command::new("codex");
            command.arg("app-server");
            let session = CodexSession::start(
                command,
                folder.path().to_owned(),
                resume,
                String::new(),
                move |event| {
                    let _ = sent.send(event);
                },
            )
            .unwrap();
            session.configure(None, Some("low"), None);
            session
        };
        let turn = |session: &CodexSession, text: &str| {
            session.prompt(text.to_owned()).unwrap();
            let mut said = String::new();
            loop {
                let event = events.recv_timeout(Duration::from_secs(120)).unwrap();
                println!("{event:?}");
                match event {
                    ChatEvent::Message { text } => said.push_str(&text),
                    ChatEvent::Permission { id, .. } => {
                        session.answer(id, "allow".to_owned()).unwrap();
                    }
                    ChatEvent::TurnEnded { .. } => return said,
                    ChatEvent::Failed { message } => panic!("{message}"),
                    _ => {}
                }
            }
        };
        let session = start(None);
        turn(
            &session,
            "The code word is PINEAPPLE. Create a file ok.txt containing ok, using apply_patch.",
        );
        assert!(folder.path().join("ok.txt").exists());
        let id = session.session_id();
        drop(session);
        while events.recv_timeout(Duration::from_secs(5)) != Ok(ChatEvent::Closed) {}
        let said = turn(&start(id), "What is the code word? No tools.");
        assert!(said.contains("PINEAPPLE"), "{said}");
    }
}

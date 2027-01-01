//! A conversation with Claude Code over its own `stream-json` protocol, with no adapter in between.
//! One thread reads the process; prompts, cancels and permission answers are written to its input.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread;

use serde_json::{Value, json};

use super::chat_session::{START_TIMEOUT, Sink, stop};
use super::chat_session::{percent, tokens, tool_images};
use super::{ChatError, ChatEvent, FileChange, PermissionChoice, ToolActivity};
use super::{ContextCategory, ContextUsage};
use super::{Prompt, Question, QuestionOption};
use crate::process::app_image_environment::clean_command;

/// The flags that turn the CLI into the protocol; a caller adds its own around them.
pub const PROTOCOL_ARGUMENTS: [&str; 9] = [
    "-p",
    "--input-format",
    "stream-json",
    "--output-format",
    "stream-json",
    "--verbose",
    "--include-partial-messages",
    "--permission-prompt-tool",
    "stdio",
];

const STDERR_LINES: usize = 5;
const CONTEXT: &str = "context";

struct Ask {
    request_id: String,
    input: Value,
    suggestions: Value,
    /// The texts of an `AskUserQuestion`, which its answers are keyed by.
    questions: Vec<String>,
}

#[derive(Default)]
struct Shared {
    stdin: Mutex<Option<ChildStdin>>,
    pending: Mutex<HashMap<u32, Ask>>,
    busy: AtomicBool,
    cancelled: AtomicBool,
    session_id: Mutex<Option<String>>,
}

pub struct ClaudeSession {
    shared: Arc<Shared>,
    child: Child,
}

impl ClaudeSession {
    /// Starts `command` (the `claude` program with `PROTOCOL_ARGUMENTS`) in `directory`.
    pub fn start(
        mut command: Command,
        directory: PathBuf,
        sink: impl Fn(ChatEvent) + Send + Sync + 'static,
    ) -> Result<Self, ChatError> {
        clean_command(&mut command);
        command
            .current_dir(directory)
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
            .name("claude-chat-errors".to_owned())
            .spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    let mut tail = lock(&tail);
                    tail.push_back(line);
                    if tail.len() > STDERR_LINES {
                        tail.pop_front();
                    }
                }
            })?;

        let (ready, started) = mpsc::channel();
        let sink: Sink = Arc::new(sink);
        thread::Builder::new()
            .name("claude-chat".to_owned())
            .spawn(move || {
                let mut next_permission = 0;
                let mut running = false;
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    let Ok(message) = serde_json::from_str::<Value>(&line) else {
                        continue;
                    };
                    if message["type"] == "control_response" && !running {
                        running = true;
                        let _ = ready.send(Ok(()));
                        continue;
                    }
                    shared.receive(&message, &mut next_permission, &sink);
                }
                if !running {
                    // Stderr may still be unread when stdout closes.
                    let _ = errors_reader.join();
                    let said = lock(&errors).iter().cloned().collect::<Vec<_>>();
                    let _ = ready.send(Err(said.join("\n")));
                } else if shared.busy.swap(false, Ordering::SeqCst) {
                    let said = lock(&errors).iter().cloned().collect::<Vec<_>>();
                    sink(ChatEvent::Failed {
                        message: said.join("\n"),
                    });
                }
                sink(ChatEvent::Closed);
            })?;

        session.shared.write(&json!({
            "type": "control_request",
            "request_id": "initialize",
            "request": { "subtype": "initialize", "hooks": null },
        }))?;
        match started.recv_timeout(START_TIMEOUT) {
            Ok(Ok(())) => Ok(session),
            Ok(Err(message)) => Err(ChatError::Start(message)),
            Err(error) => Err(ChatError::Start(error.to_string())),
        }
    }

    /// The conversation's id, which `--resume` takes; none before the first turn starts.
    pub fn session_id(&self) -> Option<String> {
        lock(&self.shared.session_id).clone()
    }

    pub fn prompt(&self, prompt: impl Into<Prompt>) -> Result<(), ChatError> {
        let prompt = prompt.into();
        if self.shared.busy.swap(true, Ordering::SeqCst) {
            return Err(ChatError::Busy);
        }
        self.shared.cancelled.store(false, Ordering::SeqCst);
        self.shared.write(&json!({
            "type": "user",
            "message": { "role": "user", "content": content(prompt) },
            "parent_tool_use_id": null,
            "session_id": "",
        }))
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
            self.shared.respond(
                &ask.request_id,
                &json!({ "behavior": "deny", "message": "The user stopped the turn." }),
            )?;
        }
        self.shared.write(&json!({
            "type": "control_request",
            "request_id": "interrupt",
            "request": { "subtype": "interrupt" },
        }))
    }

    /// Answers a question: the picks for each of its parts, in the order asked.
    pub fn reply(&self, question: u32, answers: Vec<Vec<String>>) -> Result<(), ChatError> {
        let ask = lock(&self.shared.pending)
            .remove(&question)
            .ok_or(ChatError::UnknownPermission)?;
        let mut input = ask.input;
        input["answers"] = ask
            .questions
            .into_iter()
            .zip(answers)
            .map(|(question, picks)| (question, Value::from(picks.join(", "))))
            .collect::<serde_json::Map<_, _>>()
            .into();
        self.shared.respond(
            &ask.request_id,
            &json!({ "behavior": "allow", "updatedInput": input }),
        )
    }

    pub fn answer(&self, permission: u32, choice: String) -> Result<(), ChatError> {
        let ask = lock(&self.shared.pending)
            .remove(&permission)
            .ok_or(ChatError::UnknownPermission)?;
        let response = match choice.as_str() {
            "allow" => json!({ "behavior": "allow", "updatedInput": ask.input }),
            "always" => json!({
                "behavior": "allow",
                "updatedInput": ask.input,
                "updatedPermissions": ask.suggestions,
            }),
            _ => json!({ "behavior": "deny", "message": "The user denied this." }),
        };
        self.shared.respond(&ask.request_id, &response)
    }
}

impl Drop for ClaudeSession {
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

    fn respond(&self, request_id: &str, response: &Value) -> Result<(), ChatError> {
        self.write(&json!({
            "type": "control_response",
            "response": { "subtype": "success", "request_id": request_id, "response": response },
        }))
    }

    fn receive(&self, message: &Value, next_permission: &mut u32, sink: &Sink) {
        if let Some(id) = message["session_id"].as_str().filter(|id| !id.is_empty()) {
            *lock(&self.session_id) = Some(id.to_owned());
        }
        match message["type"].as_str() {
            Some("control_request") => {
                let request = &message["request"];
                let request_id = message["request_id"].as_str().unwrap_or_default();
                if request["subtype"] != "can_use_tool" {
                    // Anything unanswered would hang the turn.
                    let _ = self.write(&json!({
                        "type": "control_response",
                        "response": { "subtype": "error", "request_id": request_id, "error": "not supported" },
                    }));
                    return;
                }
                *next_permission += 1;
                if request["tool_name"] == "AskUserQuestion" {
                    let questions = questions_of(&request["input"]["questions"]);
                    lock(&self.pending).insert(
                        *next_permission,
                        Ask {
                            request_id: request_id.to_owned(),
                            input: request["input"].clone(),
                            suggestions: Value::Null,
                            questions: questions.iter().map(|q| q.question.clone()).collect(),
                        },
                    );
                    sink(ChatEvent::Question {
                        id: *next_permission,
                        questions,
                    });
                    return;
                }
                let suggestions = request["permission_suggestions"].clone();
                let mut choices = vec![choice("allow", "Allow", "allow_once")];
                if suggestions.as_array().is_some_and(|all| !all.is_empty()) {
                    choices.push(choice("always", "Always allow", "allow_always"));
                }
                choices.push(choice("deny", "Deny", "reject_once"));
                lock(&self.pending).insert(
                    *next_permission,
                    Ask {
                        request_id: request_id.to_owned(),
                        input: request["input"].clone(),
                        suggestions,
                        questions: Vec::new(),
                    },
                );
                sink(ChatEvent::Permission {
                    id: *next_permission,
                    tool: tool_call(
                        &request["tool_use_id"],
                        &request["tool_name"],
                        &request["input"],
                    ),
                    choices,
                });
            }
            Some("control_response") => {
                let response = &message["response"];
                if response["request_id"] == CONTEXT
                    && let Some(usage) = usage_of(&response["response"])
                {
                    sink(ChatEvent::Usage(usage));
                }
            }
            Some("result") => {
                // Asked after every turn; the answer comes as a `control_response`.
                let _ = self.write(&json!({
                    "type": "control_request",
                    "request_id": CONTEXT,
                    "request": { "subtype": "get_context_usage" },
                }));
                self.busy.store(false, Ordering::SeqCst);
                lock(&self.pending).clear();
                sink(if self.cancelled.swap(false, Ordering::SeqCst) {
                    ChatEvent::TurnEnded {
                        stop_reason: "cancelled".to_owned(),
                    }
                } else if message["is_error"] == true {
                    ChatEvent::Failed {
                        message: message["result"]
                            .as_str()
                            .or(message["subtype"].as_str())
                            .unwrap_or_default()
                            .to_owned(),
                    }
                } else {
                    ChatEvent::TurnEnded {
                        stop_reason: "end_turn".to_owned(),
                    }
                });
            }
            Some("system") => match message["subtype"].as_str() {
                Some("background_tasks_changed") => sink(ChatEvent::Background {
                    tasks: message["tasks"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|task| task["description"].as_str().unwrap_or_default().to_owned())
                        .collect(),
                }),
                // A turn of its own: no prompt had marked the session busy.
                Some("init") if !self.busy.swap(true, Ordering::SeqCst) => {
                    sink(ChatEvent::TurnStarted);
                }
                _ => {}
            },
            _ => events_of(message).into_iter().for_each(|event| sink(event)),
        }
    }
}

/// The answer to `get_context_usage`; deferred tools and free space are not in the context.
fn usage_of(response: &Value) -> Option<ContextUsage> {
    let count = |value: &Value| value.as_u64().unwrap_or_default();
    let last = &response["apiUsage"];
    let read = count(&last["cache_read_input_tokens"]);
    let input = read + count(&last["input_tokens"]) + count(&last["cache_creation_input_tokens"]);
    Some(ContextUsage {
        used: tokens(response["totalTokens"].as_u64()?),
        size: tokens(response["maxTokens"].as_u64()?),
        cache_hit: percent(read, input),
        categories: response["categories"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|category| category["kind"] == "used")
            .map(|category| ContextCategory {
                name: category["name"].as_str().unwrap_or_default().to_owned(),
                tokens: tokens(count(&category["tokens"])),
            })
            .filter(|category| category.tokens > 0)
            .collect(),
    })
}

/// Plain text stays a string; images make it a list of blocks.
fn content(prompt: Prompt) -> Value {
    if prompt.images.is_empty() {
        return prompt.text.into();
    }
    let images = prompt.images.into_iter().map(|image| {
        json!({ "type": "image", "source": {
            "type": "base64", "media_type": image.mime, "data": image.data,
        } })
    });
    images
        .chain([json!({ "type": "text", "text": prompt.text })])
        .collect()
}

/// The questions of Claude's and Codex's question tools, which share this shape.
pub(super) fn questions_of(list: &Value) -> Vec<Question> {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    list.as_array()
        .into_iter()
        .flatten()
        .map(|question| Question {
            question: text(&question["question"]),
            header: text(&question["header"]),
            multiple: question["multiSelect"] == true,
            options: question["options"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|option| QuestionOption {
                    label: text(&option["label"]),
                    description: text(&option["description"]),
                })
                .collect(),
        })
        .collect()
}

/// What the screen shows of one line: streamed text, tool calls and their results.
fn events_of(message: &Value) -> Vec<ChatEvent> {
    // A subagent's own traffic stays out of the conversation.
    if !message["parent_tool_use_id"].is_null() {
        return Vec::new();
    }
    let blocks = || {
        message["message"]["content"]
            .as_array()
            .into_iter()
            .flatten()
    };
    match message["type"].as_str() {
        Some("stream_event") => {
            let delta = &message["event"]["delta"];
            let text = |key: &str| delta[key].as_str().filter(|t| !t.is_empty());
            match delta["type"].as_str() {
                Some("text_delta") => text("text")
                    .map(|t| ChatEvent::Message { text: t.to_owned() })
                    .into_iter()
                    .collect(),
                Some("thinking_delta") => text("thinking")
                    .map(|t| ChatEvent::Thought { text: t.to_owned() })
                    .into_iter()
                    .collect(),
                _ => Vec::new(),
            }
        }
        Some("assistant") => blocks()
            .filter(|block| block["type"] == "tool_use")
            .map(|block| ChatEvent::Tool(tool_call(&block["id"], &block["name"], &block["input"])))
            .collect(),
        Some("user") => blocks()
            .filter(|block| block["type"] == "tool_result")
            .map(|block| {
                let status = if block["is_error"] == true {
                    "failed"
                } else {
                    "completed"
                };
                ChatEvent::Tool(ToolActivity {
                    id: block["tool_use_id"].as_str().unwrap_or_default().to_owned(),
                    title: None,
                    kind: None,
                    status: Some(status.to_owned()),
                    diffs: Vec::new(),
                    images: tool_images(
                        block["content"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|part| {
                                let source = &part["source"];
                                (part["type"] == "image")
                                    .then(|| {
                                        source["media_type"].as_str().zip(source["data"].as_str())
                                    })
                                    .flatten()
                            }),
                    ),
                })
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn tool_call(id: &Value, name: &Value, input: &Value) -> ToolActivity {
    let text = |key: &str| input[key].as_str().map(str::to_owned);
    let name = name.as_str().unwrap_or_default();
    let detail = text("command")
        .or_else(|| text("file_path"))
        .or_else(|| text("pattern"))
        .or_else(|| text("url"))
        .or_else(|| text("description"));
    let change = match name {
        "Edit" => text("new_string").map(|new| (text("old_string"), new)),
        "Write" => text("content").map(|new| (None, new)),
        _ => None,
    };
    ToolActivity {
        id: id.as_str().unwrap_or_default().to_owned(),
        title: Some(match detail {
            Some(detail) => format!("{name}: {detail}"),
            None => name.to_owned(),
        }),
        kind: None,
        status: Some("in_progress".to_owned()),
        diffs: change
            .zip(text("file_path"))
            .map(|((old_text, new_text), path)| FileChange {
                path,
                old_text,
                new_text,
            })
            .into_iter()
            .collect(),
        images: Vec::new(),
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

    /// Asks one permission per prompt and ends the turn with what it was answered.
    const FAKE: &str = r#"
        read -r init
        echo '{"type":"control_response","response":{"subtype":"success","request_id":"initialize"}}'
        read -r prompt
        echo '{"type":"stream_event","parent_tool_use_id":null,"event":{"delta":{"type":"text_delta","text":"hi"}}}'
        echo '{"type":"control_request","request_id":"r1","request":{"subtype":"can_use_tool","tool_name":"Edit","tool_use_id":"t1","input":{"file_path":"a.rs","old_string":"a","new_string":"b"}}}'
        read -r answer
        case "$answer" in *'"behavior":"allow"'*) error=false ;; *) error=true ;; esac
        echo "{\"type\":\"result\",\"is_error\":$error,\"result\":\"denied\"}"
        read -r rest
    "#;

    #[test]
    fn context_usage_counts_what_is_used() {
        let usage = usage_of(&json!({
            "totalTokens": 30, "maxTokens": 100,
            "apiUsage": { "input_tokens": 1, "cache_creation_input_tokens": 1, "cache_read_input_tokens": 8 },
            "categories": [
                { "name": "System prompt", "tokens": 30, "kind": "used" },
                { "name": "MCP tools (deferred)", "tokens": 9, "kind": "deferred" },
            ],
        }))
        .unwrap();
        assert_eq!(
            (usage.used, usage.size, usage.cache_hit),
            (30, 100, Some(80))
        );
        assert_eq!(usage.categories.len(), 1);
    }

    #[test]
    fn an_image_a_tool_returns_is_kept() {
        let events = events_of(&json!({ "type": "user", "message": { "content": [{
            "type": "tool_result",
            "tool_use_id": "t",
            "content": [
                { "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": "aGk=" } },
                { "type": "image", "source": { "type": "base64", "media_type": "image/svg+xml", "data": "aGk=" } },
            ],
        }] } }));
        assert!(matches!(&events[..], [ChatEvent::Tool(tool)] if tool.images.len() == 1));
    }

    #[test]
    fn streams_asks_and_ends_the_turn_with_the_answer() {
        let (sent, events) = mpsc::channel();
        let mut command = Command::new("sh");
        command.args(["-c", FAKE]);
        let session = ClaudeSession::start(command, PathBuf::from("/"), move |event| {
            let _ = sent.send(event);
        })
        .unwrap();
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
        let ChatEvent::Permission { id, tool, choices } = next() else {
            panic!("no permission");
        };
        assert_eq!(tool.title.as_deref(), Some("Edit: a.rs"));
        assert_eq!(tool.diffs[0].new_text, "b");
        assert_eq!(choices.len(), 2);
        session.answer(id, "allow".to_owned()).unwrap();
        assert_eq!(
            next(),
            ChatEvent::TurnEnded {
                stop_reason: "end_turn".to_owned()
            }
        );
    }

    #[test]
    fn says_what_runs_in_the_background_and_when_it_wakes_by_itself() {
        let fake = r#"
            read -r init
            echo '{"type":"control_response","response":{"subtype":"success","request_id":"initialize"}}'
            read -r prompt
            echo '{"type":"system","subtype":"init"}'
            echo '{"type":"system","subtype":"background_tasks_changed","tasks":[{"description":"bun dev"}]}'
            echo '{"type":"result"}'
            echo '{"type":"system","subtype":"background_tasks_changed","tasks":[]}'
            echo '{"type":"system","subtype":"init"}'
            read -r rest
        "#;
        let (sent, events) = mpsc::channel();
        let mut command = Command::new("sh");
        command.args(["-c", fake]);
        let session = ClaudeSession::start(command, PathBuf::from("/"), move |event| {
            let _ = sent.send(event);
        })
        .unwrap();
        session.prompt("go".to_owned()).unwrap();
        let next = || events.recv_timeout(Duration::from_secs(5)).unwrap();
        let tasks = |names: &[&str]| ChatEvent::Background {
            tasks: names.iter().map(|name| (*name).to_owned()).collect(),
        };
        assert_eq!(next(), tasks(&["bun dev"]));
        assert!(matches!(next(), ChatEvent::TurnEnded { .. }));
        assert_eq!(next(), tasks(&[]));
        assert_eq!(next(), ChatEvent::TurnStarted);
    }

    #[test]
    fn a_question_is_answered_by_the_text_it_asked() {
        let fake = r#"
            read -r init
            echo '{"type":"control_response","response":{"subtype":"success","request_id":"initialize"}}'
            read -r prompt
            echo '{"type":"control_request","request_id":"q","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","input":{"questions":[{"question":"Which?","header":"Pick","multiSelect":true,"options":[{"label":"a","description":""}]}]}}}'
            read -r answer
            case "$answer" in *'"answers":{"Which?":"a, mine"}'*) error=false ;; *) error=true ;; esac
            echo "{\"type\":\"result\",\"is_error\":$error,\"result\":\"wrong\"}"
            read -r rest
        "#;
        let (sent, events) = mpsc::channel();
        let mut command = Command::new("sh");
        command.args(["-c", fake]);
        let session = ClaudeSession::start(command, PathBuf::from("/"), move |event| {
            let _ = sent.send(event);
        })
        .unwrap();
        let next = || events.recv_timeout(Duration::from_secs(5)).unwrap();

        session.prompt("go".to_owned()).unwrap();
        let ChatEvent::Question { id, questions } = next() else {
            panic!("no question");
        };
        assert!(questions[0].multiple);
        session
            .reply(id, vec![vec!["a".to_owned(), "mine".to_owned()]])
            .unwrap();
        assert_eq!(
            next(),
            ChatEvent::TurnEnded {
                stop_reason: "end_turn".to_owned()
            }
        );
    }

    #[test]
    fn a_program_that_fails_to_start_says_why() {
        let mut command = Command::new("sh");
        command.args(["-c", "read -r init; echo 'not logged in' >&2"]);
        let error = ClaudeSession::start(command, PathBuf::from("/"), |_| {})
            .err()
            .unwrap();
        assert!(error.to_string().contains("not logged in"), "{error}");
    }

    /// Needs a logged-in `claude`: `cargo test -p lynx-core real_claude -- --ignored --nocapture`.
    #[test]
    #[ignore = "uses the user's Claude plan"]
    fn real_claude_asks_before_writing() {
        let folder = tempfile::tempdir().unwrap();
        let (sent, events) = mpsc::channel();
        let mut command = Command::new("claude");
        command.args(PROTOCOL_ARGUMENTS).args([
            "--model",
            "haiku",
            "--setting-sources",
            "project",
            "--permission-mode",
            "default",
            "--no-session-persistence",
        ]);
        let session = ClaudeSession::start(command, folder.path().to_owned(), move |event| {
            let _ = sent.send(event);
        })
        .unwrap();
        session
            .prompt("Create a file named ok.txt containing ok, with the Write tool.".to_owned())
            .unwrap();
        loop {
            let event = events.recv_timeout(Duration::from_secs(90)).unwrap();
            println!("{event:?}");
            match event {
                ChatEvent::Permission { id, .. } => {
                    session.answer(id, "allow".to_owned()).unwrap();
                }
                ChatEvent::TurnEnded { .. } => break,
                ChatEvent::Failed { message } => panic!("{message}"),
                _ => {}
            }
        }
        assert!(folder.path().join("ok.txt").exists());
    }

    /// The question tool has to reach the person even when nothing else asks, and an image has to
    /// be read. `cargo test -p lynx-core real_claude_full_access -- --ignored --nocapture`.
    #[test]
    #[ignore = "uses the user's Claude plan"]
    fn real_claude_full_access_still_asks_questions_and_reads_images() {
        use base64::Engine;
        use base64::engine::general_purpose::STANDARD;

        let folder = tempfile::tempdir().unwrap();
        let (sent, events) = mpsc::channel();
        let mut command = Command::new("claude");
        command.args(PROTOCOL_ARGUMENTS).args([
            "--model",
            "haiku",
            "--setting-sources",
            "project",
            "--permission-mode",
            "bypassPermissions",
            "--no-session-persistence",
        ]);
        let session = ClaudeSession::start(command, folder.path().to_owned(), move |event| {
            let _ = sent.send(event);
        })
        .unwrap();
        // A 8x8 red square.
        let red = "iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAIAAABLbSncAAAAEklEQVR4nGP4z8CAFWEXHbQSACj/P8Fu7N9hAAAAAElFTkSuQmCC";
        let image = crate::chat::PromptImage {
            mime: "image/png".to_owned(),
            data: red.to_owned(),
        };
        session
            .prompt(crate::chat::Prompt {
                text:
                    "What colour is this image? Then use AskUserQuestion to ask me whether I like \
                       it (options Yes and No), and repeat my answer."
                        .to_owned(),
                images: vec![image],
            })
            .unwrap();
        let mut said = String::new();
        let mut asked = false;
        loop {
            let event = events.recv_timeout(Duration::from_secs(90)).unwrap();
            println!("{event:?}");
            match event {
                ChatEvent::Question { id, .. } => {
                    asked = true;
                    session.reply(id, vec![vec!["Yes".to_owned()]]).unwrap();
                }
                ChatEvent::Message { text } => said.push_str(&text),
                ChatEvent::TurnEnded { .. } => break,
                ChatEvent::Failed { message } => panic!("{message}"),
                _ => {}
            }
        }
        assert!(asked, "no question: {said}");
        // A file it opens comes back as a picture of the tool, not only as words.
        std::fs::write(
            folder.path().join("shot.png"),
            STANDARD.decode(red).unwrap(),
        )
        .unwrap();
        session
            .prompt("Open shot.png with the Read tool.".to_owned())
            .unwrap();
        let mut seen = 0;
        loop {
            match events.recv_timeout(Duration::from_secs(90)).unwrap() {
                ChatEvent::Tool(tool) => seen += tool.images.len(),
                ChatEvent::TurnEnded { .. } => break,
                ChatEvent::Failed { message } => panic!("{message}"),
                _ => {}
            }
        }
        assert_eq!(seen, 1);
        assert!(
            said.to_lowercase().contains("red") && said.contains("like"),
            "{said}"
        );
    }
}

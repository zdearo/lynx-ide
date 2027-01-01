//! One agent process, one conversation. A thread drives the protocol; callers only send commands.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread;
use std::time::Duration;

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::schema::{
    CancelNotification, ContentBlock, ImageContent, InitializeRequest, NewSessionRequest,
    PromptRequest, RequestPermissionOutcome, RequestPermissionRequest, RequestPermissionResponse,
    ResumeSessionRequest, SelectedPermissionOutcome, SessionConfigOptionValue, SessionId,
    SessionNotification, SessionUpdate, SetSessionConfigOptionRequest, TextContent,
    ToolCallContent,
};
use agent_client_protocol::{Agent, ByteStreams, Client, ConnectTo, Responder, V1};
use futures::StreamExt;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use futures::future::{Either, select};
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::process::app_image_environment::clean_command;

pub(super) const START_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ChatEvent {
    Message {
        text: String,
    },
    Thought {
        text: String,
    },
    Tool(ToolActivity),
    Permission {
        id: u32,
        tool: ToolActivity,
        choices: Vec<PermissionChoice>,
    },
    /// The agent asks the person to pick before it goes on.
    Question {
        id: u32,
        questions: Vec<Question>,
    },
    /// In a room with several bots: what follows is this one's.
    Speaker {
        bot: String,
    },
    /// A private message between two bots, without its words: `bot` is the one whose conversation
    /// this is, `peer` the other one, `sent` whether `bot` wrote it.
    Private {
        bot: String,
        peer: String,
        sent: bool,
    },
    /// Something went wrong that does not end the turn, as one member of a room failing.
    Error {
        text: String,
    },
    /// The agent began a turn nobody asked for, as when a background task it left ends.
    TurnStarted,
    /// What the agent has running in the background now, by description; empty when nothing.
    Background {
        tasks: Vec<String>,
    },
    TurnEnded {
        stop_reason: String,
    },
    /// How full the agent's context is, as it last said.
    Usage(ContextUsage),
    Failed {
        message: String,
    },
    /// The agent is gone; the session takes no more commands.
    Closed,
}

/// Tokens in the context window, and what they are where the agent tells.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ContextUsage {
    pub used: u32,
    pub size: u32,
    /// Percent of the last request's input that the provider had cached.
    pub cache_hit: Option<u8>,
    pub categories: Vec<ContextCategory>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ContextCategory {
    pub name: String,
    pub tokens: u32,
}

pub(super) fn percent(part: u64, whole: u64) -> Option<u8> {
    (whole > 0).then(|| (part.min(whole) * 100 / whole) as u8)
}

pub(super) fn tokens(count: u64) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// A tool call, or an update to one: absent fields keep their last value.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ToolActivity {
    pub id: String,
    pub title: Option<String>,
    pub kind: Option<String>,
    pub status: Option<String>,
    pub diffs: Vec<FileChange>,
    /// What the tool gave back to look at, such as a screenshot or an image it opened.
    #[serde(default)]
    pub images: Vec<PromptImage>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FileChange {
    pub path: String,
    pub old_text: Option<String>,
    pub new_text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PermissionChoice {
    pub id: String,
    pub name: String,
    /// `allow_once`, `allow_always`, `reject_once` or `reject_always`.
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub question: String,
    /// A word or two that name it.
    pub header: String,
    pub options: Vec<QuestionOption>,
    /// Whether several options may be picked.
    pub multiple: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct QuestionOption {
    pub label: String,
    pub description: String,
}

/// How much the agent may do without asking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ChatMode {
    /// Reads and proposes; changes nothing.
    Plan,
    Ask,
    /// Everything is allowed, the YOLO of the terminals.
    All,
}

/// A message to the agent.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Prompt {
    pub text: String,
    pub images: Vec<PromptImage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PromptImage {
    pub mime: String,
    /// Base64, as every protocol takes it.
    pub data: String,
}

/// About 5 MB of file, the most the agents' APIs take.
const MAX_IMAGE_BASE64: usize = 7_000_000;
const MAX_TOOL_IMAGES: usize = 4;

impl PromptImage {
    /// The image, if it is one a webview and the agents both take.
    pub fn accepted(mime: &str, data: &str) -> Option<Self> {
        let known = matches!(
            mime,
            "image/png" | "image/jpeg" | "image/webp" | "image/gif"
        );
        (known
            && data.len() <= MAX_IMAGE_BASE64
            && data
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"+/=".contains(&byte)))
        .then(|| Self {
            mime: mime.to_owned(),
            data: data.to_owned(),
        })
    }
}

/// The images among the content blocks a tool returned, each as `(mime, base64)`.
pub(super) fn tool_images<'a>(
    blocks: impl Iterator<Item = (&'a str, &'a str)>,
) -> Vec<PromptImage> {
    blocks
        .filter_map(|(mime, data)| PromptImage::accepted(mime, data))
        .take(MAX_TOOL_IMAGES)
        .collect()
}

impl From<String> for Prompt {
    fn from(text: String) -> Self {
        Self {
            text,
            images: Vec::new(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ChatError {
    #[error("could not start the agent: {0}")]
    Spawn(#[from] std::io::Error),
    #[error("the agent did not start a session: {0}")]
    Start(String),
    #[error("the agent is still answering")]
    Busy,
    #[error("the chat session is closed")]
    Closed,
    #[error("that request is no longer pending")]
    UnknownPermission,
    #[error("send up to 4 PNG, JPEG, WebP or GIF images of up to 5 MB each")]
    Images,
}

enum Order {
    Prompt(Prompt),
    Cancel,
    Configure(&'static str, String),
}

type Pending = Arc<Mutex<HashMap<u32, Responder<RequestPermissionResponse, V1>>>>;
pub(super) type Sink = Arc<dyn Fn(ChatEvent) + Send + Sync>;

pub struct ChatSession {
    orders: UnboundedSender<Order>,
    pending: Pending,
    busy: Arc<AtomicBool>,
    child: Option<Child>,
    id: String,
}

impl ChatSession {
    /// Starts `command` (for example `opencode acp`) and opens a conversation in `directory`,
    /// or takes up the one `resume` names, without its history being told again.
    pub fn start(
        mut command: Command,
        directory: PathBuf,
        resume: Option<String>,
        sink: impl Fn(ChatEvent) + Send + Sync + 'static,
    ) -> Result<Self, ChatError> {
        clean_command(&mut command);
        command
            .current_dir(&directory)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // shortcut: stderr is dropped, so a failed start says little; keep a tail when needed.
            .stderr(Stdio::null());
        // Its own group, so closing also stops the commands the agent left running.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child = command.spawn()?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            stop(&mut child);
            return Err(ChatError::Start("no standard streams".to_owned()));
        };
        let transport = ByteStreams::new(
            blocking::Unblock::new(stdin),
            blocking::Unblock::new(stdout),
        );
        match Self::connect(transport, directory, resume, sink) {
            Ok(mut session) => {
                session.child = Some(child);
                Ok(session)
            }
            Err(error) => {
                stop(&mut child);
                Err(error)
            }
        }
    }

    pub(super) fn connect(
        transport: impl ConnectTo<Client> + 'static,
        directory: PathBuf,
        resume: Option<String>,
        sink: impl Fn(ChatEvent) + Send + Sync + 'static,
    ) -> Result<Self, ChatError> {
        let (orders, received) = unbounded();
        let (ready, started) = mpsc::channel();
        let pending = Pending::default();
        let busy = Arc::new(AtomicBool::new(false));
        let sink: Sink = Arc::new(sink);
        let shared = (pending.clone(), busy.clone());

        thread::Builder::new()
            .name("acp-chat".to_owned())
            .spawn(move || {
                let (pending, busy) = shared;
                let result = async_io::block_on(drive(
                    transport,
                    directory,
                    resume,
                    received,
                    ready.clone(),
                    pending,
                    busy,
                    sink.clone(),
                ));
                if let Err(error) = result {
                    // Before the session exists the caller is waiting for this; after, the screen is.
                    let _ = ready.send(Err(error.to_string()));
                    sink(ChatEvent::Failed {
                        message: error.to_string(),
                    });
                }
                sink(ChatEvent::Closed);
            })?;

        match started.recv_timeout(START_TIMEOUT) {
            Ok(Ok(id)) => Ok(Self {
                id,
                orders,
                pending,
                busy,
                child: None,
            }),
            Ok(Err(message)) => Err(ChatError::Start(message)),
            Err(error) => Err(ChatError::Start(error.to_string())),
        }
    }

    /// The agent's own id of the conversation.
    pub fn session_id(&self) -> Option<String> {
        Some(self.id.clone())
    }

    pub fn prompt(&self, prompt: impl Into<Prompt>) -> Result<(), ChatError> {
        if self.busy.swap(true, Ordering::SeqCst) {
            return Err(ChatError::Busy);
        }
        self.send(Order::Prompt(prompt.into()))
    }

    /// Picks an option of the agent's, such as its model. One it refuses is logged and left as it was.
    pub fn configure(&self, option: &'static str, value: Option<&str>) -> Result<(), ChatError> {
        match value {
            Some(value) => self.send(Order::Configure(option, value.to_owned())),
            None => Ok(()),
        }
    }

    /// Asks the agent to stop the turn. One that ignores it is stopped by dropping the session.
    pub fn cancel(&self) -> Result<(), ChatError> {
        self.send(Order::Cancel)
    }

    pub fn answer(&self, permission: u32, choice: String) -> Result<(), ChatError> {
        let responder = lock(&self.pending)
            .remove(&permission)
            .ok_or(ChatError::UnknownPermission)?;
        responder
            .respond(RequestPermissionResponse::new(
                RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(choice)),
            ))
            .map_err(|_| ChatError::Closed)
    }

    fn send(&self, order: Order) -> Result<(), ChatError> {
        self.orders
            .unbounded_send(order)
            .map_err(|_| ChatError::Closed)
    }
}

impl Drop for ChatSession {
    fn drop(&mut self) {
        self.orders.close_channel();
        if let Some(child) = &mut self.child {
            stop(child);
        }
    }
}

pub(super) fn stop(child: &mut Child) {
    // An exited process may have had its id reused, so it gets no signal.
    if matches!(child.try_wait(), Ok(None)) {
        #[cfg(unix)]
        if let Some(group) = i32::try_from(child.id())
            .ok()
            .and_then(rustix::process::Pid::from_raw)
        {
            let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
        }
        // shortcut: on Windows only the agent dies, not what it started; use a job object there.
        let _ = child.kill();
    }
    let _ = child.wait();
}

fn lock(
    pending: &Pending,
) -> std::sync::MutexGuard<'_, HashMap<u32, Responder<RequestPermissionResponse, V1>>> {
    pending.lock().unwrap_or_else(PoisonError::into_inner)
}

#[allow(clippy::too_many_arguments)]
async fn drive(
    transport: impl ConnectTo<Client> + 'static,
    directory: PathBuf,
    resume: Option<String>,
    mut orders: UnboundedReceiver<Order>,
    ready: mpsc::Sender<Result<String, String>>,
    pending: Pending,
    busy: Arc<AtomicBool>,
    sink: Sink,
) -> Result<(), agent_client_protocol::Error> {
    let updates = sink.clone();
    let asks = (sink.clone(), pending.clone());
    let mut next_permission = 0;

    Client
        .v1()
        .on_receive_notification(
            async move |notification: SessionNotification, _| {
                if let Some(event) = event_from(notification.update) {
                    updates(event);
                }
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .on_receive_request(
            async move |request: RequestPermissionRequest, responder, _| {
                let (sink, pending) = &asks;
                next_permission += 1;
                let call = request.tool_call;
                let tool = ToolActivity {
                    id: call.tool_call_id.to_string(),
                    title: call.fields.title,
                    kind: call.fields.kind.and_then(name),
                    status: call.fields.status.and_then(name),
                    diffs: diffs(call.fields.content.unwrap_or_default()),
                    images: Vec::new(),
                };
                let choices = request
                    .options
                    .into_iter()
                    .map(|option| PermissionChoice {
                        id: option.option_id.to_string(),
                        name: option.name,
                        kind: name(option.kind).unwrap_or_default(),
                    })
                    .collect();
                lock(pending).insert(next_permission, responder);
                sink(ChatEvent::Permission {
                    id: next_permission,
                    tool,
                    choices,
                });
                Ok(())
            },
            agent_client_protocol::on_receive_request!(),
        )
        .connect_with(transport, async move |connection: ConnectionTo<Agent>| {
            connection
                .send_request(InitializeRequest::new(ProtocolVersion::V1))
                .block_task()
                .await?;
            let session = match resume {
                Some(id) => {
                    let session = SessionId::new(id);
                    connection
                        .send_request(ResumeSessionRequest::new(session.clone(), directory))
                        .block_task()
                        .await?;
                    session
                }
                None => {
                    connection
                        .send_request(NewSessionRequest::new(directory))
                        .block_task()
                        .await?
                        .session_id
                }
            };
            let _ = ready.send(Ok(session.to_string()));

            // The crate does not end this closure when the agent goes away, so watch for it.
            let mut gone = std::pin::pin!(connection.incoming_closed());
            while let Either::Left((Some(order), _)) = select(orders.next(), &mut gone).await {
                match order {
                    Order::Prompt(prompt) => {
                        let (sink, busy) = (sink.clone(), busy.clone());
                        // Not awaited here: a cancel has to get through while the turn runs.
                        connection
                            .send_request(PromptRequest::new(
                                session.clone(),
                                std::iter::once(ContentBlock::Text(TextContent::new(prompt.text)))
                                    .chain(prompt.images.into_iter().map(|image| {
                                        ContentBlock::Image(ImageContent::new(
                                            image.data, image.mime,
                                        ))
                                    }))
                                    .collect::<Vec<_>>(),
                            ))
                            .on_receiving_result(async move |result| {
                                busy.store(false, Ordering::SeqCst);
                                sink(match result {
                                    Ok(response) => ChatEvent::TurnEnded {
                                        stop_reason: name(response.stop_reason).unwrap_or_default(),
                                    },
                                    Err(error) => ChatEvent::Failed {
                                        message: error.to_string(),
                                    },
                                });
                                Ok(())
                            })?;
                    }
                    Order::Configure(option, value) => {
                        // Awaited, so the prompt after it runs with the new value.
                        if let Err(error) = connection
                            .send_request(SetSessionConfigOptionRequest::new(
                                session.clone(),
                                option,
                                SessionConfigOptionValue::value_id(value),
                            ))
                            .block_task()
                            .await
                        {
                            log::warn!("the agent refused {option}: {error}");
                        }
                    }
                    Order::Cancel => {
                        connection.send_notification(CancelNotification::new(session.clone()))?;
                        // The protocol requires every open request to be answered as cancelled.
                        for (_, responder) in lock(&pending).drain() {
                            responder.respond(RequestPermissionResponse::new(
                                RequestPermissionOutcome::Cancelled,
                            ))?;
                        }
                    }
                }
            }
            Ok(())
        })
        .await
}

fn event_from(update: SessionUpdate) -> Option<ChatEvent> {
    match update {
        SessionUpdate::AgentMessageChunk(chunk) => {
            text_of(chunk.content).map(|text| ChatEvent::Message { text })
        }
        SessionUpdate::AgentThoughtChunk(chunk) => {
            text_of(chunk.content).map(|text| ChatEvent::Thought { text })
        }
        SessionUpdate::ToolCall(call) => Some(ChatEvent::Tool(ToolActivity {
            id: call.tool_call_id.to_string(),
            title: Some(call.title),
            kind: name(call.kind),
            status: name(call.status),
            images: images_of(&call.content),
            diffs: diffs(call.content),
        })),
        SessionUpdate::ToolCallUpdate(call) => {
            let content = call.fields.content.unwrap_or_default();
            Some(ChatEvent::Tool(ToolActivity {
                id: call.tool_call_id.to_string(),
                title: call.fields.title,
                kind: call.fields.kind.and_then(name),
                status: call.fields.status.and_then(name),
                images: images_of(&content),
                diffs: diffs(content),
            }))
        }
        SessionUpdate::UsageUpdate(usage) => Some(ChatEvent::Usage(ContextUsage {
            used: tokens(usage.used),
            size: tokens(usage.size),
            ..ContextUsage::default()
        })),
        _ => None,
    }
}

fn text_of(content: ContentBlock) -> Option<String> {
    match content {
        ContentBlock::Text(text) => Some(text.text),
        _ => None,
    }
}

fn images_of(content: &[ToolCallContent]) -> Vec<PromptImage> {
    tool_images(content.iter().filter_map(|item| match item {
        ToolCallContent::Content(block) => match &block.content {
            ContentBlock::Image(image) => Some((image.mime_type.as_str(), image.data.as_str())),
            _ => None,
        },
        _ => None,
    }))
}

fn diffs(content: Vec<ToolCallContent>) -> Vec<FileChange> {
    content
        .into_iter()
        .filter_map(|item| match item {
            ToolCallContent::Diff(diff) => Some(FileChange {
                path: diff.path.to_string_lossy().into_owned(),
                old_text: diff.old_text,
                new_text: diff.new_text,
            }),
            _ => None,
        })
        .collect()
}

/// The wire name of a protocol enum, such as `in_progress`.
fn name(value: impl Serialize) -> Option<String> {
    serde_json::to_value(value)
        .ok()?
        .as_str()
        .map(str::to_owned)
}

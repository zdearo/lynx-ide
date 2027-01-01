//! Two stdio peers exchange length-prefixed frames: a JSON header and, for byte streams, a raw
//! body that is never turned into JSON. Channel zero is reserved for control.

use std::io::{self, Read, Write};

use lynx_browser_protocol::remote::{ClientMessage, DaemonMessage};
use lynx_core::chat::chat_sessions::{ChatAgent, ChatChoice};
use lynx_core::chat::{ChatEvent, PromptImage};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::rpc::{Request, RpcFailure};

mod event_credit;
pub use event_credit::EventCredit;

pub const VERSION: u32 = 9;
/// Maximum number of unconsumed events on each terminal or tunnel channel.
pub const STREAM_WINDOW: usize = 32;
const MAX_FRAME: usize = 32 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum ProtocolError {
    #[error("remote stream: {0}")]
    Io(#[from] io::Error),
    #[error("remote frame: {0}")]
    Json(#[from] serde_json::Error),
    #[error("remote frame exceeds its size limit")]
    Size,
    #[error("invalid remote frame")]
    InvalidFrame,
    #[error("remote protocol version {received} is incompatible with {VERSION}")]
    Version { received: u32 },
}

#[derive(Deserialize, Serialize)]
pub struct Frame {
    pub channel: u32,
    pub seq: u64,
    pub ack: u64,
    pub body: Message,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", tag = "type", content = "data")]
pub enum Message {
    Hello {
        version: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        journal: Option<uuid::Uuid>,
    },
    Ping,
    Pong,
    Request {
        id: uuid::Uuid,
        request: Box<Request>,
    },
    Response(Result<Value, RpcFailure>),
    /// Server-push on a stream channel: worktree changes from the host watcher, and a
    /// terminal's snapshot, output and exit from the host's PTY daemon.
    Event(ServerEvent),
    /// Starts watching a worktree on the host; `WorktreeChanged` events follow on this channel.
    WatchSubscribe {
        path: String,
    },
    WatchStop,
    /// Returns one event slot after the desktop consumes a stream event.
    StreamCredit,
    /// Returns one upload slot after the server writes tunnel data to its local socket.
    TunnelCredit,
    /// Abandons a stream and wakes any producer waiting for credit.
    StreamAbort,
    /// Ends a stream whose event delivery could not continue.
    StreamFailed,
    /// Attaches to a terminal the host's PTY daemon runs; its events follow on this channel.
    /// `after_seq` is the last output batch the client already saw (0 for a fresh attach).
    TerminalAttach {
        session: String,
        after_seq: u32,
        cols: u16,
        rows: u16,
    },
    TerminalWrite {
        #[serde(skip)]
        data: String,
    },
    TerminalResize {
        cols: u16,
        rows: u16,
    },
    TerminalKill,
    TerminalDetach,
    /// Follows one of the host's conversations, starting its process when needed. Records
    /// after `after_seq` come as events on this channel.
    ChatAttach {
        session: String,
        after_seq: u64,
    },
    ChatCommand(Box<ChatCommand>),
    /// Opens a byte stream to this host's loopback `port`; `TunnelData` follows both ways
    /// on the same channel, and `TunnelClose` half-closes the client's side.
    TunnelOpen {
        port: u16,
    },
    TunnelData {
        #[serde(skip)]
        data: Vec<u8>,
    },
    TunnelClose,
    /// Opens a line to this host's browser; `Browser` messages follow both ways on the channel.
    BrowserAttach,
    Browser(Box<ClientMessage>),
    AgentToolReply {
        id: uuid::Uuid,
        result: Value,
    },
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", tag = "event", content = "data")]
pub enum ServerEvent {
    AgentHook {
        session: String,
        report: lynx_core::agents::hook_hub::HookReport,
    },
    AgentTool {
        session: String,
        id: uuid::Uuid,
        tool: String,
        arguments: Value,
    },
    WatchChanged {
        directories: Vec<String>,
        everything: bool,
        git: bool,
    },
    WatchError {
        message: String,
    },
    TerminalSnapshot {
        session: String,
        #[serde(skip)]
        data: String,
        last_seq: u32,
        pid: Option<u32>,
    },
    TerminalOutput {
        session: String,
        seq: u32,
        #[serde(skip)]
        data: String,
    },
    TerminalExit {
        session: String,
        code: Option<i32>,
    },
    TerminalError {
        session: String,
        message: String,
    },
    Chat {
        record: Box<ChatRecord>,
    },
    ChatUnavailable {
        message: String,
    },
    TunnelData {
        #[serde(skip)]
        data: Vec<u8>,
    },
    Browser(Box<DaemonMessage>),
    TunnelClosed,
    TunnelError {
        message: String,
    },
}

impl ServerEvent {
    pub fn terminal_session(&self) -> Option<&str> {
        match self {
            Self::AgentHook { session, .. }
            | Self::AgentTool { session, .. }
            | Self::TerminalSnapshot { session, .. }
            | Self::TerminalOutput { session, .. }
            | Self::TerminalExit { session, .. }
            | Self::TerminalError { session, .. } => Some(session),
            Self::WatchChanged { .. }
            | Self::Chat { .. }
            | Self::ChatUnavailable { .. }
            | Self::WatchError { .. }
            | Self::TunnelData { .. }
            | Self::Browser(_)
            | Self::TunnelClosed
            | Self::TunnelError { .. } => None,
        }
    }
}

impl Frame {
    pub fn hello() -> Self {
        Self::server_hello(None)
    }

    pub fn server_hello(journal: Option<uuid::Uuid>) -> Self {
        Self {
            channel: 0,
            seq: 0,
            ack: 0,
            body: Message::Hello {
                version: VERSION,
                journal,
            },
        }
    }

    pub fn check_hello(self) -> Result<Option<uuid::Uuid>, ProtocolError> {
        match self {
            Self {
                channel: 0,
                seq: 0,
                ack: 0,
                body:
                    Message::Hello {
                        version: VERSION,
                        journal,
                    },
            } => Ok(journal),
            Self {
                channel: 0,
                body: Message::Hello { version, .. },
                ..
            } if version != VERSION => Err(ProtocolError::Version { received: version }),
            _ => Err(ProtocolError::InvalidFrame),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatCommand {
    /// A worker of the conversation the action is for.
    #[serde(default)]
    pub target: Option<String>,
    /// The host applies a command once, however many times it arrives.
    pub id: uuid::Uuid,
    pub action: ChatAction,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ChatAction {
    Send {
        /// The folder on the host.
        worktree: String,
        agent: ChatAgent,
        /// Whether the user lets an agent coordinate workers.
        #[serde(default)]
        orchestration: bool,
        choice: ChatChoice,
        resume: Option<String>,
        text: String,
        images: Vec<PromptImage>,
        /// Goes in the agent's system context: the rules of a worker the desktop runs here.
        #[serde(default)]
        instructions: Option<String>,
    },
    /// Ends the agent's process; the conversation and its log stay.
    End,
    Cancel,
    Answer {
        permission: u32,
        choice: String,
    },
    Reply {
        question: u32,
        answers: Vec<Vec<String>>,
    },
    Close,
}

/// A worker a conversation on the host started.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkerStarted {
    pub session: String,
    pub member: String,
    pub role: String,
    pub agent: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// What it was told, as its first message.
    pub text: String,
}

/// One numbered entry of a conversation's log: an event, or that a command arrived.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ChatRecord {
    /// The worker of this conversation that `event` is about; the conversation itself when none.
    #[serde(default)]
    pub worker: Option<String>,
    #[serde(default)]
    pub started: Option<Box<WorkerStarted>>,
    /// What the workers reported, for the next message.
    #[serde(default)]
    pub report: Option<String>,
    pub seq: u64,
    pub event: Option<ChatEvent>,
    pub accepted: Option<uuid::Uuid>,
    /// The agent's own id of the conversation, once it has one.
    pub agent_session: Option<String>,
    /// The accepted command started a turn: a restarted host knows one was running.
    #[serde(default)]
    pub opens_turn: bool,
    /// The process was ended on request: nothing of it is running.
    #[serde(default)]
    pub ended: bool,
}

/// The bytes a message carries outside its header.
fn body(message: &Message) -> &[u8] {
    match message {
        Message::TerminalWrite { data } => data.as_bytes(),
        Message::TunnelData { data } | Message::Event(ServerEvent::TunnelData { data }) => data,
        Message::Event(
            ServerEvent::TerminalSnapshot { data, .. } | ServerEvent::TerminalOutput { data, .. },
        ) => data.as_bytes(),
        Message::Event(ServerEvent::Browser(message)) => match &**message {
            DaemonMessage::Frame { data, .. } => data,
            _ => &[],
        },
        _ => &[],
    }
}

fn set_body(message: &mut Message, body: Vec<u8>) -> Result<(), ProtocolError> {
    let text = |bytes| String::from_utf8(bytes).map_err(|_| ProtocolError::InvalidFrame);
    match message {
        Message::TerminalWrite { data } => *data = text(body)?,
        Message::TunnelData { data } | Message::Event(ServerEvent::TunnelData { data }) => {
            *data = body
        }
        Message::Event(
            ServerEvent::TerminalSnapshot { data, .. } | ServerEvent::TerminalOutput { data, .. },
        ) => *data = text(body)?,
        Message::Event(ServerEvent::Browser(message)) => match &mut **message {
            DaemonMessage::Frame { data, .. } => *data = body,
            _ if body.is_empty() => {}
            _ => return Err(ProtocolError::InvalidFrame),
        },
        _ if body.is_empty() => {}
        _ => return Err(ProtocolError::InvalidFrame),
    }
    Ok(())
}

/// `[length][header length][JSON header][raw body]`, lengths big-endian.
pub fn encode(frame: &Frame) -> Result<Vec<u8>, ProtocolError> {
    let header = serde_json::to_vec(frame)?;
    let body = body(&frame.body);
    let length = 4 + header.len() + body.len();
    if length > MAX_FRAME {
        return Err(ProtocolError::Size);
    }
    let mut bytes = Vec::with_capacity(4 + length);
    bytes.extend_from_slice(&(length as u32).to_be_bytes());
    bytes.extend_from_slice(&(header.len() as u32).to_be_bytes());
    bytes.extend_from_slice(&header);
    bytes.extend_from_slice(body);
    Ok(bytes)
}

pub fn write(mut output: impl Write, frame: &Frame) -> Result<(), ProtocolError> {
    output.write_all(&encode(frame)?)?;
    output.flush()?;
    Ok(())
}

pub fn read(mut input: impl Read) -> Result<Option<Frame>, ProtocolError> {
    let mut size = [0; 4];
    if input.read(&mut size[..1])? == 0 {
        return Ok(None);
    }
    input.read_exact(&mut size[1..])?;
    let size = u32::from_be_bytes(size) as usize;
    if size <= 4 || size > MAX_FRAME {
        return Err(ProtocolError::Size);
    }
    let mut header_size = [0; 4];
    input.read_exact(&mut header_size)?;
    let header_size = u32::from_be_bytes(header_size) as usize;
    if header_size == 0 || header_size > size - 4 {
        return Err(ProtocolError::Size);
    }
    let mut header = vec![0; header_size];
    input.read_exact(&mut header)?;
    let mut bytes = vec![0; size - 4 - header_size];
    input.read_exact(&mut bytes)?;
    let mut frame: Frame = serde_json::from_slice(&header)?;
    set_body(&mut frame.body, bytes)?;
    Ok(Some(frame))
}

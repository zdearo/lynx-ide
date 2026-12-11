//! Two stdio peers exchange length-prefixed frames. Channel zero is reserved for control.

use std::io::{self, Read, Write};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::rpc::{Request, RpcFailure};

mod event_credit;
pub use event_credit::EventCredit;

pub const VERSION: u32 = 5;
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
        data: String,
    },
    TerminalResize {
        cols: u16,
        rows: u16,
    },
    TerminalKill,
    TerminalDetach,
    /// Opens a byte stream to this host's loopback `port`; `TunnelData` follows both ways
    /// on the same channel, and `TunnelClose` half-closes the client's side.
    TunnelOpen {
        port: u16,
    },
    TunnelData {
        data: Vec<u8>,
    },
    TunnelClose,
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
        data: String,
        last_seq: u32,
        pid: Option<u32>,
    },
    TerminalOutput {
        session: String,
        seq: u32,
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
    TunnelData {
        data: Vec<u8>,
    },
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
            | Self::WatchError { .. }
            | Self::TunnelData { .. }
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

pub fn encode(frame: &Frame) -> Result<Vec<u8>, ProtocolError> {
    let payload = serde_json::to_vec(frame)?;
    if payload.len() > MAX_FRAME {
        return Err(ProtocolError::Size);
    }
    let mut bytes = Vec::with_capacity(4 + payload.len());
    bytes.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    bytes.extend_from_slice(&payload);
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
    if size == 0 || size > MAX_FRAME {
        return Err(ProtocolError::Size);
    }
    let mut payload = vec![0; size];
    input.read_exact(&mut payload)?;
    Ok(Some(serde_json::from_slice(&payload)?))
}

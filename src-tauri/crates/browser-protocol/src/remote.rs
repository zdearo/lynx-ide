//! What the desktop says to the browser process of an SSH host, and back. Page ids are the
//! desktop's own; the host maps them to its engine's and keeps a page by `key` when the desktop
//! goes away, so asking for the same key again takes the page up where it is.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::engine::engine_files::EngineStatus;
use crate::engine::engine_installer::EngineProgress;
use crate::frame_codec::Rect;
use crate::message::{FromHost, PageId, ToHost};

/// Frames of one page that may be on their way before the host waits for an answer.
pub const FRAMES_IN_FLIGHT: u32 = 2;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ClientMessage {
    /// Said first by a desktop: this connection can run the tools agents on the host ask for.
    Desktop,
    /// From an agent's side: a `browser_*` tool to run. Answered by `ToolDone`.
    Tool(Box<HostTool>),
    /// The desktop's answer to `DaemonMessage::Tool`.
    ToolResult { request: u32, result: Value },
    /// Starts the engine if needed; answered by `Ready` or `Failed`.
    Start,
    /// Installs the engine on the host, with progress, then answers `Status`.
    Install { force: bool },
    /// A page the desktop knows as `page`. The host keeps it by `key`. Answered by
    /// `Opened`, then by the engine's `PageCreated` unless the page was already there.
    Open {
        page: PageId,
        key: String,
        profile_key: String,
        temporary: bool,
    },
    /// `ClosePage` or a page command, under the desktop's page id.
    Engine { message: ToHost },
    /// The desktop has shown a frame of `page`.
    FrameAck { page: PageId },
    /// Checks a file of a worktree on the host before a page receives it.
    CheckUpload {
        request: u32,
        worktree: String,
        path: String,
    },
    /// Where a download for this owner may be written; answered by `DownloadPlace`.
    PrepareDownload {
        request: u32,
        owner: String,
        file_name: String,
    },
    /// Waits for the engine to report the download `token`; answered by `DownloadResult`.
    AwaitDownload { request: u32, token: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum DaemonMessage {
    /// A tool for the desktop to run; answered by `ToolResult`.
    Tool {
        request: u32,
        tool: Box<HostTool>,
    },
    /// The result of the `Tool` this connection asked for.
    ToolDone {
        result: Value,
    },
    Status {
        status: EngineStatus,
    },
    Progress {
        progress: EngineProgress,
    },
    Ready,
    /// The engine is not there or did not start, or an install failed.
    Failed {
        message: String,
    },
    /// `adopted`: the page was already running, so it must not be loaded again.
    Opened {
        page: PageId,
        adopted: bool,
    },
    /// Everything the engine says about a page except its frames.
    Engine {
        message: FromHost,
    },
    /// One patch of a page's picture; `last` completes the frame.
    Frame {
        page: PageId,
        width: u32,
        height: u32,
        rect: Rect,
        last: bool,
        #[serde(skip)]
        data: Vec<u8>,
    },
    Upload {
        request: u32,
        /// The file's path on the host with its name, relative path and size.
        file: Result<UploadedFile, String>,
    },
    DownloadPlace {
        request: u32,
        place: Result<DownloadPlace, String>,
    },
    DownloadResult {
        request: u32,
        /// The downloaded file's size, or why there is none.
        bytes: Result<u64, String>,
    },
}

/// A tool an agent on the host called. Only the desktop can run it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostTool {
    /// The worktree's folder on the host.
    pub worktree: String,
    pub session: String,
    /// The harness name (`claude`, `codex`...).
    pub agent: String,
    pub name: String,
    pub arguments: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadedFile {
    pub path: String,
    pub name: String,
    pub relative: String,
    pub bytes: u64,
    /// Tells two reads of the file apart.
    pub digest: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadPlace {
    pub token: String,
    pub directory: String,
    pub path: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The messages inside `Engine` have their own `type`, which must not collide with ours.
    #[test]
    fn engine_messages_survive_the_wire() {
        let asked = ClientMessage::Engine {
            message: ToHost::ClosePage { page: 1 },
        };
        let said = DaemonMessage::Engine {
            message: FromHost::PageCreated { page: 1 },
        };
        let json = serde_json::to_string(&asked).expect("encodes");
        assert!(matches!(
            serde_json::from_str(&json).expect("decodes"),
            ClientMessage::Engine { .. }
        ));
        let json = serde_json::to_string(&said).expect("encodes");
        assert!(matches!(
            serde_json::from_str(&json).expect("decodes"),
            DaemonMessage::Engine { .. }
        ));
    }
}

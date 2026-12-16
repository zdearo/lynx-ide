//! Types shared by the Tauri IPC contract, the Rust service and the CLI operations.
//! `EmulatorDevice` and `EmulatorSession` match `src/emulator/emulator-api.ts`.

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::ipc::{InvokeResponseBody, IpcResponse};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum EmulatorDeviceState {
    Shutdown,
    Booting,
    Booted,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EmulatorDevice {
    pub id: String,
    pub name: String,
    pub state: EmulatorDeviceState,
    pub detail: Option<String>,
    pub os_version: Option<String>,
    pub api_level: Option<String>,
    pub is_available: bool,
    pub availability_error: Option<String>,
    pub last_used_at: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum EmulatorSessionState {
    Starting,
    Booting,
    Connected,
    Disconnected,
    Suspended,
    Stopping,
    Error,
    Stopped,
}

/// Rotation in degrees: 0, 90, 180 or 270. Frontend `EmulatorRotation` is the same union.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EmulatorSession {
    pub id: String,
    pub worktree_path: String,
    pub device_id: String,
    pub device_name: String,
    pub state: EmulatorSessionState,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub rotation: u32,
    pub error: Option<String>,
    /// Whether Lynx started this device for this session and may shut it down.
    pub managed: bool,
    pub title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EmulatorStopResult {
    pub removed_sessions: Vec<String>,
    pub shutdown: bool,
    pub reason: Option<String>,
}

/// One manual Team canvas edge granting a member Use access to an emulator session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EmulatorLink {
    pub session_id: String,
    pub member_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum EmulatorTouchPhase {
    Begin,
    Move,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EmulatorTouchPoint {
    pub phase: EmulatorTouchPhase,
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum EmulatorButton {
    Home,
    Back,
    Recents,
    Power,
    VolumeUp,
    VolumeDown,
}

/// One input operation. Touch carries frontend gesture batches; Tap/Swipe/Scroll are the CLI
/// helpers and all coordinates are normalized to 0..1 of the display.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum EmulatorInput {
    Touch {
        points: Vec<EmulatorTouchPoint>,
    },
    Tap {
        x: f64,
        y: f64,
    },
    Swipe {
        from_x: f64,
        from_y: f64,
        to_x: f64,
        to_y: f64,
        duration_ms: Option<u32>,
    },
    Scroll {
        x: f64,
        y: f64,
        delta_x: Option<f64>,
        delta_y: Option<f64>,
    },
    Text {
        text: String,
    },
    Key {
        key: String,
        code: Option<String>,
        shift: Option<bool>,
        control: Option<bool>,
        alt: Option<bool>,
        meta: Option<bool>,
    },
    Button {
        button: EmulatorButton,
    },
    Rotate {
        rotation: u32,
    },
}

/// Raw frame body: empty when no frame is newer than the requested sequence, otherwise
/// `u32 LE sequence || PNG or JPEG bytes`, straight from `stream::Stream::frame`.
#[derive(Type)]
pub struct EmulatorFrameBytes(#[specta(type = Vec<u8>)] pub Vec<u8>);

impl IpcResponse for EmulatorFrameBytes {
    fn body(self) -> tauri::Result<InvokeResponseBody> {
        Ok(InvokeResponseBody::Raw(self.0))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EmulatorAccessibilityBounds {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EmulatorAccessibilityNode {
    pub class_name: Option<String>,
    pub text: Option<String>,
    pub resource_id: Option<String>,
    pub content_desc: Option<String>,
    pub package_name: Option<String>,
    pub clickable: Option<bool>,
    pub enabled: Option<bool>,
    pub focused: Option<bool>,
    pub scrollable: Option<bool>,
    pub bounds: Option<EmulatorAccessibilityBounds>,
    pub children: Vec<EmulatorAccessibilityNode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct EmulatorLogEntry {
    pub timestamp: Option<String>,
    pub pid: Option<u32>,
    pub tid: Option<u32>,
    pub level: Option<String>,
    pub tag: Option<String>,
    pub message: String,
}

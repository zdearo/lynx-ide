//! Android emulator and device service: discovery, AVD boot, session ownership, ADB input,
//! CLI operations and the Tauri IPC surface. Display frames come from [`stream::Stream`].

pub mod agent_bridge;
pub mod capabilities;
pub mod commands;
pub mod device;
pub mod discovery;
pub mod error;
pub mod input;
pub mod links;
pub mod process;
pub mod service;
pub mod stream;
pub mod types;
pub mod validation;

pub use agent_bridge::EmulatorToolBridge;
pub use error::EmulatorError;
pub use service::EmulatorService;

#[cfg(all(test, target_os = "linux"))]
mod tests;

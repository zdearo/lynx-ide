//! Agent sessions: which harness a terminal runs, and what that agent is doing right now.

pub mod agent_catalog;
pub mod agent_commands;
pub mod agent_monitor;
pub mod codex_app_server;
pub mod launch_line;
pub mod session_title;
pub mod terminal_presets;
pub mod tool_catalog;

pub use lynx_core::agents::{
    activity, agent_prompt_file, harness, hook_events, hook_hub, hook_install, hook_relay,
    hook_targets, skill_file,
};

pub mod tool_cli;

#[cfg(all(test, unix))]
pub use lynx_core::agents::{hub_address, hub_link};

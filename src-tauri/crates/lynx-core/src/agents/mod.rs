//! Agent hooks, installers and CLI shared by the desktop and remote server.

pub mod activity;
pub mod agent_prompt_file;
pub mod agent_tool_definitions;
pub mod claude_hooks;
pub mod cli_permissions;
pub mod codex_hooks;
pub mod emulator_tools;
pub mod harness;
pub mod hook_events;
pub mod hook_hub;
pub mod hook_install;
pub mod hook_ownership;
pub mod hook_relay;
pub mod hook_targets;
pub mod hub_address;
#[cfg(windows)]
pub mod hub_file;
pub mod hub_link;
pub mod json_hook_file;
pub mod omp_hooks;
pub mod opencode_hooks;
pub mod orchestration_tools;
pub mod pasted_text;
pub mod plugin_file;
pub mod role_profile;
pub mod skill_file;
pub mod startup_context;
pub mod tool_catalog;
pub mod tool_cli;
pub mod tool_transport;

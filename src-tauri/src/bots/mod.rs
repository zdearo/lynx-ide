//! Bots: assistants that Lynx runs itself, through Claude Code or the ChatGPT account connected in Lynx.

pub mod app_command_host;
pub mod bot_access;
pub mod bot_activity;
pub mod bot_artifact;
pub mod bot_artifact_flow;
pub mod bot_branch;
pub mod bot_bridge;
pub mod bot_browser_pause;
pub mod bot_browser_pause_store;
pub mod bot_chat;
pub mod bot_cli;
pub mod bot_connections;
pub mod bot_conversation;
pub mod bot_delete_impact;
pub mod bot_execution_commands;
pub mod bot_home;
mod bot_image;
pub mod bot_move_commands;
pub mod bot_private_app;
pub mod bot_tab_commands;
pub mod bot_tab_effects;
pub mod bot_tab_route;
pub mod bot_tab_ui;
pub mod bot_thread;
pub mod bot_tools;
pub mod bot_trigger_admission;
pub mod bot_trigger_runtime;
pub mod bot_triggers;
pub mod bot_turn;
pub mod bot_turn_ipc;
pub mod bots_commands;
pub mod bots_events;
pub mod channel_turns;
pub mod claude_cli;
pub mod confidential_ledger;
pub mod host_bots;
pub mod host_bridge;
pub mod host_channels;
pub mod host_projects;
pub mod host_projects_app;
pub mod host_workers;
pub mod lynx_machines;
pub use lynx_core::bots::bot_private;
pub use lynx_core::bots::{
    base_instructions, bot_execution_policy, bot_folder, bot_mcp, bot_memory, bot_memory_capture,
    bot_processes, bot_profile, bot_recall, bot_skills, bot_topics, claude_launch, claude_models,
    command_permissions, mcp_policy, mcp_policy_store,
};
use lynx_core::bots::{bot_configuration, bot_self};
pub use lynx_core::bots::{channel, channel_chat, jev_decider, jev_key, turn_note};
pub use lynx_core::chat::conversation_key;
pub mod core_conversation;
pub mod mcp_approval_commands;
pub(crate) use lynx_core::bots::mcp_client;
pub mod mcp_commands;
pub mod mcp_gate;
pub mod model_catalog;
pub mod thread_import;
#[cfg(target_os = "linux")]
pub(crate) mod trigger_headless;
pub use lynx_core::bots::worktree_command;
#[cfg(target_os = "linux")]
use lynx_core::bots::{trigger_webhook_payload, trigger_webhook_receiver};

#[cfg(test)]
mod mediation_tests;

pub mod bot_catalog;
mod catalog_mcp_oauth;

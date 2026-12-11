//! Single registry of IPC commands and events. The TypeScript contract in
//! `src/bindings.ts` is generated from it; never edit that file by hand.

use tauri_specta::{Builder, collect_commands, collect_events};

use crate::agents::agent_commands as agents;
use crate::app_info;
use crate::bots::bot_home;
use crate::bots::bot_turn_ipc::{BotActivityChanged, BotTurnsChanged};
use crate::bots::bots_commands as bots;
use crate::bots::bots_events::{
    BotCommandsChanged, BotReplyDelta, ChannelStatus, ChatGptAuthChanged, ChatMessageAdded,
};
use crate::bots::mcp_commands::{self as mcp, McpApprovalsChanged};
use crate::browser::recording_commands as recording;
use crate::browser::{
    BrowserAgentActivity, BrowserAgentReleased, BrowserControlChanged, BrowserEngineProgress,
    BrowserPagesChanged, BrowserStateChanged, BrowserThumbnailChanged, browser_commands as browser,
    engine_commands as engine,
};
use crate::changes::change_tracker::WorktreeChangesChanged;
use crate::changes::changes_commands as changes;
use crate::config::config_commands as config;
use crate::config::config_events::ConfigChanged;
use crate::files::files_commands as files;
use crate::links;
use crate::performance;
use crate::pull_request::pull_request_commands as pull_request;
use crate::remote;
use crate::team::team_commands as team;
use crate::team::team_events::TeamChanged;
use crate::terminal::terminal_commands as terminal;
use crate::terminal::terminal_events::{
    AgentStatusChanged, TerminalClosed, TerminalCreated, TerminalExit, TerminalTitleChanged,
};
use crate::updates::update_commands as updates;
use crate::updates::update_events::UpdateStatusChanged;
use crate::usage::usage_commands as usage;
use crate::watching::watch_commands as watching;
use crate::watching::worktree_events::WorktreeChanged;
use crate::workspace::workspace_commands as workspace;
use crate::workspace::workspace_events::WorktreeCreated;

pub fn builder() -> Builder<tauri::Wry> {
    Builder::<tauri::Wry>::new()
        .commands(collect_commands![
            app_info::app_info,
            remote::remote_hosts,
            remote::remote_host_save,
            remote::remote_host_remove,
            remote::remote_host_probe,
            remote::remote_host_setup_check,
            remote::remote_host_setup_install,
            remote::remote_host_setup_open_install,
            remote::remote_checkouts,
            remote::remote_checkout_open,
            remote::remote_checkout_remove,
            remote::remote_project_import,
            remote::remote_project_clone,
            remote::remote_create_project_worktree,
            remote::remote_project_worktree_open,
            remote::remote_files,
            remote::remote_read,
            remote::remote_save,
            remote::remote_git_status,
            remote::remote_git_diff,
            remote::remote_worktrees,
            remote::remote_create_worktree,
            remote::remote_preview_start,
            remote::remote_previews,
            remote::remote_preview_stop,
            remote::remote_preview_open,
            remote::remote_preview_open_external,
            remote::remote_terminal_open,
            remote::remote_terminal_write,
            remote::remote_terminal_ack,
            remote::remote_terminal_resize,
            remote::remote_terminal_close,
            remote::host_commands::remote_host_terminal_open,
            remote::host_commands::remote_host_preview_open,
            remote::host_commands::remote_host_preview_open_external,
            performance::performance_status,
            performance::performance_set_active,
            performance::performance_live_connection,
            performance::performance_copy_live_connection,
            performance::performance_ui_delay,
            performance::performance_ui_observations,
            performance::performance_export,
            performance::performance_discard,
            bots::bots_chatgpt_status,
            bots::bots_chatgpt_sign_in,
            bots::bots_chatgpt_sign_out,
            bots::bots_list,
            bots::bots_models,
            bots::bots_message_previews,
            bots::bots_create,
            bots::bots_get,
            bots::bots_conversation,
            bots::bots_conversation_page,
            bots::bots_activity,
            crate::bots::bot_connections::bots_connections,
            bots::bots_chat,
            bots::bots_update_instructions,
            bots::bots_update_profile,
            bots::bots_delete,
            bots::bots_delete_impact,
            bots::bots_grants,
            bots::bots_approve_access,
            bots::bots_deny_access,
            bots::bots_revoke_access,
            bots::bots_worker_grants,
            bots::bots_revoke_workers,
            bots::bots_workers,
            bots::bots_work,
            bots::bots_update_setup,
            bots::bots_default_project,
            bots::bots_set_default_project,
            bots::bots_approval_mode,
            bots::bots_set_approval_mode,
            bots::bots_jev_status,
            bots::bots_jev_save_key,
            bots::bots_jev_clear_key,
            bots::bots_jev_test,
            bots::bots_allowed_commands,
            crate::bots::bot_execution_commands::bots_execution_settings,
            crate::bots::bot_execution_commands::bots_execution_set_mode,
            crate::bots::bot_execution_commands::bots_execution_host_grant,
            bots::bots_allow_commands,
            bots::bots_disallow_command,
            bots::bots_running_commands,
            bots::bots_stop_command,
            bots::bots_memory,
            bots::bots_memory_save,
            bot_home::bots_home_list,
            bot_home::bots_home_read,
            bot_home::bots_home_save,
            bot_home::bots_home_save_reply,
            bots::bots_threads,
            bots::bots_thread_create,
            bots::bots_thread_rename,
            bots::bots_thread_delete,
            bots::bots_stop,
            bots::bots_turns,
            bots::bots_queue_send,
            bots::bots_send_image,
            bots::bots_read_image,
            bots::bots_save_image,
            bots::bots_stop_and_send,
            bots::bots_stop_turn,
            bots::bots_queue_cancel,
            bots::bots_retry,
            bots::bots_queue_run,
            bots::channels_stop,
            bots::bots_skills,
            bots::bots_skills_inventory,
            bots::bots_skill_preview,
            bots::bots_skill_inspect,
            bots::bots_skill_install_reviewed,
            bots::bots_skill_set_enabled,
            bots::bots_skill_add,
            bots::bots_skill_remove,
            bots::bots_mcp_servers,
            bots::bots_mcp_review,
            bots::bots_mcp_add_reviewed,
            bots::bots_mcp_probe,
            bots::bots_mcp_add,
            bots::bots_mcp_remove,
            mcp::bots_mcp_rules,
            mcp::bots_mcp_set_rule,
            mcp::bots_mcp_grants,
            mcp::bots_mcp_grant,
            mcp::bots_mcp_revoke_grant,
            mcp::bots_mcp_pending,
            mcp::bots_mcp_answer,
            bots::channels_update_members,
            bots::channels_delete,
            bots::channels_list,
            bots::channels_create,
            bots::channels_conversation,
            bots::channels_chat,
            browser::browser_open,
            browser::browser_navigate,
            browser::browser_back,
            browser::browser_forward,
            browser::browser_reload,
            browser::browser_stop,
            browser::browser_state,
            browser::browser_pages,
            browser::browser_thumbnails,
            browser::browser_page_new,
            browser::browser_page_show,
            browser::browser_page_close,
            browser::browser_place,
            browser::browser_hide,
            browser::browser_page_state,
            browser::browser_page_detach,
            browser::browser_page_attach,
            browser::browser_page_assign_agent,
            browser::browser_page_take_control,
            browser::browser_page_hand_back,
            recording::browser_page_recording_state,
            recording::browser_page_recording_start,
            recording::browser_page_recording_stop,
            recording::browser_page_recording_discard,
            recording::browser_page_share,
            recording::browser_page_recording_save_skill,
            browser::browser_close,
            engine::browser_engine_status,
            engine::browser_engine_install,
            engine::browser_engine_remove,
            workspace::list_repos,
            workspace::add_repo,
            workspace::create_project,
            workspace::remove_repo,
            crate::workspace::sidebar_icons::sidebar_icons_get,
            crate::workspace::sidebar_icons::sidebar_icon_save,
            workspace::list_worktrees,
            workspace::create_worktree,
            workspace::remove_worktree,
            workspace::repo_refs,
            workspace::list_folders,
            workspace::create_folder,
            workspace::preview_linked_folder,
            workspace::rescan_linked_folder,
            workspace::unlink_folder,
            workspace::rename_folder,
            workspace::move_folder,
            workspace::delete_folder,
            workspace::set_folder_collapsed,
            workspace::move_repo,
            terminal::create_terminal,
            terminal::list_terminals,
            terminal::pty_daemon_status,
            terminal::pty_daemon_memory,
            terminal::hibernate_terminal,
            terminal::restore_terminal,
            agents::agent_launch_line,
            terminal::prepare_quit,
            terminal::terminal_attach,
            terminal::write_terminal,
            terminal::resize_terminal,
            terminal::mark_agent_seen,
            terminal::close_terminal,
            agents::agent_catalog,
            agents::agent_presets,
            agents::hook_status,
            agents::hub_status,
            agents::install_hooks,
            agents::remove_hooks,
            agents::write_agent_prompt,
            config::get_config,
            config::update_config,
            config::list_shells,
            config::open_config_file,
            files::list_directory,
            files::search_worktree_files,
            files::create_worktree_path,
            files::rename_worktree_file,
            files::delete_worktree_file,
            files::read_file,
            files::read_file_image,
            files::write_file,
            files::reveal_in_file_manager,
            changes::read_file_diff,
            changes::stage_change,
            changes::stage_changes,
            changes::discard_changes,
            changes::unstage_change,
            changes::commit_changes,
            changes::get_last_commit_message,
            changes::draft_commit_message,
            changes::get_branch_sync,
            changes::push_branch,
            changes::fetch_remote,
            changes::pull_branch,
            changes::force_push_branch,
            changes::list_commits,
            changes::list_commit_files,
            links::open_link,
            pull_request::get_pull_request,
            pull_request::clean_up_merged_worktree,
            pull_request::get_check_log,
            pull_request::get_pull_request_files,
            pull_request::get_pull_request_discussion,
            pull_request::comment_on_pull_request,
            pull_request::reply_to_review_thread,
            pull_request::resolve_review_thread,
            pull_request::get_merge_methods,
            pull_request::run_pull_request_action,
            pull_request::get_github_account,
            pull_request::create_github_remote,
            pull_request::get_pull_request_form,
            pull_request::draft_pull_request_text,
            pull_request::create_pull_request,
            watching::watch_worktree,
            watching::refresh_changes,
            usage::get_plan_usage,
            updates::get_update_status,
            updates::check_for_updates,
            updates::install_update,
            updates::restart_to_update,
            team::team_snapshot,
            team::team_add_member,
            team::team_set_parent,
            team::team_set_orchestrator,
            team::team_set_role,
            team::team_set_task,
            team::team_dismiss_member,
            team::team_set_linked,
            team::team_set_dependencies,
            team::team_set_expanded,
            team::team_note_save,
            team::team_note_delete,
            team::team_note_link,
            team::team_note_unlink,
            team::team_worker_progress,
            team::team_turn_changes,
            team::team_queries,
        ])
        .events(collect_events![
            TerminalCreated,
            TerminalClosed,
            TerminalExit,
            AgentStatusChanged,
            TerminalTitleChanged,
            ConfigChanged,
            WorktreeChanged,
            WorktreeChangesChanged,
            WorktreeCreated,
            BrowserStateChanged,
            BrowserPagesChanged,
            BrowserThumbnailChanged,
            BrowserAgentActivity,
            BrowserAgentReleased,
            BrowserControlChanged,
            BrowserEngineProgress,
            UpdateStatusChanged,
            ChatGptAuthChanged,
            BotReplyDelta,
            BotTurnsChanged,
            BotActivityChanged,
            BotCommandsChanged,
            ChannelStatus,
            ChatMessageAdded,
            McpApprovalsChanged,
            TeamChanged,
        ])
}

#[cfg(test)]
mod tests {
    use specta_typescript::Typescript;

    use super::*;

    const BINDINGS_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../src/bindings.ts");

    // Fails when a command or type changes in Rust without regenerating the bindings.
    #[test]
    fn committed_bindings_match_rust_contract() {
        let dir = tempfile::tempdir().expect("temp dir");
        let generated_path = dir.path().join("bindings.ts");
        builder()
            .export(Typescript::default(), &generated_path)
            .expect("export bindings");

        let generated = std::fs::read_to_string(generated_path).expect("read generated");
        let committed = std::fs::read_to_string(BINDINGS_PATH).unwrap_or_default();
        assert_eq!(
            generated, committed,
            "src/bindings.ts is out of date; run `bun run bindings`"
        );
    }

    // Run through `bun run bindings`; ignored so a plain `cargo test` never writes files.
    #[test]
    #[ignore = "writes src/bindings.ts"]
    fn write_bindings() {
        builder()
            .export(Typescript::default(), BINDINGS_PATH)
            .expect("export bindings");
    }
}

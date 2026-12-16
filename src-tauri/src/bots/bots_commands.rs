//! Thin commands for the bots: their folders, their conversations, the ChatGPT sign-in and the Claude
//! test. The work sits in the domain modules.

use std::io::Write;
use std::path::Path;
use std::sync::Arc;

use tauri::{AppHandle, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use tauri_specta::Event;

use crate::error::{AppError, IpcError};
use crate::orchestration::service::{Orchestration, WorkerRow};
use crate::process::blocking_task::run_blocking;
use crate::team::team_events::TeamChanged;
use crate::team::team_model::NewTeamMember;
use crate::team::team_service::TeamService;

use super::bot_access::{AccessRequest, AccessState, Grant, RegisteredRepos, RequestKind};
use super::bot_catalog::BotCatalog;
use super::bot_chat::{BotChat, BotReply, Submitted};
use super::bot_configuration;
use super::bot_conversation::{Author, ChatMessage};
use super::bot_delete_impact::{DeleteImpact, delete_impact};
use super::bot_folder::{
    self, ApprovalMode, BotDetail, BotError, BotProfile, BotSetup, BotSummary, BotsRoot, NewBot,
};
use super::bot_mcp::{self, BotMcpServer};
use super::bot_memory::{self, MemoryView};
use super::bot_processes::{BotProcesses, RunningCommand};
use super::bot_skills::{self, BotSkill};
use super::bot_thread::{self, BotMessagePreview, ThreadSummary};
use super::bot_tools::Announce;
use super::bot_turn::TurnRecord;
use super::bots_events::{BotReplyDelta, ChannelStatus, ChatMessageAdded};
use super::channel::{ChannelSummary, NewChannel};
use super::channel_chat::{ChannelChat, ChannelSink};
use super::chatgpt_bot::ChatGptBot;
use super::chatgpt_login::{ChatGptLogin, ChatGptStatus};
use super::command_permissions;
use super::conversation_key::{ConversationKey, SessionKey};
use super::jev_decider::{self, JevTest};
use super::jev_key;
use super::model_catalog::{self, BotModelCatalog};

/// The recent executions and the traces for messages in the visible page.
#[tauri::command]
#[specta::specta]
pub async fn bots_activity(
    chat: State<'_, Arc<BotChat>>,
    channels: State<'_, Arc<ChannelChat>>,
    conversation: String,
    after: Option<u32>,
    reply_ids: Vec<String>,
) -> Result<super::bot_activity::ActivitySnapshot, IpcError> {
    let chat = Arc::clone(chat.inner());
    let channels = Arc::clone(channels.inner());
    run_blocking(move || {
        if reply_ids.len() > 100 || reply_ids.iter().any(|id| id.len() > 128) {
            return Err(AppError::ChangeRefused("Invalid bot activity query"));
        }
        let key = conversation
            .parse::<ConversationKey>()
            .map_err(|_| AppError::ChangeRefused("Unknown conversation"))?;
        Ok(match key {
            ConversationKey::Thread { bot, thread } => {
                chat.activity(&bot, &thread, after, &reply_ids)?
            }
            ConversationKey::Channel { id } => channels.activity(&id, after, &reply_ids)?,
        })
    })
    .await
}

/// Returns at most one window of history, plus outstanding decisions.
#[tauri::command]
#[specta::specta]
pub async fn bots_conversation_page(
    chat: State<'_, Arc<BotChat>>,
    channels: State<'_, Arc<ChannelChat>>,
    conversation: String,
    before: Option<String>,
    around: Option<String>,
    after: Option<String>,
    limit: u32,
) -> Result<super::bot_conversation::ConversationPage, IpcError> {
    let chat = Arc::clone(chat.inner());
    let channels = Arc::clone(channels.inner());
    run_blocking(move || {
        if [&before, &around, &after]
            .into_iter()
            .filter(|cursor| cursor.is_some())
            .count()
            > 1
        {
            return Err(AppError::ChangeRefused(
                "Only one conversation cursor can be used",
            ));
        }
        let key = conversation
            .parse::<ConversationKey>()
            .map_err(|_| AppError::ChangeRefused("Unknown conversation"))?;
        let (before, around, after) = (before.as_deref(), around.as_deref(), after.as_deref());
        Ok(match key {
            ConversationKey::Thread { bot, thread } => {
                chat.history_page(&bot, &thread, before, around, after, limit)?
            }
            ConversationKey::Channel { id } => {
                channels.history_page(&id, before, around, after, limit)?
            }
        })
    })
    .await
}

/// Every bot in the bots folder, by name.
#[tauri::command]
#[specta::specta]
pub async fn bots_list(root: State<'_, Arc<BotsRoot>>) -> Result<Vec<BotSummary>, IpcError> {
    let root = Arc::clone(root.inner());
    run_blocking(move || Ok::<_, AppError>(bot_folder::list(&root.0)?)).await
}

/// Loads the current provider's own catalog without sending a chat message.
#[tauri::command]
#[specta::specta]
pub async fn bots_models(
    chatgpt: State<'_, Arc<ChatGptBot>>,
    provider: String,
) -> Result<BotModelCatalog, IpcError> {
    let chatgpt = Arc::clone(chatgpt.inner());
    run_blocking(move || Ok(model_catalog::read(&provider, &chatgpt))).await
}

/// Reads the sidebar previews without opening or creating any threads.
#[tauri::command]
#[specta::specta]
pub async fn bots_message_previews(
    root: State<'_, Arc<BotsRoot>>,
) -> Result<Vec<BotMessagePreview>, IpcError> {
    let root = Arc::clone(root.inner());
    run_blocking(move || {
        Ok::<_, AppError>(
            bot_folder::list(&root.0)?
                .into_iter()
                .filter_map(|bot| {
                    let dir = bot_folder::folder_of(&root.0, &bot.id).ok()?;
                    bot_thread::latest_message(&dir, bot.id)
                })
                .collect(),
        )
    })
    .await
}

/// Makes a bot from the form. Its folder and files are written before the answer comes back.
#[tauri::command]
#[specta::specta]
pub async fn bots_create(
    root: State<'_, Arc<BotsRoot>>,
    bot: NewBot,
) -> Result<BotSummary, IpcError> {
    let root = Arc::clone(root.inner());
    run_blocking(move || Ok::<_, AppError>(bot_folder::create(&root.0, bot)?)).await
}

/// Replaces what a bot is told to do. Its next answer already uses the new instructions.
#[tauri::command]
#[specta::specta]
pub async fn bots_update_instructions(
    root: State<'_, Arc<BotsRoot>>,
    id: String,
    instructions: String,
) -> Result<BotDetail, IpcError> {
    let root = Arc::clone(root.inner());
    run_blocking(move || {
        Ok::<_, AppError>(bot_folder::update_instructions(
            &root.0,
            &id,
            &instructions,
        )?)
    })
    .await
}

/// Changes the bot's display name and short description.
#[tauri::command]
#[specta::specta]
pub async fn bots_update_profile(
    root: State<'_, Arc<BotsRoot>>,
    id: String,
    profile: BotProfile,
) -> Result<BotDetail, IpcError> {
    let root = Arc::clone(root.inner());
    run_blocking(move || Ok::<_, AppError>(bot_folder::update_profile(&root.0, &id, profile)?))
        .await
}

/// Reads the optional project context; an absent project never implies authority.
#[tauri::command]
#[specta::specta]
pub async fn bots_default_project(
    root: State<'_, Arc<BotsRoot>>,
    id: String,
) -> Result<Option<String>, IpcError> {
    let root = Arc::clone(root.inner());
    run_blocking(move || {
        let folder = bot_folder::BotFolder::existing(&root.0, &id)?;
        Ok::<_, AppError>(
            folder
                .settings()
                .map_err(BotError::from)?
                .default_project_id,
        )
    })
    .await
}

/// Sets project context independently of project grants and team membership.
#[tauri::command]
#[specta::specta]
pub async fn bots_set_default_project(
    root: State<'_, Arc<BotsRoot>>,
    repos: State<'_, Arc<dyn RegisteredRepos>>,
    id: String,
    project_id: Option<String>,
) -> Result<(), IpcError> {
    let root = Arc::clone(root.inner());
    let repos = Arc::clone(repos.inner());
    run_blocking(move || {
        if project_id
            .as_ref()
            .is_some_and(|id| !repos.repos().iter().any(|repo| &repo.id == id))
        {
            return Err(BotError::UnknownRepo.into());
        }
        bot_folder::edit_settings(&root.0, &id, |settings| {
            settings.default_project_id = project_id;
        })?;
        Ok::<_, AppError>(())
    })
    .await
}

/// Changes a bot's engine, model and team. Its name, colour and instructions stay as they are.
#[tauri::command]
#[specta::specta]
pub async fn bots_update_setup(
    root: State<'_, Arc<BotsRoot>>,
    id: String,
    setup: BotSetup,
) -> Result<BotDetail, IpcError> {
    let root = Arc::clone(root.inner());
    run_blocking(move || Ok::<_, AppError>(bot_folder::update_setup(&root.0, &id, setup)?)).await
}

#[tauri::command]
#[specta::specta]
pub async fn bots_approval_mode(
    root: State<'_, Arc<BotsRoot>>,
    id: String,
) -> Result<ApprovalMode, IpcError> {
    let root = Arc::clone(root.inner());
    run_blocking(move || Ok::<_, AppError>(bot_folder::approval_mode(&root.0, &id)?)).await
}

#[tauri::command]
#[specta::specta]
pub async fn bots_set_approval_mode(
    root: State<'_, Arc<BotsRoot>>,
    id: String,
    mode: ApprovalMode,
) -> Result<ApprovalMode, IpcError> {
    let root = Arc::clone(root.inner());
    run_blocking(move || Ok::<_, AppError>(bot_folder::set_approval_mode(&root.0, &id, mode)?))
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn bots_workspace(root: State<'_, Arc<BotsRoot>>, id: String) -> Result<bool, IpcError> {
    let root = Arc::clone(root.inner());
    run_blocking(move || Ok::<_, AppError>(bot_folder::workspace_enabled(&root.0, &id)?)).await
}

#[tauri::command]
#[specta::specta]
pub async fn bots_set_workspace(
    root: State<'_, Arc<BotsRoot>>,
    id: String,
    enabled: bool,
) -> Result<bool, IpcError> {
    let root = Arc::clone(root.inner());
    run_blocking(move || Ok::<_, AppError>(bot_folder::set_workspace(&root.0, &id, enabled)?)).await
}

/// Whether a Jev key is saved. The key itself never leaves the backend.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct JevStatus {
    pub configured: bool,
}

fn jev_key_file(root: &BotsRoot) -> std::path::PathBuf {
    root.0.join("jev.key")
}

fn jev_status_of(root: &BotsRoot) -> JevStatus {
    JevStatus {
        configured: jev_key::read(&jev_key_file(root)).is_some(),
    }
}

/// Whether a Jev key is saved.
#[tauri::command]
#[specta::specta]
pub async fn bots_jev_status(root: State<'_, Arc<BotsRoot>>) -> Result<JevStatus, IpcError> {
    let root = Arc::clone(root.inner());
    run_blocking(move || Ok::<_, AppError>(jev_status_of(&root))).await
}

/// Saves the Jev key, replacing the old one.
#[tauri::command]
#[specta::specta]
pub async fn bots_jev_save_key(
    root: State<'_, Arc<BotsRoot>>,
    key: String,
) -> Result<JevStatus, IpcError> {
    let root = Arc::clone(root.inner());
    run_blocking(move || {
        jev_key::save(&jev_key_file(&root), &key)?;
        Ok::<_, AppError>(jev_status_of(&root))
    })
    .await
}

/// Forgets the Jev key.
#[tauri::command]
#[specta::specta]
pub async fn bots_jev_clear_key(root: State<'_, Arc<BotsRoot>>) -> Result<JevStatus, IpcError> {
    let root = Arc::clone(root.inner());
    run_blocking(move || {
        jev_key::clear(&jev_key_file(&root)).map_err(BotError::from)?;
        Ok::<_, AppError>(jev_status_of(&root))
    })
    .await
}

/// Asks Jev a fixed question with the saved key, to show whether it works and how long it takes.
#[tauri::command]
#[specta::specta]
pub async fn bots_jev_test(root: State<'_, Arc<BotsRoot>>) -> Result<JevTest, IpcError> {
    let root = Arc::clone(root.inner());
    run_blocking(move || Ok::<_, AppError>(jev_decider::test(&jev_key_file(&root)))).await
}

/// The command patterns a bot may run, for the details tab.
#[tauri::command]
#[specta::specta]
pub async fn bots_allowed_commands(
    root: State<'_, Arc<BotsRoot>>,
    id: String,
) -> Result<Vec<String>, IpcError> {
    let root = Arc::clone(root.inner());
    run_blocking(move || Ok::<_, AppError>(command_permissions::allowed(&root.0, &id)?)).await
}

/// Lets a bot run the command patterns, one per entry. Returns the patterns after it.
#[tauri::command]
#[specta::specta]
pub async fn bots_allow_commands(
    root: State<'_, Arc<BotsRoot>>,
    id: String,
    patterns: Vec<String>,
) -> Result<Vec<String>, IpcError> {
    let root = Arc::clone(root.inner());
    run_blocking(move || Ok::<_, AppError>(command_permissions::allow(&root.0, &id, &patterns)?))
        .await
}

/// Takes a command pattern back from a bot. Returns the patterns after it.
#[tauri::command]
#[specta::specta]
pub async fn bots_disallow_command(
    root: State<'_, Arc<BotsRoot>>,
    id: String,
    pattern: String,
) -> Result<Vec<String>, IpcError> {
    let root = Arc::clone(root.inner());
    run_blocking(move || Ok::<_, AppError>(command_permissions::remove(&root.0, &id, &pattern)?))
        .await
}

/// The commands a bot left running, and the end of what each printed, for the Agents tab.
#[tauri::command]
#[specta::specta]
pub async fn bots_running_commands(
    processes: State<'_, Arc<BotProcesses>>,
    id: String,
) -> Result<Vec<RunningCommand>, IpcError> {
    let processes = Arc::clone(processes.inner());
    run_blocking(move || Ok::<_, AppError>(processes.status(&id))).await
}

/// Stops a command a bot left running.
#[tauri::command]
#[specta::specta]
pub async fn bots_stop_command(
    processes: State<'_, Arc<BotProcesses>>,
    id: String,
    session: String,
) -> Result<(), IpcError> {
    let processes = Arc::clone(processes.inner());
    run_blocking(move || Ok::<_, AppError>(processes.stop(&id, &session)?)).await
}

/// The bot's memory, and how much of it loads each turn.
#[tauri::command]
#[specta::specta]
pub async fn bots_memory(
    root: State<'_, Arc<BotsRoot>>,
    id: String,
) -> Result<MemoryView, IpcError> {
    let root = Arc::clone(root.inner());
    run_blocking(move || {
        let dir = bot_folder::folder_of(&root.0, &id)?;
        Ok::<_, AppError>(bot_memory::view(&dir))
    })
    .await
}

/// Replaces the bot's memory with what the person wrote.
#[tauri::command]
#[specta::specta]
pub async fn bots_memory_save(
    root: State<'_, Arc<BotsRoot>>,
    id: String,
    text: String,
) -> Result<MemoryView, IpcError> {
    let root = Arc::clone(root.inner());
    run_blocking(move || {
        let dir = bot_folder::folder_of(&root.0, &id)?;
        Ok::<_, AppError>(bot_memory::save(&dir, &text)?)
    })
    .await
}

/// The skills a bot has, for the details tab.
#[tauri::command]
#[specta::specta]
pub async fn bots_skills(
    root: State<'_, Arc<BotsRoot>>,
    id: String,
) -> Result<Vec<BotSkill>, IpcError> {
    let root = Arc::clone(root.inner());
    run_blocking(move || {
        let dir = bot_folder::folder_of(&root.0, &id)?;
        Ok::<_, AppError>(bot_skills::list(&dir))
    })
    .await
}

/// Copies a skill folder the person picked into the bot. Returns the bot's skills after it.
#[tauri::command]
#[specta::specta]
pub async fn bots_skill_add(
    root: State<'_, Arc<BotsRoot>>,
    id: String,
    path: String,
) -> Result<Vec<BotSkill>, IpcError> {
    let root = Arc::clone(root.inner());
    run_blocking(move || {
        let dir = bot_folder::folder_of(&root.0, &id)?;
        Ok::<_, AppError>(bot_skills::add(&dir, Path::new(&path))?)
    })
    .await
}

/// Lists installed skills and their activation state. The runtime only loads enabled copies.
#[tauri::command]
#[specta::specta]
pub async fn bots_skills_inventory(
    root: State<'_, Arc<BotsRoot>>,
    id: String,
) -> Result<Vec<bot_skills::ManagedBotSkill>, IpcError> {
    let root = Arc::clone(root.inner());
    run_blocking(move || {
        let dir = bot_folder::folder_of(&root.0, &id)?;
        Ok::<_, AppError>(bot_skills::inventory(&dir))
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn bots_skill_preview(
    root: State<'_, Arc<BotsRoot>>,
    id: String,
    path: String,
) -> Result<bot_skills::BotSkillPreview, IpcError> {
    let root = Arc::clone(root.inner());
    run_blocking(move || {
        bot_folder::folder_of(&root.0, &id)?;
        let source = checked_skill_source(&root.0, Path::new(&path))?;
        Ok::<_, AppError>(bot_skills::preview(&source)?)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn bots_skill_inspect(
    root: State<'_, Arc<BotsRoot>>,
    id: String,
    name: String,
) -> Result<bot_skills::BotSkillPreview, IpcError> {
    let root = Arc::clone(root.inner());
    run_blocking(move || {
        let dir = bot_folder::folder_of(&root.0, &id)?;
        Ok::<_, AppError>(bot_skills::inspect(&dir, &name)?)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn bots_skill_install_reviewed(
    root: State<'_, Arc<BotsRoot>>,
    id: String,
    path: String,
    name: String,
    digest: String,
) -> Result<Vec<bot_skills::ManagedBotSkill>, IpcError> {
    let root = Arc::clone(root.inner());
    run_blocking(move || {
        let dir = bot_folder::folder_of(&root.0, &id)?;
        let source = checked_skill_source(&root.0, Path::new(&path))?;
        bot_skills::install_proposal(&dir, &source, &name, &digest)?;
        Ok::<_, AppError>(bot_skills::inventory(&dir))
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn bots_skill_set_enabled(
    root: State<'_, Arc<BotsRoot>>,
    id: String,
    name: String,
    enabled: bool,
) -> Result<Vec<bot_skills::ManagedBotSkill>, IpcError> {
    let root = Arc::clone(root.inner());
    run_blocking(move || {
        let dir = bot_folder::folder_of(&root.0, &id)?;
        Ok::<_, AppError>(bot_skills::set_enabled(&dir, &name, enabled)?)
    })
    .await
}

fn checked_skill_source(root: &Path, chosen: &Path) -> Result<std::path::PathBuf, BotError> {
    if !chosen.is_absolute() || !std::fs::symlink_metadata(chosen)?.is_dir() {
        return Err(BotError::InvalidSkill);
    }
    let actual = std::fs::canonicalize(chosen)?;
    let data = std::fs::canonicalize(root.parent().unwrap_or(root))?;
    if actual.starts_with(&data) || data.starts_with(&actual) {
        return Err(BotError::InvalidSkill);
    }
    Ok(actual)
}

/// Takes a skill out of the bot. Returns the bot's skills after it.
#[tauri::command]
#[specta::specta]
pub async fn bots_skill_remove(
    root: State<'_, Arc<BotsRoot>>,
    id: String,
    name: String,
) -> Result<Vec<BotSkill>, IpcError> {
    let root = Arc::clone(root.inner());
    run_blocking(move || {
        let dir = bot_folder::folder_of(&root.0, &id)?;
        Ok::<_, AppError>(bot_skills::remove(&dir, &name)?)
    })
    .await
}

/// MCP commands carry secrets, so only the main window may call them, like `bots_connections`.
fn main_window(window: &WebviewWindow) -> Result<(), IpcError> {
    if window.label() == "main" {
        Ok(())
    } else {
        Err(AppError::ChangeRefused("Open the bot in Lynx to manage its MCP servers.").into())
    }
}

/// The MCP servers a bot has, by name and where each runs. Their secrets are not listed.
#[tauri::command]
#[specta::specta]
pub async fn bots_mcp_servers(
    window: WebviewWindow,
    root: State<'_, Arc<BotsRoot>>,
    id: String,
) -> Result<Vec<BotMcpServer>, IpcError> {
    main_window(&window)?;
    let root = Arc::clone(root.inner());
    run_blocking(move || {
        let dir = bot_folder::folder_of(&root.0, &id)?;
        Ok::<_, AppError>(bot_mcp::list(&dir)?)
    })
    .await
}

/// Reviews the configured endpoint(s) without launching anything or returning authentication data.
#[tauri::command]
#[specta::specta]
pub async fn bots_mcp_review(
    window: WebviewWindow,
    root: State<'_, Arc<BotsRoot>>,
    id: String,
    config: String,
) -> Result<bot_mcp::BotMcpReview, IpcError> {
    main_window(&window)?;
    let root = Arc::clone(root.inner());
    run_blocking(move || {
        let dir = bot_folder::folder_of(&root.0, &id)?;
        Ok::<_, AppError>(bot_mcp::review(&dir, &config)?)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn bots_mcp_add_reviewed(
    window: WebviewWindow,
    root: State<'_, Arc<BotsRoot>>,
    id: String,
    config: String,
    digest: String,
) -> Result<Vec<BotMcpServer>, IpcError> {
    main_window(&window)?;
    let root = Arc::clone(root.inner());
    run_blocking(move || {
        let dir = bot_folder::folder_of(&root.0, &id)?;
        Ok::<_, AppError>(bot_mcp::add_reviewed(&dir, &config, &digest)?)
    })
    .await
}

#[derive(serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase", tag = "status")]
pub enum BotMcpProbe {
    Connected { tools: Vec<String> },
    Failed { message: String },
}

/// Tests a saved server by initialization and tool discovery, not by calling the tools.
#[tauri::command]
#[specta::specta]
pub async fn bots_mcp_probe(
    window: WebviewWindow,
    root: State<'_, Arc<BotsRoot>>,
    id: String,
    name: String,
) -> Result<BotMcpProbe, IpcError> {
    main_window(&window)?;
    let root = Arc::clone(root.inner());
    run_blocking(move || {
        let dir = bot_folder::folder_of(&root.0, &id)?;
        let servers = bot_mcp::servers(&dir)?;
        let server = servers.get(&name).ok_or(BotError::UnknownMcp)?;
        Ok::<_, AppError>(match super::chatgpt_mcp::probe(&dir, server) {
            Ok(tools) => BotMcpProbe::Connected { tools },
            Err(message) => BotMcpProbe::Failed { message },
        })
    })
    .await
}

/// Takes an MCP server out of a bot. Returns the bot's servers after it.
#[tauri::command]
#[specta::specta]
pub async fn bots_mcp_remove(
    window: WebviewWindow,
    root: State<'_, Arc<BotsRoot>>,
    id: String,
    name: String,
) -> Result<Vec<BotMcpServer>, IpcError> {
    main_window(&window)?;
    let root = Arc::clone(root.inner());
    run_blocking(move || {
        let dir = bot_folder::folder_of(&root.0, &id)?;
        Ok::<_, AppError>(bot_mcp::remove(&dir, &name)?)
    })
    .await
}

/// Replaces a channel's members, and returns the channel as it now is.
#[tauri::command]
#[specta::specta]
pub async fn channels_update_members(
    chat: State<'_, Arc<ChannelChat>>,
    id: String,
    members: Vec<String>,
) -> Result<ChannelSummary, IpcError> {
    let chat = Arc::clone(chat.inner());
    run_blocking(move || Ok::<_, AppError>(chat.update_members(&id, members)?)).await
}

/// Removes a bot with its conversation. Refused while the bot is answering.
#[tauri::command]
#[specta::specta]
pub async fn bots_delete(
    app: AppHandle,
    chat: State<'_, Arc<BotChat>>,
    processes: State<'_, Arc<BotProcesses>>,
    orchestration: State<'_, Arc<Orchestration>>,
    id: String,
) -> Result<(), IpcError> {
    let chat = Arc::clone(chat.inner());
    let processes = Arc::clone(processes.inner());
    let orchestration = Arc::clone(orchestration.inner());
    let team_changed = run_blocking(move || {
        Ok::<_, AppError>(delete_bot(&chat, &processes, &orchestration, &id)?)
    })
    .await?;
    if team_changed {
        let _ = TeamChanged {}.emit(&app);
    }
    Ok(())
}

/// What deleting a bot takes with it, for the confirmation. Changes nothing.
#[tauri::command]
#[specta::specta]
pub async fn bots_delete_impact(
    team: State<'_, Arc<TeamService>>,
    orchestration: State<'_, Arc<Orchestration>>,
    id: String,
) -> Result<DeleteImpact, IpcError> {
    let team = Arc::clone(team.inner());
    let orchestration = Arc::clone(orchestration.inner());
    run_blocking(move || delete_impact(&team, &orchestration, &id)).await
}

/// The folder goes first, so a bot that is answering is refused before the team is touched. Once the folder is
/// gone the bot is gone, so a team that fails to drop it is logged and the delete still succeeds. Returns
/// whether the team lost a member.
fn delete_bot(
    chat: &BotChat,
    processes: &BotProcesses,
    orchestration: &Orchestration,
    id: &str,
) -> Result<bool, BotError> {
    chat.delete(id)?;
    // What the bot left running goes with it.
    processes.stop_all(id);
    // Every session the removed team members held stops with them. Best effort: the bot is deleted already.
    match orchestration.remove_bot_members(id) {
        Ok(removed) => Ok(removed > 0),
        Err(error) => {
            log::error!("could not remove bot {id} from the team: {error}");
            Ok(false)
        }
    }
}

/// How a bot's own tools show a message they saved: as a chat event, so the chat shows it at once.
pub fn announce_message(app: AppHandle) -> Announce {
    Arc::new(move |thread: &str, message: &ChatMessage| {
        let _ = ChatMessageAdded {
            thread: thread.to_owned(),
            message: message.clone(),
        }
        .emit(&app);
    })
}

/// The projects in which the person let a bot read and coordinate workers.
#[tauri::command]
#[specta::specta]
pub async fn bots_grants(
    root: State<'_, Arc<BotsRoot>>,
    id: String,
) -> Result<Vec<Grant>, IpcError> {
    let root = Arc::clone(root.inner());
    run_blocking(move || Ok::<_, AppError>(bot_folder::grants(&root.0, &id)?)).await
}

/// Applies the stored request the person approved and wakes the bot to continue.
#[tauri::command]
#[specta::specta]
#[allow(clippy::too_many_arguments)]
pub async fn bots_approve_access(
    app: AppHandle,
    chat: State<'_, Arc<BotChat>>,
    root: State<'_, Arc<BotsRoot>>,
    repos: State<'_, Arc<dyn RegisteredRepos>>,
    team: State<'_, Arc<TeamService>>,
    catalog: State<'_, Arc<BotCatalog>>,
    id: String,
    thread: String,
    message_id: String,
) -> Result<BotReply, IpcError> {
    let chat = Arc::clone(chat.inner());
    let root = Arc::clone(root.inner());
    let repos = Arc::clone(repos.inner());
    let team = Arc::clone(team.inner());
    let catalog = Arc::clone(catalog.inner());
    run_blocking(move || {
        let (note, configuration, review) =
            chat.resolve_request(&id, &thread, &message_id, AccessState::Approved, |asked| {
                if asked.kind == RequestKind::GithubReview {
                    let draft = asked
                        .github_review
                        .clone()
                        .ok_or(BotError::UnknownRequest)?;
                    return Ok((String::new(), false, Some(draft)));
                }
                Ok((
                    apply_access(
                        &root.0,
                        &id,
                        &message_id,
                        repos.as_ref(),
                        team.as_ref(),
                        asked,
                    )?,
                    asked.kind == RequestKind::Configuration,
                    None,
                ))
            })?;
        let session = SessionKey::thread(&id, &thread);
        if let Some(review) = review {
            // The stored request has been consumed. A lost remote response cannot make the
            // same chat card send a second time; the broker also reserves this exact SHA.
            let result = tauri::async_runtime::block_on(catalog.publish_direct(&id, *review));
            let (ok, note) = match result {
                Ok(receipt) => (true, format!("GitHub review posted: {}", receipt.url)),
                Err(error) => (false, error),
            };
            let message = chat.record_github_review_result(&id, &thread, ok, &note)?;
            let _ = ChatMessageAdded {
                thread: bot_thread::key_of(&id, &thread),
                message,
            }
            .emit(&app);
            return Ok(BotReply { ok, text: note });
        }
        if configuration {
            chat.wake(&session, &note);
            BotChat::kick(Arc::clone(&chat), session);
            return Ok(BotReply {
                ok: true,
                text: note,
            });
        }
        let _ = TeamChanged {}.emit(&app);
        let key = bot_thread::key_of(&id, &thread);
        let mut on_text = |piece: &str| {
            let _ = BotReplyDelta {
                thread: key.clone(),
                author: id.clone(),
                text: piece.to_owned(),
            }
            .emit(&app);
        };
        match chat.resume(&id, &thread, &note, &mut on_text) {
            Ok(message) => {
                BotChat::kick(Arc::clone(&chat), session);
                Ok::<_, AppError>(BotReply {
                    ok: message.author == Author::Bot,
                    text: message.text,
                })
            }
            Err(BotError::Busy) => {
                // This request's reply is already visible, but a newer turn may be running.
                // The approval was applied once; queue only its continuation.
                chat.wake(&session, &note);
                BotChat::kick(Arc::clone(&chat), session);
                Ok(BotReply {
                    ok: true,
                    text: note,
                })
            }
            Err(error) => Err(error.into()),
        }
    })
    .await
}

fn apply_access(
    root: &Path,
    id: &str,
    message_id: &str,
    repos: &dyn RegisteredRepos,
    team: &TeamService,
    asked: &AccessRequest,
) -> Result<String, BotError> {
    Ok(match asked.kind {
        RequestKind::Project | RequestKind::Workers => {
            let repo_id = asked.repo_id.as_deref().ok_or(BotError::UnknownRepo)?;
            let project = repos
                .repos()
                .into_iter()
                .find(|repo| repo.id == repo_id)
                .ok_or(BotError::UnknownRepo)?;
            if asked.kind == RequestKind::Workers {
                // A legacy card requested only worker coordination on an already-approved project.
                // It can be settled, but must never create new access if that project was revoked.
                if !bot_folder::grants(root, id)?
                    .iter()
                    .any(|grant| grant.id == repo_id)
                {
                    return Err(BotError::ProjectAccessRequired);
                }
                return Ok(format!(
                    "Seu acesso a {} já permite ler o contexto e coordenar workers. Retome a tarefa de onde parou.",
                    project.name
                ));
            }
            let worktree = main_team_worktree(repos, repo_id)?;
            bot_folder::grant_after_preparing(
                root,
                id,
                Grant {
                    id: project.id,
                    name: project.name.clone(),
                },
                || prepare_bot_worktree_team(root, team, id, &worktree),
                |created| {
                    if let Some(member) = created
                        && let Err(error) = team.dismiss_member(&member)
                    {
                        log::error!("could not remove an uncommitted project team member: {error}");
                    }
                },
            )?;
            format!(
                "A pessoa aprovou seu acesso a {} para ler o contexto e coordenar workers. Retome a tarefa de onde parou.",
                project.name
            )
        }
        RequestKind::Commands => {
            command_permissions::allow(root, id, &asked.items)?;
            format!(
                "A pessoa liberou estes comandos para você: {}. Retome a tarefa de onde parou.",
                asked.items.join(", ")
            )
        }
        RequestKind::GithubReview => return Err(BotError::UnknownRequest),
        RequestKind::Configuration => asked
            .configuration
            .as_ref()
            .ok_or(BotError::UnknownRequest)?
            .apply(root, id, message_id)?,
    })
}

/// Project access includes the bot's coordinator membership in the project's main worktree team.
pub fn ensure_bot_project_team(
    bots_dir: &Path,
    repos: &dyn RegisteredRepos,
    team: &TeamService,
    bot: &str,
    repo_id: &str,
) -> Result<(), BotError> {
    let worktree = main_team_worktree(repos, repo_id)?;
    ensure_bot_worktree_team(bots_dir, team, bot, &worktree)
}

fn main_team_worktree(repos: &dyn RegisteredRepos, repo_id: &str) -> Result<String, BotError> {
    let worktrees = repos
        .team_worktrees(repo_id)
        .map_err(BotError::ProjectTeam)?;
    let mut mains = worktrees.into_iter().filter(|(_, is_main)| *is_main);
    match (mains.next(), mains.next()) {
        (Some((worktree, _)), None) => Ok(worktree),
        _ => Err(BotError::ProjectTeam(
            "the project does not have exactly one registered main worktree".to_owned(),
        )),
    }
}

/// Used only for an exact, already-authorized registered checkout.
pub(crate) fn ensure_bot_worktree_team(
    bots_dir: &Path,
    team: &TeamService,
    bot: &str,
    worktree: &str,
) -> Result<(), BotError> {
    prepare_bot_worktree_team(bots_dir, team, bot, worktree).map(|_| ())
}

/// Prepare the coordinator in the exact Team, returning its ID only if this call created it.
fn prepare_bot_worktree_team(
    bots_dir: &Path,
    team: &TeamService,
    bot: &str,
    worktree: &str,
) -> Result<Option<String>, BotError> {
    if team
        .members()
        .map_err(|error| BotError::ProjectTeam(error.to_string()))?
        .iter()
        .any(|member| member.bot_id.as_deref() == Some(bot) && member.worktree == worktree)
    {
        return Ok(None);
    }
    let role = bot_folder::detail(bots_dir, bot)?.name;
    match team.add_member(NewTeamMember::Bot {
        bot_id: bot.to_owned(),
        role,
        worktree: worktree.to_owned(),
    }) {
        Ok(member) => Ok(Some(member.id)),
        Err(error)
            if team.members().is_ok_and(|members| {
                members.iter().any(|member| {
                    member.bot_id.as_deref() == Some(bot) && member.worktree == worktree
                })
            }) =>
        {
            let _ = error;
            Ok(None)
        }
        Err(error) => Err(BotError::ProjectTeam(error.to_string())),
    }
}

/// Brings existing project grants into the unified project/team model when Lynx starts.
pub fn reconcile_project_teams(bots_dir: &Path, repos: &dyn RegisteredRepos, team: &TeamService) {
    let bots = match bot_folder::list(bots_dir) {
        Ok(bots) => bots,
        Err(error) => {
            log::error!("could not read bots while reconciling project teams: {error}");
            return;
        }
    };
    for bot in bots {
        let Ok(folder) = bot_folder::BotFolder::existing(bots_dir, &bot.id) else {
            continue;
        };
        let Ok(settings) = folder.settings() else {
            continue;
        };
        for project in settings.projects {
            if let Err(error) = ensure_bot_project_team(bots_dir, repos, team, &bot.id, &project.id)
            {
                log::error!(
                    "could not add bot {} to project {} team: {error}",
                    bot.id,
                    project.id
                );
            }
        }
    }
}

/// Refuses a bot's access request. The bot sees the refusal in the conversation.
#[tauri::command]
#[specta::specta]
pub async fn bots_deny_access(
    chat: State<'_, Arc<BotChat>>,
    id: String,
    thread: String,
    message_id: String,
) -> Result<(), IpcError> {
    let chat = Arc::clone(chat.inner());
    run_blocking(move || {
        let kind =
            chat.resolve_request(&id, &thread, &message_id, AccessState::Denied, |asked| {
                Ok(asked.kind)
            })?;
        if matches!(kind, RequestKind::Configuration | RequestKind::GithubReview) {
            let session = SessionKey::thread(&id, &thread);
            let note = if kind == RequestKind::GithubReview {
                "The owner refused to post this review. Do not publish or ask again without a new request."
            } else { bot_configuration::REFUSED };
            chat.wake(&session, note);
            BotChat::kick(Arc::clone(&chat), session);
        }
        Ok::<_, AppError>(())
    })
    .await
}

/// Takes back project access, including worker coordination. Returns the remaining projects.
#[tauri::command]
#[specta::specta]
pub async fn bots_revoke_access(
    app: AppHandle,
    root: State<'_, Arc<BotsRoot>>,
    orchestration: State<'_, Arc<Orchestration>>,
    repos: State<'_, Arc<dyn RegisteredRepos>>,
    id: String,
    repo_id: String,
) -> Result<Vec<Grant>, IpcError> {
    let root = Arc::clone(root.inner());
    let orchestration = Arc::clone(orchestration.inner());
    let repos = Arc::clone(repos.inner());
    let grants = run_blocking(move || {
        let worktrees = repos.team_worktrees(&repo_id).map_err(BotError::ProjectTeam)?;
        let previous = bot_folder::grants(&root.0, &id)?
            .into_iter()
            .find(|grant| grant.id == repo_id);
        bot_folder::revoke(&root.0, &id, &repo_id)?;
        let cleanup = (|| {
            for (worktree, _) in worktrees {
                orchestration.remove_bot_members_from_worktree(&id, &worktree)
                    .map_err(|error| BotError::ProjectTeam(error.to_string()))?;
            }
            Ok::<_, BotError>(())
        })();
        if let Err(error) = cleanup {
            if let Some(grant) = previous
                && let Err(restore_error) = bot_folder::grant(&root.0, &id, grant)
            {
                log::error!(
                    "could not restore bot {id}'s project grant after team cleanup failed: {restore_error}"
                );
            }
            return Err(error.into());
        }
        Ok::<_, AppError>(bot_folder::grants(&root.0, &id)?)
    })
    .await?;
    let _ = TeamChanged {}.emit(&app);
    Ok(grants)
}

/// The workers a bot started, and whether each still runs, for the bot's agents tab.
#[tauri::command]
#[specta::specta]
pub async fn bots_workers(
    orchestration: State<'_, Arc<Orchestration>>,
    id: String,
) -> Result<Vec<WorkerRow>, IpcError> {
    let orchestration = Arc::clone(orchestration.inner());
    run_blocking(move || Ok::<_, AppError>(orchestration.workers_of_bot(&id)?)).await
}

/// The persisted work items and current worker projections for a bot or one exact origin.
#[tauri::command]
#[specta::specta]
pub async fn bots_work(
    orchestration: State<'_, Arc<Orchestration>>,
    root: State<'_, Arc<BotsRoot>>,
    bot: String,
    origin: Option<String>,
) -> Result<Vec<crate::orchestration::bot_work::BotWorkItem>, IpcError> {
    let orchestration = Arc::clone(orchestration.inner());
    let root = Arc::clone(root.inner());
    run_blocking(move || {
        bot_folder::BotFolder::existing(&root.0, &bot)?;
        if let Some(origin) = &origin
            && !origin
                .parse::<SessionKey>()
                .is_ok_and(|key| key.bot() == bot)
        {
            return Err(AppError::ChangeRefused("Unknown bot work origin"));
        }
        Ok(orchestration.bot_work(&bot, origin.as_deref())?)
    })
    .await
}

/// One bot's settings, instructions and folder, for the details tab.
#[tauri::command]
#[specta::specta]
pub async fn bots_get(root: State<'_, Arc<BotsRoot>>, id: String) -> Result<BotDetail, IpcError> {
    let root = Arc::clone(root.inner());
    run_blocking(move || Ok::<_, AppError>(bot_folder::detail(&root.0, &id)?)).await
}

/// One thread of a bot, oldest message first.
#[tauri::command]
#[specta::specta]
pub async fn bots_conversation(
    chat: State<'_, Arc<BotChat>>,
    id: String,
    thread: String,
) -> Result<Vec<ChatMessage>, IpcError> {
    let chat = Arc::clone(chat.inner());
    run_blocking(move || Ok::<_, AppError>(chat.history(&id, &thread)?)).await
}

/// The threads of a bot, the most recently active first. A bot with none gets its first.
#[tauri::command]
#[specta::specta]
pub async fn bots_threads(
    chat: State<'_, Arc<BotChat>>,
    id: String,
) -> Result<Vec<ThreadSummary>, IpcError> {
    let chat = Arc::clone(chat.inner());
    run_blocking(move || Ok::<_, AppError>(chat.threads(&id)?)).await
}

/// Starts a new thread with a bot.
#[tauri::command]
#[specta::specta]
pub async fn bots_thread_create(
    chat: State<'_, Arc<BotChat>>,
    id: String,
) -> Result<ThreadSummary, IpcError> {
    let chat = Arc::clone(chat.inner());
    run_blocking(move || Ok::<_, AppError>(chat.create_thread(&id)?)).await
}

/// Gives a thread a title; a blank one makes it untitled again.
#[tauri::command]
#[specta::specta]
pub async fn bots_thread_rename(
    chat: State<'_, Arc<BotChat>>,
    id: String,
    thread: String,
    title: String,
) -> Result<ThreadSummary, IpcError> {
    let chat = Arc::clone(chat.inner());
    run_blocking(move || Ok::<_, AppError>(chat.rename_thread(&id, &thread, &title)?)).await
}

/// Removes a thread with its conversation. Refused while the bot is answering.
#[tauri::command]
#[specta::specta]
pub async fn bots_thread_delete(
    chat: State<'_, Arc<BotChat>>,
    id: String,
    thread: String,
) -> Result<(), IpcError> {
    let chat = Arc::clone(chat.inner());
    run_blocking(move || Ok::<_, AppError>(chat.delete_thread(&id, &thread)?)).await
}

/// Stops the answer a bot is writing in a thread. What it had written stays there, marked as stopped.
#[tauri::command]
#[specta::specta]
pub async fn bots_stop(
    chat: State<'_, Arc<BotChat>>,
    id: String,
    thread: String,
) -> Result<bool, IpcError> {
    let chat = Arc::clone(chat.inner());
    run_blocking(move || Ok::<_, AppError>(chat.stop(&id, &thread))).await
}

/// Stops the answer of a channel: who is writing, and who was waiting. What was written stays.
#[tauri::command]
#[specta::specta]
pub async fn channels_stop(
    chat: State<'_, Arc<ChannelChat>>,
    id: String,
) -> Result<bool, IpcError> {
    let chat = Arc::clone(chat.inner());
    run_blocking(move || Ok::<_, AppError>(chat.stop(&id))).await
}

/// Every channel, by name.
#[tauri::command]
#[specta::specta]
pub async fn channels_list(
    chat: State<'_, Arc<ChannelChat>>,
) -> Result<Vec<ChannelSummary>, IpcError> {
    let chat = Arc::clone(chat.inner());
    run_blocking(move || Ok::<_, AppError>(chat.list()?)).await
}

/// Makes a channel with its members.
#[tauri::command]
#[specta::specta]
pub async fn channels_create(
    chat: State<'_, Arc<ChannelChat>>,
    channel: NewChannel,
) -> Result<ChannelSummary, IpcError> {
    let chat = Arc::clone(chat.inner());
    run_blocking(move || Ok::<_, AppError>(chat.create(channel)?)).await
}

/// Removes a channel with its conversation. Refused while the channel is answering.
#[tauri::command]
#[specta::specta]
pub async fn channels_delete(
    chat: State<'_, Arc<ChannelChat>>,
    id: String,
) -> Result<(), IpcError> {
    let chat = Arc::clone(chat.inner());
    run_blocking(move || Ok::<_, AppError>(chat.delete(&id)?)).await
}

/// The conversation of a channel, oldest message first.
#[tauri::command]
#[specta::specta]
pub async fn channels_conversation(
    chat: State<'_, Arc<ChannelChat>>,
    id: String,
) -> Result<Vec<ChatMessage>, IpcError> {
    let chat = Arc::clone(chat.inner());
    run_blocking(move || Ok::<_, AppError>(chat.history(&id)?)).await
}

/// Sends the person's message to a channel. While the members answer, the channel's events go out as
/// they happen: each message saved, the status of the answer, and the pieces of each reply.
#[tauri::command]
#[specta::specta]
pub async fn channels_chat(
    app: AppHandle,
    chat: State<'_, Arc<ChannelChat>>,
    id: String,
    text: String,
) -> Result<(), IpcError> {
    let chat = Arc::clone(chat.inner());
    run_blocking(move || {
        let mut events = ChannelEvents {
            thread: ConversationKey::Channel { id: id.clone() }.to_string(),
            app,
        };
        Ok::<_, AppError>(chat.send_streaming(&id, &text, &mut events)?)
    })
    .await
}

/// The turns of a bot's thread that are not finished, oldest first: queued, running, or interrupted.
#[tauri::command]
#[specta::specta]
pub async fn bots_turns(
    chat: State<'_, Arc<BotChat>>,
    id: String,
    thread: String,
) -> Result<Vec<TurnRecord>, IpcError> {
    let chat = Arc::clone(chat.inner());
    run_blocking(move || Ok::<_, AppError>(chat.turns(&id, &thread)?)).await
}

/// Sends the person's message as turn `turn`. A free thread answers it now and streams the answer; a thread
/// that is answering takes the message into its queue and returns at once as `queued`.
#[tauri::command]
#[specta::specta]
pub async fn bots_queue_send(
    app: AppHandle,
    chat: State<'_, Arc<BotChat>>,
    id: String,
    thread: String,
    turn: String,
    text: String,
) -> Result<Submitted, IpcError> {
    let chat = Arc::clone(chat.inner());
    run_blocking(move || {
        let mut on_text = stream_to(app, id.clone(), thread.clone());
        let submitted = chat.queue_turn(&id, &thread, &turn, &text, &mut on_text)?;
        after_answer(&chat, &submitted, &id, &thread);
        Ok::<_, AppError>(submitted)
    })
    .await
}

/// Attaches an image to the user's next turn without mixing bytes into conversation history.
#[tauri::command]
#[specta::specta]
pub async fn bots_send_image(
    app: AppHandle,
    chat: State<'_, Arc<BotChat>>,
    id: String,
    thread: String,
    turn: String,
    text: String,
    image: super::bot_image::ImageUpload,
) -> Result<Submitted, IpcError> {
    let chat = Arc::clone(chat.inner());
    run_blocking(move || {
        let image = super::bot_image::PreparedImage::upload(image)?;
        let mut on_text = stream_to(app, id.clone(), thread.clone());
        let submitted = chat.queue_image_turn(&id, &thread, &turn, &text, &image, &mut on_text)?;
        after_answer(&chat, &submitted, &id, &thread);
        Ok::<_, AppError>(submitted)
    })
    .await
}

/// Fetches the bytes only when the UI displays an image card belonging to this thread.
#[tauri::command]
#[specta::specta]
pub async fn bots_read_image(
    chat: State<'_, Arc<BotChat>>,
    id: String,
    thread: String,
    image: String,
) -> Result<crate::files::file_image::FileImage, IpcError> {
    let chat = Arc::clone(chat.inner());
    run_blocking(move || Ok::<_, AppError>(chat.read_image(&id, &thread, &image)?)).await
}

/// Saves only a persisted attachment, at the path the person chooses in the native dialog.
#[tauri::command]
#[specta::specta]
pub async fn bots_save_image(
    app: AppHandle,
    chat: State<'_, Arc<BotChat>>,
    id: String,
    thread: String,
    image: String,
) -> Result<bool, IpcError> {
    let chat = Arc::clone(chat.inner());
    run_blocking(move || {
        let (name, data) = chat.image_for_save(&id, &thread, &image)?;
        let basename = name.rsplit(['/', '\\']).next().unwrap_or("image.png");
        let Some(target) = app
            .dialog()
            .file()
            .set_file_name(basename)
            .add_filter("PNG", &["png"])
            .blocking_save_file()
        else {
            return Ok::<_, AppError>(false);
        };
        let write = || -> std::io::Result<()> {
            let target = target
                .into_path()
                .map_err(|error| std::io::Error::other(error.to_string()))?;
            let parent = target
                .parent()
                .filter(|path| !path.as_os_str().is_empty())
                .ok_or_else(|| {
                    std::io::Error::other("The selected image destination is invalid.")
                })?;
            let mut file = tempfile::NamedTempFile::new_in(parent)?;
            file.write_all(&data)?;
            file.persist(target).map_err(|error| error.error)?;
            Ok(())
        };
        write().map_err(BotError::Io)?;
        Ok(true)
    })
    .await
}

/// Parar e enviar, as one command: stops `stop_turn` while it is still the turn answered, then queues `turn`
/// behind what was queued before it, or answers it now when the thread is free.
#[tauri::command]
#[specta::specta]
pub async fn bots_stop_and_send(
    app: AppHandle,
    chat: State<'_, Arc<BotChat>>,
    id: String,
    thread: String,
    stop_turn: Option<String>,
    turn: String,
    text: String,
) -> Result<Submitted, IpcError> {
    let chat = Arc::clone(chat.inner());
    run_blocking(move || {
        let mut on_text = stream_to(app, id.clone(), thread.clone());
        let submitted = chat.stop_and_send(
            &id,
            &thread,
            stop_turn.as_deref(),
            &turn,
            &text,
            &mut on_text,
        )?;
        after_answer(&chat, &submitted, &id, &thread);
        Ok::<_, AppError>(submitted)
    })
    .await
}

/// Stops the turn `turn`, only while it is the one being answered. Returns whether the stop was asked.
#[tauri::command]
#[specta::specta]
pub async fn bots_stop_turn(
    chat: State<'_, Arc<BotChat>>,
    id: String,
    thread: String,
    turn: String,
) -> Result<bool, IpcError> {
    let chat = Arc::clone(chat.inner());
    run_blocking(move || Ok::<_, AppError>(chat.stop_turn(&id, &thread, &turn))).await
}

/// Takes a queued message out of the queue, before its turn starts.
#[tauri::command]
#[specta::specta]
pub async fn bots_queue_cancel(
    chat: State<'_, Arc<BotChat>>,
    id: String,
    thread: String,
    turn: String,
) -> Result<(), IpcError> {
    let chat = Arc::clone(chat.inner());
    run_blocking(move || Ok::<_, AppError>(chat.cancel(&id, &thread, &turn)?)).await
}

/// Asks again for an interrupted turn, on purpose. It streams its answer when the thread is free, and waits
/// in the queue, in its place, when it is not.
#[tauri::command]
#[specta::specta]
pub async fn bots_retry(
    app: AppHandle,
    chat: State<'_, Arc<BotChat>>,
    id: String,
    thread: String,
    turn: String,
) -> Result<Submitted, IpcError> {
    let chat = Arc::clone(chat.inner());
    run_blocking(move || {
        let mut on_text = stream_to(app, id.clone(), thread.clone());
        let submitted = chat.retry(&id, &thread, &turn, &mut on_text)?;
        after_answer(&chat, &submitted, &id, &thread);
        Ok::<_, AppError>(submitted)
    })
    .await
}

/// Runs the queued messages of a thread that is free, as after the app was reopened, streaming each answer.
#[tauri::command]
#[specta::specta]
pub async fn bots_queue_run(
    app: AppHandle,
    chat: State<'_, Arc<BotChat>>,
    id: String,
    thread: String,
) -> Result<(), IpcError> {
    let chat = Arc::clone(chat.inner());
    run_blocking(move || {
        let mut on_text = stream_to(app, id.clone(), thread.clone());
        chat.run_queue(&id, &thread, &mut on_text)?;
        // News that came while the queue ran is read now that the thread is free.
        BotChat::kick(Arc::clone(&chat), SessionKey::thread(&id, &thread));
        Ok::<_, AppError>(())
    })
    .await
}

/// The pieces of a bot's answer, sent to the screen under the thread's key as they are written.
fn stream_to(app: AppHandle, id: String, thread: String) -> impl FnMut(&str) {
    let key = bot_thread::key_of(&id, &thread);
    move |piece: &str| {
        let _ = BotReplyDelta {
            thread: key.clone(),
            author: id.clone(),
            text: piece.to_owned(),
        }
        .emit(&app);
    }
}

/// What a bot's answer leaves behind once it was written: the queue is read again and memory may be filed.
/// A queued message only waits, so it leaves nothing: the answer that holds the thread does this for it.
fn after_answer(chat: &Arc<BotChat>, submitted: &Submitted, id: &str, thread: &str) {
    if matches!(submitted, Submitted::Answered { .. }) {
        BotChat::kick(Arc::clone(chat), SessionKey::thread(id, thread));
        BotChat::after_turn(Arc::clone(chat), id.to_owned(), thread.to_owned());
    }
}

/// Turns what a channel's send reports into the events the screen listens to.
struct ChannelEvents {
    thread: String,
    app: AppHandle,
}

impl ChannelSink for ChannelEvents {
    fn text(&mut self, author: &str, piece: &str) {
        let _ = BotReplyDelta {
            thread: self.thread.clone(),
            author: author.to_owned(),
            text: piece.to_owned(),
        }
        .emit(&self.app);
    }

    fn status(&mut self, phase: &str, author: Option<&str>, waiting: &[String]) {
        let _ = ChannelStatus {
            thread: self.thread.clone(),
            phase: phase.to_owned(),
            author: author.map(str::to_owned),
            waiting: waiting.to_vec(),
        }
        .emit(&self.app);
    }

    fn message(&mut self, message: &ChatMessage) {
        let _ = ChatMessageAdded {
            thread: self.thread.clone(),
            message: message.clone(),
        }
        .emit(&self.app);
    }
}

/// Sends the user's message to a bot and waits for its answer. Each piece of the answer goes out as a
/// `BotReplyDelta` event while it is written. Off the main thread: an answer takes seconds.
#[tauri::command]
#[specta::specta]
pub async fn bots_chat(
    app: AppHandle,
    chat: State<'_, Arc<BotChat>>,
    id: String,
    thread: String,
    text: String,
) -> Result<BotReply, IpcError> {
    let chat = Arc::clone(chat.inner());
    run_blocking(move || {
        let key = bot_thread::key_of(&id, &thread);
        let mut on_text = |piece: &str| {
            let _ = BotReplyDelta {
                thread: key.clone(),
                author: id.clone(),
                text: piece.to_owned(),
            }
            .emit(&app);
        };
        let reply = chat.send_streaming(&id, &thread, &text, &mut on_text)?;
        // News that came while the thread answered is read now that it is free.
        BotChat::kick(Arc::clone(&chat), SessionKey::thread(&id, &thread));
        BotChat::after_turn(Arc::clone(&chat), id.clone(), thread.clone());
        Ok::<_, AppError>(reply)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub fn bots_chatgpt_status(login: State<'_, Arc<ChatGptLogin>>) -> ChatGptStatus {
    login.status()
}

/// Opens the browser and returns at once. The outcome comes later as an event.
#[tauri::command]
#[specta::specta]
pub fn bots_chatgpt_sign_in(login: State<'_, Arc<ChatGptLogin>>) -> ChatGptStatus {
    login.inner().sign_in()
}

/// Ends the session at OpenAI, a network call, so it runs off the main thread.
#[tauri::command]
#[specta::specta]
pub async fn bots_chatgpt_sign_out(
    login: State<'_, Arc<ChatGptLogin>>,
) -> Result<ChatGptStatus, IpcError> {
    let login = Arc::clone(login.inner());
    run_blocking(move || Ok::<_, AppError>(login.sign_out())).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::harness::HarnessId;
    use crate::bots::bot_processes::CommandHost;
    use crate::bots::claude_cli::ClaudeCli;
    use crate::orchestration::service::WorkerHost;
    use crate::orchestration::service_tests::FakeHost;
    use crate::persistence::AppDatabase;
    use crate::team::team_error::TeamError;
    use crate::team::team_model::NewTeamMember;
    use crate::team::team_model::{MessageKind, TeamMessage};
    use tempfile::TempDir;

    /// Bots here run no commands, so no terminal is ever asked for one.
    struct NoTerminals;

    impl CommandHost for NoTerminals {
        fn start(&self, _cwd: &Path, _command: &str) -> Result<String, String> {
            Err("no terminals in tests".to_owned())
        }
        fn running(&self, _session: &str) -> bool {
            false
        }
        fn output(&self, _session: &str) -> String {
            String::new()
        }
        fn stop(&self, _session: &str) {}
    }

    /// The team as the app builds it: a bot joins only while its folder is under `bots`.
    fn team_over(database: &Arc<AppDatabase>, bots: &Path) -> Arc<TeamService> {
        let bots = bots.to_path_buf();
        Arc::new(TeamService::new(
            Arc::clone(database),
            Box::new(move |bot_id: &str| bot_folder::folder_of(&bots, bot_id).is_ok()),
        ))
    }

    /// The docs bot joining the team of `/repo`.
    fn docs_joins() -> NewTeamMember {
        NewTeamMember::Bot {
            bot_id: "docs".to_owned(),
            role: "Docs".to_owned(),
            worktree: std::env::temp_dir()
                .join("repo")
                .to_string_lossy()
                .into_owned(),
        }
    }

    /// The orchestration over `team`, with a fake terminal host.
    fn orchestration_over(team: &Arc<TeamService>) -> Orchestration {
        Orchestration::new(Arc::clone(team), Arc::new(FakeHost::new()))
    }

    /// The bot's parts over one database file in `dir`, where the bot folder `docs` exists.
    fn parts(dir: &TempDir) -> (BotChat, BotProcesses, Arc<AppDatabase>) {
        let bots = dir.path().join("bots");
        bot_folder::BotFolder::open(&bots, "docs").expect("the folder opens");
        let claude = Arc::new(ClaudeCli::new(bots.clone(), dir.path().to_path_buf()));
        let chat = BotChat::new(bots.clone(), claude);
        let processes = BotProcesses::new(Arc::new(NoTerminals), bots);
        let database = Arc::new(AppDatabase::open(&dir.path().join("app.db")).expect("open"));
        (chat, processes, database)
    }

    struct ProjectRepos(Vec<(String, bool)>);

    impl RegisteredRepos for ProjectRepos {
        fn repos(&self) -> Vec<crate::bots::bot_access::RepoRef> {
            vec![crate::bots::bot_access::RepoRef {
                id: "repo".into(),
                name: "Documentation".into(),
            }]
        }

        fn folders_of(&self, _: &str) -> Vec<std::path::PathBuf> {
            vec![]
        }

        fn team_worktrees(&self, _: &str) -> Result<Vec<(String, bool)>, String> {
            Ok(self.0.clone())
        }
    }

    #[test]
    fn project_approval_waits_for_the_team_and_legacy_cards_cannot_restore_access() {
        let dir = TempDir::new().unwrap();
        let (_, _, database) = parts(&dir);
        let bots = dir.path().join("bots");
        let project = dir.path().join("project").to_string_lossy().into_owned();
        let repos = ProjectRepos(vec![(project.clone(), true)]);
        let request = AccessRequest {
            repo_id: Some("repo".into()),
            ..AccessRequest::default()
        };
        let failing = TeamService::new(Arc::clone(&database), Box::new(|_| false));
        assert!(matches!(
            apply_access(&bots, "docs", "card", &repos, &failing, &request),
            Err(BotError::ProjectTeam(_))
        ));
        assert!(bot_folder::grants(&bots, "docs").unwrap().is_empty());
        assert!(failing.members().unwrap().is_empty());

        let team = team_over(&database, &bots);
        let legacy = AccessRequest {
            kind: RequestKind::Workers,
            ..request.clone()
        };
        assert!(matches!(
            apply_access(&bots, "docs", "old-card", &repos, &team, &legacy),
            Err(BotError::ProjectAccessRequired)
        ));
        let answer = apply_access(&bots, "docs", "card", &repos, &team, &request).unwrap();
        assert!(answer.contains("ler o contexto e coordenar workers"));
        assert_eq!(
            bot_folder::grants(&bots, "docs").unwrap(),
            [Grant {
                id: "repo".into(),
                name: "Documentation".into(),
            }]
        );
        let members = team.members().unwrap();
        assert_eq!(members.len(), 1);
        assert_eq!(members[0].worktree, project);
        assert_eq!(members[0].bot_id.as_deref(), Some("docs"));
        apply_access(&bots, "docs", "old-card", &repos, &team, &legacy).unwrap();
        assert_eq!(team.members().unwrap().len(), 1);
        bot_folder::revoke(&bots, "docs", "repo").unwrap();
        assert!(matches!(
            apply_access(&bots, "docs", "old-card", &repos, &team, &legacy),
            Err(BotError::ProjectAccessRequired)
        ));
        assert!(bot_folder::grants(&bots, "docs").unwrap().is_empty());
    }

    #[test]
    fn settings_failure_does_not_leave_a_new_project_team_member_or_grant() {
        let dir = TempDir::new().unwrap();
        let (_, _, database) = parts(&dir);
        let bots = dir.path().join("bots");
        let worktree = dir.path().join("project").to_string_lossy().into_owned();
        let repos = ProjectRepos(vec![(worktree, true)]);
        let team = team_over(&database, &bots);
        // The destination of the atomic write is unavailable, but the old settings still read.
        std::fs::create_dir(bots.join("docs").join("bot.json.tmp")).unwrap();
        let request = AccessRequest {
            repo_id: Some("repo".into()),
            ..AccessRequest::default()
        };
        assert!(apply_access(&bots, "docs", "card", &repos, &team, &request).is_err());
        assert!(team.members().unwrap().is_empty());
        assert!(bot_folder::grants(&bots, "docs").unwrap().is_empty());
    }

    #[test]
    fn deleting_a_bot_removes_its_folder_and_its_place_in_the_team() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, processes, database) = parts(&dir);
        let team = team_over(&database, &dir.path().join("bots"));
        team.add_member(docs_joins()).expect("join");

        assert!(delete_bot(&chat, &processes, &orchestration_over(&team), "docs").expect("delete"));

        assert!(!dir.path().join("bots").join("docs").exists());
        assert!(team.snapshot().expect("snapshot").members.is_empty());
    }

    #[test]
    fn deleting_a_bot_stops_manually_attached_live_sessions_at_each_depth() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, processes, database) = parts(&dir);
        let team = team_over(&database, &dir.path().join("bots"));
        let bot = team.add_member(docs_joins()).expect("join");
        let host = Arc::new(FakeHost::new());
        let orchestration = Orchestration::new(Arc::clone(&team), host.clone());
        let start = |role: &str, orchestrator| {
            let session = host
                .start(role, &bot.worktree, "fake-terminal")
                .expect("terminal starts");
            let member = team
                .add_member(NewTeamMember::Agent {
                    role: role.to_owned(),
                    harness: Some(HarnessId::Claude),
                    parent_id: None,
                    orchestrator,
                    task: String::new(),
                    acceptance: String::new(),
                    depends_on: Vec::new(),
                    worktree: bot.worktree.clone(),
                    session_id: Some(session.clone()),
                    key: None,
                    start_when_released: false,
                })
                .expect("loose agent");
            assert!(member.dispatch_state.is_none());
            assert!(host.running(&session));
            (member.id, session)
        };
        let (helper, helper_session) = start("Helper", true);
        let (tester, tester_session) = start("Tester", false);
        let (outside, outside_session) = start("Outside", false);
        team.set_parent(&helper, Some(&bot.id))
            .expect("link helper");
        team.set_parent(&tester, Some(&helper))
            .expect("link tester");
        team.set_linked(&outside, &bot.id, true)
            .expect("pair outside");

        assert!(delete_bot(&chat, &processes, &orchestration, "docs").expect("delete"));

        let mut stopped = host.stopped();
        stopped.sort();
        assert_eq!(stopped, [helper_session.clone(), tester_session.clone()]);
        assert!(!host.running(&helper_session));
        assert!(!host.running(&tester_session));
        assert!(host.running(&outside_session));
        let snapshot = team.snapshot().expect("snapshot");
        assert_eq!(snapshot.members.len(), 1);
        assert_eq!(snapshot.members[0].id, outside);
    }

    #[test]
    fn a_deleted_bot_cannot_join_a_team_again() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, processes, database) = parts(&dir);
        let team = team_over(&database, &dir.path().join("bots"));
        team.add_member(docs_joins()).expect("join");
        delete_bot(&chat, &processes, &orchestration_over(&team), "docs").expect("delete");

        let joined = team.add_member(docs_joins());

        assert!(matches!(joined, Err(TeamError::UnknownBot)));
        assert!(team.snapshot().expect("snapshot").members.is_empty());
    }

    #[test]
    fn a_team_that_cannot_drop_the_bot_does_not_undo_its_deletion() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, processes, database) = parts(&dir);
        let team = team_over(&database, &dir.path().join("bots"));
        team.add_member(docs_joins()).expect("join");
        // The team's table is gone, so its change fails.
        database
            .lock()
            .execute_batch("DROP TABLE team_members")
            .expect("drop");

        assert!(
            !delete_bot(&chat, &processes, &orchestration_over(&team), "docs").expect("delete")
        );

        assert!(!dir.path().join("bots").join("docs").exists());
    }

    #[test]
    fn deleting_a_bot_takes_its_workers_and_their_messages_with_it() {
        let dir = TempDir::new().expect("a temporary folder");
        let (chat, processes, database) = parts(&dir);
        let team = team_over(&database, &dir.path().join("bots"));
        let bot = team.add_member(docs_joins()).expect("join");
        let worker = team
            .add_member(NewTeamMember::Agent {
                role: "Writer".to_owned(),
                harness: Some(HarnessId::Claude),
                parent_id: Some(bot.id.clone()),
                orchestrator: false,
                task: "Audite".to_owned(),
                acceptance: String::new(),
                depends_on: Vec::new(),
                worktree: std::env::temp_dir()
                    .join("repo")
                    .to_string_lossy()
                    .into_owned(),
                session_id: None,
                key: None,
                start_when_released: false,
            })
            .expect("a member under the bot");
        team.add_message(&TeamMessage {
            id: "message-docs".to_owned(),
            member_id: worker.id.clone(),
            kind: MessageKind::Done,
            body: "Feito".to_owned(),
            created_at: 1,
        })
        .expect("message");

        delete_bot(&chat, &processes, &orchestration_over(&team), "docs").expect("delete");

        assert!(team.snapshot().expect("snapshot").members.is_empty());
        assert!(
            database.messages_of(&worker.id).expect("read").is_empty(),
            "the messages of the bot's workers go with them"
        );
    }
}

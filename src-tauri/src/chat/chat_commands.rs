//! IPC of the chat layout. The frontend names a worktree; Git has to have reported it.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
#[cfg(target_os = "linux")]
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use lynx_core::chat::{ChatError, ChatEvent, ChatMode, PromptImage};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tauri_specta::Event;

use super::chat_history::{self, ChatHistory};
use super::chat_models;
use super::chat_queue::{ChatQueue, Outgoing, QueuedMessage};
use super::chat_sessions::{ChatAgent, ChatChoice, ChatSessions};
use super::remote_chats::RemoteChats;
use super::triggered_chat::ChatStarted;
use super::worker_runs::{self, ChatWorkerStarted, WorkerRuns};
use crate::bots::bot_private_app;
use crate::bots::channel_chat::ChannelChat;
use crate::bots::channel_turns::{self, ChannelRuns};
use crate::bots::conversation_key::SessionKey;
use crate::bots::host_bots;
use crate::bots::host_bridge;
use crate::bots::host_channels;
use crate::bots::host_workers;
use crate::bots::model_catalog::ModelOption;
use crate::config::ConfigStore;
use crate::error::{AppError, IpcError};
use crate::orchestration::service::Orchestration;
use crate::persistence::{ChatPage, ChatRecord};
use crate::process::blocking_task::run_blocking;
use crate::remote::server_connection::Endpoint;
use crate::team::team_model::Outcome;
use crate::workspace::workspace_service::WorkspaceService;
use crate::workspace::worktree_target::WorktreeTarget;
use lynx_core::chat::chat_dispatch::WorkerOrder;
use lynx_core::chat::chat_dispatch::{
    ChatDispatch, ChatHost, PromptText, report_launch, without_plan_command,
};
use lynx_core::chat::worker_runs::WorkerStarted;
use lynx_core::storage::NewChatMessage;
use lynx_server::bot_rpc::BotRequest;
use lynx_server::protocol::{ChatAction, ChatCommand, ChatRecord as HostRecord};

#[tauri::command]
#[specta::specta]
pub async fn chat_history(
    app: AppHandle,
    history: State<'_, Arc<ChatHistory>>,
    session: String,
    before: Option<u32>,
) -> Result<ChatPage, IpcError> {
    let history = Arc::clone(&history);
    run_blocking(move || match host_bots::route(&session) {
        Some((host, session)) => host_bots::history(&app, &host, &session, before),
        None => Ok::<_, AppError>(history.page(&session, before)?),
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn chat_list(history: State<'_, Arc<ChatHistory>>) -> Result<Vec<ChatRecord>, IpcError> {
    let history = Arc::clone(&history);
    run_blocking(move || Ok::<_, AppError>(history.list()?)).await
}

/// The conversation loop of `lynx-core`, over the app's state.
pub(crate) fn dispatcher(app: &AppHandle) -> ChatDispatch {
    ChatDispatch {
        history: Arc::clone(&app.state::<Arc<ChatHistory>>()),
        sessions: Arc::clone(&app.state::<Arc<ChatSessions>>()),
        queue: Arc::clone(&app.state::<Arc<ChatQueue>>()),
        runs: Arc::clone(&app.state::<Arc<WorkerRuns>>()),
        host: Arc::new(AppChatHost(app.clone())),
    }
}

struct AppChatHost(AppHandle);

impl ChatHost for AppChatHost {
    fn event(&self, session: &str, event: &ChatEvent) {
        let sent = ChatSessionEvent {
            session: session.to_owned(),
            event: event.clone(),
        };
        if let Err(error) = sent.emit(&self.0) {
            log::error!("could not send a chat event: {error}");
        }
    }

    fn queue(&self, session: &str, queue: Vec<QueuedMessage>, sent: Option<PromptText>) {
        let event = ChatQueueEvent {
            session: session.to_owned(),
            queue,
            sent,
        };
        if let Err(error) = event.emit(&self.0) {
            log::error!("could not send the chat queue: {error}");
        }
    }

    fn divert(&self, session: &str, event: ChatEvent) -> Option<ChatEvent> {
        // A channel member's session shows in its channel.
        if let Ok(key @ SessionKey::Channel { .. }) = session.parse() {
            channel_turns::relay(&self.0, &key, event);
            return None;
        }
        Some(event)
    }

    fn take(&self, session: &str, message: Outgoing) -> Option<Outgoing> {
        if WorktreeTarget::is_ssh_key(&message.worktree) {
            if let Err(error) = send_to_host(&self.0, session, message, None) {
                let message = error.to_string();
                relay(&self.0, session, ChatEvent::Failed { message });
            }
            return None;
        }
        let Some(channel) = channel_turns::channel_of(session) else {
            return Some(message);
        };
        channel_turns::run(&self.0, channel, message);
        None
    }

    fn elsewhere(&self, session: &str, order: WorkerOrder) -> Option<Result<(), String>> {
        let action = match order {
            WorkerOrder::Start {
                message,
                instructions,
            } => {
                if !WorktreeTarget::is_ssh_key(&message.worktree) {
                    return None;
                }
                let sent = send_to_host(&self.0, session, message, Some(instructions.to_owned()));
                return Some(sent.map_err(|error| error.to_string()));
            }
            // A worker that is there is in its turn, which its agent would refuse here too.
            WorkerOrder::FollowUp(_) => {
                return match runs_own_on_host(&self.0, session) {
                    Ok(true) => Some(Err(ChatError::Busy.to_string())),
                    Ok(false) => None,
                    Err(error) => Some(Err(error.to_string())),
                };
            }
            WorkerOrder::End => ChatAction::End,
        };
        match runs_own_on_host(&self.0, session) {
            Ok(true) => Some(
                forward(&self.0, session, action)
                    .map(|_| ())
                    .map_err(|error| error.to_string()),
            ),
            Ok(false) => None,
            Err(error) => Some(Err(error.to_string())),
        }
    }

    fn worker_started(&self, started: WorkerStarted) {
        if let Err(error) = ChatWorkerStarted(started).emit(&self.0) {
            log::error!("could not show a worker: {error}");
        }
    }

    fn report(&self, session: &str, failed: bool, summary: &str) -> Result<(), String> {
        let outcome = if failed {
            Outcome::Failed
        } else {
            Outcome::Done
        };
        self.0
            .state::<Arc<Orchestration>>()
            .report(session, outcome, summary)
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    fn worker_ended(&self, session: &str) -> Result<(), String> {
        self.0
            .state::<Arc<Orchestration>>()
            .worker_status_changed(session)
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
}

/// Where a conversation runs when it is on an SSH host: the connection and the folder there.
fn on_host(app: &AppHandle, worktree: &str) -> Result<Option<(Arc<Endpoint>, String)>, AppError> {
    if !WorktreeTarget::is_ssh_key(worktree) {
        return Ok(None);
    }
    match WorktreeTarget::for_app(app, worktree).map_err(AppError::TaskFailed)? {
        WorktreeTarget::Remote(_, workspace, endpoint) => {
            Ok(Some((endpoint, workspace.checkout.path.clone())))
        }
        WorktreeTarget::Local(_) => Err(AppError::WorktreeNotFound(worktree.to_owned())),
    }
}

/// A worker of this computer's conversations whose agent runs on a host, as a conversation of its
/// own there. A worker a host's conversation started lives inside that one instead.
fn runs_own_on_host(app: &AppHandle, session: &str) -> Result<bool, AppError> {
    let history = app.state::<Arc<ChatHistory>>();
    let on_ssh = |id: &str| -> Result<bool, AppError> {
        let position = history.position(id)?;
        Ok(position.is_some_and(|(worktree, _)| WorktreeTarget::is_ssh_key(&worktree)))
    };
    let Some((parent, _)) = history.database().chat_parent(session)? else {
        return Ok(false);
    };
    Ok(on_ssh(session)? && !on_ssh(&parent)?)
}

fn send_to_host(
    app: &AppHandle,
    session: &str,
    message: Outgoing,
    instructions: Option<String>,
) -> Result<(), AppError> {
    let (endpoint, path) = on_host(app, &message.worktree)?
        .ok_or_else(|| AppError::WorktreeNotFound(message.worktree.clone()))?;
    let history = app.state::<Arc<ChatHistory>>();
    let seq = history.position(session)?.map_or(0, |(_, seq)| seq);
    history.set_position(session, seq, true)?;
    let action = ChatAction::Send {
        worktree: path,
        agent: message.agent,
        orchestration: app
            .state::<Arc<ConfigStore>>()
            .config()
            .orchestration
            .enabled,
        text: without_plan_command(message.text, message.choice.mode),
        choice: message.choice,
        resume: history.agent_session(session)?,
        images: message.images,
        instructions,
    };
    keep_and_send(
        app,
        session,
        &message.worktree,
        &endpoint,
        seq,
        None,
        action,
    )
}

/// Saved before it goes, so closing the app with the host away does not lose it.
fn keep_and_send(
    app: &AppHandle,
    session: &str,
    worktree: &str,
    endpoint: &Arc<Endpoint>,
    seq: u64,
    target: Option<String>,
    action: ChatAction,
) -> Result<(), AppError> {
    let command = ChatCommand {
        id: uuid::Uuid::new_v4(),
        target,
        action,
    };
    let saved =
        serde_json::to_string(&command).map_err(|error| AppError::TaskFailed(error.to_string()))?;
    app.state::<Arc<ChatHistory>>().database().keep_outgoing(
        &command.id.to_string(),
        session,
        worktree,
        &saved,
    )?;
    app.state::<Arc<RemoteChats>>()
        .command(session, endpoint, seq, command);
    Ok(())
}

/// Sends `action` to the host of a saved conversation; false when it runs on this computer.
fn forward(app: &AppHandle, session: &str, action: ChatAction) -> Result<bool, AppError> {
    let history = app.state::<Arc<ChatHistory>>();
    // A worker a host started lives with the conversation that started it.
    let parent = match history.database().chat_parent(session)? {
        Some((id, _)) if !runs_own_on_host(app, session)? => Some(id),
        _ => None,
    };
    let owner = parent.as_deref().unwrap_or(session);
    let Some((worktree, seq)) = history.position(owner)? else {
        return Ok(false);
    };
    let Some((endpoint, _)) = on_host(app, &worktree)? else {
        return Ok(false);
    };
    let target = parent.is_some().then(|| session.to_owned());
    keep_and_send(app, owner, &worktree, &endpoint, seq, target, action)?;
    Ok(true)
}

/// A member left the team: the folders its workers' conversations have on a host go. What was
/// said stays here, and a later message starts the folder again.
pub fn close_member_on_host(app: &AppHandle, member: &str) {
    let history = app.state::<Arc<ChatHistory>>();
    let close = || -> Result<(), AppError> {
        for worker in history.database().member_chats(member)? {
            if runs_own_on_host(app, &worker)? {
                forward(app, &worker, ChatAction::Close)?;
            }
        }
        Ok(())
    };
    if let Err(error) = close() {
        log::info!("could not close a member's workers on their host: {error}");
    }
}

/// Lists a conversation a host started on its own and follows it from its first record.
pub fn follow_triggered(app: &AppHandle, session: &str, worktree: &str) -> Result<(), String> {
    let history = app.state::<Arc<ChatHistory>>();
    let database = history.database();
    match database.chat_position(session).map_err(|e| e.to_string())? {
        // Taken already, and followed again at the next launch while its turn runs.
        Some((known, _)) if known == worktree => return Ok(()),
        Some(_) => return Err("That conversation is another's.".to_owned()),
        None => {}
    }
    let (endpoint, _) = on_host(app, worktree)
        .map_err(|e| e.to_string())?
        .ok_or("That is not a folder of a host.")?;
    database
        .start_chat(session, worktree, chat_history::now() / 1000)
        // Marked running, so closing the app before its first record does not drop it.
        .and_then(|()| database.set_chat_position(session, 0, true))
        .map_err(|e| e.to_string())?;
    app.state::<Arc<RemoteChats>>().watch(session, &endpoint, 0);
    if let Err(error) = (ChatStarted {
        session: session.to_owned(),
    })
    .emit(app)
    {
        log::error!("could not list a triggered conversation: {error}");
    }
    Ok(())
}

/// Takes up the turns that were running on hosts when the app last closed.
pub fn resume_remote(app: &AppHandle) {
    let busy = match app.state::<Arc<ChatHistory>>().busy_remote() {
        Ok(busy) => busy,
        Err(error) => return log::error!("could not read the remote chats: {error}"),
    };
    for (session, worktree, seq) in busy {
        match on_host(app, &worktree) {
            Ok(Some((endpoint, _))) => {
                // Its report is still owed.
                if runs_own_on_host(app, &session).unwrap_or(false) {
                    app.state::<Arc<WorkerRuns>>().open(&session);
                }
                // So what the person sends now waits for this turn.
                relay(app, &session, ChatEvent::TurnStarted);
                app.state::<Arc<RemoteChats>>()
                    .watch(&session, &endpoint, seq);
            }
            Ok(None) => {}
            Err(error) => log::info!("a remote chat is not reachable: {error}"),
        }
    }
    resend(app);
}

/// Hands the hosts what they had not confirmed; each applies a command once, by its id.
fn resend(app: &AppHandle) {
    let history = app.state::<Arc<ChatHistory>>();
    let kept = match history.database().outgoing() {
        Ok(kept) => kept,
        Err(error) => return log::error!("could not read what was left to send: {error}"),
    };
    for (session, worktree, command) in kept {
        let Ok(command) = serde_json::from_str::<ChatCommand>(&command) else {
            log::error!("a saved command cannot be read");
            continue;
        };
        match on_host(app, &worktree) {
            Ok(Some((endpoint, _))) => {
                // A closed conversation has no row left: anything of it is read and ignored.
                let seq = history
                    .position(&session)
                    .ok()
                    .flatten()
                    .map_or(0, |(_, seq)| seq);
                app.state::<Arc<RemoteChats>>()
                    .command(&session, &endpoint, seq, command);
            }
            Ok(None) => {}
            Err(error) => log::info!("a remote chat is not reachable: {error}"),
        }
    }
}

/// A worker a conversation on a host started: kept here like a local one.
fn keep_host_worker(
    app: &AppHandle,
    parent: &str,
    worker: lynx_server::protocol::WorkerStarted,
) -> Result<(), AppError> {
    let history = app.state::<Arc<ChatHistory>>();
    let Some((worktree, _)) = history.position(parent)? else {
        return Ok(());
    };
    let at = chat_history::now();
    history.sent(&NewChatMessage {
        chat: &worker.session,
        worktree: &worktree,
        agent: &worker.agent,
        model: worker.model.as_deref(),
        effort: worker.effort.as_deref(),
        mode: history.mode(parent)?,
        text: &worker.text,
        images: &[],
        at,
    })?;
    history.worker_started(parent, &worker.session, &worker.member, &worker.role)?;
    let started = WorkerStarted {
        parent: parent.to_owned(),
        session: worker.session,
        member: worker.member,
        role: worker.role,
        agent: worker.agent,
        worktree,
        model: worker.model,
        text: worker.text,
        at: at as f64,
    };
    if let Err(error) = ChatWorkerStarted(started).emit(app) {
        log::error!("could not show a worker: {error}");
    }
    Ok(())
}

/// What a host told a conversation of its workers, already on its way to the agent there.
fn keep_host_report(app: &AppHandle, session: &str, text: &str) -> Result<(), AppError> {
    let history = app.state::<Arc<ChatHistory>>();
    let (worktree, agent, model, effort) = report_launch(
        history.database(),
        &app.state::<Arc<ChatSessions>>(),
        session,
    )?;
    history.sent(&NewChatMessage {
        chat: session,
        worktree: &worktree,
        agent: agent.name(),
        model: model.as_deref(),
        effort: effort.as_deref(),
        mode: history.mode(session)?,
        text,
        images: &[],
        at: chat_history::now(),
    })?;
    dispatcher(app).announce_queue(
        session,
        Some(PromptText {
            text: text.to_owned(),
            images: Vec::new(),
        }),
    );
    Ok(())
}

/// One record of a conversation that runs on a host.
pub fn relay_remote(app: &AppHandle, session: &str, record: HostRecord) {
    let history = app.state::<Arc<ChatHistory>>();
    let seq = record.seq;
    if let Some(id) = record.accepted
        && let Err(error) = history.database().drop_outgoing(&id.to_string())
    {
        log::error!("could not forget a delivered command: {error}");
    }
    let save = |busy: bool| {
        if let Err(error) = history.set_position(session, seq, busy) {
            log::error!("could not save a chat's position: {error}");
        }
    };
    if let Some(worker) = record.started {
        if let Err(error) = keep_host_worker(app, session, *worker) {
            log::error!("could not keep a worker of a host: {error}");
        }
        return save(true);
    }
    if let Some(text) = record.report {
        if let Err(error) = keep_host_report(app, session, &text) {
            log::error!("could not keep the reports of a host's workers: {error}");
        }
        return save(true);
    }
    let target = record.worker.as_deref().unwrap_or(session);
    if let Some(id) = &record.agent_session
        && let Err(error) = history.keep_agent_session(target, id)
    {
        log::error!("could not save the agent's session: {error}");
    }
    if record.ended {
        return save(false);
    }
    let Some(event) = record.event else {
        return;
    };
    // Streaming text is not a place to resume from: its start is only in memory until the block ends.
    let position = match &event {
        ChatEvent::Message { .. } | ChatEvent::Thought { .. } => None,
        ChatEvent::TurnEnded { .. } | ChatEvent::Failed { .. } | ChatEvent::Closed => {
            // A worker that ends still has its report to hand to the conversation.
            Some(record.worker.is_some())
        }
        _ => Some(true),
    };
    relay(app, target, event);
    if let Some(busy) = position {
        save(busy);
    }
}

/// Keeps what an agent said, then tells the screen.
pub fn relay(app: &AppHandle, session: &str, event: ChatEvent) {
    dispatcher(app).relay(session, event);
}

/// Queues `message` for a conversation and sends it at once if nothing is running.
pub fn submit(app: &AppHandle, session: &str, message: &Outgoing) -> Result<(), AppError> {
    Ok(dispatcher(app).submit(session, message)?)
}

/// `submit` for who cannot wait while the agent starts.
pub fn enqueue(app: &AppHandle, session: &str, message: &Outgoing) -> Result<(), AppError> {
    Ok(dispatcher(app).enqueue(session, message)?)
}

/// Queues what workers reported, with the agent and model the conversation already uses.
pub fn submit_report(
    app: &AppHandle,
    session: &str,
    text: &str,
    mode: ChatMode,
) -> Result<(), AppError> {
    Ok(dispatcher(app).submit_report(session, text, mode)?)
}

/// Something the agent of a conversation said or asked.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct ChatSessionEvent {
    pub session: String,
    pub event: ChatEvent,
}

/// What waits for a conversation changed; `sent` is the message that just left the queue.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct ChatQueueEvent {
    pub session: String,
    pub queue: Vec<QueuedMessage>,
    pub sent: Option<PromptText>,
}

#[tauri::command]
#[specta::specta]
#[allow(clippy::too_many_arguments)]
pub async fn chat_send(
    app: AppHandle,
    session: String,
    worktree: String,
    agent: ChatAgent,
    choice: ChatChoice,
    text: String,
    images: Vec<PromptImage>,
    workspace: State<'_, WorkspaceService>,
) -> Result<(), IpcError> {
    // A bot's conversation runs where its profile says, which is no worktree.
    let bot = session.starts_with("bot:");
    let channel = channel_turns::channel_of(&session).map(str::to_owned);
    // A host's folder is checked when the message is handed to it.
    if !bot
        && channel.is_none()
        && host_bots::route(&session).is_none()
        && !WorktreeTarget::is_ssh_key(&worktree)
    {
        workspace.resolve_worktree(&worktree)?;
    }
    check_images(&images)?;
    // Only the two bots write in their private conversation.
    if channel
        .as_deref()
        .is_some_and(|id| crate::bots::channel::pair_members(id).is_some())
    {
        return Err(
            AppError::ChangeRefused("Only the bots write in a private conversation").into(),
        );
    }
    // A channel takes words only.
    let images = if channel.is_some() {
        Vec::new()
    } else {
        images
    };
    let mut message = Outgoing {
        worktree,
        agent,
        choice,
        text,
        images,
        to: None,
        origin: None,
    };
    let message_session = session.clone();
    run_blocking(move || {
        if let Some((host, session)) = host_bots::route(&message_session) {
            let request = BotRequest::Send {
                session: session.clone(),
                plan: message.choice.mode == Some(ChatMode::Plan),
                text: message.text,
                images: message.images,
                capture: app.state::<Arc<ConfigStore>>().config().bots.memory.capture,
                setup: lynx_server::bot_rpc::HostSetup {
                    orchestration: app
                        .state::<Arc<ConfigStore>>()
                        .config()
                        .orchestration
                        .enabled,
                    projects: app
                        .state::<Arc<crate::remote::RemoteState>>()
                        .projects_on(&host)
                        .map_err(AppError::TaskFailed)?,
                    peers: host_bridge::peers(&app, &host),
                    desktop_projects: crate::bots::host_projects_app::projects(&app),
                    desktop_accounts: host_bridge::accounts(&app, &host),
                },
            };
            host_channels::before_send(&app, &host, &session)?;
            if let Some(bot) = lynx_core::chat::conversation_key::bot_of_session(&session) {
                bot_private_app::person_spoke(&app, &[&format!("{bot}@{host}")]);
            }
            host_bots::act(&app, &host, &session, request)?;
            // What the person says lets a pair that hit its limit talk again.
            host_bots::private_changed(&app);
            return Ok(());
        }
        if let Some(id) = channel {
            channel_turns::import(&app, &id)?;
            let (dir, settings) = app.state::<Arc<ChannelChat>>().folder(&id)?;
            let members: Vec<&str> = settings.members.iter().map(String::as_str).collect();
            bot_private_app::person_spoke(&app, &members);
            message.worktree = dir.display().to_string();
            message.agent = ChatAgent::Claude;
        }
        if bot {
            if let Some(id) = lynx_core::chat::conversation_key::bot_of_session(&session) {
                bot_private_app::person_spoke(&app, &[&id]);
            }
            (message.worktree, message.agent, ..) = report_launch(
                app.state::<Arc<ChatHistory>>().database(),
                &app.state::<Arc<ChatSessions>>(),
                &session,
            )?;
        }
        submit(&app, &session, &message)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn chat_unqueue(app: AppHandle, session: String, message: u32) -> Result<(), IpcError> {
    run_blocking(move || {
        if let Some((host, session)) = host_bots::route(&session) {
            let request = BotRequest::Unqueue {
                session: session.clone(),
                message,
            };
            return host_bots::act(&app, &host, &session, request);
        }
        app.state::<Arc<ChatHistory>>()
            .database()
            .unqueue_chat_message(&session, message)?;
        dispatcher(&app).announce_queue(&session, None);
        Ok::<_, AppError>(())
    })
    .await
}

const MAX_IMAGES: usize = 4;
/// Base64 characters of one image, about 5 MB of it.
/// What the screen sends goes on to the agent's API, so it is checked here.
fn check_images(images: &[PromptImage]) -> Result<(), AppError> {
    let fine = |image: &PromptImage| PromptImage::accepted(&image.mime, &image.data).is_some();
    if images.len() <= MAX_IMAGES && images.iter().all(fine) {
        Ok(())
    } else {
        Err(AppError::Chat(ChatError::Images.into()))
    }
}

/// What the person picked to send along.
#[derive(Debug, Default, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatAttachments {
    pub images: Vec<PromptImage>,
    /// Paths the agent reads itself, relative to the worktree when inside it.
    pub files: Vec<String>,
}

/// Opens the system's file picker: an image goes to the agent, any other file is named to it.
#[tauri::command]
#[specta::specta]
pub async fn chat_pick_attachments(
    app: AppHandle,
    worktree: String,
) -> Result<ChatAttachments, IpcError> {
    run_blocking(move || {
        let picked = app
            .dialog()
            .file()
            .blocking_pick_files()
            .unwrap_or_default();
        let mut found = attachments(
            Path::new(&worktree),
            picked.into_iter().filter_map(|file| file.into_path().ok()),
        );
        if WorktreeTarget::is_ssh_key(&worktree) {
            upload(&app, &worktree, &mut found.files)?;
        } else if let Some((host, _)) = host_bots::route(&worktree) {
            // A host's conversation gives its own name here, having no folder on this computer.
            for file in &mut found.files {
                let text = read_attachment(file)?;
                *file = host_bots::call(&app, &host, BotRequest::Upload { text })?;
            }
        }
        Ok::<_, AppError>(found)
    })
    .await
}

fn attachments(worktree: &Path, picked: impl Iterator<Item = PathBuf>) -> ChatAttachments {
    let mut found = ChatAttachments::default();
    for path in picked {
        match image_of(&path).filter(|_| found.images.len() < MAX_IMAGES) {
            Some(image) => found.images.push(image),
            None => {
                let shown = path.strip_prefix(worktree).unwrap_or(&path);
                found.files.push(shown.to_string_lossy().into_owned());
            }
        }
    }
    found
}

/// Puts the picked files on the host, where the agent can read them.
// shortcut: text only, up to the prompt file's limit, and the name is lost; upload bytes if
// people attach other files to remote chats.
fn upload(app: &AppHandle, worktree: &str, files: &mut [String]) -> Result<(), AppError> {
    let target = WorktreeTarget::for_app(app, worktree).map_err(AppError::TaskFailed)?;
    for file in files {
        *file = target.prepare_agent_prompt(&read_attachment(file)?)?;
    }
    Ok(())
}

fn read_attachment(file: &str) -> Result<String, AppError> {
    fs::read_to_string(file)
        .map_err(|error| AppError::TaskFailed(format!("could not read an attachment: {error}")))
}

fn image_of(path: &Path) -> Option<PromptImage> {
    let mime = match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        _ => return None,
    };
    let size = fs::metadata(path).ok()?.len();
    let bytes = (size <= 5_000_000).then(|| fs::read(path).ok()).flatten()?;
    PromptImage::accepted(mime, &STANDARD.encode(bytes))
}

/// The clipboard's image, for where the webview's paste event does not carry one (WebKitGTK).
#[tauri::command]
#[specta::specta]
pub async fn chat_clipboard_image(app: AppHandle) -> Result<Option<PromptImage>, IpcError> {
    run_blocking(move || Ok::<_, AppError>(clipboard_image(&app))).await
}

#[cfg(target_os = "linux")]
fn clipboard_image(app: &AppHandle) -> Option<PromptImage> {
    let (sent, received) = std::sync::mpsc::channel();
    // GTK is read on its own thread.
    app.run_on_main_thread(move || {
        let clipboard = gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD);
        let png = clipboard
            .wait_for_image()
            .and_then(|image| image.save_to_bufferv("png", &[]).ok());
        let _ = sent.send(png);
    })
    .ok()?;
    let png = received.recv_timeout(Duration::from_secs(5)).ok()??;
    PromptImage::accepted("image/png", &STANDARD.encode(png))
}

#[cfg(not(target_os = "linux"))]
fn clipboard_image(_app: &AppHandle) -> Option<PromptImage> {
    None
}

/// Empty when the agent's CLI cannot say, so the chat keeps the agent's own model.
#[tauri::command]
#[specta::specta]
pub async fn chat_models(
    app: AppHandle,
    agent: ChatAgent,
    worktree: Option<String>,
) -> Result<Vec<ModelOption>, IpcError> {
    run_blocking(move || {
        let listed = match worktree.filter(|path| WorktreeTarget::is_ssh_key(path)) {
            // What an SSH worktree's host offers, not what this computer does.
            Some(path) => match WorktreeTarget::for_app(&app, &path) {
                Ok(WorktreeTarget::Remote(host, ..)) => chat_models::list_on(agent, &host.alias),
                Ok(WorktreeTarget::Local(_)) => Err("That is not an SSH worktree.".to_owned()),
                Err(error) => Err(error),
            },
            None => chat_models::list(agent),
        };
        Ok::<_, AppError>(listed.unwrap_or_else(|error| {
            log::info!("no model list for the chat: {error}");
            Vec::new()
        }))
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn chat_answer(
    app: AppHandle,
    session: String,
    permission: u32,
    choice: String,
    workers: State<'_, Arc<WorkerRuns>>,
    sessions: State<'_, Arc<ChatSessions>>,
    channels: State<'_, Arc<ChannelRuns>>,
) -> Result<(), IpcError> {
    if let Some((host, session)) = host_bots::route(&session) {
        let request = BotRequest::Answer {
            session: session.clone(),
            permission,
            choice,
        };
        return run_blocking(move || host_bots::act(&app, &host, &session, request)).await;
    }
    let sessions = Arc::clone(&sessions);
    let (session, permission) = asking(&channels, session, permission)?;
    if let Some((host, session)) = host_bridge::member_route(&session) {
        let request = BotRequest::Answer {
            session: session.clone(),
            permission,
            choice,
        };
        return run_blocking(move || host_bots::act(&app, &host, &session, request)).await;
    }
    workers.resumed(&session);
    run_blocking(move || {
        let action = ChatAction::Answer {
            permission,
            choice: choice.clone(),
        };
        if forward(&app, &session, action)? {
            return Ok(());
        }
        sessions
            .answer(&session, permission, choice)
            .map_err(|error| AppError::Chat(error.into()))
    })
    .await
}

/// The person's picks for a question: for each of its parts, in the order asked.
#[tauri::command]
#[specta::specta]
pub async fn chat_reply(
    app: AppHandle,
    session: String,
    question: u32,
    answers: Vec<Vec<String>>,
    workers: State<'_, Arc<WorkerRuns>>,
    sessions: State<'_, Arc<ChatSessions>>,
    channels: State<'_, Arc<ChannelRuns>>,
) -> Result<(), IpcError> {
    if let Some((host, session)) = host_bots::route(&session) {
        let request = BotRequest::Reply {
            session: session.clone(),
            question,
            answers,
        };
        return run_blocking(move || host_bots::act(&app, &host, &session, request)).await;
    }
    let sessions = Arc::clone(&sessions);
    let (session, question) = asking(&channels, session, question)?;
    if let Some((host, session)) = host_bridge::member_route(&session) {
        let request = BotRequest::Reply {
            session: session.clone(),
            question,
            answers,
        };
        return run_blocking(move || host_bots::act(&app, &host, &session, request)).await;
    }
    workers.resumed(&session);
    run_blocking(move || {
        let action = ChatAction::Reply {
            question,
            answers: answers.clone(),
        };
        if forward(&app, &session, action)? {
            return Ok(());
        }
        sessions
            .reply(&session, question, answers)
            .map_err(|error| AppError::Chat(error.into()))
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn chat_cancel(
    app: AppHandle,
    session: String,
    sessions: State<'_, Arc<ChatSessions>>,
) -> Result<(), IpcError> {
    let sessions = Arc::clone(&sessions);
    run_blocking(move || {
        if let Some((host, session)) = host_bots::route(&session) {
            let request = BotRequest::Cancel {
                session: session.clone(),
            };
            return host_bots::act(&app, &host, &session, request);
        }
        if forward(&app, &session, ChatAction::Cancel)? {
            return Ok(());
        }
        if let Some(id) = channel_turns::channel_of(&session) {
            return channel_turns::stop(&app, id).map_err(|error| AppError::Chat(error.into()));
        }
        sessions
            .cancel(&session)
            .map_err(|error| AppError::Chat(error.into()))
    })
    .await
}

/// Where an answer to a card of `session` goes: in a channel, to the member that asked.
fn asking(channels: &ChannelRuns, session: String, card: u32) -> Result<(String, u32), IpcError> {
    let Some(id) = channel_turns::channel_of(&session) else {
        return Ok((session, card));
    };
    channels
        .take_ask(id, card)
        .ok_or_else(|| AppError::Chat(ChatError::UnknownPermission.into()).into())
}

/// The person stops a worker of a conversation.
#[tauri::command]
#[specta::specta]
pub async fn chat_worker_stop(
    app: AppHandle,
    session: String,
    member: String,
    orchestration: State<'_, Arc<Orchestration>>,
    history: State<'_, Arc<ChatHistory>>,
) -> Result<(), IpcError> {
    let orchestration = Arc::clone(&orchestration);
    let history = Arc::clone(&history);
    run_blocking(move || {
        // A worker kept here under a host's bot runs here: its conversation names no host.
        let here = history
            .worker_of(&session, &member)?
            .is_some_and(|(worker, _)| !worker.contains('@'));
        let route = host_bridge::member_route(&session).or_else(|| host_bots::route(&session));
        if let Some((host, session)) = route.filter(|_| !here) {
            return host_workers::stop(&app, &host, &session, member);
        }
        orchestration
            .stop_worker(&session, &member)
            .map_err(AppError::from)
    })
    .await
}

/// Puts a conversation away or brings it back. Away, its process ends; history and workers stay.
#[tauri::command]
#[specta::specta]
pub async fn chat_archive(
    app: AppHandle,
    session: String,
    archived: bool,
    sessions: State<'_, Arc<ChatSessions>>,
    history: State<'_, Arc<ChatHistory>>,
) -> Result<(), IpcError> {
    let (sessions, history) = (Arc::clone(&sessions), Arc::clone(&history));
    run_blocking(move || {
        if archived {
            sessions.end(&session);
            app.state::<Arc<ChatQueue>>().forget(&session);
        }
        Ok::<_, AppError>(history.archive(&session, archived)?)
    })
    .await
}

/// Ends the conversation and forgets it.
#[tauri::command]
#[specta::specta]
pub async fn chat_close(
    app: AppHandle,
    session: String,
    sessions: State<'_, Arc<ChatSessions>>,
    history: State<'_, Arc<ChatHistory>>,
) -> Result<(), IpcError> {
    let (sessions, history) = (Arc::clone(&sessions), Arc::clone(&history));
    let app = app.clone();
    run_blocking(move || {
        for worker in history.workers(&session)? {
            worker_runs::stop(&app, &worker);
            // One that runs on a host has a conversation of its own to remove there.
            if runs_own_on_host(&app, &worker)?
                && let Err(error) = forward(&app, &worker, ChatAction::Close)
            {
                log::info!("could not close a worker on its host: {error}");
            }
        }
        // A host that no longer exists has nothing to close.
        if let Err(error) = forward(&app, &session, ChatAction::Close) {
            log::info!("could not close a chat on its host: {error}");
        }
        sessions.close(&session);
        app.state::<Arc<ChatQueue>>().forget(&session);
        Ok::<_, AppError>(history.delete(&session)?)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picked_image_is_sent_and_any_other_file_is_named_from_the_worktree() {
        let dir = tempfile::tempdir().expect("temp dir");
        let image = dir.path().join("a.PNG");
        fs::write(&image, [1u8, 2, 3]).expect("write");
        let found = attachments(
            dir.path(),
            [
                image,
                dir.path().join("src/a.rs"),
                PathBuf::from("/etc/hosts"),
            ]
            .into_iter(),
        );
        assert_eq!(found.images.len(), 1);
        assert_eq!(found.files, ["src/a.rs", "/etc/hosts"]);
    }
}

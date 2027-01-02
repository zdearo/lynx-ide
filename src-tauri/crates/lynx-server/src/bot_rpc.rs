//! What the desktop asks of the bots that live on this host, and what they answer.

use lynx_core::bots::bot_configuration::ConfigurationChange;
use lynx_core::bots::bot_connections::ConnectionAction;
use lynx_core::bots::bot_folder::{BotProfile, BotSetup, BotSummary, NewBot};
use lynx_core::bots::bot_github_review::PreparedGitHubReview;
use lynx_core::bots::bot_home::BotHomeFile;
use lynx_core::bots::bot_move::MoveRequest;
use lynx_core::bots::bot_skills::SkillPackage;
use lynx_core::bots::bot_triggers::TriggerRequest;
use lynx_core::bots::channel::{ChannelSummary, NewChannel};
use lynx_core::bots::mcp_policy_store::RuleMode;
use lynx_core::chat::chat_dispatch::PromptText;
use lynx_core::chat::chat_queue::QueuedMessage;
use lynx_core::chat::worker_runs::WorkerStarted;
use lynx_core::chat::{ChatEvent, PromptImage};
use lynx_core::storage::{ChatPage, ChatRecord};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", tag = "do", rename_all_fields = "camelCase")]
pub enum BotRequest {
    List,
    Create {
        bot: NewBot,
    },
    Delete {
        id: String,
    },
    Detail {
        id: String,
    },
    Edit {
        id: String,
        change: BotChange,
    },
    Memory {
        id: String,
    },
    SaveMemory {
        id: String,
        text: String,
    },
    Threads {
        id: String,
    },
    CreateThread {
        id: String,
    },
    RenameThread {
        session: String,
        title: String,
    },
    DeleteThread {
        session: String,
    },
    History {
        session: String,
        before: Option<u32>,
    },
    Send {
        session: String,
        text: String,
        images: Vec<PromptImage>,
        plan: bool,
        /// The person's setting: whether what is said may be filed in the bot's memory.
        capture: bool,
        setup: HostSetup,
    },
    Unqueue {
        session: String,
        message: u32,
    },
    Answer {
        session: String,
        permission: u32,
        choice: String,
    },
    Reply {
        session: String,
        question: u32,
        answers: Vec<Vec<String>>,
    },
    Cancel {
        session: String,
    },
    /// Stops one worker of a conversation.
    StopWorker {
        session: String,
        member: String,
    },
    /// The bot's Work view, or that of one of its conversations.
    Work {
        id: String,
        origin: Option<String>,
    },
    /// What happened after `after`, waiting up to `wait_ms` for something to. Without an epoch it
    /// only says where the log is.
    Events {
        epoch: Option<Uuid>,
        after: u64,
        wait_ms: u32,
    },
    /// The bot's triggers: list them, change one, or decide a held run.
    Triggers {
        id: String,
        request: TriggerRequest,
    },
    /// The bot's webhooks on this host.
    Connections {
        id: String,
        request: ConnectionAction,
    },
    /// The runs of every bot that wait for the person.
    HeldTriggers,
    /// One step of moving a bot to or from this host.
    Move {
        request: MoveRequest,
    },
    /// The bot's skills, MCP servers, projects and what it asked the person for.
    Manage {
        id: String,
        request: ManageRequest,
    },
    /// A `bot_*` tool the daemon answers, called from the shell of a bot of this host.
    Tool {
        session: String,
        tool: String,
        arguments: Value,
    },
    /// The channels of this host's bots. What is said in one goes by the requests above.
    Channel {
        request: ChannelRequest,
    },
    /// The private conversations between bots that wait for the person.
    Private,
    /// What goes between this host and the desktop to reach other machines.
    Bridge {
        request: BridgeRequest,
    },
    /// A text file the person attached, kept where this host's agents can read it.
    Upload {
        text: String,
    },
    /// Ends a daemon that has nothing to do, for a newer one to take its place.
    Retire,
}

impl BotRequest {
    pub fn mutates(&self) -> bool {
        !matches!(
            self,
            Self::List
                | Self::Detail { .. }
                | Self::Memory { .. }
                | Self::Threads { .. }
                | Self::History { .. }
                | Self::Work { .. }
                | Self::Events { .. }
                | Self::Private
                | Self::Bridge {
                    request: BridgeRequest::Take
                }
                | Self::Retire
                | Self::Manage {
                    request: ManageRequest::Skills
                        | ManageRequest::SkillInspect { .. }
                        | ManageRequest::McpServers
                        | ManageRequest::McpReview { .. }
                        | ManageRequest::McpRules
                        | ManageRequest::HomeList
                        | ManageRequest::HomeRead { .. }
                        | ManageRequest::McpProbe { .. }
                        | ManageRequest::Identity { create: false }
                        | ManageRequest::Grants
                        | ManageRequest::Impact
                        | ManageRequest::Prepare { .. }
                        | ManageRequest::DefaultProject
                        | ManageRequest::Asks
                        | ManageRequest::Secrets
                        | ManageRequest::Commands,
                    ..
                }
                | Self::HeldTriggers
                | Self::Channel {
                    request: ChannelRequest::List
                }
                | Self::Triggers {
                    request: TriggerRequest::List,
                    ..
                }
                | Self::Connections {
                    request: ConnectionAction::List,
                    ..
                }
                | Self::Move {
                    request: MoveRequest::State { .. }
                        | MoveRequest::Read { .. }
                        | MoveRequest::Received { .. }
                        | MoveRequest::Lost { .. }
                }
        )
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(
    rename_all = "camelCase",
    tag = "what",
    rename_all_fields = "camelCase"
)]
pub enum BridgeRequest {
    /// What waits for the desktop. It stays until `Done`.
    Take,
    /// Removes an item, and hands `note` to the conversation it came from.
    Done { id: String, note: Option<String> },
    /// Hands what another machine said to a conversation of this host. `id` is delivered once.
    Deliver {
        id: String,
        session: String,
        note: String,
    },
    /// Shows in a conversation of this host that a private message went or came.
    Mark {
        id: String,
        session: String,
        peer: String,
        sent: bool,
    },
    /// The bots of other machines this host's bots may write to, and the desktop's projects.
    Peers {
        peers: Vec<HostPeer>,
        #[serde(default)]
        projects: Vec<HostPeer>,
        /// This host's bots that were granted a connected account on the desktop.
        #[serde(default)]
        accounts: Vec<String>,
    },
    /// A PNG of a desktop project, shown in a conversation of this host. `id` is delivered once.
    Image {
        id: String,
        session: String,
        name: String,
        /// Base64.
        data: String,
    },
    /// The turn of a member of a channel the desktop keeps. Its events are those of
    /// `bot:<bot>:ch-desk.<channel>`.
    Turn {
        bot: String,
        channel: String,
        whole: String,
        fresh: String,
        plan: bool,
    },
    /// The bot is no longer in that channel of the desktop.
    Leave { bot: String, channel: String },
}

/// Something a bot of this host asked of the desktop, kept on disk until it is done. The desktop
/// trusts none of it but `id`: the host is the one of the connection.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeItem {
    pub id: String,
    /// The conversation that asked.
    pub session: String,
    /// `message` and `report`; the desktop leaves a kind it does not know where it is.
    pub kind: String,
    pub payload: Value,
}

/// A bot of another machine, as the desktop names it: `<bot>@desktop` or `<bot>@<host>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostPeer {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(
    rename_all = "camelCase",
    tag = "what",
    rename_all_fields = "camelCase"
)]
pub enum ChannelRequest {
    List,
    Create {
        channel: NewChannel,
    },
    UpdateMembers {
        id: String,
        members: Vec<String>,
    },
    Delete {
        id: String,
    },
    /// The desktop's Jev key while the person has Jev on, sent ahead of each message.
    Jev {
        key: Option<String>,
    },
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostChannel {
    pub channel: ChannelSummary,
    /// A member waits for an answer of the person.
    pub waiting: bool,
}

/// `config` holds the servers' secrets: it crosses SSH only, and this type has no `Debug`.
#[derive(Clone, Deserialize, Serialize)]
#[serde(
    rename_all = "camelCase",
    tag = "what",
    rename_all_fields = "camelCase"
)]
pub enum ManageRequest {
    Skills,
    SkillInspect {
        name: String,
    },
    SkillInstall {
        package: SkillPackage,
        name: String,
        digest: String,
    },
    SkillSetEnabled {
        name: String,
        enabled: bool,
    },
    SkillRemove {
        name: String,
    },
    McpServers,
    McpReview {
        config: String,
    },
    McpAdd {
        config: String,
        digest: String,
    },
    McpRemove {
        name: String,
    },
    McpRules,
    McpSetRule {
        server: String,
        mode: RuleMode,
        tools: Vec<String>,
    },
    /// The documents of the Files view.
    HomeList,
    HomeRead {
        file: BotHomeFile,
    },
    HomeSave {
        file: BotHomeFile,
        expected: String,
        text: String,
    },
    /// Starts a saved MCP server there and lists its tools.
    McpProbe {
        name: String,
    },
    /// What tells this bot apart from another of the same name; `create` writes it if missing.
    Identity {
        create: bool,
    },
    Grants,
    /// What deleting the bot takes with it.
    Impact,
    DefaultProject,
    /// What the card of a change proposed from the desktop shows; nothing is written.
    Prepare {
        change: ConfigurationChange,
    },
    /// A change the person approved on the desktop.
    Apply {
        change: ConfigurationChange,
    },
    /// One of the projects the bot was given, or none.
    SetDefaultProject {
        project: Option<String>,
    },
    Revoke {
        project: String,
    },
    /// The names of the keys the person gave the bot; the values never come back.
    Secrets,
    /// Saves a key, or removes it without a value. The value crosses SSH only.
    SecretSet {
        name: String,
        value: Option<String>,
    },
    /// The commands the bot left running.
    Commands,
    CommandStop {
        session: String,
    },
    /// What the bot asked for and the person has not decided.
    Asks,
    Decide {
        ask: String,
        approve: bool,
        /// What the desktop did about it, told to the bot in place of the daemon's own note.
        #[serde(default)]
        note: Option<String>,
    },
}

/// A bot's request for access to a project of this host, waiting for the person.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct HostAsk {
    pub id: String,
    /// The conversation it was made in, which goes on once the person approves.
    pub session: String,
    pub project_id: String,
    pub project_name: String,
    pub reason: String,
    /// Of a project of the desktop, which decides it: the host never sets it.
    #[serde(default)]
    pub desktop: bool,
    /// A `bot_configure` proposal instead of a project, with what its card shows.
    #[serde(default)]
    pub items: Vec<String>,
    #[serde(default)]
    pub configuration: Option<ConfigurationChange>,
    /// A review the desktop prepared; the desktop shows its own copy and is who posts it.
    #[serde(default)]
    pub github_review: Option<Box<PreparedGitHubReview>>,
}

/// What the desktop knows about this host and the bots on it need to delegate work.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostSetup {
    /// The person's orchestration setting.
    pub orchestration: bool,
    /// The projects registered on this host.
    pub projects: Vec<HostProject>,
    /// The bots of other machines.
    #[serde(default)]
    pub peers: Vec<HostPeer>,
    /// The projects of the desktop, which a bot may ask to work in there.
    #[serde(default)]
    pub desktop_projects: Vec<HostPeer>,
    /// The bots whose triggered runs need the desktop's connected accounts, and wait for it.
    #[serde(default)]
    pub desktop_accounts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostProject {
    pub id: String,
    pub name: String,
    /// Its registered checkout on this host.
    pub path: String,
}

/// One thing the details of a bot change.
#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", tag = "what", content = "to")]
pub enum BotChange {
    Instructions(String),
    Profile(BotProfile),
    Setup(BotSetup),
}

/// A conversation of a bot; `at` is when it was last said something in, or when it began.
#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostThread {
    pub id: String,
    pub title: String,
    pub at: i64,
}

/// The last thing said in any of a bot's conversations.
#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostPreview {
    pub session: String,
    pub kind: String,
    pub text: String,
    pub at: i64,
}

/// A point in the daemon's event log. The epoch changes when the daemon starts again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub struct Cursor {
    pub epoch: Uuid,
    pub seq: u64,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostBot {
    pub bot: BotSummary,
    /// Its conversations waiting for an answer of the person.
    pub waiting: Vec<String>,
    /// The workers of its conversations that wait for an answer.
    #[serde(default)]
    pub asking_workers: Vec<String>,
    pub latest: Option<HostPreview>,
}

/// Pair ids (`dm.<a>.<b>`), as this host names them.
#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostPrivate {
    pub stopped: Vec<String>,
    pub waiting: Vec<String>,
}

/// A page of a conversation and, for the newest one, what is not in it yet.
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostHistory {
    pub page: ChatPage,
    pub queue: Vec<QueuedMessage>,
    pub pending: Vec<ChatEvent>,
    pub cursor: Cursor,
    /// Who the conversation put to work.
    #[serde(default)]
    pub workers: Vec<ChatRecord>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostEvents {
    pub cursor: Cursor,
    /// The log no longer holds what came after the cursor asked for: read the conversations again.
    pub reset: bool,
    pub items: Vec<HostEvent>,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct HostEvent {
    pub seq: u64,
    pub session: String,
    /// The conversation that started `session`, when it is a worker.
    #[serde(default)]
    pub parent: Option<String>,
    pub update: HostUpdate,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum HostUpdate {
    Event {
        event: ChatEvent,
    },
    Queue {
        queue: Vec<QueuedMessage>,
        sent: Option<PromptText>,
    },
    /// Something waits for the desktop: `BridgeRequest::Take`.
    Bridge,
    /// A worker the conversation started.
    Worker {
        started: Box<WorkerStarted>,
    },
}

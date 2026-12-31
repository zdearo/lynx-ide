use std::io;

use lynx_core::error::WorktreeError;
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::agents::hook_install::HookInstallError;
use crate::config::config_store::ConfigError;
use crate::files::files_error::FilesError;
use crate::git::GitError;
use crate::orchestration::service::OrchestrationError;
use crate::persistence::DatabaseError;
use crate::pull_request::github_remote::GitHubRemoteError;
use crate::pull_request::pull_request_create::CreatePullRequestError;
use crate::pull_request::pull_request_lookup::PullRequestError;
use crate::team::team_error::TeamError;
use crate::terminal::TerminalError;

impl From<lynx_core::bots::trigger_refusal::Refused> for AppError {
    fn from(refused: lynx_core::bots::trigger_refusal::Refused) -> Self {
        Self::ChangeRefused(refused.0)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("{0} is not inside a git repository")]
    NotAGitRepo(String),
    #[error("bare repositories are not supported")]
    BareRepo,
    #[error("repository not found: {0}")]
    RepoNotFound(String),
    #[error("worktree not found: {0}")]
    WorktreeNotFound(String),
    #[error("invalid name: {0}")]
    InvalidName(String),
    #[error("{0}")]
    InvalidCommit(&'static str),
    #[error("{0} already exists")]
    AlreadyExists(String),
    #[error("the worktree has uncommitted changes")]
    WorktreeHasChanges,
    #[error("the main worktree cannot be removed")]
    CannotRemoveMainWorktree,
    #[error("folder not found: {0}")]
    FolderNotFound(String),
    #[error("a folder cannot be moved into itself or into one of its own folders")]
    FolderCycle,
    #[error("workspaces can contain only one level of groups")]
    FolderDepth,
    #[error("location not found: {0}")]
    LocationNotFound(String),
    #[error("location is not a folder: {0}")]
    LocationNotADirectory(String),
    #[error("could not create {path}: {source}")]
    CreateDirectory {
        path: String,
        #[source]
        source: io::Error,
    },
    #[error(transparent)]
    Git(#[from] GitError),
    #[error(transparent)]
    Database(#[from] DatabaseError),
    #[error(transparent)]
    Terminal(#[from] TerminalError),
    #[error(transparent)]
    Orchestration(#[from] OrchestrationError),
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error(transparent)]
    Files(#[from] FilesError),
    #[error(transparent)]
    CommitDraft(#[from] lynx_core::changes::commit_message_draft::DraftError),
    #[error(transparent)]
    PullRequest(#[from] crate::pull_request::pull_request_lookup::PullRequestError),
    #[error(transparent)]
    GitHubRemote(#[from] crate::pull_request::github_remote::GitHubRemoteError),
    #[error(transparent)]
    PromptFile(#[from] crate::agents::agent_prompt_file::PromptFileError),
    #[error(transparent)]
    CreatePullRequest(#[from] crate::pull_request::pull_request_create::CreatePullRequestError),
    #[error(transparent)]
    LinkedFolder(#[from] crate::workspace::linked_folders::LinkedFolderError),
    #[error(transparent)]
    Chat(#[from] crate::chat::chat_sessions::ChatStartError),
    #[error("only https links can be opened")]
    InvalidLink,
    #[error("{0}")]
    PushUnavailable(&'static str),
    #[error("{0}")]
    ChangeRefused(&'static str),
    #[error("could not open the link: {0}")]
    OpenLink(#[source] std::io::Error),
    #[error(transparent)]
    AgentHooks(#[from] HookInstallError),
    #[error(transparent)]
    Browser(#[from] crate::browser::BrowserError),
    #[error(transparent)]
    Emulator(#[from] crate::emulator::EmulatorError),
    #[error(transparent)]
    Update(#[from] crate::updates::update_service::UpdateError),
    #[error(transparent)]
    Bot(#[from] crate::bots::bot_folder::BotError),
    #[error(transparent)]
    Team(#[from] TeamError),
    #[error(transparent)]
    Window(#[from] crate::windows::WindowError),
    #[error("{message}")]
    RemoteWorktree { kind: IpcErrorKind, message: String },
    #[error("background task failed: {0}")]
    TaskFailed(String),
}

impl From<WorktreeError> for AppError {
    fn from(error: WorktreeError) -> Self {
        match error {
            WorktreeError::Git(error) => Self::Git(error),
            WorktreeError::Files(error) => Self::Files(error),
            WorktreeError::CommitDraft(error) => Self::CommitDraft(error),
            WorktreeError::PullRequest(error) => Self::PullRequest(error),
            WorktreeError::GitHubRemote(error) => Self::GitHubRemote(error),
            WorktreeError::CreatePullRequest(error) => Self::CreatePullRequest(error),
            WorktreeError::InvalidCommit(error) => Self::InvalidCommit(error),
            WorktreeError::PushUnavailable(error) => Self::PushUnavailable(error),
            WorktreeError::ChangeRefused(error) => Self::ChangeRefused(error),
            WorktreeError::TaskFailed(error) => Self::TaskFailed(error),
        }
    }
}

/// Error as the frontend sees it: a stable `kind` to branch on and a message to show.
#[derive(Debug, Serialize, Type)]
pub struct IpcError {
    pub kind: IpcErrorKind,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum IpcErrorKind {
    NotAGitRepo,
    BareRepo,
    RepoNotFound,
    WorktreeNotFound,
    InvalidName,
    InvalidCommit,
    CommitDraft,
    GhNotInstalled,
    GhNotLoggedIn,
    GhNoRemote,
    PullRequest,
    InvalidLink,
    PushUnavailable,
    ChangeRefused,
    InvalidRepoName,
    InvalidPullRequest,
    PullRequestExists,
    NoDifference,
    RemoteNameTaken,
    RemoteAlreadyExists,
    GitHub,
    AlreadyExists,
    WorktreeHasChanges,
    CannotRemoveMainWorktree,
    FolderNotFound,
    FolderCycle,
    FolderDepth,
    LinkedFolder,
    Git,
    Storage,
    InvalidConfig,
    InvalidPath,
    PathNotFound,
    NotADirectory,
    NotAFile,
    FileTooLarge,
    BinaryFile,
    FileChanged,
    FileSystem,
    BrokenConfigFile,
    TerminalNotFound,
    TerminalNotRunning,
    Terminal,
    Orchestration,
    AgentHooks,
    BrowserEngineMissing,
    BrowserEngineOutdated,
    Browser,
    EmulatorSdkMissing,
    EmulatorUnavailable,
    EmulatorDeviceNotFound,
    EmulatorDeviceUnavailable,
    EmulatorBootFailed,
    EmulatorBootTimeout,
    EmulatorSessionNotFound,
    EmulatorNotAllowed,
    EmulatorInvalid,
    Emulator,
    Update,
    InvalidBot,
    /// The bot is answering: the message is queued or the turn is refused until its answer is written.
    BotBusy,
    /// The answer to that message was interrupted; the person retries it on purpose.
    TurnInterrupted,
    /// The message is not interrupted, so there is nothing to retry.
    TurnNotInterrupted,
    /// The message is no longer queued: it started, was answered, or was cancelled.
    TurnNotQueued,
    /// The team has no member with that id.
    TeamNotFound,
    /// A team value is malformed: a role, a text, a bot id, a worktree or a session id that is not valid.
    TeamInvalid,
    /// A team rule refuses the change, e.g. a cycle or two bots in a line.
    TeamRefused,
    /// The window label or argument is not a trusted app window.
    WindowInvalid,
    /// The window is no longer open or registered.
    WindowNotFound,
    Internal,
}

impl From<AppError> for IpcError {
    fn from(error: AppError) -> Self {
        let kind = match &error {
            AppError::NotAGitRepo(_) => IpcErrorKind::NotAGitRepo,
            AppError::BareRepo => IpcErrorKind::BareRepo,
            AppError::RepoNotFound(_) => IpcErrorKind::RepoNotFound,
            AppError::WorktreeNotFound(_) => IpcErrorKind::WorktreeNotFound,
            AppError::InvalidName(_) => IpcErrorKind::InvalidName,
            AppError::InvalidCommit(_) => IpcErrorKind::InvalidCommit,
            AppError::CommitDraft(_) => IpcErrorKind::CommitDraft,
            AppError::PullRequest(error) => match error {
                PullRequestError::NotInstalled => IpcErrorKind::GhNotInstalled,
                PullRequestError::NotLoggedIn => IpcErrorKind::GhNotLoggedIn,
                PullRequestError::NoRemote => IpcErrorKind::GhNoRemote,
                _ => IpcErrorKind::PullRequest,
            },
            AppError::InvalidLink => IpcErrorKind::InvalidLink,
            AppError::PromptFile(_) => IpcErrorKind::FileSystem,
            AppError::PushUnavailable(_) => IpcErrorKind::PushUnavailable,
            AppError::ChangeRefused(_) => IpcErrorKind::ChangeRefused,
            AppError::CreatePullRequest(error) => match error {
                CreatePullRequestError::NotInstalled => IpcErrorKind::GhNotInstalled,
                CreatePullRequestError::NotLoggedIn => IpcErrorKind::GhNotLoggedIn,
                CreatePullRequestError::Invalid(_) => IpcErrorKind::InvalidPullRequest,
                CreatePullRequestError::AlreadyExists => IpcErrorKind::PullRequestExists,
                CreatePullRequestError::NoDifference => IpcErrorKind::NoDifference,
                CreatePullRequestError::TimedOut | CreatePullRequestError::Failed(_) => {
                    IpcErrorKind::GitHub
                }
            },
            AppError::GitHubRemote(error) => match error {
                GitHubRemoteError::NotInstalled => IpcErrorKind::GhNotInstalled,
                GitHubRemoteError::NotLoggedIn => IpcErrorKind::GhNotLoggedIn,
                GitHubRemoteError::InvalidRepoName(_) => IpcErrorKind::InvalidRepoName,
                GitHubRemoteError::NameTaken => IpcErrorKind::RemoteNameTaken,
                GitHubRemoteError::RemoteExists => IpcErrorKind::RemoteAlreadyExists,
                GitHubRemoteError::TimedOut | GitHubRemoteError::Failed(_) => IpcErrorKind::GitHub,
            },
            AppError::OpenLink(_) => IpcErrorKind::FileSystem,
            AppError::AlreadyExists(_) => IpcErrorKind::AlreadyExists,
            AppError::WorktreeHasChanges => IpcErrorKind::WorktreeHasChanges,
            AppError::CannotRemoveMainWorktree => IpcErrorKind::CannotRemoveMainWorktree,
            AppError::FolderNotFound(_) => IpcErrorKind::FolderNotFound,
            AppError::FolderCycle => IpcErrorKind::FolderCycle,
            AppError::FolderDepth => IpcErrorKind::FolderDepth,
            AppError::LinkedFolder(_) => IpcErrorKind::LinkedFolder,
            AppError::LocationNotFound(_) => IpcErrorKind::PathNotFound,
            AppError::LocationNotADirectory(_) => IpcErrorKind::NotADirectory,
            AppError::CreateDirectory { .. } => IpcErrorKind::FileSystem,
            AppError::Git(_) => IpcErrorKind::Git,
            AppError::Database(_) => IpcErrorKind::Storage,
            AppError::Config(ConfigError::InvalidValues(_)) => IpcErrorKind::InvalidConfig,
            AppError::Config(ConfigError::BrokenFile(_)) => IpcErrorKind::BrokenConfigFile,
            AppError::Config(ConfigError::Io { .. }) => IpcErrorKind::Storage,
            AppError::Files(FilesError::InvalidPath(_) | FilesError::OutsideWorktree(_)) => {
                IpcErrorKind::InvalidPath
            }
            AppError::Files(FilesError::NotFound(_)) => IpcErrorKind::PathNotFound,
            AppError::Files(FilesError::NotADirectory(_)) => IpcErrorKind::NotADirectory,
            AppError::Files(FilesError::NotAFile(_)) => IpcErrorKind::NotAFile,
            AppError::Files(FilesError::TooLarge { .. }) => IpcErrorKind::FileTooLarge,
            AppError::Files(FilesError::Binary(_)) => IpcErrorKind::BinaryFile,
            AppError::Files(FilesError::Changed(_)) => IpcErrorKind::FileChanged,
            AppError::Files(FilesError::Io { .. }) => IpcErrorKind::FileSystem,
            AppError::Terminal(TerminalError::NotFound(_)) => IpcErrorKind::TerminalNotFound,
            AppError::Terminal(TerminalError::NotRunning) => IpcErrorKind::TerminalNotRunning,
            AppError::Terminal(_) => IpcErrorKind::Terminal,
            AppError::Orchestration(_) => IpcErrorKind::Orchestration,
            AppError::AgentHooks(_) => IpcErrorKind::AgentHooks,
            AppError::Browser(crate::browser::BrowserError::EngineMissing(_)) => {
                IpcErrorKind::BrowserEngineMissing
            }
            AppError::Browser(crate::browser::BrowserError::EngineOutdated(_)) => {
                IpcErrorKind::BrowserEngineOutdated
            }
            AppError::Browser(_) => IpcErrorKind::Browser,
            AppError::Emulator(error) => match error {
                crate::emulator::EmulatorError::SdkMissing => IpcErrorKind::EmulatorSdkMissing,
                crate::emulator::EmulatorError::EmulatorMissing
                | crate::emulator::EmulatorError::Unsupported => IpcErrorKind::EmulatorUnavailable,
                crate::emulator::EmulatorError::AvdNotFound(_)
                | crate::emulator::EmulatorError::DeviceNotFound(_) => {
                    IpcErrorKind::EmulatorDeviceNotFound
                }
                crate::emulator::EmulatorError::DeviceUnavailable { .. } => {
                    IpcErrorKind::EmulatorDeviceUnavailable
                }
                crate::emulator::EmulatorError::BootFailed { .. } => {
                    IpcErrorKind::EmulatorBootFailed
                }
                crate::emulator::EmulatorError::BootTimedOut { .. } => {
                    IpcErrorKind::EmulatorBootTimeout
                }
                crate::emulator::EmulatorError::SessionNotFound(_) => {
                    IpcErrorKind::EmulatorSessionNotFound
                }
                crate::emulator::EmulatorError::NotAllowed(_) => IpcErrorKind::EmulatorNotAllowed,
                crate::emulator::EmulatorError::InvalidInput(_)
                | crate::emulator::EmulatorError::InvalidArgument(_) => {
                    IpcErrorKind::EmulatorInvalid
                }
                _ => IpcErrorKind::Emulator,
            },
            AppError::Update(_) => IpcErrorKind::Update,
            AppError::Bot(error) => match error {
                crate::bots::bot_folder::BotError::Busy => IpcErrorKind::BotBusy,
                crate::bots::bot_folder::BotError::TurnInterrupted => IpcErrorKind::TurnInterrupted,
                crate::bots::bot_folder::BotError::NotInterrupted => {
                    IpcErrorKind::TurnNotInterrupted
                }
                crate::bots::bot_folder::BotError::NotQueued => IpcErrorKind::TurnNotQueued,
                _ => IpcErrorKind::InvalidBot,
            },
            AppError::Team(error) => match error {
                TeamError::MemberNotFound(_) => IpcErrorKind::TeamNotFound,
                TeamError::Database(_) => IpcErrorKind::Storage,
                TeamError::InvalidRole
                | TeamError::InvalidText
                | TeamError::InvalidBot
                | TeamError::InvalidWorktree
                | TeamError::InvalidSession => IpcErrorKind::TeamInvalid,
                _ => IpcErrorKind::TeamRefused,
            },
            AppError::RemoteWorktree { kind, .. } => *kind,
            AppError::Window(error) => match error {
                crate::windows::WindowError::WindowNotFound(_) => IpcErrorKind::WindowNotFound,
                crate::windows::WindowError::UntrustedWindow(_)
                | crate::windows::WindowError::InvalidClaim(_)
                | crate::windows::WindowError::InvalidArgument(_)
                | crate::windows::WindowError::Unauthorized(_) => IpcErrorKind::WindowInvalid,
                crate::windows::WindowError::Host(_) => IpcErrorKind::Internal,
                crate::windows::WindowError::Database(_) => IpcErrorKind::Storage,
            },
            AppError::Chat(_) => IpcErrorKind::Internal,
            AppError::TaskFailed(_) => IpcErrorKind::Internal,
        };
        Self {
            kind,
            message: error.to_string(),
        }
    }
}

use lynx_core::agents::harness::HarnessId;
use lynx_core::changes::turn_changes::{TurnSnapshot, TurnWindow};
use lynx_core::changes::{branch_sync::PullKind, file_diff::DiffSource};
use lynx_core::pull_request::{
    pull_request_actions::PullRequestAction, pull_request_create::CreatePullRequestRequest,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoteCheckout {
    pub path: String,
    pub git_common_dir: String,
    pub git_identity: String,
    pub branch: Option<String>,
    pub head: String,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(
    rename_all = "camelCase",
    tag = "request",
    rename_all_fields = "camelCase"
)]
pub enum Request {
    Inspect {
        path: String,
    },
    Clone {
        origin: String,
    },
    Bootstrap {
        origin: String,
        published_base: String,
        expected_base: Option<String>,
        branch: String,
    },
    Worktree {
        checkout: RemoteCheckout,
        operation: Operation,
    },
    TerminalCreate {
        session: String,
        cwd: String,
        /// Empty means the host account's own shell.
        program: String,
        args: Vec<String>,
        env: Vec<(String, String)>,
        cols: u16,
        rows: u16,
    },
    TerminalKill {
        session: String,
    },
    TerminalList,
    EnsureAgent {
        harness: HarnessId,
    },
    PreparePrompt {
        text: String,
    },
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(
    rename_all = "camelCase",
    tag = "method",
    rename_all_fields = "camelCase"
)]
pub enum Operation {
    Land {
        from: RemoteCheckout,
    },
    BeginTurn,
    EndTurn {
        begin: TurnSnapshot,
        window: TurnWindow,
    },
    CreateWorktree {
        path: String,
        branch: String,
    },
    Directory {
        path: String,
    },
    Read {
        path: String,
    },
    Image {
        path: String,
    },
    Write {
        path: String,
        content: String,
        expected_hash: Option<String>,
    },
    Search {
        directory: String,
        query: String,
        include_ignored: bool,
        include_hidden: bool,
    },
    Create {
        directory: String,
        name: String,
        folder: bool,
    },
    Rename {
        path: String,
        name: String,
    },
    Delete {
        path: String,
    },
    Diff {
        path: String,
        original_path: Option<String>,
        source: DiffSource,
    },
    Stage {
        paths: Vec<String>,
    },
    Unstage {
        path: String,
        original_path: Option<String>,
    },
    Commit {
        summary: String,
        description: String,
        amend: bool,
        allow_pushed: bool,
    },
    LastMessage,
    Branch,
    Push,
    History {
        limit: u32,
    },
    CommitFiles {
        hash: String,
    },
    Fetch,
    Pull {
        kind: PullKind,
    },
    ForcePush,
    Status,
    Pr,
    PrForm,
    CreatePr {
        request: CreatePullRequestRequest,
    },
    MergeMethods,
    PrAction {
        number: u32,
        action: PullRequestAction,
        head: Option<String>,
    },
    PrFiles {
        number: u32,
        head: String,
        page: u32,
    },
    PrDiscussion {
        number: u32,
    },
    PrComment {
        number: u32,
        body: String,
    },
    Reply {
        thread: String,
        body: String,
    },
    Resolve {
        thread: String,
        resolved: bool,
    },
    CheckLog {
        details_url: String,
        failed_only: bool,
    },
}

#[cfg(target_os = "linux")]
impl Request {
    pub(crate) fn mutates(&self) -> bool {
        match self {
            Self::Inspect { .. } | Self::TerminalList => false,
            Self::Clone { .. } | Self::Bootstrap { .. } => true,
            Self::TerminalCreate { .. }
            | Self::TerminalKill { .. }
            | Self::EnsureAgent { .. }
            | Self::PreparePrompt { .. } => true,
            Self::Worktree { operation, .. } => matches!(
                operation,
                Operation::Land { .. }
                    | Operation::CreateWorktree { .. }
                    | Operation::Write { .. }
                    | Operation::Create { .. }
                    | Operation::Rename { .. }
                    | Operation::Delete { .. }
                    | Operation::Stage { .. }
                    | Operation::Unstage { .. }
                    | Operation::Commit { .. }
                    | Operation::Push
                    | Operation::Fetch
                    | Operation::Pull { .. }
                    | Operation::ForcePush
                    | Operation::CreatePr { .. }
                    | Operation::PrAction { .. }
                    | Operation::PrComment { .. }
                    | Operation::Reply { .. }
                    | Operation::Resolve { .. }
            ),
        }
    }
}

#[derive(Debug, Deserialize, Serialize, thiserror::Error)]
#[error("{message}")]
pub struct RpcFailure {
    pub kind: FailureKind,
    pub message: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FailureKind {
    Git,
    ChangeRefused,
    InvalidCommit,
    PushUnavailable,
    GhNotInstalled,
    GhNotLoggedIn,
    GhNoRemote,
    GitHub,
    PullRequest,
    InvalidPullRequest,
    PullRequestExists,
    NoDifference,
    InvalidPath,
    PathNotFound,
    NotADirectory,
    NotAFile,
    FileTooLarge,
    BinaryFile,
    FileChanged,
    FileSystem,
    Internal,
}

#[cfg(target_os = "linux")]
mod agent;
#[cfg(target_os = "linux")]
pub(crate) mod dispatch;

mod origin;
pub use origin::validate_origin;

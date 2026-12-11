use std::sync::Arc;

use tauri::State;

use crate::error::IpcError;
use crate::process::blocking_task::run_blocking;
use crate::remote::RemoteState;
use crate::workspace::workspace_service::WorkspaceService;
use crate::workspace::worktree_target::WorktreeTarget;

use crate::config::ConfigStore;
use crate::error::AppError;
use crate::workspace::workspace_models::RemoveWorktreeResult;
use lynx_core::changes::commit_message_prompt::style_text;
use lynx_core::pull_request::github_remote::{CreateRemoteRequest, GitHubAccount, account};
use lynx_core::pull_request::pull_request_actions::{MergeMethod, PullRequestAction};
use lynx_core::pull_request::pull_request_create::{
    CreatePullRequestRequest, CreatedPullRequest, PullRequestForm,
};
use lynx_core::pull_request::pull_request_discussion::Discussion;
use lynx_core::pull_request::pull_request_draft::DraftedPullRequest;
use lynx_core::pull_request::pull_request_files::PullRequestFilePage;
use lynx_core::pull_request::pull_request_logs::CheckLog;
use lynx_core::pull_request::pull_request_lookup::PullRequest;

/// The pull request of a worktree's branch, or `None` when the branch has none.
#[tauri::command]
#[specta::specta]
pub async fn get_pull_request(
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    worktree_path: String,
) -> Result<Option<PullRequest>, IpcError> {
    let workspace = workspace.inner().clone();
    let remote = Arc::clone(remote.inner());
    run_blocking(move || {
        WorktreeTarget::resolve(&workspace, &remote, &worktree_path)?.get_pull_request()
    })
    .await
}

/// Removes the worktree of a branch whose pull request is merged, and the branch with it.
/// GitHub is asked here, not trusted from the screen: the pull request must be merged, and the
/// branch is deleted only if it still points at the commit that was merged. Uncommitted changes
/// stop it, as in any safe removal.
#[tauri::command]
#[specta::specta]
pub async fn clean_up_merged_worktree(
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    terminals: State<'_, crate::terminal::terminal_manager::TerminalManager>,
    repo_id: String,
    worktree_path: String,
) -> Result<RemoveWorktreeResult, IpcError> {
    let workspace = workspace.inner().clone();
    let remote = Arc::clone(remote.inner());
    let terminals = terminals.inner().clone();
    run_blocking(move || {
        WorktreeTarget::resolve(&workspace, &remote, &worktree_path)?.clean_up_merged_worktree(
            repo_id,
            &workspace,
            &remote,
            &terminals,
            &worktree_path,
        )
    })
    .await
}

/// The login and organizations `gh` is signed in with, for the account picker of the remote dialog.
/// With a worktree, the account of the machine that worktree lives on.
#[tauri::command]
#[specta::specta]
pub async fn get_github_account(
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    worktree_path: Option<String>,
) -> Result<GitHubAccount, IpcError> {
    let workspace = workspace.inner().clone();
    let remote = Arc::clone(remote.inner());
    run_blocking(move || match &worktree_path {
        Some(path) => {
            WorktreeTarget::resolve(&workspace, &remote, path)?.get_github_account()
        }
        None => account().map_err(AppError::from),
    })
    .await
}

/// Creates the GitHub repository for a local one that has no remote, and connects it as `origin`.
#[tauri::command]
#[specta::specta]
pub async fn create_github_remote(
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    worktree_path: String,
    request: CreateRemoteRequest,
) -> Result<(), IpcError> {
    let workspace = workspace.inner().clone();
    let remote = Arc::clone(remote.inner());
    run_blocking(move || {
        WorktreeTarget::resolve(&workspace, &remote, &worktree_path)?.create_github_remote(request)
    })
    .await
}

/// What the create-pull-request form starts from: the bases, the default one and a title.
#[tauri::command]
#[specta::specta]
pub async fn get_pull_request_form(
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    worktree_path: String,
) -> Result<PullRequestForm, IpcError> {
    let workspace = workspace.inner().clone();
    let remote = Arc::clone(remote.inner());
    run_blocking(move || {
        WorktreeTarget::resolve(&workspace, &remote, &worktree_path)?.get_pull_request_form()
    })
    .await
}

/// A title and description from the user's agent CLI. Nothing is created. The agent and the title
/// style come from the Git settings.
#[tauri::command]
#[specta::specta]
pub async fn draft_pull_request_text(
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    store: State<'_, Arc<ConfigStore>>,
    worktree_path: String,
    base: String,
) -> Result<DraftedPullRequest, IpcError> {
    let workspace = workspace.inner().clone();
    let remote = Arc::clone(remote.inner());
    let git = store.config().git;
    let style = style_text(
        git.commit_message_style,
        git.commit_message_instructions.as_deref(),
    )
    .to_owned();
    run_blocking(move || {
        WorktreeTarget::resolve(&workspace, &remote, &worktree_path)?.draft_pull_request_text(
            base,
            git.commit_message_agent,
            &style,
        )
    })
    .await
}

/// Pushes the branch if the remote lacks it, then opens the pull request.
#[tauri::command]
#[specta::specta]
pub async fn create_pull_request(
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    worktree_path: String,
    request: CreatePullRequestRequest,
) -> Result<CreatedPullRequest, IpcError> {
    let workspace = workspace.inner().clone();
    let remote = Arc::clone(remote.inner());
    run_blocking(move || {
        WorktreeTarget::resolve(&workspace, &remote, &worktree_path)?.create_pull_request(request)
    })
    .await
}

/// The merge methods the repository allows, for the merge button's picker.
#[tauri::command]
#[specta::specta]
pub async fn get_merge_methods(
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    worktree_path: String,
) -> Result<Vec<MergeMethod>, IpcError> {
    let workspace = workspace.inner().clone();
    let remote = Arc::clone(remote.inner());
    run_blocking(move || {
        WorktreeTarget::resolve(&workspace, &remote, &worktree_path)?.get_merge_methods()
    })
    .await
}

/// Merges, closes, reopens or changes the draft state of a pull request. The interface confirms a merge.
#[tauri::command]
#[specta::specta]
pub async fn run_pull_request_action(
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    worktree_path: String,
    number: u32,
    action: PullRequestAction,
    expected_head: Option<String>,
) -> Result<(), IpcError> {
    let workspace = workspace.inner().clone();
    let remote = Arc::clone(remote.inner());
    run_blocking(move || {
        WorktreeTarget::resolve(&workspace, &remote, &worktree_path)?.run_pull_request_action(
            number,
            action,
            expected_head,
        )
    })
    .await
}

/// A page of GitHub's changed files for the PR of this worktree.
#[tauri::command]
#[specta::specta]
pub async fn get_pull_request_files(
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    worktree_path: String,
    number: u32,
    head: String,
    page: u32,
) -> Result<PullRequestFilePage, IpcError> {
    let workspace = workspace.inner().clone();
    let remote = Arc::clone(remote.inner());
    run_blocking(move || {
        WorktreeTarget::resolve(&workspace, &remote, &worktree_path)?
            .get_pull_request_files(number, head, page)
    })
    .await
}

/// The conversation, reviews and inline threads of a pull request.
#[tauri::command]
#[specta::specta]
pub async fn get_pull_request_discussion(
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    worktree_path: String,
    number: u32,
) -> Result<Discussion, IpcError> {
    let workspace = workspace.inner().clone();
    let remote = Arc::clone(remote.inner());
    run_blocking(move || {
        WorktreeTarget::resolve(&workspace, &remote, &worktree_path)?
            .get_pull_request_discussion(number)
    })
    .await
}

/// A new comment on the conversation of a pull request.
#[tauri::command]
#[specta::specta]
pub async fn comment_on_pull_request(
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    worktree_path: String,
    number: u32,
    body: String,
) -> Result<(), IpcError> {
    let workspace = workspace.inner().clone();
    let remote = Arc::clone(remote.inner());
    run_blocking(move || {
        WorktreeTarget::resolve(&workspace, &remote, &worktree_path)?
            .comment_on_pull_request(number, body)
    })
    .await
}

/// A reply in an inline review thread.
#[tauri::command]
#[specta::specta]
pub async fn reply_to_review_thread(
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    worktree_path: String,
    thread_id: String,
    body: String,
) -> Result<(), IpcError> {
    let workspace = workspace.inner().clone();
    let remote = Arc::clone(remote.inner());
    run_blocking(move || {
        WorktreeTarget::resolve(&workspace, &remote, &worktree_path)?
            .reply_to_review_thread(thread_id, body)
    })
    .await
}

/// Marks an inline review thread resolved, or open again.
#[tauri::command]
#[specta::specta]
pub async fn resolve_review_thread(
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    worktree_path: String,
    thread_id: String,
    resolved: bool,
) -> Result<(), IpcError> {
    let workspace = workspace.inner().clone();
    let remote = Arc::clone(remote.inner());
    run_blocking(move || {
        WorktreeTarget::resolve(&workspace, &remote, &worktree_path)?
            .resolve_review_thread(thread_id, resolved)
    })
    .await
}

/// The log of the GitHub Actions job a check points at. Only its end is returned.
#[tauri::command]
#[specta::specta]
pub async fn get_check_log(
    workspace: State<'_, WorkspaceService>,
    remote: State<'_, Arc<RemoteState>>,
    worktree_path: String,
    details_url: String,
    failed_only: bool,
) -> Result<CheckLog, IpcError> {
    let workspace = workspace.inner().clone();
    let remote = Arc::clone(remote.inner());
    run_blocking(move || {
        WorktreeTarget::resolve(&workspace, &remote, &worktree_path)?
            .get_check_log(details_url, failed_only)
    })
    .await
}

use std::collections::BTreeSet;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path};

use lynx_core::agents::{harness::HarnessId, hook_hub::HookHub};
use lynx_core::changes::turn_changes;
use lynx_core::changes::{
    branch_sync, change_discard, change_staging, commit_changes, commit_history,
    commit_message_draft, file_diff,
};
use lynx_core::error::WorktreeError;
use lynx_core::files::{
    directory_listing, file_content, file_image, file_navigation, files_error::FilesError,
};
use lynx_core::git::GitError;
use lynx_core::git::git_command::git;
use lynx_core::git::land::land_branch_with;
use lynx_core::git::worktree_manager::{self, BranchDeletion};
use lynx_core::pull_request::{
    github_remote::{self, GitHubRemoteError},
    pull_request_actions, pull_request_create, pull_request_discussion, pull_request_draft,
    pull_request_files, pull_request_logs, pull_request_lookup,
};
use lynx_core::watching;
use serde::Serialize;
use serde_json::{Value, json};

use super::{FailureKind as Kind, Operation, RemoteCheckout, Request, RpcFailure};
use crate::checkout::{self, CheckoutError};
use crate::terminal_daemon;

pub(crate) fn dispatch(request: Request, hub: &HookHub) -> Result<Value, RpcFailure> {
    match request {
        Request::Inspect { path } => value(checkout::inspect(&path)?),
        Request::Clone { origin } => value(checkout::acquire(&origin, None, None, None)?),
        Request::Bootstrap {
            origin,
            published_base,
            expected_base,
            branch,
        } => value(checkout::acquire(
            &origin,
            Some(&published_base),
            expected_base.as_deref(),
            Some(&branch),
        )?),
        Request::Worktree {
            checkout,
            operation,
        } => worktree(&checkout, operation),
        Request::TerminalCreate {
            session,
            cwd,
            program,
            args,
            mut env,
            startup,
            cols,
            rows,
        } => {
            if cols == 0 || rows == 0 {
                return Err(refused("Terminal size must be above zero."));
            }
            env.retain(|(key, _)| {
                !matches!(
                    key.as_str(),
                    "LYNX_SESSION_ID"
                        | "LYNX_HOOK_SOCKET"
                        | "LYNX_HOOK_TOKEN"
                        | lynx_pty_daemon::client::DIR_ENV
                )
            });
            env.extend(hub.session_env(&session));
            env.extend(terminal_daemon::claude_token_env());
            env.push((
                lynx_pty_daemon::client::DIR_ENV.to_owned(),
                terminal_daemon::dir().to_string_lossy().into_owned(),
            ));
            // A create retry must not refresh context for a terminal that already exists.
            if let Some(startup) = startup {
                let harness = HarnessId::Claude;
                let available = hub.status().listening && super::agent::has_startup_hook(harness);
                if !available && startup.role.is_some() {
                    return Err(refused(
                        "This role needs the Lynx Claude Code hooks on the SSH host. Set up the agent on this host or clear the startup role.",
                    ));
                }
                if available
                    && !terminal_daemon::list()
                        .map_err(internal)?
                        .contains(&session)
                    && let Some(context) =
                        startup.render(Path::new(&cwd), true, super::agent::has_lynx_skill(harness))
                {
                    hub.prepare_startup(&session, harness, context);
                }
            }
            let pid = terminal_daemon::create(&session, &cwd, &program, &args, &env, cols, rows)
                .inspect_err(|_| hub.cancel_startup(&session))
                .map_err(internal)?;
            Ok(json!({ "pid": pid }))
        }
        Request::TerminalKill { session } => {
            hub.cancel_startup(&session);
            terminal_daemon::kill(&session).map_err(internal)?;
            Ok(Value::Null)
        }
        Request::TerminalList => value(terminal_daemon::list().map_err(internal)?),
        Request::Bot { bot } => crate::bot_daemon::call(*bot),
        Request::EnsureAgent { harness } => {
            if !hub.status().listening {
                return Err(internal(hub.status().reason.unwrap_or_else(|| {
                    "Agent hooks are unavailable on the host.".into()
                })));
            }
            super::agent::ensure(harness).map_err(|error| refused(&error))?;
            Ok(Value::Null)
        }
        Request::PreparePrompt { text } => {
            let path = super::agent::write_prompt(&text).map_err(internal)?;
            Ok(json!({ "path": path, "shell": terminal_daemon::host_shell() }))
        }
    }
}

fn internal(message: String) -> RpcFailure {
    RpcFailure {
        kind: Kind::Internal,
        message,
    }
}

fn worktree(checkout: &RemoteCheckout, operation: Operation) -> Result<Value, RpcFailure> {
    let root = checkout::bound(checkout)?;
    match operation {
        Operation::Land { from } => value(land(&from, checkout, root)?),
        Operation::BeginTurn => value(turn_changes::capture(root, &BTreeSet::new())?),
        Operation::EndTurn { begin, window } => {
            value(turn_changes::summarize(root, &begin, window)?)
        }
        Operation::CreateWorktree { path, branch } => {
            value(checkout::create(root, &path, &branch)?)
        }
        Operation::Directory { path } => value(directory_listing::list_directory(
            root,
            file_path(root, &path)?,
        )?),
        Operation::Read { path } => value(file_content::read_text(root, file_path(root, &path)?)?),
        Operation::Image { path } => value(file_image::read_image(root, file_path(root, &path)?)?),
        Operation::Write {
            path,
            content,
            expected_hash,
        } => value(file_content::write_text(
            root,
            file_path(root, &path)?,
            &content,
            expected_hash.as_deref(),
        )?),
        Operation::Search {
            directory,
            query,
            include_ignored,
            include_hidden,
        } => value(file_navigation::search(
            root,
            file_path(root, &directory)?,
            &query,
            include_ignored,
            include_hidden,
        )?),
        Operation::Create {
            directory,
            name,
            folder,
        } => value(file_navigation::create(
            root,
            file_path(root, &directory)?,
            git_path(&name)?,
            folder,
        )?),
        Operation::Rename { path, name } => value(file_navigation::rename_file(
            root,
            file_path(root, &path)?,
            git_path(&name)?,
        )?),
        Operation::Delete { path } => {
            file_navigation::delete_file(root, file_path(root, &path)?)?;
            Ok(Value::Null)
        }
        Operation::Diff {
            path,
            original_path,
            source,
        } => {
            let original_path = original_path.as_deref().map(git_path).transpose()?;
            value(file_diff::read_diff(
                root,
                git_path(&path)?,
                original_path,
                &source,
            )?)
        }
        Operation::Stage { paths } => {
            for path in &paths {
                git_path(path)?;
            }
            change_staging::stage_many(root, &paths)?;
            Ok(Value::Null)
        }
        Operation::Unstage {
            path,
            original_path,
        } => {
            let original_path = original_path.as_deref().map(git_path).transpose()?;
            change_staging::unstage(root, git_path(&path)?, original_path)?;
            Ok(Value::Null)
        }
        Operation::Commit {
            summary,
            description,
            amend,
            allow_pushed,
        } => {
            let mode = if amend {
                commit_changes::CommitMode::Amend { allow_pushed }
            } else {
                commit_changes::CommitMode::New
            };
            commit_changes::commit(root, &summary, &description, mode)?;
            Ok(Value::Null)
        }
        Operation::LastMessage => {
            let (summary, description) = commit_changes::last_message(root)?;
            Ok(json!({ "summary": summary, "description": description }))
        }
        Operation::Branch => value(branch_sync::read(root)?),
        Operation::Push => {
            push_current(root, false)?;
            Ok(Value::Null)
        }
        Operation::History { limit } => value(commit_history::list(root, limit)?),
        Operation::CommitFiles { hash } => value(commit_history::list_files(root, &hash)?),
        Operation::Fetch => {
            branch_sync::fetch(root)?;
            Ok(Value::Null)
        }
        Operation::Pull { kind } => {
            check_pull(root)?;
            branch_sync::pull(root, kind)?;
            Ok(Value::Null)
        }
        Operation::ForcePush => {
            push_current(root, true)?;
            Ok(Value::Null)
        }
        Operation::Status => value(watching::read_changes(root)?),
        Operation::Pr => value(pull_request_lookup::lookup_same_repository(root)?),
        Operation::PrForm => value(pull_request_create::form(root)?),
        Operation::CreatePr { request } => {
            pull_request_create::validate(&request).map_err(WorktreeError::from)?;
            let sync = branch_sync::read(root)?;
            let head = sync.branch.as_deref().ok_or_else(|| {
                refused("Choose a named Git branch before opening a pull request.")
            })?;
            if head == request.base {
                return Err(WorktreeError::from(
                    pull_request_create::CreatePullRequestError::Invalid(
                        "choose a different base branch",
                    ),
                )
                .into());
            }
            if pull_request_lookup::lookup_same_repository(root)?
                .is_some_and(|pr| pr.state == pull_request_lookup::PullRequestState::Open)
            {
                return Err(WorktreeError::from(
                    pull_request_create::CreatePullRequestError::AlreadyExists,
                )
                .into());
            }
            if sync.upstream.is_none() || sync.ahead > 0 {
                push_current(root, false)?;
            }
            value(pull_request_create::create_published(
                root,
                &request,
                Some(head),
            )?)
        }
        Operation::MergeMethods => value(pull_request_actions::merge_methods(root)?),
        Operation::PrAction {
            number,
            action,
            head,
        } => {
            let expected = if matches!(
                action,
                pull_request_actions::PullRequestAction::Merge { .. }
            ) {
                let head = head
                    .as_deref()
                    .filter(|head| checkout::valid_hash(head))
                    .ok_or_else(|| refused("Refresh the pull request before merging."))?;
                Some(head)
            } else {
                None
            };
            verify_pr(root, number, expected)?;
            pull_request_actions::run_action_at_head(root, number, &action, expected)?;
            Ok(Value::Null)
        }
        Operation::PrFiles { number, head, page } => value(pull_request_files::read_for_branch(
            root,
            number,
            &head,
            page,
            pull_request_lookup::lookup_same_repository,
        )?),
        Operation::PrDiscussion { number } => {
            verify_pr(root, number, None)?;
            value(pull_request_discussion::read(root, number)?)
        }
        Operation::PrComment { number, body } => {
            verify_body(&body)?;
            verify_pr(root, number, None)?;
            pull_request_discussion::add_comment(root, number, &body)?;
            Ok(Value::Null)
        }
        Operation::Reply { thread, body } => {
            verify_thread(root, &thread)?;
            verify_body(&body)?;
            pull_request_discussion::reply_to_thread(root, &thread, &body)?;
            Ok(Value::Null)
        }
        Operation::Resolve { thread, resolved } => {
            verify_thread(root, &thread)?;
            pull_request_discussion::set_thread_resolved(root, &thread, resolved)?;
            Ok(Value::Null)
        }
        Operation::CheckLog {
            details_url,
            failed_only,
        } => {
            let pr = pull_request_lookup::lookup_same_repository(root)?
                .ok_or_else(|| refused("No pull request is associated with this checkout."))?;
            if !pr
                .checks
                .iter()
                .any(|check| check.details_url.as_deref() == Some(&details_url))
            {
                return Err(refused(
                    "That job is not associated with this pull request.",
                ));
            }
            value(pull_request_logs::read(root, &details_url, failed_only)?)
        }
        Operation::Discard { paths } => {
            for path in &paths {
                git_path(path)?;
            }
            change_discard::discard(root, &paths)?;
            Ok(Value::Null)
        }
        Operation::DraftCommit { agent, style } => value(
            commit_message_draft::draft_message(root, agent, &style)
                .map_err(|error| RpcFailure::from(WorktreeError::from(error)))?,
        ),
        Operation::DraftPr { base, agent, style } => {
            value(pull_request_draft::draft(root, agent, &style, &base)?)
        }
        Operation::CreateGithubRemote { request } => {
            github_remote::create_remote(root, &request)?;
            Ok(Value::Null)
        }
        Operation::GithubAccount => value(github_remote::account()?),
        Operation::RemoveWorktree { force, merged_head } => {
            remove_worktree_host(root, force, merged_head.as_deref())
        }
        Operation::AvailableAgents => value(super::agent::available()),
        Operation::RoleProfiles => {
            value(lynx_core::agents::role_profile::list(root).map_err(role_error)?)
        }
        Operation::ReadRoleProfile { id } => {
            value(lynx_core::agents::role_profile::read(root, &id).map_err(role_error)?)
        }
        Operation::SaveRoleProfile {
            id,
            instructions,
            expected,
        } => value(
            lynx_core::agents::role_profile::save(root, &id, instructions, expected.as_deref())
                .map_err(role_error)?,
        ),
        Operation::Ports => value(crate::ports::listening_in_worktree(root)),
    }
}

/// Removes this worktree (never the main one) from the repository, then its branch the way
/// the desktop does: `-d` normally, `-D` only when the branch still points at the merged head.
fn remove_worktree_host(
    root: &Path,
    force: bool,
    merged_head: Option<&str>,
) -> Result<Value, RpcFailure> {
    if let Some(head) = merged_head {
        if !checkout::valid_hash(head) {
            return Err(refused("the pull request is not merged"));
        }
        let merged = pull_request_lookup::lookup_same_repository(root)?
            .filter(|pr| pr.state == pull_request_lookup::PullRequestState::Merged)
            .is_some_and(|pr| pr.head_sha == head);
        if !merged {
            return Err(refused("the pull request is not merged"));
        }
    }
    let entries = worktree_manager::list_worktrees(root)?;
    let (index, entry) = entries
        .iter()
        .enumerate()
        .find(|(_, entry)| same_path(&entry.path, root))
        .ok_or_else(|| refused("that worktree is not in this repository"))?;
    if index == 0 {
        return Err(refused("the main worktree cannot be removed"));
    }
    let main = entries[0].path.clone();
    if entry.prunable {
        worktree_manager::prune_worktrees(&main)?;
    } else {
        worktree_manager::remove_worktree(&main, &entry.path, force).map_err(|error| {
            if error.stderr_contains("modified or untracked files") {
                RpcFailure {
                    kind: Kind::WorktreeHasChanges,
                    message: "the worktree has uncommitted changes".to_owned(),
                }
            } else {
                RpcFailure::from(error)
            }
        })?;
    }
    let (branch_deleted, branch_kept_reason) = match entry.branch.as_deref() {
        None => (false, None),
        Some(branch) => {
            let at_merged_head = merged_head.is_some_and(|head| {
                worktree_manager::branch_tip(&main, branch).is_ok_and(|tip| tip == head)
            });
            if at_merged_head {
                match worktree_manager::delete_branch_forced(&main, branch) {
                    Ok(()) => (true, None),
                    Err(error) => (false, Some(error.to_string())),
                }
            } else {
                match worktree_manager::delete_branch(&main, branch) {
                    Ok(BranchDeletion::Deleted) => (true, None),
                    Ok(BranchDeletion::KeptUnmerged) => (
                        false,
                        Some("the branch has commits that are not merged".to_owned()),
                    ),
                    Err(error) => (false, Some(error.to_string())),
                }
            }
        }
    };
    Ok(json!({
        "branch": entry.branch,
        "branchDeleted": branch_deleted,
        "branchKeptReason": branch_kept_reason,
    }))
}

fn same_path(left: &Path, right: &Path) -> bool {
    let canonical =
        |path: &Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    canonical(left) == canonical(right)
}

fn push_current(root: &Path, force: bool) -> Result<(), RpcFailure> {
    let sync = branch_sync::read(root)?;
    let branch = sync
        .branch
        .as_deref()
        .ok_or_else(|| refused("Choose a named Git branch before pushing."))?;
    let reference = format!("refs/heads/{branch}");
    let mut args = vec![
        "push".into(),
        "--no-follow-tags".into(),
        "--recurse-submodules=no".into(),
    ];
    let remote;
    if let Some(upstream) = &sync.upstream {
        remote = git(root)
            .args(["config", "--get", &format!("branch.{branch}.remote")])
            .run()?;
        let upstream_ref = git(root)
            .args(["config", "--get", &format!("branch.{branch}.merge")])
            .run()?;
        if remote == "." || upstream_ref != reference {
            return Err(refused(
                "Push through the remote terminal when the upstream uses another branch.",
            ));
        }
        if force {
            if !sync.rewritten {
                return Err(refused(
                    "The remote branch has changes this checkout did not rewrite. Fetch and review it before pushing.",
                ));
            }
            let expected = git(root)
                .args(["rev-parse", "--verify", "--end-of-options", upstream])
                .run()?;
            if !checkout::valid_hash(&expected)
                || !branch_sync::upstream_has_only_rewritten_commits(root, &expected)
            {
                return Err(refused("The expected remote commit could not be verified."));
            }
            args.push(format!("--force-with-lease={reference}:{expected}"));
        }
    } else {
        if force {
            return Err(refused("Publish the branch before force pushing."));
        }
        remote = sync
            .remote
            .ok_or_else(|| refused("Configure a Git remote before pushing."))?;
        args.push("--set-upstream".into());
    }
    args.extend(["--".into(), remote, format!("{reference}:{reference}")]);
    git(root)
        .args(args)
        .timeout(branch_sync::NETWORK_TIMEOUT)
        .run()?;
    Ok(())
}

fn land(from: &RemoteCheckout, into: &RemoteCheckout, target: &Path) -> Result<String, RpcFailure> {
    let source = checkout::bound(from)?;
    if from.git_identity != into.git_identity
        || from.git_common_dir != into.git_common_dir
        || source == target
    {
        return Err(refused(
            "Landing requires two distinct worktrees in the same repository.",
        ));
    }
    for root in [source, target] {
        require_idle_git(root)?;
    }
    match git(target)
        .args([
            "config",
            "--name-only",
            "--get-regexp",
            r"^merge\..*\.driver$",
        ])
        .run()
    {
        Ok(_) => {
            return Err(refused(
                "This worktree has a custom merge driver. Land the worker from its SSH terminal.",
            ));
        }
        Err(GitError::Failed { stderr, .. }) if stderr.is_empty() => {}
        Err(error) => return Err(error.into()),
    }
    let source_options = checkout::worktree_git_options(source)?;
    let target_options = checkout::worktree_git_options(target)?;
    land_branch_with(source, target, |path, args| {
        let options = if path == source {
            &source_options
        } else {
            &target_options
        };
        git(path)
            .args(options)
            .args(["-c", "protocol.allow=never", "-c", "merge.autoStash=false"])
            .args(args)
            .timeout(std::time::Duration::from_secs(35))
            .run()
    })
    .map_err(|error| refused(&error.to_string()))
}

fn require_idle_git(root: &Path) -> Result<(), RpcFailure> {
    for marker in [
        "MERGE_HEAD",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "rebase-apply",
        "rebase-merge",
    ] {
        let marker = git(root).args(["rev-parse", "--git-path", marker]).run()?;
        if root.join(marker).symlink_metadata().is_ok() {
            return Err(refused(
                "Finish the existing Git operation on the host first.",
            ));
        }
    }
    Ok(())
}

fn check_pull(root: &Path) -> Result<(), RpcFailure> {
    require_idle_git(root)?;
    if !watching::read_changes(root)?.0.is_empty() {
        return Err(refused(
            "Commit or stash the remote worktree's changes before pulling.",
        ));
    }
    Ok(())
}

fn verify_pr(root: &Path, number: u32, head: Option<&str>) -> Result<(), RpcFailure> {
    if pull_request_lookup::lookup_same_repository(root)?
        .is_some_and(|pr| pr.number == number && head.is_none_or(|head| pr.head_sha == head))
    {
        Ok(())
    } else {
        Err(refused(
            "The pull request changed. Refresh it before trying again.",
        ))
    }
}

fn verify_body(body: &str) -> Result<(), RpcFailure> {
    if body.trim().is_empty() {
        Err(refused("Enter a comment before sending it."))
    } else {
        Ok(())
    }
}

fn verify_thread(root: &Path, thread: &str) -> Result<(), RpcFailure> {
    let pr = pull_request_lookup::lookup_same_repository(root)?
        .ok_or_else(|| refused("No pull request is associated with this checkout."))?;
    let discussion = pull_request_discussion::read(root, pr.number)?;
    if discussion.threads.iter().any(|entry| entry.id == thread) {
        Ok(())
    } else {
        Err(refused(
            "This thread is no longer on the current pull request.",
        ))
    }
}

fn refused(message: &str) -> RpcFailure {
    RpcFailure {
        kind: Kind::ChangeRefused,
        message: message.to_owned(),
    }
}

fn git_path(path: &str) -> Result<&str, FilesError> {
    if path.len() > 4096 || path.contains(['\\', '\0']) || Path::new(path).components().any(|component| {
        !matches!(component, Component::Normal(name) if !name.eq_ignore_ascii_case(".git"))
    }) {
        return Err(FilesError::InvalidPath(path.to_owned()));
    }
    Ok(path)
}

fn file_path<'a>(root: &Path, path: &'a str) -> Result<&'a str, FilesError> {
    git_path(path)?;
    let mut current = root.to_path_buf();
    for component in Path::new(path) {
        current.push(component);
        if let Ok(metadata) = current.symlink_metadata()
            && (metadata.is_symlink() || metadata.is_file() && metadata.nlink() != 1)
        {
            return Err(FilesError::InvalidPath(path.to_owned()));
        }
    }
    Ok(path)
}

fn value(data: impl Serialize) -> Result<Value, RpcFailure> {
    serde_json::to_value(data).map_err(|error| RpcFailure {
        kind: Kind::Internal,
        message: error.to_string(),
    })
}

impl From<CheckoutError> for RpcFailure {
    fn from(error: CheckoutError) -> Self {
        Self {
            kind: Kind::ChangeRefused,
            message: error.to_string(),
        }
    }
}

impl From<lynx_core::git::GitError> for RpcFailure {
    fn from(error: lynx_core::git::GitError) -> Self {
        WorktreeError::from(error).into()
    }
}

impl RpcFailure {
    fn from_file(error: &FilesError) -> Self {
        let kind = match error {
            FilesError::InvalidPath(_) | FilesError::OutsideWorktree(_) => Kind::InvalidPath,
            FilesError::NotFound(_) => Kind::PathNotFound,
            FilesError::NotADirectory(_) => Kind::NotADirectory,
            FilesError::NotAFile(_) => Kind::NotAFile,
            FilesError::TooLarge { .. } => Kind::FileTooLarge,
            FilesError::Binary(_) => Kind::BinaryFile,
            FilesError::Changed(_) => Kind::FileChanged,
            FilesError::Io { .. } => Kind::FileSystem,
        };
        Self {
            kind,
            message: error.to_string(),
        }
    }
}

impl From<FilesError> for RpcFailure {
    fn from(error: FilesError) -> Self {
        Self::from_file(&error)
    }
}

impl From<pull_request_lookup::PullRequestError> for RpcFailure {
    fn from(error: pull_request_lookup::PullRequestError) -> Self {
        WorktreeError::from(error).into()
    }
}

impl From<GitHubRemoteError> for RpcFailure {
    fn from(error: GitHubRemoteError) -> Self {
        WorktreeError::from(error).into()
    }
}

impl From<WorktreeError> for RpcFailure {
    fn from(error: WorktreeError) -> Self {
        use pull_request_create::CreatePullRequestError as Create;
        use pull_request_lookup::PullRequestError as Lookup;
        let kind = match &error {
            WorktreeError::Files(error) => return Self::from_file(error),
            WorktreeError::Git(_) => Kind::Git,
            WorktreeError::InvalidCommit(_) => Kind::InvalidCommit,
            WorktreeError::PushUnavailable(_) => Kind::PushUnavailable,
            WorktreeError::ChangeRefused(_) => Kind::ChangeRefused,
            WorktreeError::PullRequest(Lookup::NotInstalled)
            | WorktreeError::GitHubRemote(GitHubRemoteError::NotInstalled)
            | WorktreeError::CreatePullRequest(Create::NotInstalled) => Kind::GhNotInstalled,
            WorktreeError::PullRequest(Lookup::NotLoggedIn)
            | WorktreeError::GitHubRemote(GitHubRemoteError::NotLoggedIn)
            | WorktreeError::CreatePullRequest(Create::NotLoggedIn) => Kind::GhNotLoggedIn,
            WorktreeError::PullRequest(Lookup::NoRemote) => Kind::GhNoRemote,
            WorktreeError::PullRequest(_) => Kind::PullRequest,
            WorktreeError::CreatePullRequest(Create::Invalid(_)) => Kind::InvalidPullRequest,
            WorktreeError::CreatePullRequest(Create::AlreadyExists) => Kind::PullRequestExists,
            WorktreeError::CreatePullRequest(Create::NoDifference) => Kind::NoDifference,
            WorktreeError::GitHubRemote(_) | WorktreeError::CreatePullRequest(_) => Kind::GitHub,
            WorktreeError::CommitDraft(_) => Kind::CommitDraft,
            WorktreeError::TaskFailed(_) => Kind::Internal,
        };
        Self {
            kind,
            message: error.to_string(),
        }
    }
}

fn role_error(error: std::io::Error) -> RpcFailure {
    refused(&error.to_string())
}

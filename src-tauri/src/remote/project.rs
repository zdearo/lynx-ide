//! A registered remote checkout is never interpreted as a local path. Fixed remote operations take
//! JSON on stdin; remote text, paths, and branch names are not part of an SSH shell command.

use std::io::{Read, Write};
use std::process::{Command, Output, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use specta::Type;

use super::ssh;

const HELPER: &str = include_str!("project.py");
const WIRE_LIMIT: usize = 16 * 1024 * 1024;
const TEXT_LIMIT: usize = 2 * 1024 * 1024;
const ERROR_LIMIT: usize = 16 * 1024;
const READ_TIMEOUT: Duration = Duration::from_secs(30);
const MUTATION_TIMEOUT: Duration = Duration::from_secs(50);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoteCheckout {
    pub path: String,
    pub git_common_dir: String,
    pub git_identity: String,
    pub branch: Option<String>,
    pub head: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum RemoteFileKind {
    Directory,
    File,
    Symlink,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoteFileEntry {
    pub name: String,
    pub path: String,
    pub kind: RemoteFileKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoteFileDocument {
    pub path: String,
    pub content: String,
    pub revision: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoteGitFile {
    pub path: String,
    pub original_path: Option<String>,
    pub index_status: String,
    pub worktree_status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoteWorktree {
    pub path: String,
    pub branch: Option<String>,
    pub head: String,
    pub bare: bool,
    pub locked: bool,
    pub prunable: bool,
}

/// Command spec for a local PTY attaching to one persistent tmux session on the approved host.
/// Disconnecting the transport leaves the tmux session on that host.
pub struct RemoteTerminalInvocation {
    pub executable: String,
    pub args: Vec<String>,
}

#[derive(Serialize)]
#[serde(
    tag = "operation",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Request<'a> {
    InspectCheckout {
        path: &'a str,
    },
    ListDirectory {
        checkout: &'a RemoteCheckout,
        path: &'a str,
    },
    ReadFile {
        checkout: &'a RemoteCheckout,
        path: &'a str,
    },
    SaveFile {
        checkout: &'a RemoteCheckout,
        path: &'a str,
        expected_revision: &'a str,
        content: &'a str,
    },
    GitStatus {
        checkout: &'a RemoteCheckout,
    },
    GitDiff {
        checkout: &'a RemoteCheckout,
        path: Option<&'a str>,
        staged: bool,
    },
    ListWorktrees {
        checkout: &'a RemoteCheckout,
    },
    CreateWorktree {
        checkout: &'a RemoteCheckout,
        path: &'a str,
        branch: &'a str,
    },
}

#[derive(Serialize)]
struct TerminalRequest<'a> {
    checkout: &'a RemoteCheckout,
    session: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Response<T> {
    Result(T),
    Error(String),
}

pub fn inspect_checkout(alias: &str, path: &str) -> Result<RemoteCheckout, String> {
    request(alias, Request::InspectCheckout { path }, READ_TIMEOUT)
}

pub fn list_directory(
    alias: &str,
    checkout: &RemoteCheckout,
    path: &str,
) -> Result<Vec<RemoteFileEntry>, String> {
    request(
        alias,
        Request::ListDirectory { checkout, path },
        READ_TIMEOUT,
    )
}

pub fn read_file(
    alias: &str,
    checkout: &RemoteCheckout,
    path: &str,
) -> Result<RemoteFileDocument, String> {
    request(alias, Request::ReadFile { checkout, path }, READ_TIMEOUT)
}

pub fn save_file(
    alias: &str,
    checkout: &RemoteCheckout,
    path: &str,
    expected_revision: &str,
    content: &str,
) -> Result<RemoteFileDocument, String> {
    if content.len() > TEXT_LIMIT {
        return Err("This remote file exceeds the 2 MiB text limit.".to_owned());
    }
    request(
        alias,
        Request::SaveFile {
            checkout,
            path,
            expected_revision,
            content,
        },
        READ_TIMEOUT,
    )
}

pub fn git_status(alias: &str, checkout: &RemoteCheckout) -> Result<Vec<RemoteGitFile>, String> {
    request(alias, Request::GitStatus { checkout }, READ_TIMEOUT)
}

pub fn git_diff(
    alias: &str,
    checkout: &RemoteCheckout,
    path: Option<&str>,
    staged: bool,
) -> Result<String, String> {
    request(
        alias,
        Request::GitDiff {
            checkout,
            path,
            staged,
        },
        READ_TIMEOUT,
    )
}

pub fn list_worktrees(
    alias: &str,
    checkout: &RemoteCheckout,
) -> Result<Vec<RemoteWorktree>, String> {
    request(alias, Request::ListWorktrees { checkout }, READ_TIMEOUT)
}

pub fn create_worktree(
    alias: &str,
    checkout: &RemoteCheckout,
    path: &str,
    branch: &str,
) -> Result<RemoteCheckout, String> {
    request(
        alias,
        Request::CreateWorktree {
            checkout,
            path,
            branch,
        },
        MUTATION_TIMEOUT,
    )
}

/// ASCII IDs never become tmux options or session target patterns. The caller should namespace an
/// ID by host + worktree + terminal, and reuse it when explicitly reconnecting that terminal.
pub fn terminal_invocation(
    alias: &str,
    checkout: &RemoteCheckout,
    stable_session_id: &str,
) -> Result<RemoteTerminalInvocation, String> {
    if stable_session_id.is_empty()
        || stable_session_id.len() > 80
        || !stable_session_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err("Invalid remote session identifier.".to_owned());
    }

    let payload = serde_json::to_string(&TerminalRequest {
        checkout,
        session: format!("lynx-{stable_session_id}"),
    })
    .map_err(|error| error.to_string())?;
    let mut command = command_without_forwards(alias)?;
    command.args([
        "-tt",
        "-e",
        "none",
        "--",
        alias,
        &format!("{} --terminal {}", helper_command(), shell_word(&payload)),
    ]);
    let executable = command
        .get_program()
        .to_str()
        .ok_or("The local SSH executable path is not UTF-8.")?
        .to_owned();
    let args = command
        .get_args()
        .map(|arg| {
            arg.to_str()
                .map(str::to_owned)
                .ok_or_else(|| "The local SSH options are not UTF-8.".to_owned())
        })
        .collect::<Result<_, _>>()?;
    Ok(RemoteTerminalInvocation { executable, args })
}

fn command_without_forwards(alias: &str) -> Result<Command, String> {
    let mut command = ssh::command(alias)?;
    command.args(["-o", "ClearAllForwardings=yes"]);
    Ok(command)
}

fn helper_command() -> String {
    format!("exec python3 -I -u -c {}", shell_word(HELPER))
}

/// SSH sends one remote command string to the login shell, not a remote argv. Quote each argument
/// independently. File content does not go in the shell command, even when it would fit.
pub(super) fn shell_word(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}

fn request<T: DeserializeOwned>(
    alias: &str,
    request: Request<'_>,
    timeout: Duration,
) -> Result<T, String> {
    request_with(alias, HELPER, &request, timeout)
}

/// Shares bounded noninteractive SSH I/O with the one-shot project bootstrap.
pub(super) fn request_with<T: DeserializeOwned>(
    alias: &str,
    helper: &str,
    request: &impl Serialize,
    timeout: Duration,
) -> Result<T, String> {
    request_on(
        command_without_forwards(alias)?,
        alias,
        helper,
        request,
        timeout,
    )
}

pub(super) fn request_on<T: DeserializeOwned>(
    mut command: Command,
    alias: &str,
    helper: &str,
    request: &impl Serialize,
    timeout: Duration,
) -> Result<T, String> {
    // Even a user-configured OpenSSH SendEnv rule must not copy this desktop's
    // GitHub API tokens. Git and gh use credentials already available on the host.
    for name in [
        "GH_TOKEN",
        "GITHUB_TOKEN",
        "GH_ENTERPRISE_TOKEN",
        "GITHUB_ENTERPRISE_TOKEN",
        "GH_CONFIG_DIR",
    ] {
        command.env_remove(name);
    }
    // Large helpers do not fit Windows' OpenSSH command-line limit. Transfer
    // their trusted source and request as separate values on the existing SSH
    // channel. The request becomes stdin, never part of the Python code.
    if helper.len() > 24 * 1024 {
        const LOADER: &str = "import io,json,sys; code,data=json.loads(sys.stdin.buffer.read(16777217)); sys.stdin=io.TextIOWrapper(io.BytesIO(json.dumps(data).encode('ascii'))); exec(compile(code,'<lynx-remote>','exec'))";
        command.args([
            "--",
            alias,
            &format!("exec python3 -I -u -c {}", shell_word(LOADER)),
        ]);
        run_request(&mut command, &(helper, request), timeout)
    } else {
        command.args([
            "--",
            alias,
            &format!("exec python3 -I -u -c {}", shell_word(helper)),
        ]);
        run_request(&mut command, request, timeout)
    }
}

fn run_request<T: DeserializeOwned>(
    command: &mut Command,
    request: &impl Serialize,
    timeout: Duration,
) -> Result<T, String> {
    let input = serde_json::to_vec(request).map_err(|error| error.to_string())?;
    if input.len() > WIRE_LIMIT {
        return Err("The remote workspace request exceeded its size limit.".to_owned());
    }

    let output = run_capped(command, input, timeout)?;
    if !output.status.success() {
        let diagnostic = short_diagnostic(&output.stderr);
        return Err(if diagnostic.is_empty() {
            "The SSH workspace command failed.".to_owned()
        } else {
            format!("The SSH workspace command failed: {diagnostic}")
        });
    }
    match serde_json::from_slice(&output.stdout) {
        Ok(Response::Result(result)) => Ok(result),
        Ok(Response::Error(message)) => Err(message),
        Err(_) => Err(
            "The remote workspace returned an invalid response. Check that Python 3.9+ is installed and the SSH login shell is quiet."
                .to_owned(),
        ),
    }
}

fn short_diagnostic(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .chars()
        .filter(|character| !character.is_control() || character.is_whitespace())
        .take(600)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Drains stdin/stdout concurrently without an unbounded buffer and gives closing inherited pipes
/// the same deadline as process exit (e.g. a local SSH ProxyCommand that keeps a pipe open).
pub(super) fn run_capped(
    command: &mut Command,
    input: Vec<u8>,
    timeout: Duration,
) -> Result<Output, String> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("Could not start the remote workspace command: {error}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        thread::spawn(move || {
            let _ = stdin.write_all(&input);
        });
    }
    let (sender, receiver) = mpsc::channel();
    let stdout = child.stdout.take().ok_or("No remote stdout pipe.")?;
    let stderr = child.stderr.take().ok_or("No remote stderr pipe.")?;
    let stdout_sender = sender.clone();
    thread::spawn(move || {
        let _ = stdout_sender.send((true, collect_capped(stdout, WIRE_LIMIT)));
    });
    thread::spawn(move || {
        let _ = sender.send((false, collect_capped(stderr, ERROR_LIMIT)));
    });

    let started = Instant::now();
    let result = (|| {
        let mut stdout = None;
        let mut stderr = None;
        loop {
            match receiver.recv_timeout(Duration::from_millis(15)) {
                Ok((true, bytes)) => stdout = Some(bytes?),
                Ok((false, bytes)) => stderr = Some(bytes?),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    thread::sleep(Duration::from_millis(15))
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            if stdout.is_some()
                && stderr.is_some()
                && let Some(status) = child.try_wait().map_err(|error| error.to_string())?
            {
                return Ok(Output {
                    status,
                    stdout: stdout.unwrap_or_default(),
                    stderr: stderr.unwrap_or_default(),
                });
            }
            if started.elapsed() >= timeout {
                return Err("The remote workspace command timed out.".to_owned());
            }
        }
    })();
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

fn collect_capped(pipe: impl Read, limit: usize) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    pipe.take((limit + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("Could not read remote workspace output: {error}"))?;
    if bytes.len() > limit {
        return Err("The remote workspace response exceeded its size limit.".to_owned());
    }
    Ok(bytes)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UiRequest<'a> {
    operation: &'static str,
    checkout: &'a RemoteCheckout,
    action: &'static str,
    args: serde_json::Value,
}

#[derive(Deserialize)]
struct UiFailure {
    kind: crate::error::IpcErrorKind,
    message: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum UiResult<T> {
    Data(T),
    Error(UiFailure),
}

/// Reuse the normal editor and Changes payloads without sending a local path
/// or a command string. The remote helper validates the checkout identity for
/// every operation and supplies the same error kinds the editor expects.
pub(crate) fn ui<T: DeserializeOwned>(
    alias: &str,
    checkout: &RemoteCheckout,
    action: &'static str,
    args: serde_json::Value,
) -> Result<T, crate::error::AppError> {
    const UI_HELPER: &str = concat!(include_str!("ui.py"), "\n", include_str!("project.py"));
    worktree_operation(
        alias,
        checkout,
        action,
        args,
        UI_HELPER,
        "worktreeUi",
        READ_TIMEOUT,
    )
}

/// Bounded Git and GitHub CLI actions on the SSH account. This is not an IPC
/// command: callers build fixed, typed actions in the normal Changes/PR commands.
pub(crate) fn git<T: DeserializeOwned>(
    alias: &str,
    checkout: &RemoteCheckout,
    action: &'static str,
    args: serde_json::Value,
) -> Result<T, crate::error::AppError> {
    const GIT_HELPER: &str = concat!(
        include_str!("git_actions.py"),
        "\n",
        include_str!("bootstrap.py"),
        "\n",
        include_str!("project.py"),
    );
    let timeout = match action {
        "branch" | "lastMessage" => READ_TIMEOUT,
        "createPr" => Duration::from_secs(190),
        _ => Duration::from_secs(160),
    };
    worktree_operation(
        alias,
        checkout,
        action,
        args,
        GIT_HELPER,
        "worktreeGit",
        timeout,
    )
}

fn worktree_operation<T: DeserializeOwned>(
    alias: &str,
    checkout: &RemoteCheckout,
    action: &'static str,
    args: serde_json::Value,
    helper: &str,
    operation: &'static str,
    timeout: Duration,
) -> Result<T, crate::error::AppError> {
    use crate::error::{AppError, IpcErrorKind};
    let wire = request_with(
        alias,
        helper,
        &UiRequest {
            operation,
            checkout,
            action,
            args,
        },
        timeout,
    )
    .map_err(|message| AppError::RemoteWorktree {
        kind: if operation == "worktreeGit" {
            IpcErrorKind::Git
        } else {
            IpcErrorKind::FileSystem
        },
        message,
    })?;
    match wire {
        UiResult::Data(data) => Ok(data),
        UiResult::Error(error) => Err(AppError::RemoteWorktree {
            kind: error.kind,
            message: error.message,
        }),
    }
}

#[cfg(all(test, unix))]
#[path = "project_tests.rs"]
mod tests;

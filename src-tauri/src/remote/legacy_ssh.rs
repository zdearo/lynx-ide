//! SSH plumbing retained by the existing terminal and worker protocols.
use super::ssh::{self, shell_word};
pub use lynx_server::rpc::RemoteCheckout;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::io::{Read, Write};
use std::process::{Command, Output, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};
const WIRE_LIMIT: usize = 16 * 1024 * 1024;
const ERROR_LIMIT: usize = 16 * 1024;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Response<T> {
    Result(T),
    Error(String),
}

/// Command spec for a local PTY attaching to one persistent tmux session on the approved host.
/// Disconnecting the transport leaves the tmux session on that host.
pub struct RemoteTerminalInvocation {
    pub executable: String,
    pub args: Vec<String>,
}

fn command_without_forwards(alias: &str) -> Result<Command, String> {
    let mut command = ssh::command(alias)?;
    command.args(["-o", "ClearAllForwardings=yes"]);
    Ok(command)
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

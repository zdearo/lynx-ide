//! The PTY daemon on this host: started detached by the server, so its sessions outlive the
//! SSH connection that asked for them. The server stays a proxy in front of it.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use lynx_pty_daemon::client::{self, Client};
use lynx_pty_daemon::message::{Message, Request as DaemonRequest};
use lynx_pty_daemon::server::{VERSION_FILE, daemon_dir, is_running};

pub const DAEMON_VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), "+stream-backpressure");

const ANSWER_WAIT: Duration = Duration::from_secs(5);
const LAUNCH_WAIT: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(50);

/// Where this host's daemon keeps its sessions: under the server's own home.
pub fn dir() -> PathBuf {
    daemon_dir(&state_home())
}

pub(crate) fn state_home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .map(|home| home.join(".lynx-server"))
        .or_else(|| {
            std::env::current_exe()
                .ok()
                .and_then(|exe| exe.parent().map(Path::to_path_buf))
        })
        .unwrap_or_else(|| PathBuf::from("."))
}

/// The Claude Code token the desktop copied to this host, for what Lynx starts here.
pub(crate) fn claude_token_env() -> Option<(String, String)> {
    let token = std::fs::read_to_string(state_home().join("accounts/claude-token")).ok()?;
    let token = token.trim();
    (!token.is_empty()).then(|| ("CLAUDE_CODE_OAUTH_TOKEN".to_owned(), token.to_owned()))
}

/// The PATH the account's terminals have. SSH runs the server without an interactive shell, and installers
/// like OpenCode's only add their folder to one.
pub fn adopt_login_path() {
    let shell = host_shell();
    if !["/bash", "/zsh"].iter().any(|name| shell.ends_with(name)) {
        return;
    }
    let mut command = std::process::Command::new(shell);
    command.args(["-lic", "printf '\\n%s' \"$PATH\""]);
    let timeout = std::time::Duration::from_secs(5);
    let Ok(output) = lynx_core::process::bounded_command::run_bounded(&mut command, b"", timeout)
    else {
        return;
    };
    let said = String::from_utf8_lossy(&output.stdout);
    if let Some(path) = said.lines().last().filter(|path| path.contains('/')) {
        // SAFETY: called first thing in `main`, before any other thread exists.
        unsafe { std::env::set_var("PATH", path) };
    }
}

/// The account's own shell, as an SSH login would start it.
pub(crate) fn host_shell() -> String {
    std::env::var("SHELL")
        .ok()
        .filter(|shell| !shell.is_empty())
        .unwrap_or_else(|| "/bin/sh".to_owned())
}

fn connect(dir: &Path) -> Result<Client, String> {
    Client::connect(dir).map_err(|error| error.to_string())
}

fn exchange(client: &mut Client, request: &DaemonRequest) -> Result<Message, String> {
    client.send(request).map_err(|error| error.to_string())?;
    match client.next(ANSWER_WAIT) {
        Some(Message::Error { message }) => Err(message),
        Some(message) => Ok(message),
        None => Err("the terminal daemon did not answer".to_owned()),
    }
}

/// Starts the daemon when none runs in `dir`, detached from this connection: it must survive
/// the SSH session dropping, so it gets its own session and no inherited terminal.
pub fn ensure(dir: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        let socket = dir.join(lynx_pty_daemon::server::SOCKET_FILE);
        // Match the path encoding used by the daemon's listener.
        std::os::unix::net::SocketAddr::from_pathname(socket.to_string_lossy().as_ref()).map_err(
            |error| {
                format!(
                    "invalid terminal daemon socket path {}: {error}",
                    socket.display()
                )
            },
        )?;
    }

    if is_running(dir) {
        if current_version(dir) {
            return Ok(());
        }
        // Another server version's daemon: use it while it holds sessions, replace it when empty.
        if let Ok(mut client) = connect(dir) {
            let empty = matches!(exchange(&mut client, &DaemonRequest::List), Ok(Message::Sessions { ids }) if ids.is_empty());
            if empty {
                let _ = client.send(&DaemonRequest::Shutdown);
                let deadline = Instant::now() + LAUNCH_WAIT;
                while is_running(dir) && Instant::now() < deadline {
                    std::thread::sleep(POLL);
                }
            } else {
                return Ok(());
            }
        }
    }
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let mut command = Command::new(executable);
    command
        .arg("--pty-daemon")
        .arg(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    detach(&mut command);
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    let deadline = Instant::now() + LAUNCH_WAIT;
    loop {
        if client::connect(dir).is_ok() {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err("the terminal daemon did not start".to_owned());
        }
        std::thread::sleep(POLL);
    }
}

#[cfg(unix)]
pub(crate) fn detach(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    // SAFETY: setsid only affects the child being exec'd.
    unsafe {
        command.pre_exec(|| match rustix::process::setsid() {
            Ok(_) => Ok(()),
            Err(error) => Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                error.to_string(),
            )),
        });
    }
}

#[cfg(not(unix))]
pub(crate) fn detach(_command: &mut Command) {}

pub fn create(
    session: &str,
    cwd: &str,
    program: &str,
    args: &[String],
    env: &[(String, String)],
    cols: u16,
    rows: u16,
) -> Result<Option<u32>, String> {
    let dir = dir();
    ensure(&dir)?;
    let mut client = connect(&dir)?;
    let program = if program.is_empty() {
        host_shell()
    } else {
        program.to_owned()
    };
    match exchange(
        &mut client,
        &DaemonRequest::Create {
            id: session.to_owned(),
            cwd: cwd.to_owned(),
            program,
            args: args.to_vec(),
            env: env.to_vec(),
            cols,
            rows,
            outside_app: false,
        },
    ) {
        Ok(Message::Created { pid, .. }) => Ok(pid),
        Err(message) if message.contains("already exists") => Ok(None),
        Err(message) => Err(message),
        Ok(other) => Err(format!("the terminal daemon answered {other:?}")),
    }
}

/// The sessions the running daemon holds. None running (or no daemon) is an empty list:
/// asking never starts the daemon, so a reconnect cannot launch anything.
pub fn list() -> Result<Vec<String>, String> {
    let dir = dir();
    let Ok(mut client) = connect(&dir) else {
        return Ok(Vec::new());
    };
    match exchange(&mut client, &DaemonRequest::List) {
        Ok(Message::Sessions { ids }) => Ok(ids),
        Ok(other) => Err(format!("the terminal daemon answered {other:?}")),
        Err(message) => Err(message),
    }
}

pub fn kill(session: &str) -> Result<(), String> {
    let dir = dir();
    let Ok(mut client) = connect(&dir) else {
        return Ok(());
    };
    match exchange(
        &mut client,
        &DaemonRequest::Kill {
            id: session.to_owned(),
        },
    ) {
        Ok(Message::Ok) => Ok(()),
        Err(message) if message.contains("no session") => Ok(()),
        Err(message) => Err(message),
        Ok(other) => Err(format!("the terminal daemon answered {other:?}")),
    }
}

/// A client attached to the daemon for streaming one session's output. `None` when no daemon
/// runs: attaching never starts one, because a session can only exist in a running daemon.
pub fn attach_client() -> Result<Client, String> {
    let dir = dir();
    if current_version(&dir) {
        Client::connect_bounded(&dir, crate::protocol::STREAM_WINDOW)
            .map_err(|error| error.to_string())
    } else {
        // Older daemons silently detach overflowing clients. Keep draining their sockets
        // until the daemon can be upgraded without ending a running session.
        connect(&dir)
    }
}

fn current_version(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join(VERSION_FILE))
        .is_ok_and(|version| version.trim() == DAEMON_VERSION)
}

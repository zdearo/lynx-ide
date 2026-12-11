//! Runs the interactive Codex client and its local App Server as one terminal job.
//! Lynx's second connection only reads the title of the conversation the hook identified.

use std::ffi::OsString;
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tungstenite::client::IntoClientRequest;
use tungstenite::http::header::{AUTHORIZATION, HeaderValue};
use tungstenite::{Message, WebSocket};
use uuid::Uuid;

use crate::orchestration::service::quote_for_shell;
use crate::process::app_image_environment::clean_command;

use super::harness::CODEX_TUI_FLAG as FLAG;
pub const ENDPOINT_ENV: &str = "LYNX_CODEX_TITLE_ENDPOINT";
pub const WORKTREE_ENV: &str = "LYNX_CODEX_WORKTREE";
const TOKEN_ENV: &str = "LYNX_CODEX_REMOTE_TOKEN";
const STARTUP_WAIT: Duration = Duration::from_secs(5);
const IO_TIMEOUT: Duration = Duration::from_secs(1);

pub struct Runtime {
    directory: PathBuf,
    executable: PathBuf,
}

impl Runtime {
    pub fn new(directory: PathBuf, executable: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&directory)?;
        Ok(Self {
            directory,
            executable,
        })
    }

    pub fn endpoint_file(&self, session: &str) -> Option<PathBuf> {
        let id = Uuid::parse_str(session).ok()?;
        Some(self.directory.join(format!("{id}.json")))
    }

    /// Leaves commands for explicitly chosen remote servers and standalone subcommands alone.
    pub fn launch_line(&self, command: &str) -> Option<String> {
        let args = command
            .strip_prefix("codex")
            .filter(|suffix| suffix.is_empty() || suffix.starts_with(char::is_whitespace))?;
        if !managed_args(args.split_whitespace()) {
            return None;
        }
        let executable = self.executable.to_str()?;
        if executable.chars().any(char::is_control) {
            return None;
        }
        let invocation = quote_for_shell(executable, false);
        Some(format!("{invocation} {FLAG}{args}"))
    }
}

fn managed_args<'a>(mut args: impl Iterator<Item = &'a str>) -> bool {
    let first = args.next();
    !matches!(
        first,
        Some(
            "exec"
                | "e"
                | "review"
                | "app-server"
                | "login"
                | "logout"
                | "mcp"
                | "plugin"
                | "agents"
                | "archive"
                | "unarchive"
                | "apply"
                | "a"
                | "debug"
                | "delete"
                | "doctor"
                | "exec-server"
                | "features"
                | "migrate-nfs-db"
                | "migrate-rollouts"
                | "queue"
                | "remote-control"
                | "sandbox"
                | "update"
                | "completion"
                | "cloud"
                | "help"
        )
    ) && first.into_iter().chain(args).all(|arg| {
        !matches!(
            arg,
            "--remote" | "--remote-auth-token-env" | "--help" | "-h" | "--version" | "-V"
        ) && !arg.starts_with("--remote=")
            && !arg.starts_with("--remote-auth-token-env=")
    })
}

#[derive(Serialize, Deserialize)]
struct Endpoint {
    port: u16,
    token: String,
}

impl Endpoint {
    fn url(&self) -> String {
        format!("ws://127.0.0.1:{}", self.port)
    }

    fn read(path: &Path) -> Option<Self> {
        let bytes = fs::read(path).ok()?;
        let endpoint = serde_json::from_slice::<Self>(&bytes).ok()?;
        (endpoint.port != 0
            && endpoint.token.len() == 64
            && endpoint.token.bytes().all(|b| b.is_ascii_hexdigit()))
        .then_some(endpoint)
    }
}

pub fn run_if_requested() -> Option<i32> {
    let mut args = std::env::args_os().skip(1);
    if args.next()?.to_str()? != FLAG {
        return None;
    }
    let args = args.collect::<Vec<_>>();
    let endpoint_file = std::env::var_os(ENDPOINT_ENV).map(PathBuf::from);
    // Re-entering the AppImage can change the wrapper's working directory to its mount.
    let worktree = std::env::var_os(WORKTREE_ENV).map(PathBuf::from);
    let status = match endpoint_file.as_deref() {
        Some(path) => run_managed(path, &args, worktree.as_deref()),
        None => terminal_command(&args, worktree.as_deref()).status(),
    };
    Some(match status {
        Ok(status) => status.code().unwrap_or(1),
        Err(error) => {
            eprintln!("Lynx: could not start Codex: {error}");
            1
        }
    })
}

fn codex_command(worktree: Option<&Path>) -> Command {
    let mut command = Command::new("codex");
    clean_command(&mut command);
    command
        .env_remove(ENDPOINT_ENV)
        .env_remove(WORKTREE_ENV)
        .env_remove(TOKEN_ENV);
    if let Some(worktree) = worktree {
        command.current_dir(worktree);
    }
    command
}

fn terminal_command(args: &[OsString], worktree: Option<&Path>) -> Command {
    let mut command = codex_command(worktree);
    command.args(args);
    command
}

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn run_managed(
    endpoint_file: &Path,
    args: &[OsString],
    worktree: Option<&Path>,
) -> io::Result<ExitStatus> {
    let _ = fs::remove_file(endpoint_file);
    let launch = start(endpoint_file, worktree);
    let Ok((_server, endpoint)) = launch else {
        eprintln!("Lynx: Codex App Server unavailable, starting Codex directly.");
        return terminal_command(args, worktree).status();
    };
    let status = codex_command(worktree)
        .args([
            "--remote",
            &endpoint.url(),
            "--remote-auth-token-env",
            TOKEN_ENV,
        ])
        .args(args)
        .env(TOKEN_ENV, &endpoint.token)
        .status();
    let _ = fs::remove_file(endpoint_file);
    status
}

fn start(endpoint_file: &Path, worktree: Option<&Path>) -> io::Result<(Server, Endpoint)> {
    let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    // Codex reads this file at startup. The persistent endpoint uses a private tempfile too.
    let mut token_file = tempfile::NamedTempFile::new()?;
    token_file.write_all(token.as_bytes())?;
    token_file.flush()?;

    let mut command = codex_command(worktree);
    command
        .args([
            "app-server",
            "--listen",
            "ws://127.0.0.1:0",
            "--ws-auth",
            "capability-token",
            "--ws-token-file",
        ])
        .arg(token_file.path())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut server = Server(command.spawn()?);
    let stderr = server
        .0
        .stderr
        .take()
        .ok_or_else(|| io::Error::other("Codex gave no startup stream"))?;
    let (ready, port) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if let Some(port) = announced_port(&line) {
                let _ = ready.try_send(port);
            }
        }
    });
    let port = port.recv_timeout(STARTUP_WAIT).map_err(io::Error::other)?;
    let endpoint = Endpoint { port, token };
    let mut file = tempfile::NamedTempFile::new_in(
        endpoint_file
            .parent()
            .ok_or_else(|| io::Error::other("invalid Codex endpoint file"))?,
    )?;
    serde_json::to_writer(&mut file, &endpoint)?;
    file.persist(endpoint_file).map_err(|error| error.error)?;
    Ok((server, endpoint))
}

fn announced_port(line: &str) -> Option<u16> {
    line.trim()
        .strip_prefix("listening on: ws://127.0.0.1:")?
        .parse::<u16>()
        .ok()
        .filter(|port| *port != 0)
}

fn connect(endpoint: &Endpoint) -> anyhow::Result<WebSocket<TcpStream>> {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, endpoint.port));
    let socket = TcpStream::connect_timeout(&address, IO_TIMEOUT)?;
    socket.set_read_timeout(Some(IO_TIMEOUT))?;
    socket.set_write_timeout(Some(IO_TIMEOUT))?;
    let mut request = endpoint.url().into_client_request()?;
    request.headers_mut().insert(
        AUTHORIZATION,
        HeaderValue::from_str(&format!("Bearer {}", endpoint.token))?,
    );
    let (socket, _) = tungstenite::client(request, socket)?;
    Ok(socket)
}

/// A managed terminal publishes the endpoint before the TUI can issue its first hook.
pub fn title_endpoint_exists(path: &Path) -> bool {
    Endpoint::read(path).is_some()
}

pub fn follow_title(
    endpoint_file: &Path,
    thread: &str,
    stopped: &Receiver<()>,
    mut on_title: impl FnMut(String),
) {
    let mut last = None;
    while let Some(endpoint) = Endpoint::read(endpoint_file) {
        if let Ok(mut socket) = connect(&endpoint) {
            let mut emit = |title: String| {
                if last.as_ref() != Some(&title) {
                    last = Some(title.clone());
                    on_title(title);
                }
            };
            if read_titles(&mut socket, thread, stopped, &mut emit).is_ok() {
                return;
            }
        }
        if !matches!(
            stopped.recv_timeout(IO_TIMEOUT),
            Err(RecvTimeoutError::Timeout)
        ) {
            return;
        }
    }
}

fn read_titles(
    socket: &mut WebSocket<TcpStream>,
    thread: &str,
    stopped: &Receiver<()>,
    emit: &mut impl FnMut(String),
) -> anyhow::Result<()> {
    socket.send(Message::text(
        json!({
            "id": 1, "method": "initialize",
            "params": { "clientInfo": { "name": "lynx", "version": env!("CARGO_PKG_VERSION") } }
        })
        .to_string(),
    ))?;
    let deadline = Instant::now() + STARTUP_WAIT;
    let mut initial = true;
    let mut received_rename = false;
    while matches!(stopped.try_recv(), Err(mpsc::TryRecvError::Empty)) {
        if initial && Instant::now() >= deadline {
            anyhow::bail!("Codex did not finish initialization");
        }
        let message = match socket.read() {
            Ok(Message::Text(message)) => message,
            Ok(Message::Close(_)) => anyhow::bail!("Codex closed the title stream"),
            Ok(_) => continue,
            Err(tungstenite::Error::Io(error))
                if matches!(
                    error.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) =>
            {
                continue;
            }
            Err(error) => return Err(error.into()),
        };
        let Ok(frame) = serde_json::from_str::<Value>(&message) else {
            continue;
        };
        if frame["id"] == 1 && initial {
            anyhow::ensure!(
                frame.get("result").is_some(),
                "Codex refused initialization"
            );
            socket.send(Message::text(r#"{"method":"initialized","params":{}}"#))?;
            socket.send(Message::text(
                json!({
                    "id": 2, "method": "thread/read",
                    "params": { "threadId": thread, "includeTurns": false }
                })
                .to_string(),
            ))?;
            initial = false;
        } else if !initial
            && (!received_rename || frame["id"] != 2)
            && let Some(title) = title_in(&frame, thread)
        {
            // An in-flight read can return an older name after a live notification.
            received_rename |= frame["method"] == "thread/name/updated";
            emit(title);
        }
    }
    Ok(())
}

fn title_in(frame: &Value, thread: &str) -> Option<String> {
    let title = if frame["method"] == "thread/name/updated" && frame["params"]["threadId"] == thread
    {
        &frame["params"]["threadName"]
    } else if frame["id"] == 2 && frame["result"]["thread"]["id"] == thread {
        &frame["result"]["thread"]["name"]
    } else {
        return None;
    };
    let text = title.as_str()?.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_runs_from_the_worktree_without_overriding_explicit_arguments() {
        let dir = tempfile::tempdir().unwrap();
        let worktree = dir.path().join("project worktree");
        let args = ["resume", "--cd", "another project", "thread-a"].map(OsString::from);
        assert_eq!(
            codex_command(Some(&worktree)).get_current_dir(),
            Some(worktree.as_path())
        );
        let fallback = terminal_command(&args, Some(&worktree));
        assert_eq!(fallback.get_current_dir(), Some(worktree.as_path()));
        assert!(fallback.get_args().eq(args.iter()));
        assert!(
            fallback
                .get_envs()
                .any(|(key, value)| { key == WORKTREE_ENV && value.is_none() })
        );
        assert_eq!(terminal_command(&args, None).get_current_dir(), None);
    }

    #[test]
    fn accepts_only_the_title_of_the_followed_thread() {
        let title = json!({"method":"thread/name/updated","params":{"threadId":"thread-a","threadName":" Novo "}});
        assert_eq!(title_in(&title, "thread-a").as_deref(), Some("Novo"));
        assert_eq!(title_in(&title, "thread-b"), None);
        let reply = json!({"id":2,"result":{"thread":{"id":"thread-a","name":"Anterior"}}});
        assert_eq!(title_in(&reply, "thread-a").as_deref(), Some("Anterior"));
        assert_eq!(title_in(&reply, "thread-b"), None);
    }

    #[test]
    fn a_live_rename_takes_precedence_over_a_delayed_initial_read() {
        use std::net::TcpListener;

        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let endpoint = Endpoint {
            port: listener.local_addr().unwrap().port(),
            token: "a".repeat(64),
        };
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(STARTUP_WAIT)).unwrap();
            let mut socket = tungstenite::accept(stream).unwrap();
            let initialize = socket.read().unwrap().into_text().unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(&initialize).unwrap()["method"],
                "initialize"
            );
            socket
                .send(Message::text(r#"{"id":1,"result":{}}"#))
                .unwrap();
            let initialized = socket.read().unwrap().into_text().unwrap();
            assert_eq!(
                serde_json::from_str::<Value>(&initialized).unwrap()["method"],
                "initialized"
            );
            let read = socket.read().unwrap().into_text().unwrap();
            let read = serde_json::from_str::<Value>(&read).unwrap();
            assert_eq!(read["method"], "thread/read");
            assert_eq!(read["params"]["threadId"], "thread-a");
            for frame in [
                r#"{"method":"thread/name/updated","params":{"threadId":"thread-a","threadName":"Novo"}}"#,
                r#"{"id":2,"result":{"thread":{"id":"thread-a","name":"Anterior"}}}"#,
                r#"{"method":"thread/name/updated","params":{"threadId":"thread-b","threadName":"Outra conversa"}}"#,
            ] {
                socket.send(Message::text(frame)).unwrap();
            }
            socket.close(None).unwrap();
        });
        let (_stop, stopped) = mpsc::channel();
        let mut titles = Vec::new();
        let mut socket = connect(&endpoint).unwrap();
        let result = read_titles(&mut socket, "thread-a", &stopped, &mut |title| {
            titles.push(title);
        });
        assert!(result.is_err());
        server.join().unwrap();
        assert_eq!(titles, ["Novo"]);
    }

    #[test]
    fn the_announced_endpoint_is_a_real_loopback_port() {
        assert_eq!(
            announced_port("  listening on: ws://127.0.0.1:34567"),
            Some(34567)
        );
        assert_eq!(announced_port("  listening on: ws://0.0.0.0:34567"), None);
        assert_eq!(announced_port("  listening on: ws://127.0.0.1:0"), None);
    }

    #[test]
    fn an_explicit_connection_or_noninteractive_command_is_left_alone() {
        assert!(managed_args(
            "--model gpt-5.4 resume abc".split_whitespace()
        ));
        assert!(!managed_args(
            "--remote=unix:///tmp/other.sock".split_whitespace()
        ));
        assert!(!managed_args("exec --json prompt".split_whitespace()));
    }
}

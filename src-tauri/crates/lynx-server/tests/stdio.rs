#![cfg(target_os = "linux")]

use std::fs;
use std::io::Cursor;
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use lynx_core::changes::change_list::ChangedFile;
use lynx_core::chat::ChatEvent;
use lynx_core::chat::chat_sessions::{ChatAgent, ChatChoice};
use lynx_core::files::{directory_listing::DirectoryListing, file_content::FileText};
use lynx_server::protocol::{
    self, ChatAction, ChatCommand, Frame, Message, ProtocolError, STREAM_WINDOW, ServerEvent,
    VERSION,
};
use lynx_server::rpc::{Operation, RemoteCheckout, Request};
use serde::de::DeserializeOwned;

struct Server {
    child: Child,
    input: ChildStdin,
    output: ChildStdout,
    seq: u64,
    ack: u64,
}

impl Server {
    fn start(journal: &Path) -> Self {
        Self::start_home(journal, None)
    }

    fn start_home(journal: &Path, home: Option<&Path>) -> Self {
        Self::start_configured(journal, home, |_| {})
    }

    fn start_configured(
        journal: &Path,
        home: Option<&Path>,
        configure: impl FnOnce(&mut Command),
    ) -> Self {
        // The server refuses a journal other accounts can read; tempdir follows the umask.
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(journal, fs::Permissions::from_mode(0o700)).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_lynx-server"));
        command.arg("--stdio").env("LYNX_SERVER_STATE_DIR", journal);
        if let Some(home) = home {
            fs::set_permissions(home, fs::Permissions::from_mode(0o700)).unwrap();
            command.env("HOME", home);
        }
        configure(&mut command);
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let output = child.stdout.take().unwrap();
        Self {
            child,
            input,
            output,
            seq: 0,
            ack: 0,
        }
    }

    fn receive(&mut self) -> Frame {
        protocol::read(&mut self.output).unwrap().unwrap()
    }

    fn reply(&mut self) -> Frame {
        loop {
            let frame = self.receive();
            match frame.body {
                Message::TunnelCredit => self.ack = frame.seq,
                Message::Event(ref event)
                    if !matches!(
                        event,
                        ServerEvent::WatchChanged { .. } | ServerEvent::WatchError { .. }
                    ) =>
                {
                    self.ack = frame.seq;
                    self.send(frame.channel, Message::StreamCredit);
                    return frame;
                }
                _ => return frame,
            }
        }
    }

    fn hello(&mut self) {
        protocol::write(&mut self.input, &Frame::hello()).unwrap();
        self.reply().check_hello().unwrap();
    }

    fn send(&mut self, channel: u32, body: Message) {
        self.seq += 1;
        protocol::write(
            &mut self.input,
            &Frame {
                channel,
                seq: self.seq,
                ack: self.ack,
                body,
            },
        )
        .unwrap();
    }

    fn request<T: DeserializeOwned>(&mut self, id: uuid::Uuid, request: Request) -> T {
        let channel = self.seq as u32 + 1;
        self.send(
            channel,
            Message::Request {
                id,
                request: Box::new(request),
            },
        );
        let response = self.reply();
        assert_eq!(response.seq, self.ack + 1);
        assert_eq!(response.ack, self.seq);
        assert_eq!(response.channel, channel);
        self.ack = response.seq;
        let Message::Response(response) = response.body else {
            panic!("expected response")
        };
        serde_json::from_value(response.unwrap()).unwrap()
    }

    fn rpc<T: DeserializeOwned>(&mut self, request: Request) -> T {
        self.request(uuid::Uuid::new_v4(), request)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn byte_streams_travel_raw_beside_the_header() {
    let data: Vec<u8> = (0..=255).collect();
    let raw = protocol::encode(&Frame {
        channel: 3,
        seq: 1,
        ack: 0,
        body: Message::TunnelData { data: data.clone() },
    })
    .unwrap();
    assert!(raw.ends_with(&data) && raw.len() < data.len() + 100);
    let frame = protocol::read(Cursor::new(&raw)).unwrap().unwrap();
    assert!(matches!(frame.body, Message::TunnelData { data: read } if read == data));

    let text = "\u{1b}[31mação\u{1b}[0m".to_owned();
    let raw = protocol::encode(&Frame {
        channel: 3,
        seq: 2,
        ack: 0,
        body: Message::Event(ServerEvent::TerminalOutput {
            session: "s".into(),
            seq: 1,
            data: text.clone(),
        }),
    })
    .unwrap();
    assert!(raw.ends_with(text.as_bytes()));
    let frame = protocol::read(Cursor::new(&raw)).unwrap().unwrap();
    assert!(matches!(
        frame.body,
        Message::Event(ServerEvent::TerminalOutput { data, .. }) if data == text
    ));
}

#[test]
fn frames_round_trip_and_reject_truncation_and_unbounded_lengths() {
    let raw = protocol::encode(&Frame::hello()).unwrap();
    let mut two = Cursor::new([raw.clone(), raw.clone()].concat());
    protocol::read(&mut two)
        .unwrap()
        .unwrap()
        .check_hello()
        .unwrap();
    protocol::read(&mut two)
        .unwrap()
        .unwrap()
        .check_hello()
        .unwrap();
    assert!(protocol::read(&mut two).unwrap().is_none());
    assert!(matches!(
        protocol::read(&raw[..raw.len() - 1]),
        Err(ProtocolError::Io(_))
    ));
    assert!(matches!(
        protocol::read(&u32::MAX.to_be_bytes()[..]),
        Err(ProtocolError::Size)
    ));
}

#[test]
fn incompatible_handshake_closes_the_server() {
    let journal = tempfile::tempdir().unwrap();
    let mut server = Server::start(journal.path());
    protocol::write(
        &mut server.input,
        &Frame {
            body: Message::Hello {
                version: VERSION + 1,
                journal: None,
            },
            ..Frame::hello()
        },
    )
    .unwrap();
    server.reply().check_hello().unwrap();
    assert!(protocol::read(&mut server.output).unwrap().is_none());
    assert!(!server.child.wait().unwrap().success());
}

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

#[test]
fn stdio_lists_reads_saves_stages_and_commits() {
    let repo = tempfile::tempdir().unwrap();
    let journal = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["config", "user.name", "Server Fixture"]);
    git(&root, &["config", "user.email", "fixture@example.test"]);
    git(&root, &["config", "commit.gpgSign", "false"]);
    fs::write(root.join("readme.txt"), "before\n").unwrap();
    git(&root, &["add", "readme.txt"]);
    git(&root, &["commit", "-qm", "Initial"]);

    let mut server = Server::start(journal.path());
    server.hello();
    server.send(0, Message::Ping);
    let heartbeat = server.reply();
    assert!(matches!(heartbeat.body, Message::Pong));
    assert_eq!((heartbeat.channel, heartbeat.seq, heartbeat.ack), (0, 1, 1));
    server.ack = heartbeat.seq;

    let checkout: RemoteCheckout = server.rpc(Request::Inspect {
        path: root.to_str().unwrap().into(),
    });
    let work = |operation| Request::Worktree {
        checkout: checkout.clone(),
        operation,
    };
    let directory: DirectoryListing = server.rpc(work(Operation::Directory {
        path: String::new(),
    }));
    assert!(
        serde_json::to_string(&directory)
            .unwrap()
            .contains("readme.txt")
    );

    let path = String::from("readme.txt");
    let document: FileText = server.rpc(work(Operation::Read { path: path.clone() }));
    assert_eq!(document.content, "before\n");
    let updated: FileText = server.rpc(work(Operation::Write {
        path: path.clone(),
        content: "after\n".into(),
        expected_hash: Some(document.hash),
    }));
    assert_ne!(updated.content, document.content);

    let (changes, head): (Vec<ChangedFile>, Option<String>) = server.rpc(work(Operation::Status));
    assert_eq!(changes[0].path, path);
    let _: () = server.rpc(work(Operation::Stage { paths: vec![path] }));
    assert_eq!(
        git(&root, &["diff", "--cached", "--name-only"]),
        "readme.txt"
    );
    let commit = || {
        work(Operation::Commit {
            summary: "Update README".into(),
            description: String::new(),
            amend: false,
            allow_pushed: false,
        })
    };
    let id = uuid::Uuid::new_v4();
    let _: () = server.request(id, commit());
    let first_commit = git(&root, &["rev-parse", "HEAD"]);
    drop(server);

    // Reconnect after losing the commit response before acknowledging it.
    let mut server = Server::start(journal.path());
    server.hello();
    let _: () = server.request(id, commit());
    let (changes, new_head): (Vec<ChangedFile>, Option<String>) =
        server.rpc(work(Operation::Status));
    assert!(changes.is_empty());
    assert_ne!(new_head, head);
    assert_eq!(new_head.as_deref(), Some(first_commit.as_str()));
    assert_eq!(git(&root, &["log", "-1", "--format=%s"]), "Update README");
}

#[test]
fn stdio_watch_reports_a_new_file_on_its_channel() {
    let repo = tempfile::tempdir().unwrap();
    let journal = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["config", "user.name", "Server Fixture"]);
    git(&root, &["config", "user.email", "fixture@example.test"]);
    fs::write(root.join("readme.txt"), "before\n").unwrap();
    git(&root, &["add", "readme.txt"]);
    git(&root, &["commit", "-qm", "Initial"]);

    let mut server = Server::start(journal.path());
    server.hello();
    server.send(
        7,
        Message::WatchSubscribe {
            path: root.to_str().unwrap().into(),
        },
    );
    // Subscribing has no answer: keep writing until the watcher, started meanwhile, sees one.
    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let writer = {
        let (root, done) = (root.clone(), std::sync::Arc::clone(&done));
        std::thread::spawn(move || {
            let mut n = 0;
            while !done.load(std::sync::atomic::Ordering::Relaxed) {
                fs::write(root.join(format!("new-{n}.txt")), "new\n").unwrap();
                n += 1;
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        })
    };
    let frame = server.reply();
    server.ack = frame.seq;
    assert_eq!(frame.channel, 7, "watch events stay on their own channel");
    let Message::Event(ServerEvent::WatchChanged {
        directories,
        everything,
        git,
    }) = frame.body
    else {
        panic!("expected a watch event, got another channel body");
    };
    assert!(!everything && !git);
    assert!(directories.contains(&String::new()), "{directories:?}");
    done.store(true, std::sync::atomic::Ordering::Relaxed);
    writer.join().unwrap();
    server.send(7, Message::WatchStop);
}

#[test]
fn stdio_discards_changes_and_lists_the_worktrees_listening_ports() {
    use std::io::{BufRead, BufReader};

    let repo = tempfile::tempdir().unwrap();
    let journal = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["config", "user.name", "Server Fixture"]);
    git(&root, &["config", "user.email", "fixture@example.test"]);
    git(&root, &["config", "commit.gpgSign", "false"]);
    fs::write(root.join("readme.txt"), "before\n").unwrap();
    git(&root, &["add", "readme.txt"]);
    git(&root, &["commit", "-qm", "Initial"]);
    fs::write(root.join("readme.txt"), "after\n").unwrap();
    fs::write(root.join("new.txt"), "untracked\n").unwrap();

    // A process of the worktree holding a port open, as a dev server would.
    let mut listener = Command::new("python3")
        .arg("-c")
        .arg(
            "import socket,time\n\
             s=socket.socket()\n\
             s.setsockopt(socket.SOL_SOCKET,socket.SO_REUSEADDR,1)\n\
             s.bind(('127.0.0.1',0))\n\
             s.listen(1)\n\
             print(s.getsockname()[1],flush=True)\n\
             time.sleep(60)\n",
        )
        .current_dir(&root)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(listener.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let port: u16 = line.trim().parse().unwrap();

    let mut server = Server::start(journal.path());
    server.hello();
    let checkout: RemoteCheckout = server.rpc(Request::Inspect {
        path: root.to_str().unwrap().into(),
    });
    let work = |operation| Request::Worktree {
        checkout: checkout.clone(),
        operation,
    };
    let ports: Vec<u16> = server.rpc(work(Operation::Ports));
    assert!(ports.contains(&port), "expected {port} in {ports:?}");
    let _: () = server.rpc(work(Operation::Discard {
        paths: vec!["readme.txt".into(), "new.txt".into()],
    }));
    assert_eq!(
        fs::read_to_string(root.join("readme.txt")).unwrap(),
        "before\n"
    );
    assert!(!root.join("new.txt").exists());
    listener.kill().unwrap();
    listener.wait().unwrap();
}

#[test]
fn stalled_tunnel_keeps_its_next_bytes_and_leaves_heartbeat_responsive() {
    use std::io::Write;
    use std::net::{Ipv4Addr, TcpListener};

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let length = STREAM_WINDOW * 16 * 1024 * 2;
    let source: Vec<_> = (0..length).map(|index| (index % 251) as u8).collect();
    let bytes = source.clone();
    let upstream = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_write_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        // The test aborts the stream once it verifies that credit resumes delivery.
        let _ = socket.write_all(&bytes);
    });

    let journal = tempfile::tempdir().unwrap();
    let mut server = Server::start(journal.path());
    server.hello();
    server.send(21, Message::TunnelOpen { port });
    let mut received = Vec::new();
    for _ in 0..STREAM_WINDOW {
        let frame = server.receive();
        assert_eq!(frame.channel, 21);
        server.ack = frame.seq;
        let Message::Event(ServerEvent::TunnelData { data }) = frame.body else {
            panic!("expected tunnel data");
        };
        received.extend(data);
    }

    server.send(0, Message::Ping);
    let pong = server.receive();
    server.ack = pong.seq;
    assert!(matches!(pong.body, Message::Pong));

    server.send(21, Message::StreamCredit);
    let frame = server.receive();
    server.ack = frame.seq;
    assert_eq!(frame.channel, 21);
    let Message::Event(ServerEvent::TunnelData { data }) = frame.body else {
        panic!("expected the next tunnel bytes");
    };
    received.extend(data);
    assert_eq!(received, source[..received.len()]);
    server.send(21, Message::StreamAbort);
    upstream.join().unwrap();
}

#[test]
fn stdio_tunnel_carries_bytes_to_a_loopback_server_and_reports_a_dead_port() {
    use std::io::{Read, Write};
    use std::net::{Ipv4Addr, TcpListener};

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let echo = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut request = [0u8; 5];
        socket.read_exact(&mut request).unwrap();
        assert_eq!(&request, b"hello");
        socket.write_all(b"hello back").unwrap();
        let mut extra = [0u8; 1];
        let _ = socket.read(&mut extra);
    });

    let journal = tempfile::tempdir().unwrap();
    let mut server = Server::start(journal.path());
    server.hello();
    server.send(21, Message::TunnelOpen { port });
    server.send(
        21,
        Message::TunnelData {
            data: b"hello".to_vec(),
        },
    );
    let frame = server.reply();
    server.ack = frame.seq;
    assert_eq!(frame.channel, 21);
    let Message::Event(ServerEvent::TunnelData { data }) = frame.body else {
        panic!("expected tunnel data, got another channel body");
    };
    assert_eq!(data, b"hello back");
    server.send(21, Message::TunnelClose);
    let frame = server.reply();
    server.ack = frame.seq;
    assert!(matches!(
        frame.body,
        Message::Event(ServerEvent::TunnelClosed)
    ));
    echo.join().unwrap();

    server.send(
        22,
        Message::TunnelOpen {
            port: {
                let free = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
                free.local_addr().unwrap().port()
            },
        },
    );
    let frame = server.reply();
    server.ack = frame.seq;
    assert_eq!(frame.channel, 22);
    assert!(matches!(
        frame.body,
        Message::Event(ServerEvent::TunnelError { .. })
    ));
}

#[test]
fn stdio_terminal_survives_disconnect_and_replays_only_missed_batches() {
    let repo = tempfile::tempdir().unwrap();
    let journal = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();

    let mut server = Server::start_home(journal.path(), Some(home.path()));
    server.hello();
    let created: serde_json::Value = server.rpc(Request::TerminalCreate {
        session: "term-1".into(),
        cwd: root.to_str().unwrap().into(),
        program: "/bin/sh".into(),
        args: vec![
            "-c".into(),
            "printf 'ready\\n'; sleep 1; printf 'while-away\\n'; exec sleep 30".into(),
        ],
        env: Vec::new(),
        startup: None,
        cols: 80,
        rows: 24,
    });
    assert!(created["pid"].is_number(), "{created}");

    let mut last_seq = 0u32;
    server.send(
        9,
        Message::TerminalAttach {
            session: "term-1".into(),
            after_seq: 0,
            cols: 80,
            rows: 24,
        },
    );
    let mut seen = String::new();
    while !seen.contains("ready") {
        let frame = server.reply();
        server.ack = frame.seq;
        assert_eq!(frame.channel, 9);
        match frame.body {
            Message::Event(ServerEvent::TerminalSnapshot {
                data,
                last_seq: seq,
                ..
            }) => {
                last_seq = last_seq.max(seq);
                seen.push_str(&data);
            }
            Message::Event(ServerEvent::TerminalOutput { seq, data, .. }) => {
                last_seq = last_seq.max(seq);
                seen.push_str(&data);
            }
            Message::Event(ServerEvent::TerminalError { message, .. }) => {
                panic!("terminal attach failed: {message}")
            }
            _ => {}
        }
    }
    // Detach like a dropped connection: the daemon session keeps running without us.
    server.send(9, Message::TerminalDetach);
    std::thread::sleep(Duration::from_millis(1400));

    server.send(
        10,
        Message::TerminalAttach {
            session: "term-1".into(),
            after_seq: last_seq,
            cols: 80,
            rows: 24,
        },
    );
    loop {
        let frame = server.reply();
        server.ack = frame.seq;
        assert_eq!(frame.channel, 10);
        match frame.body {
            Message::Event(ServerEvent::TerminalSnapshot { .. }) => {
                panic!("a reattach after a short outage must replay deltas, not a snapshot")
            }
            Message::Event(ServerEvent::TerminalOutput { seq, data, .. }) => {
                assert!(seq > last_seq, "replayed batch {seq} was already seen");
                if data.contains("while-away") {
                    break;
                }
            }
            Message::Event(ServerEvent::TerminalError { message, .. }) => {
                panic!("terminal reattach failed: {message}")
            }
            _ => {}
        }
    }
    server.send(10, Message::TerminalDetach);
    std::thread::sleep(Duration::from_millis(300));

    let _: serde_json::Value = server.rpc(Request::TerminalKill {
        session: "term-1".into(),
    });
    let held: Vec<String> = server.rpc(Request::TerminalList);
    assert!(held.is_empty(), "{held:?}");
    drop(server);

    // Leave no daemon behind for the next test.
    let daemon = home
        .path()
        .join(".lynx-server")
        .join("daemon")
        .join(format!("pty-v{}", lynx_pty_daemon::server::PROTOCOL));
    if let Ok(mut client) = lynx_pty_daemon::client::Client::connect(&daemon) {
        let _ = client.send(&lynx_pty_daemon::message::Request::Shutdown);
    }
}

#[test]
fn stdio_worker_uses_installed_codex_hooks_and_the_normal_cli() {
    use std::os::unix::fs::PermissionsExt;

    use lynx_core::agents::{activity::HookEvent, harness::HarnessId, hook_events};
    use lynx_core::changes::turn_changes::{TurnChanges, TurnSnapshot, TurnWindow};
    use serde_json::{Value, json};

    let home = tempfile::tempdir().unwrap();
    let journal = tempfile::tempdir().unwrap();
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path().join("team");
    let worker = workspace.path().join("worker");
    fs::create_dir(&root).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["config", "user.name", "Server Fixture"]);
    git(&root, &["config", "user.email", "fixture@example.test"]);
    git(&root, &["config", "commit.gpgSign", "false"]);
    git(&root, &["commit", "--allow-empty", "-qm", "Initial"]);
    let codex = home.path().join("codex");
    let codex_home = home.path().join(".codex");
    let executable = env!("CARGO_BIN_EXE_lynx-server");
    let status = "UserPromptSubmit";
    let text = "Make one edit.\nThen report it.";

    fs::write(
        &codex,
        r#"#!/bin/sh
set -eu
if [ "${1:-}" = "--version" ]; then
    printf 'codex-cli 0.140.0\n'
    exit 0
fi
test "${1:-}" = "$(cat "$FIXTURE_PROMPT")"
test -S "$LYNX_HOOK_SOCKET"
test -n "$LYNX_HOOK_TOKEN"
printf "worker edit\n" > worker.txt
printf '%s\n' '{"hook_event_name":"UserPromptSubmit"}' | /bin/sh -c "$FIXTURE_HOOK"
"$FIXTURE_SERVER" --cli list | grep -q browser_snapshot
"$FIXTURE_SERVER" --cli lynx_report '{"outcome":"done","summary":"done from Codex"}'
"$FIXTURE_SERVER" --cli browser_snapshot
"#,
    )
    .unwrap();
    fs::set_permissions(&codex, fs::Permissions::from_mode(0o700)).unwrap();

    let mut server = Server::start_configured(journal.path(), Some(home.path()), |command| {
        let path = std::iter::once(home.path().to_path_buf()).chain(
            std::env::var_os("PATH")
                .into_iter()
                .flat_map(|path| std::env::split_paths(&path).collect::<Vec<_>>()),
        );
        command
            .env("PATH", std::env::join_paths(path).unwrap())
            .env("CODEX_HOME", &codex_home)
            .env("SHELL", "/bin/sh");
    });
    server.hello();
    let team: RemoteCheckout = server.rpc(Request::Inspect {
        path: root.to_str().unwrap().into(),
    });
    let checkout: RemoteCheckout = server.rpc(Request::Worktree {
        checkout: team.clone(),
        operation: Operation::CreateWorktree {
            path: worker.to_str().unwrap().into(),
            branch: "worker".into(),
        },
    });
    let worker_rpc = |operation| Request::Worktree {
        checkout: checkout.clone(),
        operation,
    };
    let begin: TurnSnapshot = server.rpc(worker_rpc(Operation::BeginTurn));
    let () = server.rpc(Request::EnsureAgent {
        harness: HarnessId::Codex,
    });
    let config = fs::read_to_string(codex_home.join("config.toml")).unwrap();
    assert!(config.contains("trusted_hash"));
    assert!(
        home.path()
            .join(".lynx-server/hook-ownership.json")
            .exists()
    );
    let skill = fs::read_to_string(home.path().join(".agents/skills/lynx/SKILL.md")).unwrap();
    assert!(skill.contains(&format!("\"{executable}\" --cli")));
    let hooks: Value =
        serde_json::from_slice(&fs::read(codex_home.join("hooks.json")).unwrap()).unwrap();
    let hook = hooks["hooks"][status][0]["hooks"][0]["command"]
        .as_str()
        .unwrap();
    let prompt: Value = server.rpc(Request::PreparePrompt {
        text: text.to_owned(),
    });
    let prompt_path = prompt["path"].as_str().unwrap();
    assert_eq!(fs::read_to_string(prompt_path).unwrap(), text);
    assert_eq!(prompt["shell"], "/bin/sh");

    let session = "codex-worker";
    let created: Value = server.rpc(Request::TerminalCreate {
        session: session.into(),
        cwd: checkout.path.clone(),
        program: String::new(),
        args: Vec::new(),
        env: vec![
            ("FIXTURE_PROMPT".into(), prompt_path.into()),
            ("FIXTURE_HOOK".into(), hook.into()),
            ("FIXTURE_SERVER".into(), executable.into()),
        ],
        startup: None,
        cols: 80,
        rows: 24,
    });
    assert!(created["pid"].is_number());
    server.send(
        12,
        Message::TerminalAttach {
            session: session.into(),
            after_seq: 0,
            cols: 80,
            rows: 24,
        },
    );

    let mut contents = String::new();
    let mut saw_hook = false;
    let mut tools = Vec::new();
    let mut started = false;
    loop {
        let frame = server.reply();
        server.ack = frame.seq;
        assert_eq!(frame.channel, 12);
        match frame.body {
            Message::Event(ServerEvent::TerminalSnapshot { data, .. }) => {
                contents.push_str(&data);
                assert!(!started);
                started = true;
                server.send(
                    12,
                    Message::TerminalWrite {
                        data: "exec codex \"$(cat \"$FIXTURE_PROMPT\")\"\r".into(),
                    },
                );
            }
            Message::Event(ServerEvent::TerminalOutput { data, .. }) => contents.push_str(&data),
            Message::Event(ServerEvent::AgentHook {
                session: caller,
                report,
            }) => {
                assert_eq!(caller, session);
                assert_eq!(report.harness, HarnessId::Codex);
                assert_eq!(
                    hook_events::event_for(report.harness, &report.payload),
                    Some(HookEvent::Working)
                );
                saw_hook = true;
            }
            Message::Event(ServerEvent::AgentTool {
                session: caller,
                id,
                tool,
                arguments,
            }) => {
                assert_eq!(caller, session);
                let reply = match tool.as_str() {
                    "lynx_report" => {
                        assert_eq!(
                            arguments,
                            json!({"outcome":"done", "summary":"done from Codex"})
                        );
                        "report accepted"
                    }
                    "browser_snapshot" => {
                        assert_eq!(arguments, json!({}));
                        "browser replied"
                    }
                    _ => panic!("unexpected tool: {tool}"),
                };
                tools.push(tool);
                server.send(
                    12,
                    Message::AgentToolReply {
                        id,
                        result: json!({"content":[{"type":"text","text":reply}]}),
                    },
                );
            }
            Message::Event(ServerEvent::TerminalExit { code, .. }) => {
                assert_eq!(code, Some(0), "{contents}");
                break;
            }
            Message::Event(ServerEvent::TerminalError { message, .. }) => panic!("{message}"),
            _ => {}
        }
    }
    assert!(saw_hook);
    assert_eq!(tools, ["lynx_report", "browser_snapshot"]);
    assert!(contents.contains("report accepted"), "{contents}");
    assert!(contents.contains("browser replied"), "{contents}");

    let changes: TurnChanges = server.rpc(worker_rpc(Operation::EndTurn {
        begin,
        window: TurnWindow {
            started_at: 1,
            ended_at: 2,
            shared: false,
        },
    }));
    assert!(changes.files.iter().any(|file| file.path == "worker.txt"));
    git(&worker, &["add", "worker.txt"]);
    git(&worker, &["commit", "-qm", "Worker task"]);
    let message: String = server.rpc(Request::Worktree {
        checkout: team,
        operation: Operation::Land { from: checkout },
    });
    assert_eq!(message, "merged worker");
    assert_eq!(
        fs::read_to_string(root.join("worker.txt")).unwrap(),
        "worker edit\n"
    );

    drop(server);
    let daemon = lynx_pty_daemon::server::daemon_dir(&home.path().join(".lynx-server"));
    if let Ok(mut client) = lynx_pty_daemon::client::Client::connect(&daemon) {
        let _ = client.send(&lynx_pty_daemon::message::Request::Shutdown);
    }
}

#[test]
fn stdio_saves_and_reads_reusable_roles_without_a_terminal_or_agent_config() {
    use lynx_core::agents::role_profile::RoleProfile;
    let repo = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let journal = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["config", "user.name", "Server Fixture"]);
    git(&root, &["config", "user.email", "fixture@example.test"]);
    git(&root, &["config", "commit.gpgSign", "false"]);
    git(&root, &["commit", "--allow-empty", "-qm", "Initial"]);
    let mut server = Server::start_home(journal.path(), Some(home.path()));
    server.hello();
    let checkout: RemoteCheckout = server.rpc(Request::Inspect {
        path: root.to_string_lossy().into_owned(),
    });
    let request = |operation| Request::Worktree {
        checkout: checkout.clone(),
        operation,
    };
    let profile: RoleProfile = server.rpc(request(Operation::SaveRoleProfile {
        id: "review".into(),
        instructions: "Only review.".into(),
        expected: None,
    }));
    let read: RoleProfile = server.rpc(request(Operation::ReadRoleProfile {
        id: "review".into(),
    }));
    assert_eq!(read.instructions, "Only review.");
    assert_eq!(read.revision, profile.revision);
    let roles: Vec<String> = server.rpc(request(Operation::RoleProfiles));
    assert_eq!(roles, ["review"]);
    assert_eq!(
        fs::read_to_string(root.join(".lynx/roles/review/ROLE.md")).unwrap(),
        "Only review."
    );
    assert!(!home.path().join(".claude").exists());
}

#[test]
fn stdio_launches_two_node_contexts_and_hosts_the_reusable_role_file() {
    use lynx_core::agents::{
        role_profile::RoleProfile,
        startup_context::{RoleContext, StartupContext},
    };
    use serde_json::{Value, json};
    let repo = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let journal = tempfile::tempdir().unwrap();
    let root = repo.path().canonicalize().unwrap();
    git(&root, &["init", "-q", "-b", "fixture-branch"]);
    git(&root, &["config", "user.name", "Server Fixture"]);
    git(&root, &["config", "user.email", "fixture@example.test"]);
    git(&root, &["config", "commit.gpgSign", "false"]);
    git(&root, &["commit", "--allow-empty", "-qm", "Initial"]);
    let claude = home.path().join("claude");
    fs::write(&claude, "#!/bin/sh\nprintf '2.1.348 (Claude Code)\\n'\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o700)).unwrap();
    let config = home.path().join(".claude");
    let mut server = Server::start_configured(journal.path(), Some(home.path()), |command| {
        let path = std::iter::once(home.path().to_path_buf()).chain(
            std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
                .collect::<Vec<_>>(),
        );
        command
            .env("PATH", std::env::join_paths(path).unwrap())
            .env("CLAUDE_CONFIG_DIR", config);
    });
    server.hello();
    let (): () = server.rpc(Request::EnsureAgent {
        harness: lynx_core::agents::harness::HarnessId::Claude,
    });
    let checkout: RemoteCheckout = server.rpc(Request::Inspect {
        path: root.to_string_lossy().into_owned(),
    });
    let request = |operation| Request::Worktree {
        checkout: checkout.clone(),
        operation,
    };
    let shared: RoleProfile = server.rpc(request(Operation::SaveRoleProfile {
        id: "review".into(),
        instructions: "Follow the test plan.".into(),
        expected: None,
    }));
    let profiles: Vec<String> = server.rpc(request(Operation::RoleProfiles));
    assert_eq!(profiles, ["review"]);
    let loaded: RoleProfile = server.rpc(request(Operation::ReadRoleProfile {
        id: "review".into(),
    }));
    assert_eq!(shared.revision, loaded.revision);
    for (name, role) in [
        (
            "NodeA",
            Some(RoleContext {
                label: shared.id,
                instructions: shared.instructions,
            }),
        ),
        ("NodeB", None),
    ] {
        let script = r#"
            printf '%s\n' '{"hook_event_name":"SessionStart","source":"startup"}' | "$1" --agent-hook claude > "$2.first"
            printf '%s\n' '{"hook_event_name":"SessionStart","source":"resume"}' | "$1" --agent-hook claude > "$2.resumed"
            printf '%s\n' '{"hook_event_name":"SessionStart","source":"startup"}' | "$1" --agent-hook claude > "$2.again"
            touch "$2.done"
            exec sleep 30
        "#;
        let created: Value = server.rpc(Request::TerminalCreate {
            session: name.into(),
            cwd: checkout.path.clone(),
            program: "/bin/sh".into(),
            args: vec![
                "-c".into(),
                script.into(),
                "fixture".into(),
                env!("CARGO_BIN_EXE_lynx-server").into(),
                name.into(),
            ],
            env: Vec::new(),
            cols: 80,
            rows: 24,
            startup: Some(StartupContext {
                node_name: Some(name.into()),
                team: Some("Team".into()),
                role,
            }),
        });
        assert!(created["pid"].is_number());
    }
    for (node, other) in [("NodeA", "NodeB"), ("NodeB", "NodeA")] {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !root.join(format!("{node}.done")).exists() {
            assert!(
                std::time::Instant::now() < deadline,
                "startup relay did not finish"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        let read = |suffix| -> Value {
            serde_json::from_slice(&fs::read(root.join(format!("{node}.{suffix}"))).unwrap())
                .unwrap()
        };
        let first = read("first");
        let context = first["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap();
        assert!(
            context.contains(node) && !context.contains(other),
            "{context}"
        );
        assert!(
            context.contains("fixture-branch") && context.contains("\"host\":\"remote\""),
            "{context}"
        );
        assert_eq!(context.contains("Follow the test plan."), node == "NodeA");
        assert_eq!(read("resumed"), json!({}));
        assert_eq!(read("again"), json!({}));
        let _: Value = server.rpc(Request::TerminalKill {
            session: node.into(),
        });
    }
    drop(server);
    let daemon = lynx_pty_daemon::server::daemon_dir(&home.path().join(".lynx-server"));
    if let Ok(mut client) = lynx_pty_daemon::client::Client::connect(&daemon) {
        let _ = client.send(&lynx_pty_daemon::message::Request::Shutdown);
    }
}

/// Reads conversation records until one carries the wanted event, returning the last `seq`.
fn chat_until(server: &mut Server, wanted: impl Fn(&ChatEvent) -> bool) -> (u64, Vec<ChatEvent>) {
    let mut events = Vec::new();
    loop {
        let Message::Event(ServerEvent::Chat { record }) = server.reply().body else {
            continue;
        };
        if let Some(event) = record.event {
            events.push(event);
            if wanted(events.last().unwrap()) {
                return (record.seq, events);
            }
        }
    }
}

#[test]
fn a_chat_turn_outlives_its_connection_and_a_resent_command_runs_once() {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    let journal = tempfile::tempdir().unwrap();
    let bin = home.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let claude = bin.join("claude");
    fs::write(
        &claude,
        r#"#!/bin/sh
echo started >> "$HOME/starts"
read -r init
echo '{"type":"control_response","response":{"subtype":"success","request_id":"initialize"}}'
while read -r prompt; do
echo '{"type":"stream_event","parent_tool_use_id":null,"event":{"delta":{"type":"text_delta","text":"before"}}}'
while [ ! -e "$HOME/go" ]; do sleep 0.05; done
echo '{"type":"stream_event","parent_tool_use_id":null,"event":{"delta":{"type":"text_delta","text":"after"}}}'
echo '{"type":"result","is_error":false}'
done
"#,
    )
    .unwrap();
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(
        home.path().join(".profile"),
        format!("PATH=\"{}:$PATH\"\n", bin.display()),
    )
    .unwrap();
    let start = || {
        let mut server = Server::start_configured(journal.path(), Some(home.path()), |command| {
            command.env("SHELL", "/bin/sh");
        });
        server.hello();
        server
    };
    let attach = |server: &mut Server, after_seq| {
        server.send(
            1,
            Message::ChatAttach {
                session: "chat-1".into(),
                after_seq,
            },
        );
    };
    let send = Message::ChatCommand(Box::new(ChatCommand {
        target: None,
        id: uuid::Uuid::new_v4(),
        action: ChatAction::Send {
            worktree: home.path().to_string_lossy().into_owned(),
            agent: ChatAgent::Claude,
            orchestration: false,
            choice: ChatChoice::default(),
            resume: None,
            text: "go".into(),
            images: Vec::new(),
        },
    }));
    let resend = |server: &mut Server| {
        let Message::ChatCommand(command) = &send else {
            unreachable!()
        };
        server.send(1, Message::ChatCommand(command.clone()));
    };
    let text = |wanted: &'static str| move |event: &ChatEvent| matches!(event, ChatEvent::Message { text } if text == wanted);

    let mut first = start();
    attach(&mut first, 0);
    resend(&mut first);
    let (seen, _) = chat_until(&mut first, text("before"));
    drop(first);
    // The turn goes on with no connection at all.
    fs::write(home.path().join("go"), "").unwrap();
    thread::sleep(Duration::from_millis(500));

    let mut second = start();
    attach(&mut second, seen);
    resend(&mut second);
    let (last, events) = chat_until(&mut second, |event| {
        matches!(event, ChatEvent::TurnEnded { .. })
    });
    assert!(last > seen);
    assert!(events.iter().any(text("after")) && !events.iter().any(text("before")));
    assert_eq!(
        fs::read_to_string(home.path().join("starts")).unwrap(),
        "started\n"
    );

    // A host that dies mid-turn ends the stream, and the next one says what was lost.
    fs::remove_file(home.path().join("go")).unwrap();
    second.send(
        1,
        Message::ChatCommand(Box::new(ChatCommand {
            target: None,
            id: uuid::Uuid::new_v4(),
            action: ChatAction::Send {
                worktree: home.path().to_string_lossy().into_owned(),
                agent: ChatAgent::Claude,
                orchestration: false,
                choice: ChatChoice::default(),
                resume: None,
                text: "again".into(),
                images: Vec::new(),
            },
        })),
    );
    chat_until(&mut second, text("before"));
    let dir = home.path().join(".lynx-server/chats/chat-1");
    let killed = Command::new("pkill")
        .arg("-9")
        .arg("-f")
        .arg(format!("chat-host {}", dir.display()))
        .status()
        .unwrap();
    assert!(killed.success());
    while !matches!(second.reply().body, Message::StreamFailed) {}
    second.send(
        2,
        Message::ChatAttach {
            session: "chat-1".into(),
            after_seq: last,
        },
    );
    chat_until(&mut second, |event| {
        matches!(event, ChatEvent::Failed { .. })
    });
    second.send(
        2,
        Message::ChatCommand(Box::new(ChatCommand {
            target: None,
            id: uuid::Uuid::new_v4(),
            action: ChatAction::Close,
        })),
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while home.path().join(".lynx-server/chats/chat-1").exists() {
        assert!(Instant::now() < deadline, "the closed chat was kept");
        thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_chat_on_the_host_runs_a_worker_and_hands_back_its_report() {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    let journal = tempfile::tempdir().unwrap();
    let bin = home.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let claude = bin.join("claude");
    // The coordinator runs the Lynx tools as an agent does; any other prompt is a worker's task.
    fs::write(
        &claude,
        format!(
            r#"#!/bin/sh
read -r init
echo '{{"type":"control_response","response":{{"subtype":"success","request_id":"initialize"}}}}'
while read -r prompt; do
case "$prompt" in
*ZZDELEGATE*)
  "{exe}" --cli lynx_member_add '{{"role":"Counter","task":"count the files"}}' >>"$HOME/tools" 2>&1
  "{exe}" --cli lynx_worker_start '{{"memberId":"Counter","agent":"claude","worktree":"current"}}' >>"$HOME/tools" 2>&1
  text=delegated ;;
*) text="12 files." ;;
esac
echo '{{"type":"stream_event","parent_tool_use_id":null,"event":{{"delta":{{"type":"text_delta","text":"'"$text"'"}}}}}}'
echo '{{"type":"result","is_error":false}}'
done
"#,
            exe = env!("CARGO_BIN_EXE_lynx-server"),
        ),
    )
    .unwrap();
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(
        home.path().join(".profile"),
        format!("PATH=\"{}:$PATH\"\n", bin.display()),
    )
    .unwrap();
    let mut server = Server::start_configured(journal.path(), Some(home.path()), |command| {
        command.env("SHELL", "/bin/sh");
    });
    server.hello();
    server.send(
        1,
        Message::ChatAttach {
            session: "chat-2".into(),
            after_seq: 0,
        },
    );
    server.send(
        1,
        Message::ChatCommand(Box::new(ChatCommand {
            target: None,
            id: uuid::Uuid::new_v4(),
            action: ChatAction::Send {
                worktree: home.path().to_string_lossy().into_owned(),
                agent: ChatAgent::Claude,
                orchestration: true,
                choice: ChatChoice::default(),
                resume: None,
                text: "ZZDELEGATE".into(),
                images: Vec::new(),
            },
        })),
    );
    let mut started = None;
    let mut worker_said = false;
    let report = loop {
        let Message::Event(ServerEvent::Chat { record }) = server.reply().body else {
            continue;
        };
        if let Some(worker) = record.started {
            started = Some(worker.session);
        }
        if record.worker.is_some() && record.worker == started {
            worker_said |= matches!(record.event, Some(ChatEvent::Message { .. }));
        }
        if let Some(report) = record.report {
            break report;
        }
    };
    assert!(
        worker_said && report.contains("12 files."),
        "{report}\n{}",
        fs::read_to_string(home.path().join("tools")).unwrap_or_default()
    );
    server.send(
        1,
        Message::ChatCommand(Box::new(ChatCommand {
            target: None,
            id: uuid::Uuid::new_v4(),
            action: ChatAction::Close,
        })),
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while home.path().join(".lynx-server/chats/chat-2").exists() {
        assert!(Instant::now() < deadline, "the closed chat was kept");
        thread::sleep(Duration::from_millis(50));
    }
}

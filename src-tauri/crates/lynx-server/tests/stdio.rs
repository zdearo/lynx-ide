#![cfg(target_os = "linux")]

use lynx_core::bots::bot_configuration::ConfigurationChange;
use lynx_core::bots::bot_delete_impact::DeleteImpact;
use lynx_core::bots::bot_home::{
    BotHomeDocument, BotHomeFailure, BotHomeFailureKind, BotHomeFile, BotHomeIndex,
};
use lynx_core::bots::mcp_client::BotMcpProbe;
use std::fs;
use std::io::Cursor;
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use lynx_core::bots::bot_connections::{ConnectionAction, ConnectionKind};
use lynx_core::bots::bot_folder::{BotDetail, BotSummary, NewBot};
use lynx_core::bots::bot_mcp::{BotMcpReview, BotMcpServer};
use lynx_core::bots::bot_memory::MemoryView;
use lynx_core::bots::bot_move::{MoveRequest, transfer};
use lynx_core::bots::bot_processes::RunningCommand;
use lynx_core::bots::bot_skills::{self, ManagedBotSkill};
use lynx_core::bots::bot_triggers::TriggerRequest;
use lynx_core::bots::channel::NewChannel;
use lynx_core::bots::mcp_policy_store::{RuleMode, ServerRule};
use lynx_core::changes::change_list::ChangedFile;
use lynx_core::chat::ChatEvent;
use lynx_core::chat::chat_sessions::{ChatAgent, ChatChoice};
use lynx_core::files::{directory_listing::DirectoryListing, file_content::FileText};
use lynx_core::orchestration::bot_work::{BotWorkItem, BotWorkStatus};
use lynx_server::bot_rpc::{
    BotChange, BotRequest, BridgeItem, BridgeRequest, ChannelRequest, Cursor as LogCursor, HostAsk,
    HostBot, HostEvents, HostHistory, HostPeer, HostPrivate, HostProject, HostSetup, HostThread,
    HostUpdate, ManageRequest,
};
use lynx_server::protocol::{
    self, ChatAction, ChatCommand, Frame, Message, ProtocolError, STREAM_WINDOW, ServerEvent,
    VERSION,
};
use lynx_server::rpc::{Operation, RemoteCheckout, Request};
use serde::de::DeserializeOwned;
use serde_json::Value;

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
        let binary = Path::new(env!("CARGO_BIN_EXE_lynx-server"));
        Self::start_binary(binary, journal, home, configure)
    }

    fn start_binary(
        binary: &Path,
        journal: &Path,
        home: Option<&Path>,
        configure: impl FnOnce(&mut Command),
    ) -> Self {
        // The server refuses a journal other accounts can read; tempdir follows the umask.
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(journal, fs::Permissions::from_mode(0o700)).unwrap();
        let mut command = Command::new(binary);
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
        serde_json::from_value(self.answered(id, request).unwrap()).unwrap()
    }

    /// The value, or why it was refused.
    fn answered(&mut self, id: uuid::Uuid, request: Request) -> Result<Value, String> {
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
        response.map_err(|error| error.to_string())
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

/// Speaks enough of Claude's protocol: it streams "one ", waits for the gate file, streams "two",
/// and asks before it goes on when the message says "ask".
const FAKE_CLAUDE: &str = r#"#!/usr/bin/env python3
import json, os, subprocess, sys, time

def out(value):
    print(json.dumps(value), flush=True)

def say(text):
    out({"type": "stream_event", "parent_tool_use_id": None, "session_id": "s1",
         "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": text}}})

# A trigger's run: one question, with a shell that only runs the CLI and no settings.
if "--no-session-persistence" in sys.argv and "--system-prompt-file" in sys.argv:
    rule = sys.argv[sys.argv.index("--allowedTools") + 1]
    safe = (sys.argv[sys.argv.index("--tools") + 1] == "Bash"
            and rule.startswith("Bash(") and rule.endswith(" --cli *)")
            and sys.argv[sys.argv.index("--setting-sources") + 1] == ""
            and "--strict-mcp-config" in sys.argv
            and not any("bypass" in arg for arg in sys.argv))
    asked = sys.stdin.read()
    if '"pullRequest":9' in asked:
        print("NO_UPDATE")
        sys.exit()
    def tool(name, arguments):
        done = subprocess.run([rule[5:-len(" --cli *)")], "--cli", name, json.dumps(arguments)],
                              capture_output=True, text=True)
        return name + " " + str(done.returncode) + ": " + done.stdout + done.stderr
    print("report " + ("safe" if safe else "unsafe"))
    print(tool("bot_trigger_read_pull_request", {"page": 1}))
    print(tool("bot_trigger_publish_review", {"baseSha": "b" * 40, "review": {"body": "ok", "comments": []}}))
    print(tool("lynx_worker_start", {}))
    if "Fix it" in asked:
        print(tool("bot_trigger_change_code", {"task": "fix the bug"}))
    print(tool("bot_request", {"kind": "project", "items": ["x"], "reason": "y"}))
    sys.exit()

# A channel's router: one question about who answers.
if "--system-prompt" in sys.argv and "membros de um canal" in sys.argv[sys.argv.index("--system-prompt") + 1]:
    sys.stdin.read()
    print(json.dumps({"answer": ["leo"]}))
    sys.exit()

# The memory capture: one question, one answer.
if "--system-prompt" in sys.argv:
    sys.stdin.read()
    print(json.dumps({"notes": [{"topic": "memory", "text": "Likes tea"}]}))
    sys.exit()

for line in sys.stdin:
    message = json.loads(line)
    if message["type"] == "control_request":
        out({"type": "control_response", "response": {"subtype": "success"}})
    if message["type"] != "user":
        continue
    content = json.dumps(message["message"]["content"], ensure_ascii=False)
    # A bot that delegates, its worker, and the report coming back.
    def cli(tool, arguments):
        done = subprocess.run([os.environ["LYNX_BIN"], "--cli", tool, json.dumps(arguments)],
                              capture_output=True, text=True)
        say(tool + " " + str(done.returncode) + ": " + done.stdout + done.stderr + "\n")
    def ask(tool, tool_input):
        out({"type": "control_request", "request_id": tool, "request": {
            "subtype": "can_use_tool", "tool_name": tool, "tool_use_id": tool, "input": tool_input}})
        return json.loads(sys.stdin.readline())["response"]["response"]["behavior"]
    # A member of a channel: what it is asked is the person's last line it was told.
    if "Membros do canal:" in content:
        me = "Bia" if "como Bia." in content else "Leo"
        last = [line for line in str(message["message"]["content"]).split("\n") if '"de":"Pessoa"' in line]
        last = last[-1] if last else ""
        if "permission" in last:
            out({"type": "control_request", "request_id": "r1", "request": {
                "subtype": "can_use_tool", "tool_name": "Bash", "tool_use_id": "t1",
                "input": {"command": "rm x"}}})
            answer = json.loads(sys.stdin.readline())
            say(me + " " + answer["response"]["response"]["behavior"])
        elif "hang" in last:
            say(me + " hanging")
            interrupt = json.loads(sys.stdin.readline())
            out({"type": "control_response", "response": {"subtype": "success", "request_id": interrupt["request_id"]}})
        else:
            say(me + " here")
    # A private message to another bot, and its answer coming back.
    elif "Mensagem privada de outro bot" in content:
        say("private answer got")
    elif "tellada" in content:
        cli("bot_list_bots", {})
        cli("bot_message", {"to": "Ada", "message": "PRIVATEHI"})
    elif "configureme" in content:
        cli("bot_read_self", {})
        cli("bot_configure", {"reason": "shorter", "change": {"operation": "updateInstructions", "instructions": "Be brief."}})
    elif "tellleo" in content:
        cli("bot_list_bots", {})
        cli("bot_message", {"to": "leo", "message": "PRIVATEHI"})
    # A bot whose worker asks for a permission and then a question, and what comes back.
    elif "PERMITDONE" in content:
        say("the worker was answered")
    elif "PERMITTASK" in content:
        first = ask("Bash", {"command": "rm x"})
        second = ask("AskUserQuestion", {"questions": [{"question": "Which?", "header": "Pick",
                     "multiSelect": False, "options": [{"label": "A", "description": "a"}]}]})
        say("PERMITDONE " + first + " " + second)
    elif "permitstaff" in content:
        cli("lynx_member_add", {"role": "Asker", "task": "PERMITTASK", "criterion": "it is done",
                                "target": {"projectId": "p1"}})
        cli("lynx_worker_start", {"memberId": "Asker", "worktree": "new"})
    # A command left running, what is said once it ends, and a key read from the environment.
    elif "deixou rodando terminou" in content:
        say("woken " + content)
    elif "runbg" in content:
        cli("bot_start_command", {"command": "while [ ! -f \"$HOME/gate\" ]; do sleep 0.1; done; echo finished-$((40+2))"})
    elif "showkey" in content:
        say("key=" + os.environ.get("APIFY_TOKEN", "none"))
    # A bot that has to be let into a project first, and what it does once it is.
    elif "askaccess" in content:
        cli("bot_request", {"kind": "project", "items": ["project"], "reason": "to read it"})
        cli("lynx_member_add", {"role": "Early", "task": "t", "criterion": "c", "target": {"projectId": "p1"}})
        cli("bot_attach_image", {"projectId": "p1", "path": "shot.png"})
        cli("browser_snapshot", {})
    elif "aprovou seu acesso" in content:
        cli("bot_attach_image", {"projectId": "p1", "path": "shot.png"})
        cli("lynx_member_add", {"role": "Late", "task": "t", "criterion": "c", "target": {"projectId": "p1"}})
        say("done looking")
    # A worker that never ends by itself, and the bot that starts it.
    elif "LINGERTASK" in content:
        with open(os.environ["HOME"] + "/lingering", "w") as file:
            file.write(str(os.getpid()))
        time.sleep(600)
    elif "linger" in content:
        cli("lynx_member_add", {"role": "Linger", "task": "LINGERTASK", "criterion": "it is done",
                                "target": {"projectId": "p1"}})
        cli("lynx_worker_start", {"memberId": "Linger", "worktree": "new"})
    elif "delegate" in content:
        cli("bot_list_workspaces", {})
        cli("lynx_member_add", {"role": "Dev", "task": "WORKERTASK", "criterion": "it is done",
                                "target": {"projectId": "p1"}})
        cli("lynx_worker_start", {"memberId": "Dev", "worktree": "new"})
        cli("bot_memory_update", {"add": "Delegates from the host"})
    elif "WORKERDONE" in content:
        say("the report arrived")
    elif "WORKERTASK" in content:
        say("WORKERDONE in " + os.getcwd())
    elif "ask" in message["message"]["content"]:
        out({"type": "control_request", "request_id": "r1", "request": {
            "subtype": "can_use_tool", "tool_name": "Bash", "tool_use_id": "t1",
            "input": {"command": "rm x"}}})
        answer = json.loads(sys.stdin.readline())
        say(answer["response"]["response"]["behavior"])
    else:
        say("one ")
        while not os.path.exists(os.environ["HOME"] + "/gate"):
            time.sleep(0.02)
        say("two")
    out({"type": "result", "subtype": "success", "is_error": False, "session_id": "s1"})
"#;

/// A port for a webhook receiver, below the range the system hands to outgoing connections:
/// one from there can be taken again before the daemon binds it.
fn free_port() -> u16 {
    use std::sync::atomic::{AtomicU16, Ordering};
    static NEXT: AtomicU16 = AtomicU16::new(0);
    let base = 20_000 + (std::process::id() % 900) as u16 * 10;
    loop {
        let port = base + NEXT.fetch_add(1, Ordering::Relaxed);
        if std::net::TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
}

/// Waiting up to here leaves no turn's end unread, which would end the next wait before its answer.
fn turn_ended(update: &HostUpdate) -> bool {
    matches!(
        update,
        HostUpdate::Event {
            event: ChatEvent::TurnEnded { .. }
        }
    )
}

struct RetireBots(tempfile::TempDir, tempfile::TempDir);

impl Drop for RetireBots {
    fn drop(&mut self) {
        // The daemon outlives its server by design; the test asks it to leave.
        let mut server = Server::start_home(self.0.path(), Some(self.1.path()));
        server.hello();
        let _: bool = server.rpc(bot(BotRequest::Retire));
    }
}

fn bot(request: BotRequest) -> Request {
    Request::Bot {
        bot: Box::new(request),
    }
}

fn events_until(
    server: &mut Server,
    cursor: &mut LogCursor,
    done: impl Fn(&HostUpdate) -> bool,
) -> Vec<HostUpdate> {
    let mut seen = Vec::new();
    for _ in 0..200 {
        let events: HostEvents = server.rpc(bot(BotRequest::Events {
            epoch: Some(cursor.epoch),
            after: cursor.seq,
            wait_ms: 100,
        }));
        assert!(!events.reset);
        *cursor = events.cursor;
        let finished = events.items.iter().any(|item| done(&item.update));
        seen.extend(events.items.into_iter().map(|item| item.update));
        if finished {
            return seen;
        }
    }
    panic!("the event never came");
}

fn text_of(updates: &[HostUpdate]) -> String {
    updates
        .iter()
        .filter_map(|update| match update {
            HostUpdate::Event {
                event: ChatEvent::Message { text },
            } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_bot_on_the_host_goes_on_without_the_desktop_and_is_followed_from_where_it_stopped() {
    use std::os::unix::fs::PermissionsExt;
    let guard = RetireBots(tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (journal, home) = (guard.0.path(), guard.1.path());
    fs::create_dir(home.join("bin")).unwrap();
    let claude = home.join("bin/claude");
    fs::write(&claude, FAKE_CLAUDE).unwrap();
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o755)).unwrap();
    // The daemon finds `claude` where the login shell does.
    fs::write(home.join(".profile"), "PATH=\"$HOME/bin:$PATH\"\n").unwrap();
    let connect = || {
        let mut server = Server::start_configured(journal, Some(home), |command| {
            command.env("SHELL", "/bin/sh");
        });
        server.hello();
        server
    };

    let mut server = connect();
    let made: BotSummary = server.rpc(bot(BotRequest::Create {
        bot: NewBot {
            name: "Bia".into(),
            color: "sky".into(),
            face: None,
            provider: "claude".into(),
            model: None,
            instructions: "Be Bia.".into(),
            team: None,
        },
    }));
    let session = format!("bot:{}:main", made.id);
    let history = |server: &mut Server| -> HostHistory {
        server.rpc(bot(BotRequest::History {
            session: session.clone(),
            before: None,
        }))
    };
    let mut cursor = history(&mut server).cursor;
    let send = |server: &mut Server, text: &str| {
        let _: serde_json::Value = server.rpc(bot(BotRequest::Send {
            session: session.clone(),
            text: text.into(),
            images: Vec::new(),
            plan: false,
            capture: true,
            setup: Default::default(),
        }));
    };
    send(&mut server, "go");
    let first = events_until(&mut server, &mut cursor, |update| {
        matches!(
            update,
            HostUpdate::Event {
                event: ChatEvent::Message { .. }
            }
        )
    });
    assert_eq!(text_of(&first), "one ");

    // The desktop goes away, and the turn ends meanwhile.
    drop(server);
    fs::write(home.join("gate"), "").unwrap();
    let mut server = connect();
    let rest = events_until(&mut server, &mut cursor, |update| {
        matches!(
            update,
            HostUpdate::Event {
                event: ChatEvent::TurnEnded { .. }
            }
        )
    });
    assert_eq!(text_of(&rest), "two");
    let saved = history(&mut server);
    assert_eq!(
        saved.page.items.matches("\"go\"").count(),
        1,
        "{}",
        saved.page.items
    );
    assert!(saved.page.items.contains("one two"), "{}", saved.page.items);
    assert!(saved.pending.is_empty());

    // A permission waits for the desktop to come back, and is answered then.
    send(&mut server, "ask");
    events_until(&mut server, &mut cursor, |update| {
        matches!(
            update,
            HostUpdate::Event {
                event: ChatEvent::Permission { .. }
            }
        )
    });
    drop(server);
    let mut server = connect();
    let bots: Vec<HostBot> = server.rpc(bot(BotRequest::List));
    assert_eq!(bots[0].waiting, std::slice::from_ref(&session));
    // A bot that is answering is not deleted, nor is the conversation it answers in.
    for refused in [
        BotRequest::Delete {
            id: made.id.clone(),
        },
        BotRequest::DeleteThread {
            session: session.clone(),
        },
    ] {
        let answer = server.answered(uuid::Uuid::new_v4(), bot(refused));
        assert!(answer.is_err(), "{answer:?}");
    }
    let waiting = history(&mut server);
    let Some(ChatEvent::Permission { id, .. }) = waiting.pending.last() else {
        panic!("no permission: {:?}", waiting.pending);
    };
    let _: serde_json::Value = server.rpc(bot(BotRequest::Answer {
        session: session.clone(),
        permission: *id,
        choice: "deny".into(),
    }));
    let after = events_until(&mut server, &mut cursor, |update| {
        matches!(
            update,
            HostUpdate::Event {
                event: ChatEvent::TurnEnded { .. }
            }
        )
    });
    assert_eq!(text_of(&after), "deny");

    // The fourth turn files what was said.
    let ended = |update: &HostUpdate| {
        matches!(
            update,
            HostUpdate::Event {
                event: ChatEvent::TurnEnded { .. }
            }
        )
    };
    for text in ["three", "four"] {
        send(&mut server, text);
        events_until(&mut server, &mut cursor, ended);
    }
    let remembered = (0..200).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(50));
        let memory: MemoryView = server.rpc(bot(BotRequest::Memory {
            id: made.id.clone(),
        }));
        memory.text.contains("Likes tea")
    });
    assert!(remembered, "nothing was filed");

    let edited: BotDetail = server.rpc(bot(BotRequest::Edit {
        id: made.id.clone(),
        change: BotChange::Instructions("Be brief.".into()),
    }));
    assert_eq!(edited.instructions, "Be brief.");

    let thread: HostThread = server.rpc(bot(BotRequest::CreateThread {
        id: made.id.clone(),
    }));
    let other = format!("bot:{}:{}", made.id, thread.id);
    let _: HostThread = server.rpc(bot(BotRequest::RenameThread {
        session: other.clone(),
        title: "Trip".into(),
    }));
    let threads = |server: &mut Server| -> Vec<(String, String)> {
        let found: Vec<HostThread> = server.rpc(bot(BotRequest::Threads {
            id: made.id.clone(),
        }));
        found.into_iter().map(|one| (one.id, one.title)).collect()
    };
    let listed = threads(&mut server);
    assert!(
        listed.contains(&(thread.id.clone(), "Trip".into())),
        "{listed:?}"
    );
    assert!(listed.contains(&("main".into(), "go".into())), "{listed:?}");
    let bots: Vec<HostBot> = server.rpc(bot(BotRequest::List));
    assert_eq!(bots[0].latest.as_ref().unwrap().session, session);
    let _: serde_json::Value = server.rpc(bot(BotRequest::DeleteThread { session: other }));
    assert_eq!(threads(&mut server).len(), 1);

    let _: serde_json::Value = server.rpc(bot(BotRequest::Delete { id: made.id }));
}

/// HMAC-SHA256 as GitHub signs a delivery.
fn github_signature(secret: &str, body: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut key = [0_u8; 64];
    if secret.len() > 64 {
        key[..32].copy_from_slice(&Sha256::digest(secret));
    } else {
        key[..secret.len()].copy_from_slice(secret.as_bytes());
    }
    let pad = |with: u8| key.map(|byte| byte ^ with);
    let inner = Sha256::new()
        .chain_update(pad(0x36))
        .chain_update(body)
        .finalize();
    let outer = Sha256::new()
        .chain_update(pad(0x5c))
        .chain_update(inner)
        .finalize();
    let hex: String = outer.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("sha256={hex}")
}

fn deliver(url: &str, secret: &str, delivery: &str, number: u64, sender: &str, head: u64) {
    use std::io::{Read, Write};
    let body = serde_json::json!({
        "action": "opened",
        "number": number,
        "sender": {"login": sender},
        "repository": {"id": 42, "full_name": "acme/app"},
        "pull_request": {
            "number": number,
            "draft": false,
            "base": {"ref": "main"},
            "head": {"sha": "a".repeat(40), "repo": {"id": head, "full_name": "acme/app"}},
            "labels": []
        }
    })
    .to_string();
    let (address, path) = url
        .strip_prefix("http://")
        .and_then(|rest| rest.split_once('/'))
        .expect("loopback url");
    assert!(address.starts_with("127.0.0.1:"), "{url}");
    let mut stream = std::net::TcpStream::connect(address).expect("receiver");
    let head = format!(
        "POST /{path} HTTP/1.1\r\nhost: {address}\r\ncontent-type: application/json\r\n\
         x-github-event: pull_request\r\nx-github-delivery: {delivery}\r\n\
         x-hub-signature-256: {}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        github_signature(secret, body.as_bytes()),
        body.len()
    );
    stream.write_all(head.as_bytes()).unwrap();
    stream.write_all(body.as_bytes()).unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    assert!(answer.starts_with("HTTP/1.1 202"), "{answer}");
}

#[test]
fn a_hosts_triggers_run_without_the_desktop_only_for_a_writer_and_a_bot_moves_between_hosts() {
    use std::os::unix::fs::PermissionsExt;
    let executable = |path: &Path, text: &str| {
        fs::write(path, text).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    };
    // Two hosts on one test machine: each needs a webhook port of its own.
    let (port, second_port) = (free_port().to_string(), free_port().to_string());
    let machine = || {
        let guard = RetireBots(tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let home = guard.1.path().to_owned();
        fs::create_dir(home.join("bin")).unwrap();
        executable(&home.join("bin/claude"), FAKE_CLAUDE);
        // Only `ana` writes to the repository.
        executable(
            &home.join("bin/gh"),
            &format!(
                "#!/bin/sh\ncase \"$2\" in */ana/permission) echo write;; */permission) echo read;; \
                 */files*) echo '[{{\"filename\":\"a.rs\",\"patch\":\"+changed line\"}}]';; \
                 *) echo '{{\"state\":\"open\",\"title\":\"A change\",\"base\":{{\"sha\":\"{base}\",\"repo\":{{\"id\":42}}}},\"head\":{{\"sha\":\"{head}\"}}}}';; esac\n",
                base = "b".repeat(40),
                head = "a".repeat(40),
            ),
        );
        fs::write(home.join(".profile"), "PATH=\"$HOME/bin:$PATH\"\n").unwrap();
        guard
    };
    let connect = |guard: &RetireBots, port: &str| {
        let port = port.to_owned();
        let mut server =
            Server::start_configured(guard.0.path(), Some(guard.1.path()), |command| {
                command
                    .env("SHELL", "/bin/sh")
                    .env("LYNX_BOT_WEBHOOK_PORT", port);
            });
        server.hello();
        server
    };
    let first = machine();
    let mut server = connect(&first, &port);
    let made: BotSummary = server.rpc(bot(BotRequest::Create {
        bot: NewBot {
            name: "Bia".into(),
            color: "sky".into(),
            face: None,
            provider: "claude".into(),
            model: None,
            instructions: "Be Bia.".into(),
            team: None,
        },
    }));
    let id = made.id.clone();
    let connections = |server: &mut Server, request: ConnectionAction| -> Value {
        server.rpc(bot(BotRequest::Connections {
            id: id.clone(),
            request,
        }))
    };
    let triggers = |server: &mut Server, request: TriggerRequest| -> Value {
        server.rpc(bot(BotRequest::Triggers {
            id: id.clone(),
            request,
        }))
    };
    let created = connections(
        &mut server,
        ConnectionAction::Create {
            kind: ConnectionKind::GithubEvents,
            repo: "acme/app".into(),
            repository_id: String::new(),
            public_origin: String::new(),
        },
    );
    let secret = created["signingSecret"].as_str().unwrap().to_owned();
    let source = created["connections"][0]["id"].as_str().unwrap().to_owned();
    let url = created["connections"][0]["localUrl"]
        .as_str()
        .unwrap()
        .to_owned();
    connections(&mut server, ConnectionAction::Test { id: source.clone() });
    connections(
        &mut server,
        ConnectionAction::SetEnabled {
            id: source.clone(),
            enabled: true,
        },
    );
    let saved = triggers(
        &mut server,
        TriggerRequest::Save {
            id: None,
            config: Box::new(
                serde_json::from_value(serde_json::json!({
                    "name": "Review", "sourceId": source,
                    "events": ["github.pull_request.opened"], "targetBranch": null,
                    "label": null, "ignoreDrafts": false, "instructions": "Say what changed.",
                    "skill": null, "allowPublish": false, "checkProfile": null
                }))
                .unwrap(),
            ),
        },
    );
    let rule = saved["triggers"][0]["id"].as_str().unwrap().to_owned();
    triggers(
        &mut server,
        TriggerRequest::Enable {
            id: rule,
            enabled: true,
        },
    );

    // The desktop goes away; the events arrive meanwhile.
    drop(server);
    deliver(&url, &secret, "d1", 1, "ana", 42);
    deliver(&url, &secret, "d2", 2, "eve", 42);
    deliver(&url, &secret, "d3", 3, "ana", 77);
    deliver(&url, &secret, "d4", 9, "ana", 42);
    let mut server = connect(&first, &port);
    let runs = |server: &mut Server| -> Vec<Value> {
        triggers(server, TriggerRequest::List)["runs"]
            .as_array()
            .unwrap()
            .clone()
    };
    let settled = (0..300)
        .find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            let runs = runs(&mut server);
            (runs.len() == 4
                && runs
                    .iter()
                    .all(|run| run["status"] != "queued" && run["status"] != "running"))
            .then_some(runs)
        })
        .expect("the runs settle");
    let count = |status: &str| settled.iter().filter(|run| run["status"] == status).count();
    assert_eq!((count("succeeded"), count("held")), (2, 2), "{settled:?}");
    // The writer's run reported in its own conversation; the silent one left none.
    let said: Vec<&str> = settled
        .iter()
        .filter(|run| run["status"] == "succeeded")
        .filter_map(|run| run["conversation"].as_str())
        .collect();
    assert_eq!(said.len(), 1, "{settled:?}");
    let report = said[0].to_owned();
    let page: HostHistory = server.rpc(bot(BotRequest::History {
        session: report.clone(),
        before: None,
    }));
    let items = &page.page.items;
    assert!(items.contains("report safe"), "{items}");
    // The run reads its pull request; publishing was not allowed, and nothing else answers it.
    assert!(items.contains("+changed line"), "{items}");
    assert!(items.contains("was not authorized"), "{items}");
    assert!(items.contains("lynx_worker_start 1"), "{items}");
    assert!(items.contains("bot_request 1"), "{items}");
    // Nobody takes that conversation on with the bot's full permissions.
    let go_on = server.answered(
        uuid::Uuid::new_v4(),
        bot(BotRequest::Send {
            session: report.clone(),
            text: "go on".into(),
            images: Vec::new(),
            plan: false,
            capture: false,
            setup: Default::default(),
        }),
    );
    assert!(go_on.is_err(), "{go_on:?}");
    let held: Vec<Value> = server.rpc(bot(BotRequest::HeldTriggers));
    assert_eq!(held.len(), 2, "{held:?}");
    triggers(
        &mut server,
        TriggerRequest::Dismiss {
            id: held[0]["id"].as_str().unwrap().to_owned(),
        },
    );

    // A default project is only one the bot was given.
    let default = |server: &mut Server, project: &str| {
        let request = ManageRequest::SetDefaultProject {
            project: Some(project.to_owned()),
        };
        server.answered(
            uuid::Uuid::new_v4(),
            bot(BotRequest::Manage {
                id: id.clone(),
                request,
            }),
        )
    };
    assert!(default(&mut server, "not-given").is_err());

    // Moving: the trigger goes along, off and with an address of the new host.
    let step = |server: &mut Server, request: MoveRequest| -> Result<Value, String> {
        server.answered(uuid::Uuid::new_v4(), bot(BotRequest::Move { request }))
    };
    let second = machine();
    let mut other = connect(&second, &second_port);
    let moved = transfer(
        &mut |request| step(&mut server, request),
        &mut |request| step(&mut other, request),
        &id,
        "second",
    );
    assert_eq!(moved.as_deref(), Ok(id.as_str()));
    let left: Vec<HostBot> = server.rpc(bot(BotRequest::List));
    let arrived: Vec<HostBot> = other.rpc(bot(BotRequest::List));
    assert!(left.is_empty());
    assert_eq!(arrived.len(), 1);
    let carried = triggers(&mut other, TriggerRequest::List);
    assert_eq!(carried["triggers"][0]["config"]["name"], "Review");
    assert_eq!(carried["triggers"][0]["enabled"], false);
}

#[test]
fn a_bot_on_the_host_delegates_to_a_worker_of_its_own_machine() {
    use std::os::unix::fs::PermissionsExt;
    let guard = RetireBots(tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (journal, home) = (guard.0.path(), guard.1.path());
    fs::create_dir(home.join("bin")).unwrap();
    let claude = home.join("bin/claude");
    fs::write(&claude, FAKE_CLAUDE).unwrap();
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(home.join(".profile"), "PATH=\"$HOME/bin:$PATH\"\n").unwrap();
    let project = home.join("project");
    fs::create_dir(&project).unwrap();
    let git = |args: &[&str]| {
        let done = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .current_dir(&project)
            .status()
            .unwrap();
        assert!(done.success(), "git {args:?}");
    };
    git(&["init", "-q"]);
    git(&["commit", "-q", "--allow-empty", "-m", "first"]);
    let project = project.canonicalize().unwrap().display().to_string();

    let mut server = Server::start_configured(journal, Some(home), |command| {
        command
            .env("SHELL", "/bin/sh")
            .env("LYNX_BIN", env!("CARGO_BIN_EXE_lynx-server"));
    });
    server.hello();
    let made: BotSummary = server.rpc(bot(BotRequest::Create {
        bot: NewBot {
            name: "Bia".into(),
            color: "sky".into(),
            face: None,
            provider: "claude".into(),
            model: None,
            instructions: "Be Bia.".into(),
            team: None,
        },
    }));
    grant_project(home, &made.id);
    let session = format!("bot:{}:main", made.id);
    let before: HostHistory = server.rpc(bot(BotRequest::History {
        session: session.clone(),
        before: None,
    }));
    let mut cursor = before.cursor;
    let _: Value = server.rpc(bot(BotRequest::Send {
        session: session.clone(),
        text: "delegate".into(),
        images: Vec::new(),
        plan: false,
        capture: false,
        setup: HostSetup {
            desktop_projects: Vec::new(),
            desktop_accounts: Vec::new(),
            orchestration: true,
            projects: vec![HostProject {
                id: "p1".into(),
                name: "project".into(),
                path: project.clone(),
            }],
            peers: Vec::new(),
        },
    }));
    let said = std::cell::RefCell::new(String::new());
    let seen = events_until(&mut server, &mut cursor, |update| {
        if let HostUpdate::Event {
            event: ChatEvent::Message { text },
        } = update
        {
            said.borrow_mut().push_str(text);
        }
        said.borrow().contains("the report arrived") && turn_ended(update)
    });
    let said = text_of(&seen);
    assert!(said.contains("lynx_member_add 0"), "{said}");
    assert!(said.contains("lynx_worker_start 0"), "{said}");
    assert!(said.contains("bot_memory_update 0"), "{said}");
    assert!(
        seen.iter().any(|update| matches!(
            update,
            HostUpdate::Worker { started } if started.role == "Dev" && started.parent == session
        )),
        "the desktop was not told of the worker"
    );
    let history: HostHistory = server.rpc(bot(BotRequest::History {
        session: session.clone(),
        before: None,
    }));
    // The conversation has the worker's card, and the worker a transcript of its own.
    let [worker] = history.workers.as_slice() else {
        panic!("{:?}", history.workers);
    };
    assert_eq!(worker.parent.as_deref(), Some(session.as_str()));
    assert!(history.page.items.contains(&worker.id));
    let transcript: HostHistory = server.rpc(bot(BotRequest::History {
        session: worker.id.clone(),
        before: None,
    }));
    let work: Vec<BotWorkItem> = server.rpc(bot(BotRequest::Work {
        id: made.id.clone(),
        origin: None,
    }));
    assert_eq!(work.len(), 1, "{work:?}");
    assert_eq!(work[0].status, BotWorkStatus::Done);
    assert_eq!(work[0].agent.as_deref(), Some("claude"));
    assert!(work[0].reports[0].body.contains("WORKERDONE"), "{work:?}");
    // The worker ran in a worktree of its own, outside the project's checkout.
    let items = transcript.page.items;
    let worktrees = home
        .canonicalize()
        .unwrap()
        .join(".lynx-server/bots/worktrees");
    let expected = format!("WORKERDONE in {}/", worktrees.display());
    assert!(items.contains(&expected), "{items}");

    // A worker's permission and its question wait for the person, who answers them.
    let _: Value = server.rpc(bot(BotRequest::Send {
        session: session.clone(),
        text: "permitstaff".into(),
        images: Vec::new(),
        plan: false,
        capture: false,
        setup: HostSetup {
            desktop_projects: Vec::new(),
            desktop_accounts: Vec::new(),
            orchestration: true,
            projects: vec![HostProject {
                id: "p1".into(),
                name: "project".into(),
                path: project.clone(),
            }],
            peers: Vec::new(),
        },
    }));
    // Of the events up to the one wanted, the session of the worker that said it.
    let asked =
        |server: &mut Server, cursor: &mut LogCursor, wanted: &dyn Fn(&ChatEvent) -> bool| {
            for _ in 0..200 {
                let events: HostEvents = server.rpc(bot(BotRequest::Events {
                    epoch: Some(cursor.epoch),
                    after: cursor.seq,
                    wait_ms: 100,
                }));
                *cursor = events.cursor;
                for item in events.items {
                    if let HostUpdate::Event { event } = item.update
                        && wanted(&event)
                    {
                        assert_eq!(item.parent.as_deref(), Some(session.as_str()));
                        return (item.session, event);
                    }
                }
            }
            panic!("the worker never asked");
        };
    let waiting = |server: &mut Server| {
        let bots: Vec<HostBot> = server.rpc(bot(BotRequest::List));
        bots[0].waiting.clone()
    };
    let (worker, event) = asked(&mut server, &mut cursor, &|event| {
        matches!(event, ChatEvent::Permission { .. })
    });
    let ChatEvent::Permission { id, choices, .. } = event else {
        unreachable!()
    };
    assert_eq!(waiting(&mut server), std::slice::from_ref(&session));
    let bots: Vec<HostBot> = server.rpc(bot(BotRequest::List));
    assert_eq!(bots[0].asking_workers, std::slice::from_ref(&worker));
    let open: HostHistory = server.rpc(bot(BotRequest::History {
        session: worker.clone(),
        before: None,
    }));
    assert!(
        open.pending
            .iter()
            .any(|event| matches!(event, ChatEvent::Permission { .. })),
        "{:?}",
        open.pending
    );
    let work: Vec<BotWorkItem> = server.rpc(bot(BotRequest::Work {
        id: made.id.clone(),
        origin: None,
    }));
    assert!(
        work.iter()
            .any(|item| item.status == BotWorkStatus::NeedsYou),
        "{work:?}"
    );
    let _: Value = server.rpc(bot(BotRequest::Answer {
        session: worker,
        permission: id,
        choice: choices[0].id.clone(),
    }));
    let (worker, event) = asked(&mut server, &mut cursor, &|event| {
        matches!(event, ChatEvent::Question { .. })
    });
    let ChatEvent::Question { id, .. } = event else {
        unreachable!()
    };
    let _: Value = server.rpc(bot(BotRequest::Reply {
        session: worker,
        question: id,
        answers: vec![vec!["A".into()]],
    }));
    let said = std::cell::RefCell::new(String::new());
    events_until(&mut server, &mut cursor, |update| {
        if let HostUpdate::Event {
            event: ChatEvent::Message { text },
        } = update
        {
            said.borrow_mut().push_str(text);
        }
        said.borrow().contains("the worker was answered") && turn_ended(update)
    });
    assert!(
        said.borrow().contains("PERMITDONE allow allow"),
        "{}",
        said.borrow()
    );
    assert!(waiting(&mut server).is_empty());

    // The person opens the first worker, done long ago, and writes to it.
    let first = history.workers[0].id.clone();
    let _: Value = server.rpc(bot(BotRequest::Send {
        session: first.clone(),
        text: "WORKERTASK again".into(),
        images: Vec::new(),
        plan: false,
        capture: false,
        setup: Default::default(),
    }));
    // Its events name the conversation that started it, which is how the desktop follows them.
    let answered = (0..200).any(|_| {
        let events: HostEvents = server.rpc(bot(BotRequest::Events {
            epoch: Some(cursor.epoch),
            after: cursor.seq,
            wait_ms: 100,
        }));
        cursor = events.cursor;
        events.items.iter().any(|item| {
            let ended = matches!(
                item.update,
                HostUpdate::Event {
                    event: ChatEvent::TurnEnded { .. }
                }
            );
            ended && item.session == first && item.parent.as_deref() == Some(session.as_str())
        })
    });
    assert!(answered, "the worker never answered");
    let again: HostHistory = server.rpc(bot(BotRequest::History {
        session: first,
        before: None,
    }));
    assert!(again.page.items.contains("WORKERTASK again"));
    assert_eq!(again.page.items.matches("WORKERDONE in").count(), 2);
}

#[test]
fn bots_of_a_host_write_to_each_other_in_private() {
    use std::os::unix::fs::PermissionsExt;
    let guard = RetireBots(tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (journal, home) = (guard.0.path(), guard.1.path());
    fs::create_dir(home.join("bin")).unwrap();
    let claude = home.join("bin/claude");
    fs::write(&claude, FAKE_CLAUDE).unwrap();
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(home.join(".profile"), "PATH=\"$HOME/bin:$PATH\"\n").unwrap();
    let mut server = Server::start_configured(journal, Some(home), |command| {
        command
            .env("SHELL", "/bin/sh")
            .env("LYNX_BIN", env!("CARGO_BIN_EXE_lynx-server"));
    });
    server.hello();
    for name in ["Bia", "Leo"] {
        let _: BotSummary = server.rpc(bot(BotRequest::Create {
            bot: NewBot {
                name: name.into(),
                color: "sky".into(),
                face: None,
                provider: "claude".into(),
                model: None,
                instructions: "Help.".into(),
                team: None,
            },
        }));
    }
    let history = |server: &mut Server, session: &str| -> HostHistory {
        server.rpc(bot(BotRequest::History {
            session: session.into(),
            before: None,
        }))
    };
    let mut cursor = history(&mut server, "bot:bia:main").cursor;
    let _: Value = server.rpc(bot(BotRequest::Send {
        session: "bot:bia:main".into(),
        text: "tellleo".into(),
        images: Vec::new(),
        plan: false,
        capture: false,
        setup: Default::default(),
    }));
    let said = std::cell::RefCell::new(String::new());
    let seen = events_until(&mut server, &mut cursor, |update| {
        if let HostUpdate::Event {
            event: ChatEvent::Message { text },
        } = update
        {
            said.borrow_mut().push_str(text);
        }
        said.borrow().contains("private answer got") && turn_ended(update)
    });
    assert!(said.borrow().contains("bot_message 0"), "{}", said.borrow());
    assert!(seen.iter().any(|update| matches!(
        update,
        HostUpdate::Event { event: ChatEvent::Private { peer, sent: true, .. } } if peer == "leo"
    )));
    let pair = history(&mut server, "channel:dm.bia.leo").page.items;
    assert!(pair.contains("PRIVATEHI"), "{pair}");
    assert!(pair.contains("Leo here"), "{pair}");
    // Only the bots write there.
    let refused = server.answered(
        uuid::Uuid::new_v4(),
        bot(BotRequest::Send {
            session: "channel:dm.bia.leo".into(),
            text: "hi".into(),
            images: Vec::new(),
            plan: false,
            capture: false,
            setup: Default::default(),
        }),
    );
    assert!(refused.is_err(), "{refused:?}");
    let private: HostPrivate = server.rpc(bot(BotRequest::Private));
    assert!(private.stopped.is_empty() && private.waiting.is_empty());

    // Deleting a bot takes its private conversations.
    let _: Value = server.rpc(bot(BotRequest::Delete { id: "leo".into() }));
    let gone = server.answered(
        uuid::Uuid::new_v4(),
        bot(BotRequest::History {
            session: "channel:dm.bia.leo".into(),
            before: None,
        }),
    );
    assert!(gone.is_err(), "{gone:?}");
}

#[test]
fn a_host_bot_asks_the_desktop_for_other_machines_and_serves_its_channels() {
    use std::os::unix::fs::PermissionsExt;
    let guard = RetireBots(tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (journal, home) = (guard.0.path(), guard.1.path());
    fs::create_dir(home.join("bin")).unwrap();
    let claude = home.join("bin/claude");
    fs::write(&claude, FAKE_CLAUDE).unwrap();
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(home.join(".profile"), "PATH=\"$HOME/bin:$PATH\"\n").unwrap();
    let connect = || {
        let mut server = Server::start_configured(journal, Some(home), |command| {
            command
                .env("SHELL", "/bin/sh")
                .env("LYNX_BIN", env!("CARGO_BIN_EXE_lynx-server"));
        });
        server.hello();
        server
    };
    let mut server = connect();
    let _: BotSummary = server.rpc(bot(BotRequest::Create {
        bot: NewBot {
            name: "Bia".into(),
            color: "sky".into(),
            face: None,
            provider: "claude".into(),
            model: None,
            instructions: "Help.".into(),
            team: None,
        },
    }));
    let ask = |server: &mut Server, request: BridgeRequest| -> Value {
        server.rpc(bot(BotRequest::Bridge { request }))
    };
    let taken = |server: &mut Server| -> Vec<BridgeItem> {
        serde_json::from_value(ask(server, BridgeRequest::Take)).unwrap()
    };
    let history = |server: &mut Server, session: &str| -> HostHistory {
        server.rpc(bot(BotRequest::History {
            session: session.into(),
            before: None,
        }))
    };
    let mut cursor = history(&mut server, "bot:bia:main").cursor;
    let _: Value = server.rpc(bot(BotRequest::Send {
        session: "bot:bia:main".into(),
        text: "tellada".into(),
        images: Vec::new(),
        plan: false,
        capture: false,
        setup: HostSetup {
            desktop_projects: Vec::new(),
            desktop_accounts: Vec::new(),
            peers: vec![HostPeer {
                id: "ada@desktop".into(),
                name: "Ada".into(),
            }],
            ..Default::default()
        },
    }));
    let ended = |update: &HostUpdate| {
        matches!(
            update,
            HostUpdate::Event {
                event: ChatEvent::TurnEnded { .. }
            }
        )
    };
    let seen = events_until(&mut server, &mut cursor, ended);
    let said = text_of(&seen);
    assert!(said.contains("Ada (id: ada@desktop)"), "{said}");
    assert!(said.contains("bot_message 0"), "{said}");
    assert!(
        seen.iter()
            .any(|update| matches!(update, HostUpdate::Bridge))
    );

    // It waits on disk: a new daemon still has it.
    let _: bool = server.rpc(bot(BotRequest::Retire));
    let mut server = connect();
    let items = taken(&mut server);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].session, "bot:bia:main");
    assert_eq!(items[0].kind, "message");
    assert_eq!(items[0].payload["to"], "ada@desktop");

    // Done takes it and hands the note to who asked, once.
    let answered = |server: &mut Server, request: BridgeRequest| {
        let mut cursor = history(server, "bot:bia:main").cursor;
        ask(server, request);
        let seen = events_until(server, &mut cursor, ended);
        assert!(text_of(&seen).contains("private answer got"));
    };
    let note = "Mensagem privada de outro bot: oi".to_owned();
    let done = BridgeRequest::Done {
        id: items[0].id.clone(),
        note: Some(note.clone()),
    };
    answered(&mut server, done.clone());
    assert!(taken(&mut server).is_empty());
    ask(&mut server, done);
    let deliver = BridgeRequest::Deliver {
        id: "d1".into(),
        session: "bot:bia:main".into(),
        note,
    };
    answered(&mut server, deliver.clone());
    let before = history(&mut server, "bot:bia:main").page.items;
    ask(&mut server, deliver);
    assert_eq!(history(&mut server, "bot:bia:main").page.items, before);

    // A project of the desktop is asked for and worked in there.
    ask(
        &mut server,
        BridgeRequest::Peers {
            peers: Vec::new(),
            projects: vec![HostPeer {
                id: "r1".into(),
                name: "site".into(),
            }],
            accounts: Vec::new(),
        },
    );
    for (tool, arguments) in [
        (
            "bot_request",
            serde_json::json!({ "kind": "project", "items": ["Site"], "reason": "r" }),
        ),
        (
            "bot_desktop_task",
            serde_json::json!({ "projectId": "r1", "task": "x" }),
        ),
        (
            "bot_start_command",
            serde_json::json!({ "projectId": "r1", "command": "ls" }),
        ),
        (
            "bot_desktop_worker",
            serde_json::json!({ "projectId": "r1", "memberId": "m1", "action": "read" }),
        ),
    ] {
        let said: Value = server.rpc(bot(BotRequest::Tool {
            session: "bot:bia:main".into(),
            tool: tool.into(),
            arguments,
        }));
        assert_eq!(said["isError"], false, "{said}");
    }
    let items = taken(&mut server);
    let kinds: Vec<&str> = items.iter().map(|item| item.kind.as_str()).collect();
    assert_eq!(kinds, ["access", "task", "command", "worker"]);
    assert!(items.iter().all(|item| item.payload["projectId"] == "r1"));
    for item in items {
        ask(
            &mut server,
            BridgeRequest::Done {
                id: item.id,
                note: None,
            },
        );
    }
    let image = BridgeRequest::Image {
        id: "i1".into(),
        session: "bot:bia:main".into(),
        name: "shot.png".into(),
        data: "iVBORw0KGgo=".into(),
    };
    ask(&mut server, image.clone());
    let shown = history(&mut server, "bot:bia:main").page.items;
    assert!(format!("{shown:?}").contains("shot.png"), "{shown:?}");
    ask(&mut server, image);
    assert_eq!(history(&mut server, "bot:bia:main").page.items, shown);

    // A member of a channel the desktop keeps speaks in a session of its own.
    let mut cursor = history(&mut server, "bot:bia:main").cursor;
    ask(
        &mut server,
        BridgeRequest::Turn {
            bot: "bia".into(),
            channel: "team".into(),
            whole: "Membros do canal: como Bia.".into(),
            fresh: "Membros do canal: como Bia.".into(),
            plan: false,
        },
    );
    let seen = events_until(&mut server, &mut cursor, ended);
    assert_eq!(text_of(&seen), "Bia here");
    let threads: Vec<HostThread> = server.rpc(bot(BotRequest::Threads { id: "bia".into() }));
    assert!(threads.iter().all(|thread| !thread.id.starts_with("ch-")));
    ask(
        &mut server,
        BridgeRequest::Leave {
            bot: "bia".into(),
            channel: "team".into(),
        },
    );
    assert!(!history(&mut server, "bot:bia:main").page.items.is_empty());
    let gone = server.answered(
        uuid::Uuid::new_v4(),
        bot(BotRequest::Bridge {
            request: BridgeRequest::Turn {
                bot: "bia".into(),
                channel: "../x".into(),
                whole: String::new(),
                fresh: String::new(),
                plan: false,
            },
        }),
    );
    assert!(gone.is_err(), "{gone:?}");
}

#[test]
fn stopping_or_deleting_a_bot_on_the_host_stops_its_workers() {
    use std::os::unix::fs::PermissionsExt;
    let guard = RetireBots(tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (journal, home) = (guard.0.path(), guard.1.path());
    fs::create_dir(home.join("bin")).unwrap();
    let claude = home.join("bin/claude");
    fs::write(&claude, FAKE_CLAUDE).unwrap();
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(home.join(".profile"), "PATH=\"$HOME/bin:$PATH\"\n").unwrap();
    let project = home.join("project");
    fs::create_dir(&project).unwrap();
    for args in [
        &["init", "-q"][..],
        &["commit", "-q", "--allow-empty", "-m", "first"],
    ] {
        let done = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .current_dir(&project)
            .status()
            .unwrap();
        assert!(done.success(), "git {args:?}");
    }
    let project = project.canonicalize().unwrap().display().to_string();
    let mut server = Server::start_configured(journal, Some(home), |command| {
        command
            .env("SHELL", "/bin/sh")
            .env("LYNX_BIN", env!("CARGO_BIN_EXE_lynx-server"));
    });
    server.hello();
    let made: BotSummary = server.rpc(bot(BotRequest::Create {
        bot: NewBot {
            name: "Bia".into(),
            color: "sky".into(),
            face: None,
            provider: "claude".into(),
            model: None,
            instructions: "Be Bia.".into(),
            team: None,
        },
    }));
    grant_project(home, &made.id);
    let session = format!("bot:{}:main", made.id);
    let before: HostHistory = server.rpc(bot(BotRequest::History {
        session: session.clone(),
        before: None,
    }));
    let mut cursor = before.cursor;
    let lingering = home.join("lingering");
    // Starts a worker that stays, and returns its process once the bot's own turn is over.
    let linger = |server: &mut Server, cursor: &mut LogCursor, session: &str| -> String {
        let _ = fs::remove_file(&lingering);
        let _: Value = server.rpc(bot(BotRequest::Send {
            session: session.into(),
            text: "linger".into(),
            images: Vec::new(),
            plan: false,
            capture: false,
            setup: HostSetup {
                desktop_projects: Vec::new(),
                desktop_accounts: Vec::new(),
                orchestration: true,
                projects: vec![HostProject {
                    id: "p1".into(),
                    name: "project".into(),
                    path: project.clone(),
                }],
                peers: Vec::new(),
            },
        }));
        let seen = events_until(server, cursor, |update| {
            matches!(
                update,
                HostUpdate::Event {
                    event: ChatEvent::TurnEnded { .. }
                }
            )
        });
        assert!(
            seen.iter().any(|update| matches!(
                update,
                HostUpdate::Event { event: ChatEvent::Background { tasks } } if tasks == &["Linger"]
            )),
            "{}",
            text_of(&seen)
        );
        for _ in 0..200 {
            if let Ok(pid) = fs::read_to_string(&lingering)
                && !pid.is_empty()
            {
                return pid;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("no worker started");
    };
    let gone = |pid: &str| {
        (0..200).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            !std::path::Path::new("/proc").join(pid).exists()
        })
    };

    let worker = linger(&mut server, &mut cursor, &session);
    // A desktop that opens the conversation now is told a worker runs.
    let now: HostHistory = server.rpc(bot(BotRequest::History {
        session: session.clone(),
        before: None,
    }));
    assert!(matches!(
        now.pending.as_slice(),
        [ChatEvent::Background { .. }]
    ));
    let _: Value = server.rpc(bot(BotRequest::Cancel {
        session: session.clone(),
    }));
    assert!(gone(&worker), "Stop left the worker running");
    events_until(&mut server, &mut cursor, |update| {
        matches!(
            update,
            HostUpdate::Event { event: ChatEvent::Background { tasks } } if tasks.is_empty()
        )
    });

    // A second bot, so its member has a name of its own.
    let another = |server: &mut Server, name: &str| -> String {
        let made: BotSummary = server.rpc(bot(BotRequest::Create {
            bot: NewBot {
                name: name.into(),
                color: "sky".into(),
                face: None,
                provider: "claude".into(),
                model: None,
                instructions: "Work.".into(),
                team: None,
            },
        }));
        grant_project(home, &made.id);
        made.id
    };
    let other = another(&mut server, "Caio");
    let session = format!("bot:{other}:main");
    let before: HostHistory = server.rpc(bot(BotRequest::History {
        session: session.clone(),
        before: None,
    }));
    let worker = linger(&mut server, &mut { before.cursor }, &session);
    // One worker stopped by itself, as its card and the Work view do.
    let work: Vec<BotWorkItem> = server.rpc(bot(BotRequest::Work {
        id: other.clone(),
        origin: None,
    }));
    let _: Value = server.rpc(bot(BotRequest::StopWorker {
        session: session.clone(),
        member: work[0].member_id.clone(),
    }));
    assert!(gone(&worker), "Stop worker left the worker running");
    let work: Vec<BotWorkItem> = server.rpc(bot(BotRequest::Work {
        id: other.clone(),
        origin: None,
    }));
    assert_eq!(work[0].status, BotWorkStatus::Stopped, "{work:?}");

    let other = another(&mut server, "Duda");
    let session = format!("bot:{other}:main");
    let before: HostHistory = server.rpc(bot(BotRequest::History {
        session: session.clone(),
        before: None,
    }));
    let worker = linger(&mut server, &mut { before.cursor }, &session);
    let _: Value = server.rpc(bot(BotRequest::Delete { id: other }));
    assert!(gone(&worker), "Delete left the worker running");
}

/// Kills the host's daemon, which outlives its server by design.
struct KillDaemon(std::path::PathBuf);

impl KillDaemon {
    fn kill(&self) -> bool {
        Command::new("pkill")
            .args(["-9", "-f"])
            .arg(format!(
                "bot-daemon {}",
                self.0.join(".lynx-server/bots").display()
            ))
            .status()
            .unwrap()
            .success()
    }
}

impl Drop for KillDaemon {
    fn drop(&mut self) {
        self.kill();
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
    let daemon = KillDaemon(home.path().to_path_buf());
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
case "$prompt" in *control_request*) continue;; esac
echo '{"type":"stream_event","parent_tool_use_id":null,"event":{"delta":{"type":"text_delta","text":"before"}}}'
while [ -d "$HOME" ] && [ ! -e "$HOME/go" ]; do sleep 0.05; done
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
            instructions: None,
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
    let again = ChatCommand {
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
            instructions: None,
        },
    };
    second.send(1, Message::ChatCommand(Box::new(again.clone())));
    chat_until(&mut second, text("before"));
    assert!(daemon.kill());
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
    // The host started over, and a command it had already taken is not run again.
    second.send(2, Message::ChatCommand(Box::new(again.clone())));
    thread::sleep(Duration::from_millis(500));
    assert_eq!(
        fs::read_to_string(home.path().join("starts")).unwrap(),
        "started\n"
    );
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

/// A `codex app-server` that answers each turn with where it runs and how its thread was opened.
const FAKE_CODEX: &str = r#"#!/bin/sh
read -r initialize
echo '{"id":1,"result":{}}'
read -r initialized
read -r open
case "$open" in *thread/resume*) how=resumed ;; *) how=fresh ;; esac
echo '{"id":2,"result":{"thread":{"id":"th"}}}'
while read -r turn; do
echo '{"method":"item/agentMessage/delta","params":{"threadId":"th","delta":"'"$how in $PWD"'"}}'
echo '{"method":"turn/completed","params":{"threadId":"th","turn":{"status":"completed"}}}'
done
"#;

#[test]
fn a_chat_on_the_host_runs_a_worker_and_hands_back_its_report() {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    let _daemon = KillDaemon(home.path().to_path_buf());
    let journal = tempfile::tempdir().unwrap();
    let bin = home.path().join("bin");
    fs::create_dir(&bin).unwrap();
    // The coordinator runs the Lynx tools as an agent does.
    let claude = format!(
        r#"#!/bin/sh
lynx() {{ "{exe}" --cli "$@" >>"$HOME/tools" 2>&1; }}
read -r init
echo '{{"type":"control_response","response":{{"subtype":"success","request_id":"initialize"}}}}'
while read -r prompt; do
case "$prompt" in *control_request*) continue;; esac
case "$prompt" in
*ZZDELEGATE*)
  lynx lynx_member_add '{{"role":"Counter","task":"count the files"}}'
  lynx lynx_worker_start '{{"memberId":"Counter","agent":"codex","worktree":"new"}}'
  text=delegated ;;
*ZZAGAIN*)
  lynx lynx_assign '{{"memberId":"Counter","task":"count them again"}}'
  lynx lynx_worker_start '{{"memberId":"Counter","agent":"codex","worktree":"current","restore":true}}'
  text=delegated ;;
*) text=noted ;;
esac
echo '{{"type":"stream_event","parent_tool_use_id":null,"event":{{"delta":{{"type":"text_delta","text":"'"$text"'"}}}}}}'
echo '{{"type":"result","is_error":false,"session_id":"c1"}}'
done
"#,
        exe = env!("CARGO_BIN_EXE_lynx-server"),
    );
    for (name, script) in [("claude", claude.as_str()), ("codex", FAKE_CODEX)] {
        let path = bin.join(name);
        fs::write(&path, script).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    fs::write(
        home.path().join(".profile"),
        format!("PATH=\"{}:$PATH\"\n", bin.display()),
    )
    .unwrap();
    let project = home.path().join("project");
    fs::create_dir(&project).unwrap();
    git(&project, &["init", "-q"]);
    let commit = ["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q"];
    git(
        &project,
        &[&commit[..], &["--allow-empty", "-m", "first"]].concat(),
    );
    let connect = |after_seq| {
        let mut server = Server::start_configured(journal.path(), Some(home.path()), |command| {
            command.env("SHELL", "/bin/sh");
        });
        server.hello();
        server.send(
            1,
            Message::ChatAttach {
                session: "chat-2".into(),
                after_seq,
            },
        );
        server
    };
    let command = |action| {
        Message::ChatCommand(Box::new(ChatCommand {
            target: None,
            id: uuid::Uuid::new_v4(),
            action,
        }))
    };
    let send = |text: &str| {
        command(ChatAction::Send {
            worktree: project.to_string_lossy().into_owned(),
            agent: ChatAgent::Claude,
            orchestration: true,
            choice: ChatChoice::default(),
            resume: None,
            text: text.into(),
            images: Vec::new(),
            instructions: None,
        })
    };
    let tools = || fs::read_to_string(home.path().join("tools")).unwrap_or_default();

    // The report is handed to the coordinator and answered with no desktop attached.
    let mut server = connect(0);
    server.send(1, send("ZZDELEGATE"));
    while !matches!(
        server.reply().body,
        Message::Event(ServerEvent::Chat { record }) if record.accepted.is_some()
    ) {}
    drop(server);
    let log = home.path().join(".lynx-server/chats/chat-2/events.jsonl");
    let deadline = Instant::now() + Duration::from_secs(20);
    while !fs::read_to_string(&log).is_ok_and(|log| log.contains("noted")) {
        assert!(Instant::now() < deadline, "no report:\n{}", tools());
        thread::sleep(Duration::from_millis(50));
    }

    // A desktop that comes back reads all of it, once.
    let mut server = connect(0);
    let follow = |server: &mut Server, reported: &mut Option<String>| {
        let (mut worker, mut said) = (None, String::new());
        loop {
            let Message::Event(ServerEvent::Chat { record }) = server.reply().body else {
                continue;
            };
            if let Some(started) = record.started {
                worker = Some(started.session);
            }
            if record.report.is_some() {
                *reported = record.report;
            } else if let Some(ChatEvent::Message { text }) = record.event {
                if record.worker.is_some() {
                    said.push_str(&text);
                } else if text == "noted" {
                    return (worker, said);
                }
            }
        }
    };
    let mut report = None;
    let (first, said) = follow(&mut server, &mut report);
    assert!(said.starts_with("fresh in "), "{said}\n{}", tools());
    assert!(said.contains("/.lynx-server/bots/worktrees/"), "{said}");
    assert!(report.unwrap().contains(&said));

    // Restoring takes up the worker's own conversation.
    server.send(1, send("ZZAGAIN"));
    let mut report = None;
    let (again, said) = follow(&mut server, &mut report);
    assert_eq!(again, first, "{}", tools());
    assert!(said.starts_with("resumed in "), "{said}");

    server.send(1, command(ChatAction::Close));
    let deadline = Instant::now() + Duration::from_secs(5);
    while home.path().join(".lynx-server/chats/chat-2").exists() {
        assert!(Instant::now() < deadline, "the closed chat was kept");
        thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_conversation_the_host_cannot_open_says_why() {
    let home = tempfile::tempdir().unwrap();
    let _daemon = KillDaemon(home.path().to_path_buf());
    let journal = tempfile::tempdir().unwrap();
    // A directory where the log belongs: it cannot be opened.
    fs::create_dir_all(home.path().join(".lynx-server/chats/chat-1/events.jsonl")).unwrap();
    let mut server = Server::start_configured(journal.path(), Some(home.path()), |command| {
        command.env("SHELL", "/bin/sh");
    });
    server.hello();
    server.send(
        1,
        Message::ChatAttach {
            session: "chat-1".into(),
            after_seq: 0,
        },
    );
    loop {
        if let Message::Event(ServerEvent::ChatUnavailable { message }) = server.reply().body {
            assert!(!message.is_empty());
            break;
        }
    }
}

/// A home whose login shell finds `script` as `claude`.
fn home_with_claude(script: &str) -> tempfile::TempDir {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    let bin = home.path().join("bin");
    fs::create_dir(&bin).unwrap();
    fs::write(bin.join("claude"), script).unwrap();
    fs::set_permissions(bin.join("claude"), fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("PATH=\"{}:$PATH\"\n", bin.display());
    fs::write(home.path().join(".profile"), path).unwrap();
    home
}

fn desktop(binary: &Path, journal: &Path, home: &Path) -> Server {
    let mut server = Server::start_binary(binary, journal, Some(home), |command| {
        command.env("SHELL", "/bin/sh");
    });
    server.hello();
    server
}

fn chat_command(server: &mut Server, action: ChatAction) -> uuid::Uuid {
    let id = uuid::Uuid::new_v4();
    server.send(
        1,
        Message::ChatCommand(Box::new(ChatCommand {
            target: None,
            id,
            action,
        })),
    );
    id
}

fn attach_chat(server: &mut Server, session: &str, after_seq: u64) {
    server.send(
        1,
        Message::ChatAttach {
            session: session.into(),
            after_seq,
        },
    );
}

fn say(home: &Path, text: &str) -> ChatAction {
    ChatAction::Send {
        worktree: home.to_string_lossy().into_owned(),
        agent: ChatAgent::Claude,
        orchestration: false,
        choice: ChatChoice::default(),
        resume: None,
        text: text.into(),
        images: Vec::new(),
        instructions: None,
    }
}

#[test]
fn the_first_of_two_desktops_to_answer_a_permission_wins() {
    let home = home_with_claude(
        r#"#!/bin/sh
read -r init
echo '{"type":"control_response","response":{"subtype":"success","request_id":"initialize"}}'
read -r prompt
echo '{"type":"control_request","request_id":"r1","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"ls"}}}'
read -r answer
echo "$answer" >> "$HOME/answers"
while [ -d "$HOME" ] && [ ! -e "$HOME/go" ]; do sleep 0.05; done
echo '{"type":"result","is_error":false}'
while read -r more; do echo "$more" >> "$HOME/answers"; done
"#,
    );
    let _daemon = KillDaemon(home.path().to_path_buf());
    let journal = tempfile::tempdir().unwrap();
    let binary = Path::new(env!("CARGO_BIN_EXE_lynx-server"));
    let mut first = desktop(binary, journal.path(), home.path());
    let mut second = desktop(binary, journal.path(), home.path());
    attach_chat(&mut first, "chat-2", 0);
    chat_command(&mut first, say(home.path(), "go"));
    attach_chat(&mut second, "chat-2", 0);
    let asked = |event: &ChatEvent| matches!(event, ChatEvent::Permission { .. });
    let (_, events) = chat_until(&mut first, asked);
    chat_until(&mut second, asked);
    let Some(ChatEvent::Permission { id, .. }) = events.last() else {
        unreachable!()
    };
    let answer = |choice: &str| ChatAction::Answer {
        permission: *id,
        choice: choice.into(),
    };
    chat_command(&mut first, answer("allow"));
    let deadline = Instant::now() + Duration::from_secs(10);
    while !home.path().join("answers").exists() {
        assert!(Instant::now() < deadline, "the agent was not answered");
        thread::sleep(Duration::from_millis(20));
    }
    let late = chat_command(&mut second, answer("deny"));
    // The host records the late command, then whatever it did with it.
    loop {
        let Message::Event(ServerEvent::Chat { record }) = second.reply().body else {
            continue;
        };
        if record.accepted == Some(late) {
            break;
        }
    }
    thread::sleep(Duration::from_millis(300));
    fs::write(home.path().join("go"), "").unwrap();
    let ended = |event: &ChatEvent| matches!(event, ChatEvent::TurnEnded { .. });
    for server in [&mut first, &mut second] {
        let (_, events) = chat_until(server, ended);
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, ChatEvent::Failed { .. })),
            "the late answer failed the turn: {events:?}"
        );
    }
    let answers = fs::read_to_string(home.path().join("answers")).unwrap();
    // The agent is also asked how full its context is; only answers to the card count.
    assert_eq!(answers.matches(r#""behavior""#).count(), 1, "{answers}");
    assert!(answers.contains(r#""behavior":"allow""#), "{answers}");
}

/// The program of the host's running daemon.
fn daemon_program(home: &Path) -> std::path::PathBuf {
    let output = Command::new("pgrep")
        .args([
            "-f",
            &format!("bot-daemon {}", home.join(".lynx-server/bots").display()),
        ])
        .output()
        .unwrap();
    let pids = String::from_utf8(output.stdout).unwrap();
    let mut pids = pids.split_whitespace();
    let pid = pids.next().expect("a daemon");
    assert_eq!(pids.next(), None, "two daemons");
    fs::read_link(format!("/proc/{pid}/exe")).unwrap()
}

#[test]
fn an_update_lets_the_running_turn_end_on_the_old_version() {
    let home = home_with_claude(
        r#"#!/bin/sh
echo started >> "$HOME/starts"
read -r init
echo '{"type":"control_response","response":{"subtype":"success","request_id":"initialize"}}'
while read -r prompt; do
case "$prompt" in *control_request*) continue;; esac
echo '{"type":"stream_event","parent_tool_use_id":null,"event":{"delta":{"type":"text_delta","text":"before"}}}'
while [ -d "$HOME" ] && [ ! -e "$HOME/go" ]; do sleep 0.05; done
echo '{"type":"stream_event","parent_tool_use_id":null,"event":{"delta":{"type":"text_delta","text":"after"}}}'
echo '{"type":"result","is_error":false}'
done
"#,
    );
    let _daemon = KillDaemon(home.path().to_path_buf());
    let journal = tempfile::tempdir().unwrap();
    // Two installs side by side, as the app leaves them.
    let install = |version: &str| {
        let dir = home.path().join(version);
        fs::create_dir(&dir).unwrap();
        fs::copy(env!("CARGO_BIN_EXE_lynx-server"), dir.join("lynx-server")).unwrap();
        dir.canonicalize().unwrap().join("lynx-server")
    };
    let old = install("old");
    thread::sleep(Duration::from_millis(20));
    let new = install("new");
    let text = |wanted: &'static str| move |event: &ChatEvent| matches!(event, ChatEvent::Message { text } if text == wanted);
    let ended = |event: &ChatEvent| matches!(event, ChatEvent::TurnEnded { .. });

    let mut before = desktop(&old, journal.path(), home.path());
    attach_chat(&mut before, "chat-3", 0);
    chat_command(&mut before, say(home.path(), "go"));
    chat_until(&mut before, text("before"));
    drop(before);

    let mut updated = desktop(&new, journal.path(), home.path());
    attach_chat(&mut updated, "chat-3", 0);
    chat_until(&mut updated, text("before"));
    assert_eq!(daemon_program(home.path()), old);
    fs::write(home.path().join("go"), "").unwrap();
    let (seen, events) = chat_until(&mut updated, ended);
    assert!(events.iter().any(text("after")));
    drop(updated);

    // With nothing left running, the next connection brings the new version up, also when many
    // conversations come back at once: none of them may be turned away.
    let mut crowd = desktop(&new, journal.path(), home.path());
    for channel in 10..20 {
        crowd.send(
            channel,
            Message::ChatAttach {
                session: format!("crowd-{channel}"),
                after_seq: 0,
            },
        );
        crowd.send(
            channel,
            Message::ChatCommand(Box::new(ChatCommand {
                target: None,
                id: uuid::Uuid::new_v4(),
                action: say(home.path(), "go"),
            })),
        );
    }
    let mut answered = std::collections::HashSet::new();
    while answered.len() < 10 {
        let frame = crowd.reply();
        match frame.body {
            Message::Event(ServerEvent::Chat { record }) => {
                if record.event.as_ref().is_some_and(ended) {
                    answered.insert(frame.channel);
                }
            }
            _ => panic!("channel {} was turned away", frame.channel),
        }
    }
    assert_eq!(daemon_program(home.path()), new);
    drop(crowd);

    let mut next = desktop(&new, journal.path(), home.path());
    attach_chat(&mut next, "chat-3", seen);
    chat_command(&mut next, say(home.path(), "again"));
    let (_, events) = chat_until(&mut next, ended);
    assert_eq!(daemon_program(home.path()), new);
    assert_eq!(
        events.iter().filter(|event| text("before")(event)).count(),
        1
    );
    assert_eq!(
        fs::read_to_string(home.path().join("starts")).unwrap(),
        // The first turn's process, the ten that came back together, and this one resumed.
        "started\n".repeat(12)
    );
}

#[test]
fn typing_in_a_host_terminal_waits_for_nothing_and_a_restarted_host_runs_nothing_again() {
    let journal = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let mut server = Server::start_home(journal.path(), Some(home.path()));
    server.hello();
    let _: Value = server.rpc(Request::TerminalCreate {
        session: "term-typing".into(),
        cwd: home.path().to_str().unwrap().into(),
        program: "/bin/cat".into(),
        args: Vec::new(),
        env: Vec::new(),
        startup: None,
        cols: 80,
        rows: 24,
    });
    let attach = Message::TerminalAttach {
        session: "term-typing".into(),
        after_seq: 0,
        cols: 80,
        rows: 24,
    };
    server.send(
        3,
        Message::TerminalAttach {
            session: "term-typing".into(),
            after_seq: 0,
            cols: 80,
            rows: 24,
        },
    );
    // The attach is answered before anything is typed.
    server.reply();
    thread::sleep(Duration::from_millis(200));
    let mut echoes: Vec<Duration> = (0..30)
        .map(|n| {
            thread::sleep(Duration::from_millis(40 + (n * 17) % 60));
            let typed = Instant::now();
            server.send(3, Message::TerminalWrite { data: "~".into() });
            loop {
                let frame = server.reply();
                if let Message::Event(ServerEvent::TerminalOutput { data, .. }) = frame.body
                    && data.contains('~')
                {
                    return typed.elapsed();
                }
            }
        })
        .collect();
    echoes.sort();
    // Loose for a busy machine; polling for input used to put the median near 25 ms.
    assert!(echoes[15] < Duration::from_millis(15), "{echoes:?}");

    let daemon = home
        .path()
        .join(".lynx-server/daemon")
        .join(format!("pty-v{}", lynx_pty_daemon::server::PROTOCOL));
    let killed = Command::new("pkill")
        .args(["-9", "-f", &format!("pty-daemon {}", daemon.display())])
        .status()
        .unwrap();
    assert!(killed.success());
    drop(server);

    let mut server = Server::start_home(journal.path(), Some(home.path()));
    server.hello();
    server.send(3, attach);
    loop {
        if let Message::Event(ServerEvent::TerminalError { .. }) = server.reply().body {
            break;
        }
    }
    let held: Vec<String> = server.rpc(Request::TerminalList);
    assert!(held.is_empty(), "the host brought back {held:?}");
    if let Ok(mut client) = lynx_pty_daemon::client::Client::connect(&daemon) {
        let _ = client.send(&lynx_pty_daemon::message::Request::Shutdown);
    }
}

#[test]
fn a_terminal_takes_the_size_of_the_desktop_that_is_typing() {
    let journal = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let mut first = Server::start_home(journal.path(), Some(home.path()));
    first.hello();
    let _: Value = first.rpc(Request::TerminalCreate {
        session: "term-size".into(),
        cwd: home.path().to_str().unwrap().into(),
        program: "/bin/sh".into(),
        args: Vec::new(),
        env: Vec::new(),
        startup: None,
        cols: 80,
        rows: 24,
    });
    let mut second = Server::start_home(journal.path(), Some(home.path()));
    second.hello();
    let attach = |server: &mut Server, cols, rows| {
        server.send(
            3,
            Message::TerminalAttach {
                session: "term-size".into(),
                after_seq: 0,
                cols,
                rows,
            },
        );
        server.reply();
        thread::sleep(Duration::from_millis(200));
    };
    let size_after_typing = |server: &mut Server, wanted: &str| {
        server.send(
            3,
            Message::TerminalWrite {
                data: "stty size\n".into(),
            },
        );
        let mut seen = String::new();
        while !seen.contains(wanted) {
            if let Message::Event(ServerEvent::TerminalOutput { data, .. }) = server.reply().body {
                seen.push_str(&data);
            }
        }
    };
    attach(&mut first, 80, 24);
    attach(&mut second, 120, 40);
    size_after_typing(&mut first, "24 80");
    size_after_typing(&mut second, "40 120");
    let daemon = home
        .path()
        .join(".lynx-server/daemon")
        .join(format!("pty-v{}", lynx_pty_daemon::server::PROTOCOL));
    if let Ok(mut client) = lynx_pty_daemon::client::Client::connect(&daemon) {
        let _ = client.send(&lynx_pty_daemon::message::Request::Shutdown);
    }
}

/// As if the person had already let `bot` into the project `p1`.
#[test]
fn a_hosts_trigger_waits_for_the_desktops_accounts_and_changes_code_in_a_conversation() {
    use std::os::unix::fs::PermissionsExt;
    let guard = RetireBots(tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (journal, home) = (guard.0.path(), guard.1.path());
    fs::create_dir(home.join("bin")).unwrap();
    for (name, text) in [("claude", FAKE_CLAUDE), ("gh", "#!/bin/sh\necho write\n")] {
        fs::write(home.join("bin").join(name), text).unwrap();
        let mode = fs::Permissions::from_mode(0o755);
        fs::set_permissions(home.join("bin").join(name), mode).unwrap();
    }
    fs::write(home.join(".profile"), "PATH=\"$HOME/bin:$PATH\"\n").unwrap();
    let project = home.join("project");
    fs::create_dir(&project).unwrap();
    for args in [
        &["init", "-q"][..],
        &["commit", "-q", "--allow-empty", "-m", "first"],
        &["remote", "add", "origin", "https://github.com/acme/app.git"],
    ] {
        let done = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .current_dir(&project)
            .status()
            .unwrap();
        assert!(done.success(), "git {args:?}");
    }
    let port = free_port();
    let mut server = Server::start_configured(journal, Some(home), |command| {
        command
            .env("SHELL", "/bin/sh")
            .env("LYNX_BOT_WEBHOOK_PORT", port.to_string());
    });
    server.hello();
    let made: BotSummary = server.rpc(bot(BotRequest::Create {
        bot: NewBot {
            name: "Bia".into(),
            color: "sky".into(),
            face: None,
            provider: "claude".into(),
            model: None,
            instructions: "Be Bia.".into(),
            team: None,
        },
    }));
    let id = made.id;
    // The projects of the host arrive with a message.
    let _: Value = server.rpc(bot(BotRequest::Send {
        session: format!("bot:{id}:main"),
        text: "showkey".into(),
        images: Vec::new(),
        plan: false,
        capture: false,
        setup: HostSetup {
            projects: vec![HostProject {
                id: "p1".into(),
                name: "project".into(),
                path: project.canonicalize().unwrap().display().to_string(),
            }],
            ..Default::default()
        },
    }));
    let accounts = |server: &mut Server, accounts: Vec<String>| {
        let _: Value = server.rpc(bot(BotRequest::Bridge {
            request: BridgeRequest::Peers {
                peers: Vec::new(),
                projects: Vec::new(),
                accounts,
            },
        }));
    };
    accounts(&mut server, vec![id.clone()]);
    let connections = |server: &mut Server, request: ConnectionAction| -> Value {
        server.rpc(bot(BotRequest::Connections {
            id: id.clone(),
            request,
        }))
    };
    let triggers = |server: &mut Server, request: TriggerRequest| -> Value {
        server.rpc(bot(BotRequest::Triggers {
            id: id.clone(),
            request,
        }))
    };
    let created = connections(
        &mut server,
        ConnectionAction::Create {
            kind: ConnectionKind::GithubEvents,
            repo: "acme/app".into(),
            repository_id: String::new(),
            public_origin: String::new(),
        },
    );
    let secret = created["signingSecret"].as_str().unwrap().to_owned();
    let source = created["connections"][0]["id"].as_str().unwrap().to_owned();
    let url = created["connections"][0]["localUrl"]
        .as_str()
        .unwrap()
        .to_owned();
    connections(&mut server, ConnectionAction::Test { id: source.clone() });
    let id_of = source.clone();
    connections(
        &mut server,
        ConnectionAction::SetEnabled {
            id: id_of,
            enabled: true,
        },
    );
    let saved = triggers(
        &mut server,
        TriggerRequest::Save {
            id: None,
            config: Box::new(
                serde_json::from_value(serde_json::json!({
                    "name": "Fix", "sourceId": source,
                    "events": ["github.pull_request.opened"], "targetBranch": null,
                    "label": null, "ignoreDrafts": false, "instructions": "Fix it.",
                    "skill": null, "allowPublish": false, "checkProfile": null
                }))
                .unwrap(),
            ),
        },
    );
    let rule = saved["triggers"][0]["id"].as_str().unwrap().to_owned();
    triggers(
        &mut server,
        TriggerRequest::Enable {
            id: rule,
            enabled: true,
        },
    );
    deliver(&url, &secret, "d1", 1, "ana", 42);
    let status =
        |server: &mut Server| triggers(server, TriggerRequest::List)["runs"][0]["status"].clone();
    // No desktop is attached, and the bot's accounts are there.
    std::thread::sleep(std::time::Duration::from_secs(5));
    assert_eq!(status(&mut server), "queued");
    accounts(&mut server, Vec::new());
    assert!(
        (0..300).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            status(&mut server) == "succeeded"
        }),
        "the run did not finish"
    );
    let waiting: Vec<BridgeItem> = server.rpc(bot(BotRequest::Bridge {
        request: BridgeRequest::Take,
    }));
    let [item] = waiting.as_slice() else {
        panic!("{waiting:?}");
    };
    assert_eq!(item.kind, "triggered");
    let session = item.payload["session"].as_str().unwrap();
    assert!(session.starts_with("triggered-"), "{session}");
    let worktree = item.payload["worktree"].as_str().unwrap();
    assert!(Path::new(worktree).join(".git").exists(), "{worktree}");
    // The desktop follows it from the start: the task is there, said to it as a report is.
    attach_chat(&mut server, session, 0);
    loop {
        let Message::Event(ServerEvent::Chat { record }) = server.reply().body else {
            continue;
        };
        if let Some(text) = record.report {
            assert!(text.contains("<external-task>") && text.contains("fix the bug"));
            break;
        }
    }
}

fn grant_project(home: &std::path::Path, bot: &str) {
    let file = home.join(format!(".lynx-server/bots/bots/{bot}/bot.json"));
    let mut settings: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    settings["projects"] = serde_json::json!([{ "id": "p1", "name": "project" }]);
    fs::write(file, serde_json::to_vec(&settings).unwrap()).unwrap();
}

#[test]
fn a_bot_on_the_host_gets_skills_servers_and_the_projects_the_person_approves() {
    use std::os::unix::fs::PermissionsExt;
    let guard = RetireBots(tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (journal, home) = (guard.0.path(), guard.1.path());
    fs::create_dir(home.join("bin")).unwrap();
    let claude = home.join("bin/claude");
    fs::write(&claude, FAKE_CLAUDE).unwrap();
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(home.join(".profile"), "PATH=\"$HOME/bin:$PATH\"\n").unwrap();
    let project = home.join("project");
    fs::create_dir(&project).unwrap();
    for args in [
        &["init", "-q"][..],
        &["commit", "-q", "--allow-empty", "-m", "first"],
    ] {
        let done = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .current_dir(&project)
            .status()
            .unwrap();
        assert!(done.success(), "git {args:?}");
    }
    fs::write(project.join("shot.png"), b"\x89PNG\r\n\x1a\nrest").unwrap();
    let project = project.canonicalize().unwrap().display().to_string();
    let mut server = Server::start_configured(journal, Some(home), |command| {
        command
            .env("SHELL", "/bin/sh")
            .env("LYNX_BIN", env!("CARGO_BIN_EXE_lynx-server"));
    });
    server.hello();
    let made: BotSummary = server.rpc(bot(BotRequest::Create {
        bot: NewBot {
            name: "Bia".into(),
            color: "sky".into(),
            face: None,
            provider: "claude".into(),
            model: None,
            instructions: "Be Bia.".into(),
            team: None,
        },
    }));
    let manage = |request| {
        bot(BotRequest::Manage {
            id: made.id.clone(),
            request,
        })
    };

    let source = home.join("resumo");
    fs::create_dir(&source).unwrap();
    fs::write(
        source.join("SKILL.md"),
        "---\nname: resumo\ndescription: Resume\n---\nCorpo\n",
    )
    .unwrap();
    let reviewed = bot_skills::preview(&source).unwrap();
    let installed: Vec<ManagedBotSkill> = server.rpc(manage(ManageRequest::SkillInstall {
        package: bot_skills::pack(&source).unwrap(),
        name: reviewed.name.clone(),
        digest: reviewed.digest.clone(),
    }));
    assert_eq!(installed[0].name, "resumo");
    assert!(installed[0].enabled);

    let config = r#"{"mcpServers":{"crm":{"command":"crm","env":{"KEY":"s3cret-value"}}}}"#;
    let review: BotMcpReview = server.rpc(manage(ManageRequest::McpReview {
        config: config.into(),
    }));
    let servers: Vec<BotMcpServer> = server.rpc(manage(ManageRequest::McpAdd {
        config: config.into(),
        digest: review.digest,
    }));
    assert_eq!(servers[0].name, "crm");
    let rules: Vec<ServerRule> = server.rpc(manage(ManageRequest::McpSetRule {
        server: "crm".into(),
        mode: RuleMode::All,
        tools: Vec::new(),
    }));
    assert_eq!(rules[0].mode, RuleMode::All);
    let bots_dir = home.join(".lynx-server/bots");
    let mode = fs::metadata(bots_dir.join(format!("bots/{}/mcp.json", made.id)))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);

    let session = format!("bot:{}:main", made.id);
    let before: HostHistory = server.rpc(bot(BotRequest::History {
        session: session.clone(),
        before: None,
    }));
    let mut cursor = before.cursor;
    let _: Value = server.rpc(bot(BotRequest::Send {
        session: session.clone(),
        text: "askaccess".into(),
        images: Vec::new(),
        plan: false,
        capture: false,
        setup: HostSetup {
            desktop_projects: Vec::new(),
            desktop_accounts: Vec::new(),
            orchestration: true,
            projects: vec![HostProject {
                id: "p1".into(),
                name: "project".into(),
                path: project,
            }],
            peers: Vec::new(),
        },
    }));
    let ended = |update: &HostUpdate| {
        matches!(
            update,
            HostUpdate::Event {
                event: ChatEvent::TurnEnded { .. }
            }
        )
    };
    let said = text_of(&events_until(&mut server, &mut cursor, ended));
    assert!(said.contains("bot_request 0"), "{said}");
    assert!(said.contains("lynx_member_add 1"), "{said}");
    assert!(said.contains("bot_attach_image 1"), "{said}");
    // No desktop is attached to this host's browser.
    assert!(said.contains("browser_snapshot 1"), "{said}");
    // The protected server asks first, and its secret reached only the file the CLI reads.
    let settings = fs::read_to_string(
        bots_dir.join(format!("bots/{}/.run/main/claude-settings.json", made.id)),
    )
    .unwrap();
    assert!(settings.contains("mcp__crm"), "{settings}");
    assert!(!settings.contains("s3cret-value"), "{settings}");

    let asks: Vec<HostAsk> = server.rpc(manage(ManageRequest::Asks));
    assert_eq!(asks.len(), 1, "{asks:?}");
    let listed: Vec<HostBot> = server.rpc(bot(BotRequest::List));
    assert_eq!(listed[0].waiting, std::slice::from_ref(&session));
    let _: Value = server.rpc(manage(ManageRequest::Decide {
        ask: asks[0].id.clone(),
        approve: true,
        note: None,
    }));
    // Up to the end of that turn: one left unread would end the next wait before its answer.
    let said = std::cell::RefCell::new(String::new());
    events_until(&mut server, &mut cursor, |update| {
        if let HostUpdate::Event {
            event: ChatEvent::Message { text },
        } = update
        {
            said.borrow_mut().push_str(text);
        }
        said.borrow().contains("done looking") && ended(update)
    });
    let said = said.into_inner();
    assert!(said.contains("bot_attach_image 0"), "{said}");
    assert!(said.contains("lynx_member_add 0"), "{said}");
    let history: HostHistory = server.rpc(bot(BotRequest::History {
        session,
        before: None,
    }));
    assert!(
        history.page.items.contains("shot.png"),
        "{}",
        history.page.items
    );

    let impact: DeleteImpact = server.rpc(manage(ManageRequest::Impact));
    assert!(!impact.members.is_empty(), "{impact:?}");

    let grants: Vec<Value> = server.rpc(manage(ManageRequest::Revoke {
        project: "p1".into(),
    }));
    assert!(grants.is_empty());

    // Files: the documents are the host's, read and saved by the same rules as here.
    let file = BotHomeFile::Instructions;
    let read: Result<BotHomeDocument, BotHomeFailure> =
        server.rpc(manage(ManageRequest::HomeRead { file: file.clone() }));
    let read = read.expect("instructions");
    assert_eq!(read.text, "Be Bia.");
    let save = |text: &str| {
        manage(ManageRequest::HomeSave {
            file: file.clone(),
            expected: read.revision.clone(),
            text: text.into(),
        })
    };
    let saved: Result<BotHomeDocument, BotHomeFailure> = server.rpc(save("Be Beatriz."));
    assert_eq!(saved.expect("save").text, "Be Beatriz.");
    let stale: Result<BotHomeDocument, BotHomeFailure> = server.rpc(save("Older draft"));
    assert!(matches!(
        stale.expect_err("conflict").kind,
        BotHomeFailureKind::Conflict
    ));
    let index: Result<BotHomeIndex, BotHomeFailure> = server.rpc(manage(ManageRequest::HomeList));
    assert!(index.expect("index").reports.is_empty());

    // The server is started on the host, where this one does not exist.
    let probe: BotMcpProbe = server.rpc(manage(ManageRequest::McpProbe { name: "crm".into() }));
    assert!(matches!(probe, BotMcpProbe::Failed { .. }));

    let none: Option<String> = server.rpc(manage(ManageRequest::Identity { create: false }));
    let first: Option<String> = server.rpc(manage(ManageRequest::Identity { create: true }));
    let again: Option<String> = server.rpc(manage(ManageRequest::Identity { create: false }));
    assert!(none.is_none() && first.is_some());
    assert_eq!(first, again);
    // A configuration is only proposed: the card applies it.
    let session = format!("bot:{}:main", made.id);
    let _: Value = server.rpc(bot(BotRequest::Send {
        session,
        text: "configureme".into(),
        images: Vec::new(),
        plan: false,
        capture: false,
        setup: HostSetup::default(),
    }));
    let said = text_of(&events_until(&mut server, &mut cursor, ended));
    assert!(said.contains("bot_read_self 0"), "{said}");
    assert!(said.contains("bot_configure 0"), "{said}");
    let asks: Vec<HostAsk> = server.rpc(manage(ManageRequest::Asks));
    assert_eq!(asks[0].items, ["Be brief."]);
    let instructions = bots_dir.join(format!("bots/{}/INSTRUCTIONS.md", made.id));
    assert_ne!(fs::read_to_string(&instructions).unwrap(), "Be brief.");
    let _: Value = server.rpc(manage(ManageRequest::Decide {
        ask: asks[0].id.clone(),
        approve: true,
        note: None,
    }));
    assert_eq!(
        fs::read_to_string(&instructions).unwrap().trim(),
        "Be brief."
    );

    // The same, proposed from the desktop by the Lynx bot and approved there.
    let change = ConfigurationChange::UpdateInstructions {
        instructions: "Be kind.".into(),
    };
    let items: Vec<String> = server.rpc(manage(ManageRequest::Prepare {
        change: change.clone(),
    }));
    assert_eq!(items, ["Be kind."]);
    let _: String = server.rpc(manage(ManageRequest::Apply { change }));
    assert_eq!(
        fs::read_to_string(&instructions).unwrap().trim(),
        "Be kind."
    );

    // A review the desktop prepared waits on a card; only the desktop's answer settles it.
    let session = format!("bot:{}:main", made.id);
    let review = serde_json::json!({
        "repository": "o/r", "generation": "g", "review": {
            "number": 1, "revision": { "headSha": "a", "baseSha": "b" }, "draft": { "body": "ok" } },
    });
    let _: Value = server.rpc(bot(BotRequest::Tool {
        session,
        tool: "bot_github_prepare_review".into(),
        arguments: serde_json::json!({ "askId": "r1", "review": review }),
    }));
    let asks: Vec<HostAsk> = server.rpc(manage(ManageRequest::Asks));
    assert!(asks[0].github_review.is_some());
    let _: Value = server.rpc(manage(ManageRequest::Decide {
        ask: "r1".into(),
        approve: true,
        note: Some("GitHub review posted: url".into()),
    }));
    let asks: Vec<HostAsk> = server.rpc(manage(ManageRequest::Asks));
    assert!(asks.is_empty());
}

#[test]
fn a_host_bots_command_outlives_the_desktop_and_wakes_it_and_its_keys_stay_on_the_host() {
    use std::os::unix::fs::PermissionsExt;
    let guard = RetireBots(tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (journal, home) = (guard.0.path(), guard.1.path());
    fs::create_dir(home.join("bin")).unwrap();
    let claude = home.join("bin/claude");
    fs::write(&claude, FAKE_CLAUDE).unwrap();
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(home.join(".profile"), "PATH=\"$HOME/bin:$PATH\"\n").unwrap();
    let connect = || {
        let mut server = Server::start_configured(journal, Some(home), |command| {
            command
                .env("SHELL", "/bin/sh")
                .env("LYNX_BIN", env!("CARGO_BIN_EXE_lynx-server"));
        });
        server.hello();
        server
    };
    let mut server = connect();
    let made: BotSummary = server.rpc(bot(BotRequest::Create {
        bot: NewBot {
            name: "Bia".into(),
            color: "sky".into(),
            face: None,
            provider: "claude".into(),
            model: None,
            instructions: "Be Bia.".into(),
            team: None,
        },
    }));
    let manage = |request| {
        bot(BotRequest::Manage {
            id: made.id.clone(),
            request,
        })
    };
    let session = format!("bot:{}:main", made.id);
    let history: HostHistory = server.rpc(bot(BotRequest::History {
        session: session.clone(),
        before: None,
    }));
    let mut cursor = history.cursor;
    let send = |server: &mut Server, text: &str| {
        let _: Value = server.rpc(bot(BotRequest::Send {
            session: session.clone(),
            text: text.into(),
            images: Vec::new(),
            plan: false,
            capture: false,
            setup: Default::default(),
        }));
    };
    let ended = |update: &HostUpdate| {
        matches!(
            update,
            HostUpdate::Event {
                event: ChatEvent::TurnEnded { .. }
            }
        )
    };

    let names: Vec<String> = server.rpc(manage(ManageRequest::SecretSet {
        name: "APIFY_TOKEN".into(),
        value: Some("s3cret-key".into()),
    }));
    assert_eq!(names, ["APIFY_TOKEN"]);
    let secrets = home.join(format!(".lynx-server/bots/bots/{}/secrets.json", made.id));
    let mode = fs::metadata(&secrets).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    send(&mut server, "showkey");
    let said = text_of(&events_until(&mut server, &mut cursor, ended));
    assert!(said.contains("key=s3cret-key"), "{said}");

    send(&mut server, "runbg");
    let said = text_of(&events_until(&mut server, &mut cursor, ended));
    assert!(said.contains("bot_start_command 0"), "{said}");

    // The desktop closes: the command goes on, and keeps the daemon from being replaced.
    drop(server);
    let mut server = connect();
    let running: Vec<RunningCommand> = server.rpc(manage(ManageRequest::Commands));
    assert!(running[0].running, "{running:?}");
    let left: bool = server.rpc(bot(BotRequest::Retire));
    assert!(!left);

    fs::write(home.join("gate"), "").unwrap();
    let said = std::cell::RefCell::new(String::new());
    events_until(&mut server, &mut cursor, |update| {
        if let HostUpdate::Event {
            event: ChatEvent::Message { text },
        } = update
        {
            said.borrow_mut().push_str(text);
        }
        // The end of the turn the notice started, not of an earlier one.
        ended(update) && said.borrow().contains("finished-42")
    });
    let done: Vec<RunningCommand> = server.rpc(manage(ManageRequest::Commands));
    assert!(!done[0].running, "{done:?}");
    assert!(done[0].output.contains("finished-42"), "{done:?}");

    fs::remove_file(home.join("gate")).unwrap();
    send(&mut server, "runbg");
    events_until(&mut server, &mut cursor, ended);
    let running: Vec<RunningCommand> = server.rpc(manage(ManageRequest::Commands));
    assert!(running[0].running, "{running:?}");
    let _: Value = server.rpc(manage(ManageRequest::CommandStop {
        session: running[0].session.clone(),
    }));
    let stopped: Vec<RunningCommand> = server.rpc(manage(ManageRequest::Commands));
    assert!(!stopped[0].running, "{stopped:?}");

    // The key is in the bot's file and nowhere the server writes about what it did.
    let mut folders = vec![journal.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else if let Ok(bytes) = fs::read(&path) {
                assert!(
                    !String::from_utf8_lossy(&bytes).contains("s3cret-key"),
                    "{}",
                    path.display()
                );
            }
        }
    }
    let log = fs::read_to_string(home.join(".lynx-server/bots/daemon.log")).unwrap_or_default();
    assert!(!log.contains("s3cret-key"), "{log}");
    let names: Vec<String> = server.rpc(manage(ManageRequest::SecretSet {
        name: "APIFY_TOKEN".into(),
        value: None,
    }));
    assert!(names.is_empty());
}

#[test]
fn a_channel_of_a_hosts_bots_takes_turns_routes_asks_and_stops() {
    use std::os::unix::fs::PermissionsExt;
    let guard = RetireBots(tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (journal, home) = (guard.0.path(), guard.1.path());
    fs::create_dir(home.join("bin")).unwrap();
    let claude = home.join("bin/claude");
    fs::write(&claude, FAKE_CLAUDE).unwrap();
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(home.join(".profile"), "PATH=\"$HOME/bin:$PATH\"\n").unwrap();
    let mut server = Server::start_configured(journal, Some(home), |command| {
        command.env("SHELL", "/bin/sh");
    });
    server.hello();
    for name in ["Bia", "Leo"] {
        let _: BotSummary = server.rpc(bot(BotRequest::Create {
            bot: NewBot {
                name: name.into(),
                color: "sky".into(),
                face: None,
                provider: "claude".into(),
                model: None,
                instructions: "Help.".into(),
                team: None,
            },
        }));
    }
    let channel = |server: &mut Server, request: ChannelRequest| -> Value {
        server.rpc(bot(BotRequest::Channel { request }))
    };
    channel(
        &mut server,
        ChannelRequest::Create {
            channel: NewChannel {
                name: "Team".into(),
                members: vec!["bia".into(), "leo".into()],
            },
        },
    );
    let session = "channel:team".to_owned();
    let history = |server: &mut Server| -> HostHistory {
        server.rpc(bot(BotRequest::History {
            session: session.clone(),
            before: None,
        }))
    };
    let mut cursor = history(&mut server).cursor;
    let send = |server: &mut Server, text: &str| {
        let _: Value = server.rpc(bot(BotRequest::Send {
            session: session.clone(),
            text: text.into(),
            images: Vec::new(),
            plan: false,
            capture: false,
            setup: Default::default(),
        }));
    };
    let ended = |update: &HostUpdate| {
        matches!(
            update,
            HostUpdate::Event {
                event: ChatEvent::TurnEnded { .. }
            }
        )
    };
    let speakers = |updates: &[HostUpdate]| -> Vec<String> {
        updates
            .iter()
            .filter_map(|update| match update {
                HostUpdate::Event {
                    event: ChatEvent::Speaker { bot },
                } => Some(bot.clone()),
                _ => None,
            })
            .collect()
    };

    // Both named: both answer, in the channel's order.
    send(&mut server, "@Bia @Leo hello");
    let seen = events_until(&mut server, &mut cursor, ended);
    assert_eq!(speakers(&seen), ["bia", "leo"]);
    assert_eq!(
        text_of(&seen),
        "Bia hereLeo here",
        "{}",
        serde_json::to_string(&seen).unwrap()
    );

    // Nobody named: the router picks.
    send(&mut server, "who can look?");
    let seen = events_until(&mut server, &mut cursor, ended);
    assert_eq!(speakers(&seen), ["leo"], "{}", text_of(&seen));

    // A member's permission waits in the channel and is answered there.
    send(&mut server, "@Bia permission");
    let seen = events_until(&mut server, &mut cursor, |update| {
        matches!(
            update,
            HostUpdate::Event {
                event: ChatEvent::Permission { .. }
            }
        )
    });
    let (permission, choice) = seen
        .iter()
        .find_map(|update| match update {
            HostUpdate::Event {
                event: ChatEvent::Permission { id, choices, .. },
            } => Some((*id, choices[0].id.clone())),
            _ => None,
        })
        .unwrap();
    let listed = channel(&mut server, ChannelRequest::List);
    assert_eq!(listed[0]["waiting"], true, "{listed}");
    let _: Value = server.rpc(bot(BotRequest::Answer {
        session: session.clone(),
        permission,
        choice,
    }));
    let seen = events_until(&mut server, &mut cursor, ended);
    assert_eq!(text_of(&seen), "Bia allow");

    // Stop ends who is writing, and who waited does not write.
    send(&mut server, "@Bia @Leo hang");
    events_until(&mut server, &mut cursor, |update| {
        matches!(
            update,
            HostUpdate::Event {
                event: ChatEvent::Message { .. }
            }
        )
    });
    let _: Value = server.rpc(bot(BotRequest::Cancel {
        session: session.clone(),
    }));
    let seen = events_until(&mut server, &mut cursor, ended);
    assert!(speakers(&seen).is_empty(), "{:?}", speakers(&seen));

    let saved = history(&mut server).page.items;
    assert!(
        saved.contains("Bia here") && saved.contains("Leo here"),
        "{saved}"
    );

    // A member leaves, and the channel goes with its conversation.
    let updated = channel(
        &mut server,
        ChannelRequest::UpdateMembers {
            id: "team".into(),
            members: vec!["leo".into()],
        },
    );
    assert_eq!(updated["members"], serde_json::json!(["leo"]));
    channel(&mut server, ChannelRequest::Delete { id: "team".into() });
    assert_eq!(
        channel(&mut server, ChannelRequest::List),
        serde_json::json!([])
    );
}

#[test]
fn a_desktops_worker_is_briefed_and_ended_on_the_host() {
    let home = home_with_claude(
        r#"#!/bin/sh
printf '%s\n' "$@" >"$HOME/arguments"
read -r init
echo '{"type":"control_response","response":{"subtype":"success","request_id":"initialize"}}'
while read -r prompt; do
case "$prompt" in *control_request*) continue;; esac
printf '%s\n' "$prompt" >>"$HOME/prompts"
done
"#,
    );
    let _daemon = KillDaemon(home.path().to_path_buf());
    let journal = tempfile::tempdir().unwrap();
    let mut server = desktop(
        Path::new(env!("CARGO_BIN_EXE_lynx-server")),
        journal.path(),
        home.path(),
    );
    attach_chat(&mut server, "worker-1", 0);
    let mut task = say(home.path(), "ZZTASK");
    if let ChatAction::Send { instructions, .. } = &mut task {
        *instructions = Some("ZZRULES".into());
    }
    chat_command(&mut server, task);
    let read = |name: &str| fs::read_to_string(home.path().join(name)).unwrap_or_default();
    let wait = |name: &str, text: &str| {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !read(name).contains(text) {
            assert!(Instant::now() < deadline, "{name} never had {text}");
            thread::sleep(Duration::from_millis(50));
        }
    };
    wait("prompts", "ZZTASK");
    assert!(
        read("arguments").contains("ZZRULES"),
        "{}",
        read("arguments")
    );
    chat_command(&mut server, ChatAction::End);
    loop {
        if let Message::Event(ServerEvent::Chat { record }) = server.reply().body
            && record.ended
        {
            break;
        }
    }
    assert!(home.path().join(".lynx-server/chats/worker-1").exists());
}

#![cfg(target_os = "linux")]

use std::fs;
use std::io::Cursor;
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::Duration;

use lynx_core::changes::change_list::ChangedFile;
use lynx_core::files::{directory_listing::DirectoryListing, file_content::FileText};
use lynx_server::protocol::{self, Frame, Message, ProtocolError, ServerEvent, VERSION};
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
        // The server refuses a journal other accounts can read; tempdir follows the umask.
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(journal, fs::Permissions::from_mode(0o700)).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_lynx-server"));
        command.arg("--stdio").env("LYNX_SERVER_STATE_DIR", journal);
        if let Some(home) = home {
            fs::set_permissions(home, fs::Permissions::from_mode(0o700)).unwrap();
            command.env("HOME", home);
        }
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

    fn reply(&mut self) -> Frame {
        protocol::read(&mut self.output).unwrap().unwrap()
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

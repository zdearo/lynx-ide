//! Opt-in check against a real SSH host: `LYNX_REMOTE_REAL_HOST=<alias> cargo test real_host -- --ignored`.
//! It writes only `/tmp/lynx-test-*` and the Lynx Server directory on that host.

use lynx_core::changes::change_list::ChangedFile;
use lynx_core::files::{directory_listing::DirectoryListing, file_content::FileText};
use std::io::Write;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use crate::chat::remote_chats::RemoteChats;
use lynx_core::chat::ChatEvent;
use lynx_core::chat::chat_sessions::{ChatAgent, ChatChoice};
use lynx_server::protocol::{ChatAction, ServerEvent};
use lynx_server::rpc::Operation;

use super::preview::{EndpointOpener, TunnelEvent, TunnelOpener};
use super::{hosts::RemoteHost, server_connection::ConnectionStatus, server_fixture, ssh};
use crate::terminal::remote_pty;
use sha2::{Digest, Sha256};

fn on_host(alias: &str, script: &str) -> String {
    let output = ssh::command(alias)
        .unwrap()
        .args(["-o", "ClearAllForwardings=yes", "--", alias, script])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{script}: {} {} {}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn real_host() -> (String, RemoteHost) {
    let alias = std::env::var("LYNX_REMOTE_REAL_HOST").expect("LYNX_REMOTE_REAL_HOST");
    let host = RemoteHost {
        id: uuid::Uuid::new_v4().to_string(),
        label: "Real host".into(),
        alias: alias.clone(),
        server_directory: None,
        status: ConnectionStatus::default(),
        connection_detail: None,
    };
    (alias, host)
}

/// Reads the terminal until `marker` shows up; the reader blocks, so it runs on its own thread.
fn read_until(reader: &mut (dyn std::io::Read + Send), marker: &str) -> Result<(), String> {
    let mut seen = Vec::new();
    let mut buffer = [0; 4096];
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        match reader.read(&mut buffer) {
            Ok(0) => return Err(format!("terminal ended before {marker}")),
            Ok(read) => seen.extend_from_slice(&buffer[..read]),
            Err(error) => return Err(error.to_string()),
        }
        if String::from_utf8_lossy(&seen).contains(marker) {
            return Ok(());
        }
    }
    Err(format!("no {marker} in {}", String::from_utf8_lossy(&seen)))
}

#[test]
#[ignore = "needs LYNX_REMOTE_REAL_HOST, an SSH alias of a disposable Linux host with git"]
fn real_host_terminal_survives_the_server_dying() {
    let (alias, host) = real_host();
    let endpoint = server_fixture::endpoint(&host).unwrap();
    let id = format!("real-host-{}", uuid::Uuid::new_v4().simple());
    let mut process = remote_pty::spawn(
        &endpoint,
        &id,
        "/tmp",
        (80, 24),
        &crate::agents::hook_hub::HookHub::disabled(),
        None,
    )
    .unwrap();
    // The typed line is echoed too: build the marker in the shell so only the output has it whole.
    process
        .writer
        .write_all(b"echo before-$((40+2))\n")
        .unwrap();
    process.writer.flush().unwrap();
    read_until(process.reader.as_mut(), "before-42").unwrap();

    // The connection drops; the host's PTY daemon keeps the shell and the link reattaches.
    on_host(&alias, "pkill -f '[l]ynx-server --stdio' || true");
    process.writer.write_all(b"echo after-$((40+3))\n").unwrap();
    process.writer.flush().unwrap();
    let survived = read_until(process.reader.as_mut(), "after-43");
    let _ = process.killer.kill();
    survived.unwrap();
}

#[test]
#[ignore = "needs LYNX_REMOTE_REAL_HOST, an SSH alias of a disposable Linux host with git"]
fn real_host_watcher_reports_a_file_written_on_the_host() {
    let (alias, host) = real_host();
    let repo = format!("/tmp/lynx-test-{}", uuid::Uuid::new_v4().simple());
    on_host(
        &alias,
        &format!("set -e; mkdir -p {repo}; git init -q -b main {repo}"),
    );
    let endpoint = server_fixture::endpoint(&host).unwrap();
    let (sender, events) = mpsc::channel();
    let sender = std::sync::Mutex::new(sender);
    let watch = endpoint.watch(
        repo.clone(),
        Arc::new(move |event| {
            let _ = sender.lock().unwrap().send(event);
        }),
    );
    // Subscribing has no answer: write until the watcher, started meanwhile, sees a file.
    let mut seen = None;
    for n in 0..20 {
        on_host(&alias, &format!("echo x > {repo}/new-{n}.txt"));
        if let Ok(event) = events.recv_timeout(Duration::from_secs(1)) {
            seen = Some(event);
            break;
        }
    }
    drop(watch);
    on_host(&alias, &format!("rm -rf {repo}"));
    match seen {
        Some(ServerEvent::WatchChanged { directories, .. }) => {
            assert!(directories.contains(&String::new()), "{directories:?}")
        }
        _ => panic!("expected a watch event on the host"),
    }
}

#[test]
#[ignore = "needs LYNX_REMOTE_REAL_HOST, an SSH alias of a disposable Linux host with git"]
fn real_host_runs_worktree_operations_and_reconnects() {
    let (alias, host) = real_host();
    let repo = format!("/tmp/lynx-test-{}", uuid::Uuid::new_v4().simple());
    on_host(
        &alias,
        &format!(
            "set -e; mkdir -p {repo}; cd {repo}; git init -q -b main; git config user.name 'Lynx Test'; \
             git config user.email test@example.invalid; git config commit.gpgSign false; \
             printf 'before\\n' > readme.txt; git add readme.txt; git commit -qm Initial"
        ),
    );

    let result = std::panic::catch_unwind(|| {
        let checkout = server_fixture::inspect(&host, &repo).unwrap();
        let listing: DirectoryListing = server_fixture::call(
            &host,
            &checkout,
            Operation::Directory {
                path: String::new(),
            },
        )
        .unwrap();
        assert!(
            serde_json::to_string(&listing)
                .unwrap()
                .contains("readme.txt")
        );
        let path = String::from("readme.txt");
        let read: FileText =
            server_fixture::call(&host, &checkout, Operation::Read { path: path.clone() }).unwrap();
        assert_eq!(read.content, "before\n");
        let _: FileText = server_fixture::call(
            &host,
            &checkout,
            Operation::Write {
                path: path.clone(),
                content: "after\n".into(),
                expected_hash: Some(read.hash),
            },
        )
        .unwrap();
        let (changes, _): (Vec<ChangedFile>, Option<String>) =
            server_fixture::call(&host, &checkout, Operation::Status).unwrap();
        assert_eq!(changes[0].path, path);
        let _: () =
            server_fixture::call(&host, &checkout, Operation::Stage { paths: vec![path] }).unwrap();
        let _: () = server_fixture::call(
            &host,
            &checkout,
            Operation::Commit {
                summary: "Update README".into(),
                description: String::new(),
                amend: false,
                allow_pushed: false,
            },
        )
        .unwrap();
        assert_eq!(
            on_host(&alias, &format!("git -C {repo} log -1 --format=%s")),
            "Update README"
        );

        // The server dies under the app: the next call reconnects on its own.
        on_host(&alias, "pkill -f '[l]ynx-server --stdio' || true");
        let (changes, _): (Vec<ChangedFile>, Option<String>) =
            server_fixture::call(&host, &checkout, Operation::Status).unwrap();
        assert!(changes.is_empty());
    });
    on_host(&alias, &format!("rm -rf {repo}"));
    if let Err(panic) = result {
        std::panic::resume_unwind(panic);
    }
}

#[test]
#[ignore = "needs LYNX_REMOTE_REAL_HOST, an SSH alias of a disposable Linux host with git and python3"]
fn real_host_previews_a_port_over_the_bulk_connection() {
    let (alias, host) = real_host();
    let port = 47_000 + std::process::id() % 1_000;
    on_host(
        &alias,
        &format!(
            "mkdir -p /tmp/lynx-test-port && head -c 3000000 /dev/urandom > /tmp/lynx-test-port/blob || exit 1; \
             nohup timeout 60 python3 -m http.server {port} --bind 127.0.0.1 -d /tmp/lynx-test-port >/dev/null 2>&1 </dev/null & \
             for i in $(seq 50); do ss -tln | grep -q ':{port} ' && exit 0; sleep 0.1; done; exit 1"
        ),
    );
    let endpoint = server_fixture::endpoint(&host).unwrap();
    let tunnel = EndpointOpener(Arc::clone(&endpoint))
        .open(port as u16)
        .unwrap();
    tunnel
        .to_host
        .send(b"GET /blob HTTP/1.0\r\nHost: localhost\r\n\r\n".to_vec())
        .unwrap();
    let mut response = Vec::new();
    while let TunnelEvent::Data(data) = tunnel
        .from_host
        .recv_timeout(Duration::from_secs(30))
        .unwrap()
    {
        response.extend(data);
    }
    let digest = on_host(&alias, "sha256sum /tmp/lynx-test-port/blob | cut -d' ' -f1");
    let start = response
        .windows(4)
        .position(|at| at == b"\r\n\r\n")
        .unwrap()
        + 4;
    assert_eq!(format!("{:x}", Sha256::digest(&response[start..])), digest);
    on_host(&alias, "rm -rf /tmp/lynx-test-port");
}

/// A stand-in `claude` in the account's `~/.local/bin`, only where there is no real one.
const FAKE_CLAUDE: &str = r#"mkdir -p ~/.local/bin /tmp/lynx-test-chat && rm -f /tmp/lynx-test-chat/go
if command -v claude >/dev/null && ! grep -q lynx-test-chat ~/.local/bin/claude; then exit 1; fi
cat > ~/.local/bin/claude <<'SCRIPT'
#!/bin/sh
# lynx-test-chat
[ "$1" = auth ] && exit 1
read -r init
echo '{"type":"control_response","response":{"subtype":"success","request_id":"initialize"}}'
read -r prompt
echo '{"type":"stream_event","parent_tool_use_id":null,"event":{"delta":{"type":"text_delta","text":"before"}}}'
while [ ! -e /tmp/lynx-test-chat/go ]; do sleep 0.05; done
echo '{"type":"stream_event","parent_tool_use_id":null,"event":{"delta":{"type":"text_delta","text":"after"}}}'
echo '{"type":"result","is_error":false}'
read -r rest
SCRIPT
chmod +x ~/.local/bin/claude"#;

#[test]
#[ignore = "needs LYNX_REMOTE_REAL_HOST, an SSH alias of a disposable Linux host without claude"]
fn real_host_chat_turn_survives_the_connection() {
    let (alias, host) = real_host();
    on_host(&alias, FAKE_CLAUDE);
    let endpoint = server_fixture::endpoint(&host).unwrap();
    let (sender, records) = mpsc::channel();
    let sender = std::sync::Mutex::new(sender);
    let chats = RemoteChats::new(Arc::new(move |_: &str, record| {
        let _ = sender.lock().unwrap().send(record);
    }));
    let session = format!("real-host-{}", uuid::Uuid::new_v4().simple());
    let next = |wanted: &dyn Fn(&ChatEvent) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let record = records
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .expect("chat record");
            if let Some(event) = record.event
                && wanted(&event)
            {
                return event;
            }
        }
    };
    let says = |wanted: &'static str| move |event: &ChatEvent| matches!(event, ChatEvent::Message { text } if text == wanted);
    chats.command(
        &session,
        &endpoint,
        0,
        None,
        ChatAction::Send {
            worktree: "/tmp/lynx-test-chat".into(),
            agent: ChatAgent::Claude,
            orchestration: false,
            choice: ChatChoice::default(),
            resume: None,
            text: "go".into(),
            images: Vec::new(),
        },
    );
    next(&says("before"));

    on_host(&alias, "pkill -f '[l]ynx-server --stdio' || true");
    on_host(&alias, "touch /tmp/lynx-test-chat/go");
    next(&says("after"));
    next(&|event| matches!(event, ChatEvent::TurnEnded { .. }));

    chats.command(&session, &endpoint, 0, None, ChatAction::Close);
    on_host(
        &alias,
        &format!(
            "for i in $(seq 100); do [ -e ~/.lynx-server/chats/{session} ] || break; sleep 0.1; done; \
             rm -rf ~/.local/bin/claude /tmp/lynx-test-chat; [ ! -e ~/.lynx-server/chats/{session} ]"
        ),
    );
}

#[test]
#[ignore = "needs LYNX_REMOTE_REAL_HOST, an SSH alias of a disposable Linux host with git"]
fn real_host_machine_screen_reads_and_stops() {
    use super::{host_sessions, machine_check};

    let (alias, host) = real_host();
    let check = machine_check::check(&alias).unwrap();
    println!("{check:#?}");
    assert_eq!(check.ssh, machine_check::SshState::Ready);
    assert!(check.health.as_ref().unwrap().disk_mib > 0);
    let folders = host_sessions::folders(&alias, "").unwrap();
    assert!(folders.path.starts_with('/'));
    for agent in [ChatAgent::Claude, ChatAgent::Codex, ChatAgent::Opencode] {
        let models = crate::chat::chat_models::list_on(agent, &alias);
        println!("{agent:?}: {:?}", models.map(|models| models.len()));
    }

    let endpoint = server_fixture::endpoint(&host).unwrap();
    let id = format!("real-host-{}", uuid::Uuid::new_v4().simple());
    let mut process = remote_pty::spawn(
        &endpoint,
        &id,
        "/tmp",
        (80, 24),
        &crate::agents::hook_hub::HookHub::disabled(),
        None,
    )
    .unwrap();
    process.writer.write_all(b"echo up-$((40+2))\n").unwrap();
    process.writer.flush().unwrap();
    read_until(process.reader.as_mut(), "up-42").unwrap();
    let listed = host_sessions::list(&alias).unwrap();
    println!("{listed:?}");
    let found = listed.iter().any(|session| session.id == id);
    host_sessions::stop(&alias, &id).unwrap();
    let left = host_sessions::list(&alias).unwrap();
    let _ = process.killer.kill();
    assert!(found, "the terminal was not listed");
    assert!(left.iter().all(|session| session.id != id));
}

#[test]
#[ignore = "needs LYNX_REMOTE_REAL_HOST, an SSH alias of a disposable Linux host with git"]
fn real_host_keeps_a_copied_token_private_and_removes_it() {
    use super::accounts::{self, Account, AccountCopy};

    let (alias, _) = real_host();
    let file = "$HOME/.lynx-server/accounts/claude-token";
    // Never over a token someone really uses there.
    on_host(&alias, &format!("test ! -e \"{file}\""));
    let fake = AccountCopy {
        account: Account::Claude,
        token: Some("sk-ant-lynx-test-not-a-token".into()),
    };
    assert!(accounts::copy(&alias, vec![fake]).unwrap().is_empty());
    let mode = on_host(&alias, &format!("stat -c %a \"{file}\""));
    accounts::remove(&alias).unwrap();
    assert_eq!(mode, "600");
    on_host(&alias, &format!("test ! -e \"{file}\""));
}

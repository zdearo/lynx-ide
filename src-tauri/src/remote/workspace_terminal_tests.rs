//! End-to-end: registered logical keys feed the ordinary Team and terminal
//! lifecycle, with actual OpenSSH transports to the test-only loopback hosts.
use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::agents::harness::HarnessId;
use crate::agents::hook_hub::HookHub;
use crate::browser::SessionOwners;
use crate::config::app_config::LaunchMode;
use crate::persistence::AppDatabase;
use crate::team::team_model::NewTeamMember;
use crate::team::team_service::TeamService;
use crate::team::team_session_members::TeamSessionMembers;
use crate::terminal::session_members::Owner;
use crate::terminal::terminal_events::TerminalEventSink;
use crate::terminal::terminal_manager::TerminalManager;

use super::{RemoteState, server_fixture, workspace_view::WORKTREE_PREFIX};

struct Sink;

impl TerminalEventSink for Sink {
    fn output(&self, _id: &str, _seq: u32, _data: String) {}
    fn exit(&self, _id: &str, _exit_code: Option<i32>) {}
}

fn manager(
    remote: &Arc<RemoteState>,
    database: &Arc<AppDatabase>,
    team: &Arc<TeamService>,
) -> TerminalManager {
    let terminals = TerminalManager::new(
        Arc::new(|| panic!("an SSH worktree must not resolve or spawn a local shell")),
        Arc::new(Sink),
        HookHub::disabled(),
        SessionOwners::default(),
        None,
        Some(Arc::clone(database)),
    );
    terminals.enable_remote_workspaces(Arc::clone(remote));
    terminals.set_session_members(Arc::new(TeamSessionMembers::new(
        Arc::clone(team),
        Box::new(|| {}),
    )));
    terminals
}

struct Registered {
    key: String,
    path: String,
}

fn register(remote: &RemoteState, fixture: &serde_json::Value, fixture_name: &str) -> Registered {
    let chosen = &fixture["hosts"][fixture_name];
    let alias = chosen["alias"].as_str().expect("host fixture alias");
    let path = chosen["root"].as_str().expect("host fixture root");
    // The test accepts only the disposable known-host configuration from
    // ssh-fixture.py, not an arbitrary SSH server the developer already uses.
    assert_eq!(alias, format!("lynx-fixture-{fixture_name}"));
    let host = remote
        .hosts
        .save(None, fixture_name, alias, None)
        .expect("register SSH host");
    let checkout = server_fixture::inspect(&host, path).expect("inspect actual remote Git");
    let saved = remote
        .remember(&host, checkout, None)
        .expect("register SSH checkout");
    Registered {
        key: format!("{WORKTREE_PREFIX}{}", saved.id),
        path: saved.checkout.path,
    }
}

fn wait_for(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(12);
    while !check() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn wait_output(terminals: &TerminalManager, id: &str, wanted: &str) {
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        let snapshot = terminals.snapshot(id).expect("normal terminal snapshot");
        if snapshot.data.contains(wanted) {
            return;
        }
        assert!(
            snapshot.running && Instant::now() < deadline,
            "wanted {wanted:?}, got {:?}",
            snapshot.data
        );
        std::thread::sleep(Duration::from_millis(25));
    }
}

#[test]
#[ignore = "requires the disposable two-host fixture via LYNX_REMOTE_SSH_FIXTURE"]
fn team_terminal_shell_and_agent_use_ssh_and_rejoin_same_remote_process() {
    let fixture_path =
        Path::new(&std::env::var("LYNX_REMOTE_SSH_FIXTURE").expect("fixture path")).to_owned();
    let fixture_directory = fixture_path.parent().unwrap();
    let fixture: serde_json::Value =
        serde_json::from_slice(&fs::read(&fixture_path).unwrap()).unwrap();
    let fallback = tempfile::tempdir().unwrap();
    let remote = Arc::new(server_fixture::state(&fallback.path().join("profile")));
    let database = Arc::new(AppDatabase::open(&fallback.path().join("pty.sqlite")).unwrap());
    let team = Arc::new(TeamService::new(Arc::clone(&database), Box::new(|_| false)));

    let alpha = register(&remote, &fixture, "alpha");
    let beta = register(&remote, &fixture, "beta");
    let root = Path::new(&beta.path);
    // A deterministic stand-in for a CLI, not a local provider session.
    let fake_claude = root.join("claude");
    fs::write(
        &fake_claude,
        r#"#!/bin/sh
printf 'active-test-agent:%s:%s\n' "$LYNX_FIXTURE_HOST" "$PWD"
printf x >> .lynx-agent-starts
printf '%s' "$$" > .lynx-agent-pid
while IFS= read -r message; do
    if [ "$message" = 'arm' ]; then
        printf 'agent-armed\n'
        sleep 1
        printf 'agent-output-while-detached:%s\n' "$$"
    else
        printf 'agent-reply:%s:%s\n' "$message" "$$"
    fi
done
"#,
    )
    .unwrap();
    fs::set_permissions(&fake_claude, fs::Permissions::from_mode(0o700)).unwrap();
    let terminals = manager(&remote, &database, &team);
    let shell = terminals
        .create(&alpha.key, None, 80, 24, Owner::Loose)
        .expect("create ordinary Team shell");
    let waiting_member = team
        .add_member(NewTeamMember::Agent {
            role: "SSH agent".to_owned(),
            harness: Some(HarnessId::Claude),
            parent_id: None,
            orchestrator: false,
            task: String::new(),
            acceptance: String::new(),
            depends_on: Vec::new(),
            worktree: beta.key.clone(),
            session_id: None,
            key: None,
            start_when_released: false,
        })
        .expect("add agent from the normal Team worktree");
    assert!(
        terminals
            .create(
                &alpha.key,
                Some("./claude"),
                80,
                24,
                Owner::Member(waiting_member.id.clone())
            )
            .is_err(),
        "a Team member cannot start on another SSH worktree"
    );
    let agent = terminals
        .create(
            &beta.key,
            Some("./claude"),
            80,
            24,
            Owner::Member(waiting_member.id.clone()),
        )
        .expect("launch ordinary Team CLI member");
    assert_eq!(shell.worktree_path, alpha.key);
    assert_eq!(agent.worktree_path, beta.key);
    assert_eq!(agent.harness, Some(HarnessId::Claude));

    // The fixture's --host-pty mode allocates a real remote terminal. Enter goes to the pane.
    terminals
        .write(
            &shell.id,
            "printf 'host-%s:%s\\n' \"$LYNX_FIXTURE_HOST\" \"$PWD\"\r",
        )
        .expect("write over ordinary terminal transport");
    wait_output(&terminals, &shell.id, &format!("host-alpha:{}", alpha.path));
    wait_output(
        &terminals,
        &agent.id,
        &format!("active-test-agent:beta:{}", beta.path),
    );
    assert!(terminals.info(&shell.id).unwrap().running);
    terminals
        .write(&shell.id, "printf 'still-%s\\n' \"$LYNX_FIXTURE_HOST\"\r")
        .expect("shell accepts another command without reconnecting");
    wait_output(&terminals, &shell.id, "still-alpha");
    assert_eq!(fs::read(root.join(".lynx-agent-starts")).unwrap(), b"x");
    terminals
        .resize(&shell.id, 112, 28)
        .expect("resize SSH PTY");
    let replay = terminals
        .replay(&shell.id)
        .expect("replay via regular terminal");
    assert_eq!((replay.cols, replay.rows), (112, 28));
    assert!(replay.data.contains("host-alpha:"));
    assert!(replay.last_seq > 0);
    let canvas = team.snapshot().unwrap();
    let holder = canvas
        .members
        .iter()
        .find(|member| member.session_id.as_deref() == Some(agent.id.as_str()))
        .expect("ordinary Team member");
    assert_eq!(holder.worktree, beta.key);
    assert_eq!(holder.id, waiting_member.id);
    let holder_id = holder.id.clone();

    let pid = fs::read_to_string(root.join(".lynx-agent-pid")).unwrap();
    let offline = fixture_directory.join("beta.offline");
    let status = fixture_directory.join("beta.state");
    terminals.write(&agent.id, "arm\r").unwrap();
    wait_output(&terminals, &agent.id, "agent-armed");
    fs::write(&offline, "").unwrap();
    wait_for("network interruption", || {
        fs::read_to_string(&status).is_ok_and(|state| state.trim() == "offline")
    });
    // The link stays open across the outage: the session reads as running throughout,
    // and the supervisor reattaches by itself when the host comes back.
    assert!(terminals.info(&agent.id).unwrap().running);
    assert!(terminals.info(&shell.id).unwrap().running);
    assert!(terminals.has_open_ssh_in(&beta.key));
    assert!(
        terminals.close(&agent.id).is_err(),
        "offline Close must not forget the job"
    );
    assert!(terminals.info(&agent.id).unwrap().running);
    assert!(
        terminals
            .relaunch(&agent.id, LaunchMode::Manual, &Default::default())
            .is_err()
    );
    std::thread::sleep(Duration::from_millis(1050));
    fs::remove_file(&offline).unwrap();
    wait_for("host back online", || {
        fs::read_to_string(&status).is_ok_and(|state| state.trim() == "online")
    });
    // No relaunch: the same session reattached by itself and replayed the missed output.
    wait_output(
        &terminals,
        &agent.id,
        &format!("agent-output-while-detached:{pid}"),
    );
    terminals.write(&agent.id, "network-restored\r").unwrap();
    wait_output(
        &terminals,
        &agent.id,
        &format!("agent-reply:network-restored:{pid}"),
    );
    assert_eq!(fs::read(root.join(".lynx-agent-starts")).unwrap(), b"x");

    terminals
        .close(&shell.id)
        .expect("explicitly stop just the other host's SSH pane");
    assert!(terminals.info(&agent.id).unwrap().running);
    assert!(!terminals.has_open_ssh_in(&alpha.key));
    terminals.quit();
    drop(terminals);

    // Reopening the app connects to this host and reattaches to the daemon session alone.
    let restarted = manager(&remote, &database, &team);
    restarted.restore();
    let fresh = restarted
        .info(&agent.id)
        .expect("reattached terminal listed");
    assert!(fresh.running && !fresh.restorable);
    assert_eq!(fresh.id, agent.id);
    assert_eq!(fresh.worktree_path, beta.key);
    assert_eq!(
        fresh.command.as_deref(),
        Some("./claude"),
        "original line is metadata only"
    );
    assert_eq!(fresh.harness, Some(HarnessId::Claude));
    restarted.write(&fresh.id, "restored-app\r").unwrap();
    wait_output(
        &restarted,
        &fresh.id,
        &format!("agent-reply:restored-app:{pid}"),
    );
    assert_eq!(fs::read(root.join(".lynx-agent-starts")).unwrap(), b"x");
    assert!(team.snapshot().unwrap().members.into_iter().any(|member| {
        member.id == holder_id && member.session_id.as_deref() == Some(fresh.id.as_str())
    }));
    restarted
        .close(&fresh.id)
        .expect("confirm remote Close before forgetting the terminal");
    let (host, _saved) = remote.workspace_for_key(&beta.key).unwrap().unwrap();
    let held: Vec<String> = remote
        .endpoint(&host)
        .unwrap()
        .call(lynx_server::rpc::Request::TerminalList)
        .unwrap();
    assert!(!held.contains(&fresh.id));
    assert!(!restarted.has_open_ssh_in(&beta.key));
    assert!(restarted.info(&fresh.id).is_err());
    let third_run = manager(&remote, &database, &team);
    third_run.restore();
    assert!(
        third_run.info(&fresh.id).is_err(),
        "Close must not resurrect a pane on restart"
    );
}

#[test]
#[ignore = "requires the disposable two-host fixture via LYNX_REMOTE_SSH_FIXTURE"]
fn an_expired_one_task_worker_is_closed_without_reattaching() {
    let path = std::env::var("LYNX_REMOTE_SSH_FIXTURE").expect("fixture path");
    let fixture = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    let profile = tempfile::tempdir().unwrap();
    let remote = Arc::new(server_fixture::state(&profile.path().join("profile")));
    let database = Arc::new(AppDatabase::open(&profile.path().join("pty.sqlite")).unwrap());
    let team = Arc::new(TeamService::new(Arc::clone(&database), Box::new(|_| false)));
    let checkout = register(&remote, &fixture, "alpha");
    let terminals = manager(&remote, &database, &team);
    let ordinary = terminals
        .create(&checkout.key, None, 80, 24, Owner::Loose)
        .unwrap();
    let expired = terminals
        .create(&checkout.key, None, 80, 24, Owner::Loose)
        .unwrap();
    terminals.quit();
    drop(terminals);

    let restarted = manager(&remote, &database, &team);
    restarted.restore_excluding(&BTreeSet::from([expired.id.clone()]));
    assert!(restarted.info(&ordinary.id).unwrap().running);
    assert!(restarted.info(&expired.id).is_err());
    restarted.expire_one_task(&expired.id).unwrap();

    let (host, _) = remote.workspace_for_key(&checkout.key).unwrap().unwrap();
    let endpoint = remote.endpoint(&host).unwrap();
    let held: Vec<String> = endpoint
        .call(lynx_server::rpc::Request::TerminalList)
        .unwrap();
    assert!(!held.contains(&expired.id));
    assert!(held.contains(&ordinary.id));
    let record = database.terminal_session(&expired.id).unwrap().unwrap();
    assert!(record.ended_at.is_some());
    assert!(!record.open_at_quit);
    restarted.close(&ordinary.id).unwrap();
}

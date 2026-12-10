//! End-to-end: registered logical keys feed the ordinary Team and terminal
//! lifecycle, with actual OpenSSH transports to the test-only loopback hosts.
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

use super::{RemoteState, project, workspace_view::WORKTREE_PREFIX};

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
        .save(None, fixture_name, alias)
        .expect("register SSH host");
    let checkout = project::inspect_checkout(alias, path).expect("inspect actual remote Git");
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
fn team_terminal_shell_and_agent_use_ssh_and_restore_without_reexecuting() {
    let fixture_path = std::env::var("LYNX_REMOTE_SSH_FIXTURE").expect("fixture path");
    let fixture: serde_json::Value =
        serde_json::from_slice(&fs::read(fixture_path).unwrap()).unwrap();
    let fallback = tempfile::tempdir().unwrap();
    let remote = Arc::new(RemoteState::new(fallback.path().join("profile")));
    let database = Arc::new(AppDatabase::open(&fallback.path().join("pty.sqlite")).unwrap());
    let team = Arc::new(TeamService::new(Arc::clone(&database), Box::new(|_| false)));

    let alpha = register(&remote, &fixture, "alpha");
    let beta = register(&remote, &fixture, "beta");
    let root = Path::new(&beta.path);
    // A deterministic stand-in for a CLI, not a local provider session.
    let fake_claude = root.join("claude");
    fs::write(
        &fake_claude,
        "#!/bin/sh\nprintf 'active-test-agent:%s:%s\\n' \"$LYNX_FIXTURE_HOST\" \"$PWD\"\nprintf x >> .lynx-agent-starts\n",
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

    // The fixture uses pipes behind its authenticated SSH channel rather
    // than a second OS PTY, so write newlines explicitly for its shell.
    terminals
        .write(
            &shell.id,
            "printf 'host-%s:%s\\n' \"$LYNX_FIXTURE_HOST\" \"$PWD\"\n",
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
        .write(&shell.id, "printf 'still-%s\n' \"$LYNX_FIXTURE_HOST\"\n")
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

    terminals.close(&shell.id).expect("close SSH shell");
    assert!(terminals.info(&agent.id).unwrap().running);
    terminals.quit();
    wait_for("transport to terminate on quit", || {
        terminals.info(&agent.id).is_ok_and(|info| !info.running)
    });
    drop(terminals);

    let restarted = manager(&remote, &database, &team);
    restarted.restore();
    let ended = restarted
        .info(&agent.id)
        .expect("disconnected terminal listed");
    assert!(!ended.running);
    assert!(ended.restorable);
    assert_eq!(fs::read(root.join(".lynx-agent-starts")).unwrap(), b"x");
    let fresh = restarted
        .relaunch(&agent.id, LaunchMode::Manual, &Default::default())
        .expect("explicit blank reconnect");
    assert_eq!(fresh.id, agent.id);
    assert_eq!(fresh.worktree_path, beta.key);
    assert!(fresh.command.is_none(), "reconnect must not rerun commands");
    assert!(
        fresh.harness.is_none(),
        "reconnect must not restart an agent"
    );
    restarted
        .write(
            &fresh.id,
            "printf 'restored-%s\\n' \"$LYNX_FIXTURE_HOST\"\n",
        )
        .unwrap();
    wait_output(&restarted, &fresh.id, "restored-beta");
    assert_eq!(fs::read(root.join(".lynx-agent-starts")).unwrap(), b"x");
    assert!(team.snapshot().unwrap().members.into_iter().any(|member| {
        member.id == holder_id && member.session_id.as_deref() == Some(fresh.id.as_str())
    }));
    restarted.close(&fresh.id).unwrap();
}

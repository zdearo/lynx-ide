use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::*;
use crate::agents::activity::{AgentActivity, AgentStatus};
use crate::agents::hook_events;
use crate::orchestration::service::quote_for_shell;
use crate::remote::{project::inspect_checkout, ssh};

fn wait_for(path: &Path, value: &str) {
    let end = Instant::now() + Duration::from_secs(7);
    while Instant::now() < end {
        if fs::read_to_string(path).is_ok_and(|actual| actual.trim() == value) {
            return;
        }
        thread::sleep(Duration::from_millis(35));
    }
    panic!("fixture path did not reach {value}: {}", path.display());
}

#[test]
#[ignore = "requires the disposable SSH fixture with e2e/remote/fixture-worker.py installed as claude/codex"]
fn ssh_worker_events_reports_and_snapshots_stay_on_the_registered_host() {
    use crate::changes::turn_changes::TurnChangeKind;
    let manifest = PathBuf::from(std::env::var_os("LYNX_REMOTE_SSH_FIXTURE").expect("SSH fixture"));
    let fixture: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    let root = PathBuf::from(fixture["hosts"]["alpha"]["root"].as_str().unwrap());
    let home = PathBuf::from(fixture["hosts"]["alpha"]["home"].as_str().unwrap());
    let beta_root = PathBuf::from(fixture["hosts"]["beta"]["root"].as_str().unwrap());
    let beta_home = PathBuf::from(fixture["hosts"]["beta"]["home"].as_str().unwrap());
    let alias = fixture["hosts"]["alpha"]["alias"].as_str().unwrap();
    let beta = fixture["hosts"]["beta"]["alias"].as_str().unwrap();
    assert!(
        manifest.parent().unwrap().join("bin/claude").is_file(),
        "install the fixture CLI first"
    );
    let checkout = inspect_checkout(alias, root.to_str().unwrap()).unwrap();
    let mut substituted = checkout.clone();
    substituted.git_identity = "wrong".to_owned();
    assert!(check(alias, &substituted, HarnessId::Claude).is_err());
    assert!(create_worktree(alias, &checkout, "../not-allowed").is_err());

    for (harness, branch, cli) in [
        (HarnessId::Claude, "lynx-task-1a2b3c4d", "claude"),
        (HarnessId::Codex, "lynx-task-2a3b4c5d", "codex"),
    ] {
        check(alias, &checkout, harness).unwrap();
        let linked = create_worktree(alias, &checkout, branch).unwrap();
        assert_eq!(linked.git_identity, checkout.git_identity);
        let path = Path::new(&linked.path);
        let initial = begin_turn(alias, &linked).unwrap();
        let work = prepare(
            alias,
            &linked,
            WorkerLaunch {
                harness,
                unattended: false,
                effort: None,
                model: None,
                prompt: "Edit just one file. This is literal: $(touch CANNOT-EXECUTE-SHELL)",
            },
            LaunchMode::Manual,
        )
        .unwrap();
        let mut child = ssh::command(alias)
            .unwrap()
            .args([
                "-o",
                "ClearAllForwardings=yes",
                "--",
                alias,
                &format!("exec {}", quote_for_shell(&work.command, false)),
            ])
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let first = poll(alias, &linked, &work.run, 0, false).unwrap().events;
        let mut cursor = 0;
        let mut state = AgentActivity::default();
        let mut saw = vec![];
        let handle = |entry: &Sequenced, state: &mut AgentActivity, saw: &mut Vec<AgentStatus>| {
            if let WorkerEvent::Hook { payload } = &entry.event {
                assert!(!payload.to_string().contains("DO-NOT-RELAY-RAW-HOOK"));
                if let Some(event) = hook_events::event_for(harness, payload)
                    && let Some(status) = state.on_hook(event)
                {
                    saw.push(status);
                }
            }
        };
        for entry in &first {
            cursor = entry.id;
            handle(entry, &mut state, &mut saw);
        }
        let approval_deadline = Instant::now() + Duration::from_secs(12);
        while saw.last() != Some(&AgentStatus::NeedsYou) {
            assert!(
                Instant::now() < approval_deadline,
                "fixture never asked permission"
            );
            for entry in poll(alias, &linked, &work.run, cursor, false)
                .unwrap()
                .events
            {
                cursor = entry.id;
                handle(&entry, &mut state, &mut saw);
            }
        }
        assert_eq!(
            saw,
            [
                AgentStatus::Idle,
                AgentStatus::Working,
                AgentStatus::NeedsYou
            ]
        );
        assert!(!beta_home.join(".lynx-ssh-workers").join(&work.run).exists());
        assert!(poll(beta, &linked, &work.run, cursor, false).is_err());

        // Interrupt both transports. The private worker outbox is still there:
        // approval can happen later and the same event cursor is reusable.
        if cli == "claude" {
            let fixture_dir = manifest.parent().unwrap();
            let offline = fixture_dir.join("alpha.offline");
            fs::write(&offline, "").unwrap();
            wait_for(&fixture_dir.join("alpha.state"), "offline");
            assert!(poll(alias, &linked, &work.run, cursor, false).is_err());
            fs::remove_file(&offline).unwrap();
            wait_for(&fixture_dir.join("alpha.state"), "online");
            let _ = child.wait();
            // A regular disposable SSH exec is killed by the fixture on
            // disconnect. Comparing the pending queue by stable ID proves
            // it was not reissued as a new worker.
            assert!(
                poll(alias, &linked, &work.run, 0, false)
                    .unwrap()
                    .events
                    .iter()
                    .any(|entry| entry.id == cursor)
            );
            assert!(!path.join("worker-result.txt").exists());
            let restored = poll(alias, &linked, &work.run, cursor, true).unwrap();
            assert!(
                restored.events.is_empty(),
                "activity was acknowledged before reattach"
            );
            assert_eq!(
                restored.latest_hook.unwrap()["hook_event_name"],
                "PermissionRequest"
            );
        } else {
            fs::write(path.join("allow-fixture-run"), "fixture approval").unwrap();
            assert!(child.wait().unwrap().success());
            let events = poll(alias, &linked, &work.run, cursor, false)
                .unwrap()
                .events;
            assert!(events.iter().any(|entry| matches!(&entry.event,
                WorkerEvent::Report { outcome, summary } if outcome == "done" && summary.contains("on alpha"))));
            assert!(
                events
                    .iter()
                    .any(|entry| matches!(entry.event, WorkerEvent::Exit { code: 0 }))
            );
            for entry in &events {
                handle(entry, &mut state, &mut saw);
            }
            assert!(saw.ends_with(&[AgentStatus::Working, AgentStatus::Done]));
            let report = end_turn(
                alias,
                &linked,
                &initial,
                TurnWindow {
                    started_at: 1,
                    ended_at: 2,
                    shared: false,
                },
            )
            .unwrap();
            assert!(
                report
                    .files
                    .iter()
                    .any(|entry| entry.path == "worker-result.txt"
                        && entry.kind == TurnChangeKind::Added)
            );
            assert!(!path.join("CANNOT-EXECUTE-SHELL").exists());
        }
        assert!(!home.join(".codex/config.toml").exists());
        assert!(!home.join(".claude/settings.json").exists());
        assert!(!root.join("worker-result.txt").exists());
        assert!(!beta_root.join("worker-result.txt").exists());
        remove(alias, &work.run);
        assert!(!home.join(".lynx-ssh-workers").join(&work.run).exists());
    }
}

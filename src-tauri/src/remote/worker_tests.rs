use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::*;
use crate::agents::activity::{AgentActivity, AgentStatus};
use crate::agents::hook_events;
use crate::changes::turn_changes::TurnChangeKind;
use crate::orchestration::service::quote_for_shell;
use crate::remote::hosts::RemoteHost;
use crate::remote::worker_stream::{Delivery, Subscription, Update, WorkerStreams};
use crate::remote::{server_fixture, ssh};

fn wait_for(description: &str, condition: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(8);
    while Instant::now() < end {
        if condition() {
            return;
        }
        thread::sleep(Duration::from_millis(25));
    }
    panic!("fixture timed out: {description}");
}

struct Fixture {
    folder: PathBuf,
    data: Value,
}

impl Fixture {
    fn load() -> Self {
        let path = PathBuf::from(std::env::var_os("LYNX_REMOTE_SSH_FIXTURE").expect("SSH fixture"));
        let folder = path.parent().unwrap().to_owned();
        assert!(folder.join("bin/claude").is_file(), "install fixture CLI");
        let data = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        Self { folder, data }
    }

    fn host(&self, name: &str) -> RemoteHost {
        RemoteHost {
            id: uuid::Uuid::new_v4().to_string(),
            label: name.into(),
            server_directory: None,
            status: Default::default(),
            connection_detail: None,
            alias: self.data["hosts"][name]["alias"].as_str().unwrap().into(),
        }
    }

    fn home(&self, name: &str) -> &Path {
        Path::new(self.data["hosts"][name]["home"].as_str().unwrap())
    }

    fn checkout(&self, host: &RemoteHost) -> RemoteCheckout {
        server_fixture::inspect(
            host,
            self.data["hosts"][&host.label]["root"].as_str().unwrap(),
        )
        .unwrap()
    }

    fn stop_host(&self, name: &str) -> Outage {
        let marker = self.folder.join(format!("{name}.offline"));
        fs::write(&marker, "").unwrap();
        let outage = Outage(marker);
        self.wait_host(name, "offline");
        outage
    }

    fn wait_host(&self, name: &str, state: &str) {
        let path = self.folder.join(format!("{name}.state"));
        wait_for(state, || {
            fs::read_to_string(&path).is_ok_and(|value| value.trim() == state)
        });
    }
}

struct Outage(PathBuf);
impl Drop for Outage {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

const PROMPT: &str = "Edit just one file. This is literal: $(touch CANNOT-EXECUTE-SHELL)";

fn bundle(host: &RemoteHost, root: &RemoteCheckout, worker: HarnessId) -> RemoteWorker {
    prepare(
        &host.alias,
        root,
        WorkerLaunch {
            harness: worker,
            unattended: false,
            effort: None,
            model: None,
            prompt: PROMPT,
        },
        LaunchMode::Manual,
    )
    .unwrap()
}

fn subscribe(
    streams: &WorkerStreams,
    host: &RemoteHost,
    root: &RemoteCheckout,
    worker: &RemoteWorker,
) -> Subscription {
    streams
        .subscribe(&host.id, &host.alias, &worker.run, root.clone())
        .unwrap()
}

fn start_worker(host: &RemoteHost, root: &RemoteCheckout, worker: &RemoteWorker) -> String {
    use std::io::Write;

    let id = uuid::Uuid::new_v4().to_string();
    let endpoint = server_fixture::endpoint(host).unwrap();
    let mut process =
        crate::terminal::remote_pty::spawn(&endpoint, &id, &root.path, 80, 24, &[]).unwrap();
    process
        .writer
        .write_all(format!("{}\r", quote_for_shell(&worker.command, false)).as_bytes())
        .unwrap();
    // The host daemon owns the session from here; the link lives on its own thread.
    Box::leak(Box::new(process));
    id
}

fn next(subscription: &Subscription) -> Delivery {
    match subscription
        .recv_timeout(Duration::from_secs(8))
        .expect("worker event")
    {
        Update::Batch(batch) => batch,
        Update::Rejected => panic!("worker event stream rejected"),
    }
}

fn approval(subscription: &Subscription, harness: HarnessId) -> (u64, Delivery) {
    let mut activity = AgentActivity::default();
    let mut saw = vec![];
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        assert!(Instant::now() < until);
        let batch = next(subscription);
        for event in &batch.events {
            let WorkerEvent::Hook { payload } = &event.event else {
                panic!("worker completes without approval");
            };
            assert!(!payload.to_string().contains("DO-NOT-RELAY-RAW-HOOK"));
            if let Some(hook) = hook_events::event_for(harness, payload)
                && let Some(status) = activity.on_hook(hook)
            {
                saw.push(status);
            }
            if saw.last() == Some(&AgentStatus::NeedsYou) {
                assert_eq!(
                    saw,
                    [
                        AgentStatus::Idle,
                        AgentStatus::Working,
                        AgentStatus::NeedsYou
                    ]
                );
                return (event.id, batch);
            }
            batch.acknowledge(event.id);
        }
    }
}

fn report_until_exit(subscription: &Subscription, mut cursor: u64, provider: &str) -> u64 {
    let mut reports = 0;
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        assert!(Instant::now() < until);
        let batch = next(subscription);
        for event in &batch.events {
            assert!(event.id > cursor);
            cursor = event.id;
            batch.acknowledge(cursor);
            match &event.event {
                WorkerEvent::Report { outcome, summary } => {
                    assert_eq!(outcome, "done");
                    assert!(summary.contains(provider));
                    reports += 1;
                }
                WorkerEvent::Exit { code } => {
                    assert_eq!(*code, 0);
                    assert_eq!(reports, 1, "one report per worker");
                    return cursor;
                }
                WorkerEvent::Hook { .. } => {}
            }
        }
    }
}

fn log_flushed(home: &Path, worker: &RemoteWorker, cursor: u64) {
    let journal = home
        .join(".lynx-ssh-workers")
        .join(&worker.run)
        .join("events.sqlite3");
    wait_for("SSH relay applied the acknowledgement", || {
        rusqlite::Connection::open_with_flags(&journal, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .and_then(|db| {
                db.query_row(
                    "SELECT count(*) FROM events WHERE id <= ?1",
                    [i64::try_from(cursor).unwrap()],
                    |row| row.get::<_, u32>(0),
                )
            })
            .is_ok_and(|count| count == 0)
    });
}

fn emit_report(host: &RemoteHost, worker: &RemoteWorker, summary: &str) {
    let path = Path::new(&worker.command).with_file_name("lynx-report");
    let command = format!(
        "exec {} done {}",
        quote_for_shell(path.to_str().unwrap(), false),
        quote_for_shell(summary, false)
    );
    let status = ssh::command(&host.alias)
        .unwrap()
        .args([
            "-T",
            "-o",
            "ClearAllForwardings=yes",
            "--",
            &host.alias,
            &command,
        ])
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
#[ignore = "requires disposable SSH and e2e/remote/fixture-worker.py installed as claude/codex"]
fn ssh_worker_event_stream_multiplexes_recovers_and_keeps_hosts_isolated() {
    let fixture = Fixture::load();
    let alpha = fixture.host("alpha");
    let beta = fixture.host("beta");
    let root = fixture.checkout(&alpha);
    let beta_root = fixture.checkout(&beta);
    let different = &mut root.clone();
    different.git_identity = "wrong".into();
    assert!(check(&alpha.alias, different, HarnessId::Claude).is_err());
    assert!(server_fixture::worker_worktree(&alpha, &root, "-not-allowed").is_err());

    let checkout_a = server_fixture::worker_worktree(&alpha, &root, "lynx-task-1a2b3c4d").unwrap();
    let checkout_b = server_fixture::worker_worktree(&alpha, &root, "lynx-task-2a3b4c5d").unwrap();
    let start = begin_turn(&alpha.alias, &checkout_b).unwrap();
    let claude = bundle(&alpha, &checkout_a, HarnessId::Claude);
    let codex = bundle(&alpha, &checkout_b, HarnessId::Codex);
    let beta_bundle = bundle(&beta, &beta_root, HarnessId::Codex);

    let streams = WorkerStreams::default();
    let a = subscribe(&streams, &alpha, &checkout_a, &claude);
    let b = subscribe(&streams, &alpha, &checkout_b, &codex);
    let beta_events = subscribe(&streams, &beta, &beta_root, &beta_bundle);
    let forged = subscribe(&streams, &beta, &checkout_a, &claude);
    assert!(matches!(
        forged.recv_timeout(Duration::from_secs(5)),
        Ok(Update::Rejected)
    ));

    let term_a = start_worker(&alpha, &checkout_a, &claude);
    let term_b = start_worker(&alpha, &checkout_b, &codex);
    let (ack_a, held_a) = approval(&a, HarnessId::Claude);
    // Do not settle A yet. B must still reach approval on the same connection.
    let (ack_b, batch_b) = approval(&b, HarnessId::Codex);
    batch_b.acknowledge(ack_b);
    drop(batch_b);
    assert_eq!(streams.starts_for(&alpha.id, &alpha.alias), 1);
    assert_eq!(streams.starts_for(&beta.id, &beta.alias), 1);
    // Drop without advancing the permission event. Only that event replays;
    // this simulates a consumer that couldn't persist the last item in a batch.
    drop(held_a);
    let ack_pending = next(&a);
    assert_eq!(ack_pending.events.len(), 1);
    assert_eq!(ack_pending.events[0].id, ack_a);
    ack_pending.acknowledge(ack_a);
    drop(ack_pending);
    log_flushed(fixture.home("alpha"), &claude, ack_a);
    log_flushed(fixture.home("alpha"), &codex, ack_b);

    let outage = fixture.stop_host("alpha");
    let before_push = Instant::now();
    emit_report(&beta, &beta_bundle, "beta stayed connected");
    let beta_report = next(&beta_events);
    assert!(before_push.elapsed() < Duration::from_secs(4));
    assert_eq!(beta_report.events.len(), 1);
    assert!(
        matches!(&beta_report.events[0].event, WorkerEvent::Report { summary, .. } if summary == "beta stayed connected")
    );
    beta_report.acknowledge(beta_report.events[0].id);
    drop(beta_report);
    assert_eq!(streams.starts_for(&beta.id, &beta.alias), 1);

    // Stop only the network transport. The real fixture CLIs in the daemon session
    // sessions can finish and durably queue reports while alpha is offline.
    for checkout in [&checkout_a, &checkout_b] {
        fs::write(
            Path::new(&checkout.path).join("allow-fixture-run"),
            "approval",
        )
        .unwrap();
        wait_for("remote work completed offline", || {
            Path::new(&checkout.path).join("worker-result.txt").exists()
        });
    }
    drop(outage);
    fixture.wait_host("alpha", "online");
    let done_a = report_until_exit(&a, ack_a, "using claude");
    let done_b = report_until_exit(&b, ack_b, "using codex");
    assert!(streams.starts_for(&alpha.id, &alpha.alias) >= 2);
    log_flushed(fixture.home("alpha"), &claude, done_a);
    log_flushed(fixture.home("alpha"), &codex, done_b);
    assert!(matches!(
        a.recv_timeout(Duration::from_millis(250)),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout)
    ));

    // A fresh desktop subscriber has no in-memory cursor. Acknowledged
    // reports are not replayed, but the most recent activity stays available.
    drop(a);
    let fresh = subscribe(&streams, &alpha, &checkout_a, &claude);
    let snapshot = next(&fresh);
    assert!(snapshot.events.is_empty());
    assert_eq!(
        snapshot.latest_hook.as_ref().unwrap()["hook_event_name"],
        "SessionEnd"
    );
    drop(snapshot);
    drop(fresh);
    drop(b);

    let result = end_turn(
        &alpha.alias,
        &checkout_b,
        &start,
        TurnWindow {
            started_at: 1,
            ended_at: 2,
            shared: false,
        },
    )
    .unwrap();
    assert!(
        result
            .files
            .iter()
            .any(|entry| entry.path == "worker-result.txt" && entry.kind == TurnChangeKind::Added)
    );
    assert!(
        !Path::new(&checkout_a.path)
            .join("CANNOT-EXECUTE-SHELL")
            .exists()
    );
    assert!(
        !Path::new(&checkout_b.path)
            .join("CANNOT-EXECUTE-SHELL")
            .exists()
    );
    assert!(!Path::new(&root.path).join("worker-result.txt").exists());
    assert!(
        !Path::new(&beta_root.path)
            .join("worker-result.txt")
            .exists()
    );
    assert!(!fixture.home("alpha").join(".codex/config.toml").exists());
    assert!(!fixture.home("alpha").join(".claude/settings.json").exists());

    for term in [&term_a, &term_b] {
        let _: serde_json::Value = server_fixture::endpoint(&alpha)
            .unwrap()
            .call(lynx_server::rpc::Request::TerminalKill {
                session: term.clone(),
            })
            .unwrap();
    }
    drop(beta_events);
    for (host, worker) in [(&alpha, claude), (&alpha, codex), (&beta, beta_bundle)] {
        remove(&host.alias, &worker.run);
        assert!(
            !fixture
                .home(&host.label)
                .join(".lynx-ssh-workers")
                .join(worker.run)
                .exists()
        );
    }
}

#[test]
#[ignore = "requires disposable SSH and the fixture Claude/Codex executables"]
fn ssh_stream_can_resume_a_worker_created_before_event_notifications() {
    let fixture = Fixture::load();
    let alpha = fixture.host("alpha");
    let root = fixture.checkout(&alpha);
    let worker = bundle(&alpha, &root, HarnessId::Codex);
    let launch = Path::new(&worker.command).with_file_name("launch.json");
    let mut legacy: Value = serde_json::from_slice(&fs::read(&launch).unwrap()).unwrap();
    legacy.as_object_mut().unwrap().remove("eventStream");
    fs::write(&launch, serde_json::to_vec(&legacy).unwrap()).unwrap();
    fs::remove_file(launch.with_file_name("event-wake")).unwrap();

    let streams = WorkerStreams::default();
    let subscription = subscribe(&streams, &alpha, &root, &worker);
    emit_report(&alpha, &worker, "before streaming");
    let message = next(&subscription);
    assert_eq!(message.events.len(), 1);
    message.acknowledge(message.events[0].id);
    log_flushed_after_drop(fixture.home("alpha"), &worker, message);
    emit_report(&alpha, &worker, "after streaming");
    let message = next(&subscription);
    assert!(matches!(&message.events[..], [Sequenced {
        event: WorkerEvent::Report { summary, .. }, ..
    }] if summary == "after streaming"));
    assert_eq!(streams.starts_for(&alpha.id, &alpha.alias), 1);
    drop(message);
    drop(subscription);
    remove(&alpha.alias, &worker.run);
}

fn log_flushed_after_drop(home: &Path, worker: &RemoteWorker, delivery: Delivery) {
    let cursor = delivery.events.last().unwrap().id;
    drop(delivery);
    log_flushed(home, worker, cursor);
}

#[test]
fn land_merge_uses_the_host_git_identity() {
    use std::io::Write as _;
    use std::process::Command;

    fn git(args: &[&str]) -> String {
        let output = Command::new("git")
            .args(args)
            .output()
            .expect("git fixture");
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    let fixture = tempfile::tempdir().unwrap();
    let home = fixture.path().join("home");
    fs::create_dir(&home).unwrap();
    fs::write(
        home.join(".gitconfig"),
        "[user]\n\tname = Host Person\n\temail = host@example.test\n",
    )
    .unwrap();
    let repo = fixture.path().join("repo");
    fs::create_dir(&repo).unwrap();
    git(&["-C", repo.to_str().unwrap(), "init", "-b", "main"]);
    fs::write(repo.join("file.txt"), "base\n").unwrap();
    git(&["-C", repo.to_str().unwrap(), "add", "."]);
    git(&[
        "-C",
        repo.to_str().unwrap(),
        "-c",
        "user.name=Setup",
        "-c",
        "user.email=setup@example.test",
        "commit",
        "-m",
        "Fixture",
    ]);
    let source = fixture.path().join("source");
    git(&[
        "-C",
        repo.to_str().unwrap(),
        "worktree",
        "add",
        "-b",
        "feature/land",
        source.to_str().unwrap(),
        "HEAD",
    ]);
    fs::write(source.join("feature.txt"), "from the worker\n").unwrap();
    git(&["-C", source.to_str().unwrap(), "add", "."]);
    git(&[
        "-C",
        source.to_str().unwrap(),
        "-c",
        "user.name=Setup",
        "-c",
        "user.email=setup@example.test",
        "commit",
        "-m",
        "Worker change",
    ]);

    // Run the same host helper the app sends over SSH, with HOME pointing at a
    // host whose global Git config carries the identity (B1).
    let helper_path = fixture.path().join("helper.py");
    fs::write(&helper_path, HELPER).unwrap();
    let run_helper = |request: Value| -> Value {
        let mut child = Command::new("python3")
            .arg(&helper_path)
            .env("HOME", &home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("python helper");
        child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(serde_json::to_vec(&request).unwrap().as_slice())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "helper: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    };
    // The checkout identity lynx-server records on import (checkout::inspect).
    let inspect = |path: &Path| -> Value {
        use std::os::unix::fs::MetadataExt;
        let path = fs::canonicalize(path).unwrap();
        let output = |args: &[&str]| {
            let out = Command::new("git")
                .arg("-C")
                .arg(&path)
                .args(args)
                .output()
                .unwrap();
            String::from_utf8(out.stdout).unwrap().trim().to_owned()
        };
        let common =
            fs::canonicalize(path.join(output(&["rev-parse", "--git-common-dir"]))).unwrap();
        let metadata = fs::metadata(&common).unwrap();
        serde_json::json!({
            "path": path.to_str().unwrap(),
            "gitCommonDir": common.to_str().unwrap(),
            "gitIdentity": format!("{}:{}", metadata.dev(), metadata.ino()),
            "branch": output(&["symbolic-ref", "--quiet", "--short", "HEAD"]),
            "head": output(&["rev-parse", "HEAD"]),
        })
    };
    let target = inspect(&repo);
    let source_checkout = inspect(&source);
    let landed = run_helper(serde_json::json!({
        "operation": "workerLand",
        "checkout": source_checkout,
        "target": target,
    }));
    assert_eq!(landed["result"], "merged feature/land");
    assert_eq!(
        git(&[
            "-C",
            repo.to_str().unwrap(),
            "log",
            "-1",
            "--format=%an %ae",
        ]),
        "Host Person host@example.test"
    );
    assert_eq!(
        fs::read_to_string(repo.join("feature.txt")).unwrap(),
        "from the worker\n"
    );
}

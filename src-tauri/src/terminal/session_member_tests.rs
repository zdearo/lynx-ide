//! The rules that tie a terminal session to its team member. The team is a fake that records what it was asked.

use std::sync::{Arc, Mutex};

use crate::agents::harness::harness_name;
use crate::agents::hook_hub::HookHub;
use crate::browser::SessionOwners;
use crate::persistence::{AppDatabase, TerminalSessionRecord};

use super::session_members::{Owner, SessionMembers};
use super::terminal_events::TerminalEventSink;
use super::terminal_manager::TerminalManager;
use super::terminal_test_support::RecordingSink;
use super::{Shell, TerminalError};
use crate::agents::harness::HarnessId;

#[derive(Default)]
struct FakeTeam {
    calls: Mutex<Vec<String>>,
    /// Refuses to give a session to a member.
    refuse: bool,
}

impl FakeTeam {
    fn calls(&self) -> Vec<String> {
        self.calls.lock().expect("lock").clone()
    }
}

impl SessionMembers for FakeTeam {
    fn attach(&self, member_id: &str, session: &str) -> Result<(), String> {
        self.calls
            .lock()
            .expect("lock")
            .push(format!("attach {member_id} {session}"));
        if self.refuse {
            Err("the team refused".to_owned())
        } else {
            Ok(())
        }
    }

    fn adopt(
        &self,
        session: &str,
        worktree: &str,
        harness: Option<HarnessId>,
    ) -> Result<(), String> {
        let harness = harness.map_or("-", harness_name);
        self.calls
            .lock()
            .expect("lock")
            .push(format!("adopt {session} {worktree} {harness}"));
        Ok(())
    }

    fn dismiss_holder(&self, session: &str) -> Result<(), String> {
        self.calls
            .lock()
            .expect("lock")
            .push(format!("dismiss {session}"));
        Ok(())
    }
}

fn manager(
    team: Option<Arc<FakeTeam>>,
    database: Option<Arc<AppDatabase>>,
) -> (TerminalManager, Arc<RecordingSink>) {
    let sink = Arc::new(RecordingSink::default());
    let shell = Arc::new(|| Shell {
        program: "/bin/sh".to_owned(),
        args: Vec::new(),
    });
    let manager = TerminalManager::new(
        shell,
        Arc::clone(&sink) as Arc<dyn TerminalEventSink>,
        HookHub::disabled(),
        SessionOwners::default(),
        None,
        database,
    );
    if let Some(team) = team {
        manager.set_session_members(team);
    }
    (manager, sink)
}

fn dir() -> tempfile::TempDir {
    tempfile::tempdir().expect("temp dir")
}

fn path(dir: &tempfile::TempDir) -> String {
    dir.path().to_string_lossy().into_owned()
}

#[test]
fn a_loose_session_gets_its_member_before_it_starts() {
    let team = Arc::new(FakeTeam::default());
    let (manager, _) = manager(Some(Arc::clone(&team)), None);
    let dir = dir();

    let info = manager
        .create(&path(&dir), Some("sleep 30"), 80, 24, Owner::Loose)
        .expect("create");

    assert_eq!(
        team.calls(),
        [format!("adopt {} {} -", info.id, path(&dir))]
    );
    manager.close_all();
}

#[test]
fn a_session_for_a_member_is_attached_to_that_member() {
    let team = Arc::new(FakeTeam::default());
    let (manager, _) = manager(Some(Arc::clone(&team)), None);
    let dir = dir();

    let info = manager
        .create(
            &path(&dir),
            Some("sleep 30"),
            80,
            24,
            Owner::Member("m1".to_owned()),
        )
        .expect("create");

    assert_eq!(team.calls(), [format!("attach m1 {}", info.id)]);
    manager.close_all();
}

#[test]
fn a_session_the_team_refuses_starts_no_process() {
    let team = Arc::new(FakeTeam {
        refuse: true,
        ..FakeTeam::default()
    });
    let (manager, _) = manager(Some(team), None);
    let dir = dir();

    let result = manager.create(
        &path(&dir),
        Some("sleep 30"),
        80,
        24,
        Owner::Member("m1".to_owned()),
    );

    assert!(matches!(result, Err(TerminalError::Refused(_))));
    assert!(manager.list().is_empty());
}

#[test]
fn a_session_for_a_member_needs_the_team_to_be_ready() {
    let (manager, _) = manager(None, None);
    let dir = dir();

    let result = manager.create(&path(&dir), None, 80, 24, Owner::Loose);

    assert!(matches!(result, Err(TerminalError::Refused(_))));
}

#[test]
fn a_bot_command_has_no_member_and_is_not_kept() {
    let team = Arc::new(FakeTeam::default());
    let database_dir = dir();
    let database = Arc::new(AppDatabase::open(&database_dir.path().join("app.db")).expect("open"));
    let (manager, _) = manager(Some(Arc::clone(&team)), Some(Arc::clone(&database)));
    let dir = dir();

    let info = manager
        .create(&path(&dir), Some("sleep 30; exit"), 80, 24, Owner::None)
        .expect("create");

    assert!(team.calls().is_empty());
    assert!(database.terminal_session(&info.id).expect("read").is_none());
    manager.close_all();
}

#[test]
fn a_loose_session_that_fails_to_start_leaves_no_member() {
    let team = Arc::new(FakeTeam::default());
    let (manager, _) = manager(Some(Arc::clone(&team)), None);
    let missing = dir();
    let gone = path(&missing);
    drop(missing);

    let result = manager.create(&gone, Some("sleep 30"), 80, 24, Owner::Loose);

    assert!(result.is_err());
    let calls = team.calls();
    assert_eq!(calls.len(), 2, "adopted, then dismissed: {calls:?}");
    assert!(calls[0].starts_with("adopt "));
    assert!(calls[1].starts_with("dismiss "));
}

#[test]
fn closing_by_the_person_dismisses_the_member_and_the_backend_closing_does_not() {
    let team = Arc::new(FakeTeam::default());
    let (manager, _) = manager(Some(Arc::clone(&team)), None);
    let dir = dir();
    let by_backend = manager
        .create(
            &path(&dir),
            Some("sleep 30"),
            80,
            24,
            Owner::Member("m1".to_owned()),
        )
        .expect("create");
    let by_person = manager
        .create(
            &path(&dir),
            Some("sleep 30"),
            80,
            24,
            Owner::Member("m2".to_owned()),
        )
        .expect("create");
    team.calls.lock().expect("lock").clear();

    manager.close_and_announce(&by_backend.id).expect("close");
    manager.close(&by_person.id).expect("close");

    assert_eq!(team.calls(), [format!("dismiss {}", by_person.id)]);
}

#[test]
fn restore_gives_a_member_to_a_session_that_can_be_restored_and_not_to_an_ended_one() {
    let team = Arc::new(FakeTeam::default());
    let database_dir = dir();
    let database = Arc::new(AppDatabase::open(&database_dir.path().join("app.db")).expect("open"));
    let work = dir();
    let record = |id: &str, harness: Option<&str>, resume: Option<&str>| TerminalSessionRecord {
        id: id.to_owned(),
        worktree_path: path(&work),
        harness: harness.map(str::to_owned),
        command: None,
        shell: "/bin/sh".to_owned(),
        resume_id: resume.map(str::to_owned),
        started_at: 1,
        ended_at: None,
        exit_code: None,
        open_at_quit: false,
        agent_title: None,
    };
    database
        .insert_terminal_session(&record("waiting", Some("claude"), Some("conv-1")))
        .expect("insert");
    database
        .insert_terminal_session(&record("gone", None, None))
        .expect("insert");
    database.end_terminal_session("gone", None).expect("end");
    let (manager, _) = manager(Some(Arc::clone(&team)), Some(Arc::clone(&database)));

    manager.restore();

    let calls = team.calls();
    assert_eq!(
        calls,
        [format!("adopt waiting {} claude", path(&work))],
        "only the session that waits to be restored gets a member"
    );
}

#[test]
fn closing_a_session_that_waits_to_be_restored_dismisses_its_member() {
    let team = Arc::new(FakeTeam::default());
    let database_dir = dir();
    let database = Arc::new(AppDatabase::open(&database_dir.path().join("app.db")).expect("open"));
    let work = dir();
    database
        .insert_terminal_session(&TerminalSessionRecord {
            id: "waiting".to_owned(),
            worktree_path: path(&work),
            harness: Some("claude".to_owned()),
            command: None,
            shell: "/bin/sh".to_owned(),
            resume_id: Some("conv-1".to_owned()),
            started_at: 1,
            ended_at: None,
            exit_code: None,
            open_at_quit: false,
            agent_title: None,
        })
        .expect("insert");
    let (manager, _) = manager(Some(Arc::clone(&team)), Some(Arc::clone(&database)));
    manager.restore();
    team.calls.lock().expect("lock").clear();

    manager.close("waiting").expect("close");

    assert_eq!(team.calls(), ["dismiss waiting"]);
    assert!(
        database
            .restorable_terminal_sessions()
            .expect("read")
            .is_empty()
    );
}

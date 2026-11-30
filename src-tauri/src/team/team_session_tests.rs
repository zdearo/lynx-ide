//! A terminal session and its team member, together: real shells on the PTY and the real team service.
//! Unix-only, because the sessions run `sh`.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::agents::harness::HarnessId;
use crate::agents::hook_hub::HookHub;
use crate::browser::SessionOwners;
use crate::persistence::AppDatabase;
use crate::terminal::Shell;
use crate::terminal::session_members::Owner;
use crate::terminal::session_members::SessionMembers;
use crate::terminal::terminal_events::TerminalEventSink;
use crate::terminal::terminal_manager::TerminalManager;

use super::team_error::TeamError;
use super::team_model::NewTeamMember;
use super::team_service::TeamService;
use super::team_session_members::TeamSessionMembers;

/// The screen is not part of these tests: sessions are started and closed, and nothing is shown.
struct Silent;

impl TerminalEventSink for Silent {
    fn output(&self, _id: &str, _seq: u32, _data: String) {}
    fn exit(&self, _id: &str, _exit_code: Option<i32>) {}
}

struct Fixture {
    _dir: tempfile::TempDir,
    worktree: String,
    team: Arc<TeamService>,
    terminals: TerminalManager,
    /// How many times the team said it changed.
    changes: Arc<AtomicUsize>,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().expect("temp dir");
    let database = Arc::new(AppDatabase::open(&dir.path().join("app.db")).expect("open"));
    let team = Arc::new(TeamService::new(Arc::clone(&database), Box::new(|_| true)));
    let terminals = TerminalManager::new(
        Arc::new(|| Shell {
            program: "/bin/sh".to_owned(),
            args: Vec::new(),
        }),
        Arc::new(Silent),
        HookHub::disabled(),
        SessionOwners::default(),
        None,
        Some(database),
    );
    let changes = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&changes);
    terminals.set_session_members(Arc::new(TeamSessionMembers::new(
        Arc::clone(&team),
        Box::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        }),
    )));
    Fixture {
        worktree: dir.path().to_string_lossy().into_owned(),
        _dir: dir,
        team,
        terminals,
        changes,
    }
}

fn agent(role: &str, worktree: &str, session_id: Option<&str>) -> NewTeamMember {
    NewTeamMember::Agent {
        role: role.to_owned(),
        harness: Some(HarnessId::Claude),
        parent_id: None,
        orchestrator: false,
        task: String::new(),
        acceptance: String::new(),
        depends_on: Vec::new(),
        worktree: worktree.to_owned(),
        session_id: session_id.map(str::to_owned),
        key: None,
        start_when_released: false,
    }
}

#[test]
fn a_worker_session_belongs_to_the_one_member_it_was_started_for() {
    let f = fixture();
    let member = f
        .team
        .add_member(agent("Builder", &f.worktree, None))
        .expect("add the member");

    let session = f
        .terminals
        .create(
            &f.worktree,
            Some("sleep 30"),
            80,
            24,
            Owner::Member(member.id.clone()),
        )
        .expect("the worker's terminal starts");
    // What the orchestration does next: its worker's details. The session it names is already the member's.
    f.team
        .start_worker(
            &member.id,
            HarnessId::Claude,
            &session.id,
            &f.worktree,
            "coordinator",
        )
        .expect("the worker starts without a second member");

    let members = f.team.members().expect("read");
    assert_eq!(members.len(), 1, "one member, not one for the terminal too");
    assert_eq!(members[0].session_id.as_deref(), Some(session.id.as_str()));
    f.terminals.close_all();
}

#[test]
fn a_session_a_member_already_holds_is_not_given_to_a_second_member() {
    let f = fixture();
    let first = f
        .team
        .add_member(agent("Shell", &f.worktree, Some("adopted-1")))
        .expect("add the member");

    assert!(matches!(
        f.team
            .add_member(agent("Shell", &f.worktree, Some("adopted-1"))),
        Err(TeamError::SessionTaken)
    ));
    // Adopting a session its member holds answers with that member, as a restart does.
    let again = f
        .team
        .adopt_session("adopted-1", &f.worktree, None)
        .expect("the holder answers");

    assert_eq!(again.id, first.id);
    assert_eq!(f.team.members().expect("read").len(), 1);
    assert!(matches!(
        f.team.adopt_session("adopted-1", "/elsewhere", None),
        Err(TeamError::SessionTaken)
    ));
}

#[test]
fn a_person_s_terminal_gets_a_member_and_closing_it_dismisses_the_member() {
    let f = fixture();

    let session = f
        .terminals
        .create(&f.worktree, Some("sleep 30"), 80, 24, Owner::Loose)
        .expect("a plain terminal starts");
    let members = f.team.members().expect("read");
    assert_eq!(members.len(), 1, "the terminal has a member of its own");
    assert_eq!(members[0].session_id.as_deref(), Some(session.id.as_str()));
    let changes_before = f.changes.load(Ordering::SeqCst);

    f.terminals.close(&session.id).expect("close");

    assert!(f.team.members().expect("read").is_empty());
    assert!(
        f.changes.load(Ordering::SeqCst) > changes_before,
        "the screen hears of it"
    );
}

#[test]
fn a_backend_close_keeps_the_worker_member_so_its_card_can_show_how_it_ended() {
    let f = fixture();
    let member = f
        .team
        .add_member(agent("Builder", &f.worktree, None))
        .expect("add the member");
    let session = f
        .terminals
        .create(
            &f.worktree,
            Some("sleep 30"),
            80,
            24,
            Owner::Member(member.id.clone()),
        )
        .expect("start");

    f.terminals
        .close_and_announce(&session.id)
        .expect("the backend ends it");

    let members = f.team.members().expect("read");
    assert_eq!(members.len(), 1, "the member stays");
    assert_eq!(members[0].session_id.as_deref(), Some(session.id.as_str()));
}

#[test]
fn a_loose_member_of_an_agent_is_named_as_the_screen_names_the_agent() {
    let f = fixture();

    let members = TeamSessionMembers::new(Arc::clone(&f.team), Box::new(|| {}));
    members
        .adopt("agent-session", &f.worktree, Some(HarnessId::Claude))
        .expect("adopt");

    let members = f.team.members().expect("read");
    assert_eq!(members.len(), 1);
    assert_eq!(members[0].role, "Claude Code");
}

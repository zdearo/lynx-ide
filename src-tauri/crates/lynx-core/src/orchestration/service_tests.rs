//! The coordination rules, tested with a host in memory: no terminal, no worktree, no settings file.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::agents::activity::AgentStatus;
use crate::agents::harness::HarnessId;
use crate::changes::turn_changes::{
    TurnChangeKind, TurnChanges, TurnFile, TurnSnapshot, TurnWindow,
};
use crate::orchestration::member_queries::QueryDisplay;
use crate::orchestration::{AgentEffort, OrchestrationConfig};
use crate::storage::Database;
use crate::team::team_error::TeamError;
use crate::team::team_model::QueryState;
use crate::team::team_model::{
    DispatchState, MessageKind, NewTeamMember, Outcome, TaskState, TeamMember, TeamMemberKind,
};
use crate::team::team_service::TeamService;

use super::reports::ReportSource;
use super::service::ChatWorker;
use super::service::free_to_type;
use super::service::{
    Assignment, FirstPrompt, LaunchSetup, NewMember, Orchestration, OrchestrationError, WorkerHost,
    WorkerWorktree,
};

/// The terminals and worktrees of a test: what it started, stopped and was asked to type.
#[derive(Default)]
pub struct FakeHost {
    /// Whether orchestration asks for a worker's reports to close the worker, as the setting says.
    /// Whether orchestration is off in Lynx's settings.
    pub off: bool,
    remote_available: bool,
    targeted_worktrees: HashMap<String, String>,
    running: Mutex<Vec<String>>,
    left: Mutex<Vec<String>>,
    statuses: Mutex<HashMap<String, AgentStatus>>,
    drafts: Mutex<Vec<String>>,
    started: Mutex<Vec<(String, String)>>,
    stopped: Mutex<Vec<String>>,
    notified: Mutex<Vec<String>>,
    sent: Mutex<Vec<(String, String)>>,
    pasted: Mutex<Vec<(String, String)>>,
    submitted: Mutex<Vec<(String, String, bool)>>,
    prompts: Mutex<Vec<String>>,
    landed: Mutex<Vec<(String, String)>>,
    /// Coordinators whose workers run in their own conversation, and the ones started there.
    chat_coordinators: Vec<String>,
    chat_started: Mutex<Vec<(String, String)>>,
    efforts: Mutex<Vec<Option<AgentEffort>>>,
    /// The worktrees whose turns began, one entry per turn.
    turn_begins: Mutex<Vec<String>>,
    /// What the next turn's end reads, when a test says so; an empty change list otherwise.
    turn_end: Mutex<Option<Result<TurnChanges, String>>>,
    /// Whether reading a worktree when a turn starts fails.
    capture_fails: bool,
    /// Whether typing text into a terminal fails.
    pastes_fail: bool,
}

impl FakeHost {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn disabled() -> Self {
        Self {
            off: true,
            ..Self::default()
        }
    }

    /// Whether the person has text in the session's input, which holds back a question.
    pub fn set_draft(&self, session: &str, draft: bool) {
        let mut drafts = self
            .drafts
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        drafts.retain(|other| other != session);
        if draft {
            drafts.push(session.to_owned());
        }
    }

    /// The effort each launch line was built with, in order.
    pub fn efforts(&self) -> Vec<Option<AgentEffort>> {
        self.efforts
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    /// The worker's process ended on its own, as an agent does when it exits.
    pub fn end(&self, session: &str) {
        self.running
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .retain(|running| running != session);
    }

    pub fn set_status(&self, session: &str, status: AgentStatus) {
        self.statuses
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(session.to_owned(), status);
    }

    /// The (worktree, command) of every terminal started, in order.
    pub fn started(&self) -> Vec<(String, String)> {
        self.started
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub fn stopped(&self) -> Vec<String> {
        self.stopped
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub fn notified(&self) -> Vec<String> {
        self.notified
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    /// The text of every prompt file written, in order.
    pub fn prompts(&self) -> Vec<String> {
        self.prompts
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub fn landed(&self) -> Vec<(String, String)> {
        self.landed
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub fn pasted(&self) -> Vec<(String, String)> {
        self.pasted
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub fn submitted(&self) -> Vec<(String, String, bool)> {
        self.submitted
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub fn sent(&self) -> Vec<(String, String)> {
        self.sent
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }
}

impl FakeHost {
    pub fn failing_captures() -> Self {
        Self {
            capture_fails: true,
            ..Self::default()
        }
    }

    pub fn failing_pastes() -> Self {
        Self {
            pastes_fail: true,
            ..Self::default()
        }
    }

    pub fn set_turn_end(&self, result: Result<TurnChanges, String>) {
        *self
            .turn_end
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(result);
    }

    pub fn turns_begun(&self) -> usize {
        self.turn_begins
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .len()
    }
}

impl WorkerHost for FakeHost {
    fn member_left(&self, member: &str) {
        self.left.lock().expect("left").push(member.to_owned());
    }

    fn runs_chat_worker(&self, caller: &str, _worktree: &str, _harness: HarnessId) -> bool {
        self.chat_coordinators.iter().any(|chat| chat == caller)
    }

    fn start_chat_worker(&self, worker: ChatWorker<'_>) -> Result<String, String> {
        let session = format!("worker-{}", worker.member_id);
        self.chat_started
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push((worker.caller.to_owned(), worker.worktree.to_owned()));
        self.running
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(session.clone());
        Ok(session)
    }

    fn ensure_agent(&self, worktree: &str, harness: HarnessId) -> Result<bool, String> {
        if !worktree.starts_with("lynx-ssh:") {
            return Ok(self.agent_on(harness));
        }
        if self.remote_available {
            Ok(true)
        } else {
            Err("The CLI is not installed on the selected SSH host.".to_owned())
        }
    }

    fn begin_turn(&self, worktree: &str) -> Result<TurnSnapshot, String> {
        self.turn_begins
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(worktree.to_owned());
        if self.capture_fails {
            Err("the worktree cannot be read".to_owned())
        } else {
            Ok(TurnSnapshot::default())
        }
    }

    fn end_turn(
        &self,
        _worktree: &str,
        _begin: &TurnSnapshot,
        window: TurnWindow,
    ) -> Result<TurnChanges, String> {
        let scripted = self
            .turn_end
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        scripted.unwrap_or_else(|| {
            Ok(TurnChanges {
                started_at: window.started_at,
                ended_at: window.ended_at,
                shared: window.shared,
                truncated: false,
                files: Vec::new(),
            })
        })
    }

    fn settings(&self) -> OrchestrationConfig {
        OrchestrationConfig { enabled: !self.off }
    }

    fn bot_target(
        &self,
        _caller: &str,
        target: Option<&crate::orchestration::ProjectTarget>,
    ) -> Result<Option<String>, String> {
        target
            .map(|target| {
                self.targeted_worktrees
                    .get(&target.project_id)
                    .cloned()
                    .ok_or_else(|| "target not available".to_owned())
            })
            .transpose()
    }

    fn new_worktree(&self, from: &str, name: &str) -> Result<String, String> {
        Ok(format!("{from}/{name}"))
    }

    fn prompt_file(&self, text: &str) -> Result<String, String> {
        self.prompts
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(text.to_owned());
        Ok("/prompts/task.md".to_owned())
    }

    fn launch_line(
        &self,
        _worktree: &str,
        harness: HarnessId,
        _unattended: bool,
        effort: Option<AgentEffort>,
    ) -> String {
        self.efforts
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(effort);
        format!("agent-{}", crate::agents::harness::harness_name(harness))
    }

    fn ready_for_input(&self, session: &str) -> bool {
        let drafted = self
            .drafts
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .iter()
            .any(|other| other == session);
        free_to_type(self.status(session), drafted)
    }

    fn start(&self, _member_id: &str, worktree: &str, command: &str) -> Result<String, String> {
        if worktree.starts_with("lynx-ssh:") {
            assert_eq!(self.turn_begins.lock().unwrap().last().unwrap(), worktree);
        }
        let mut started = self
            .started
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let session = format!("session-{}", started.len() + 1);
        started.push((worktree.to_owned(), command.to_owned()));
        self.running
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(session.clone());
        Ok(session)
    }

    fn running(&self, session: &str) -> bool {
        self.running
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .iter()
            .any(|running| running == session)
    }

    fn status(&self, session: &str) -> Option<AgentStatus> {
        self.statuses
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(session)
            .copied()
    }

    fn output(&self, session: &str) -> Result<String, String> {
        Ok(format!("the screen of {session}"))
    }

    fn stop(&self, session: &str) {
        self.end(session);
        self.stopped
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(session.to_owned());
    }

    fn notify(&self, session: &str) {
        self.notified
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(session.to_owned());
    }

    fn land(&self, from: &str, into: &str) -> Result<String, String> {
        self.landed
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push((from.to_owned(), into.to_owned()));
        Ok("merged".to_owned())
    }

    fn send(&self, session: &str, text: &str) -> Result<(), String> {
        self.sent
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push((session.to_owned(), text.to_owned()));
        Ok(())
    }

    fn send_pasted(&self, session: &str, text: &str) -> Result<(), String> {
        if self.pastes_fail {
            return Err("the terminal refused the text".to_owned());
        }
        self.pasted
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push((session.to_owned(), text.to_owned()));
        self.send(session, text)
    }

    /// The shell reads the prompt file as the first message, the way a POSIX shell does.
    fn first_prompt(&self, path: &str, text: &str) -> FirstPrompt {
        FirstPrompt {
            argument: format!("\"$(cat {path})\""),
            shown: text.to_owned(),
            echoed: false,
            windows: cfg!(windows),
        }
    }

    fn submit_when_shown(&self, session: &str, text: &str, echoed: bool) {
        self.submitted
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push((session.to_owned(), text.to_owned(), echoed));
    }
}

/// A team with one orchestrator agent, `lead`, in `/repo/app`, and an orchestration over it.
pub struct Fixture {
    _dir: tempfile::TempDir,
    pub team: Arc<TeamService>,
    pub host: Arc<FakeHost>,
    pub orchestration: Orchestration,
    pub lead: TeamMember,
}

pub const LEAD_SESSION: &str = "lead-session";
pub const WORKTREE: &str = if cfg!(windows) {
    r"C:\repo\app"
} else {
    "/repo/app"
};
pub const OTHER_WORKTREE: &str = if cfg!(windows) {
    r"C:\repo\docs"
} else {
    "/repo/docs"
};

pub fn fixture_with(host: FakeHost) -> Fixture {
    let dir = tempfile::tempdir().expect("temp dir");
    let database = Arc::new(Database::open(&dir.path().join("app.db")).expect("database"));
    let team = Arc::new(TeamService::new(Arc::clone(&database), Box::new(|_| true)));
    let host = Arc::new(host);
    let mut orchestration =
        Orchestration::new(Arc::clone(&team), Arc::clone(&host) as Arc<dyn WorkerHost>);
    orchestration.done_settle = Duration::ZERO;
    let lead = team
        .add_member(NewTeamMember::Agent {
            role: "Lead".to_owned(),
            harness: Some(HarnessId::Claude),
            parent_id: None,
            orchestrator: true,
            task: String::new(),
            acceptance: String::new(),
            depends_on: Vec::new(),
            worktree: WORKTREE.to_owned(),
            session_id: Some(LEAD_SESSION.to_owned()),
            key: None,
            start_when_released: false,
        })
        .expect("the lead joins the team");
    Fixture {
        _dir: dir,
        team,
        host,
        orchestration,
        lead,
    }
}

pub fn fixture() -> Fixture {
    fixture_with(FakeHost::new())
}

impl Fixture {
    /// Adds a member under the lead, with a task and what it waits for.
    pub fn add(&self, role: &str, task: &str, depends_on: Vec<String>) -> TeamMember {
        self.orchestration
            .add_member(LEAD_SESSION, None, role, task, "", depends_on)
            .expect("the lead adds a member")
    }

    pub fn member(&self, id: &str) -> TeamMember {
        self.team
            .members()
            .expect("members")
            .into_iter()
            .find(|member| member.id == id)
            .expect("the member is in the team")
    }
}

#[test]
fn a_member_added_by_the_lead_is_a_pending_task_with_no_agent_yet() {
    let fixture = fixture();

    let writer = fixture.add("Writer", "Escreva o guia", Vec::new());

    assert_eq!(writer.parent_id.as_deref(), Some(fixture.lead.id.as_str()));
    assert_eq!(writer.task_state, Some(TaskState::Pending));
    assert_eq!(
        writer.harness, None,
        "an agent is chosen when the worker starts"
    );
    assert_eq!(
        writer.worktree, WORKTREE,
        "the member joins the lead's team"
    );
}

#[test]
fn a_member_is_only_added_by_an_orchestrator_with_a_task() {
    let fixture = fixture();
    assert!(matches!(
        fixture
            .orchestration
            .add_member(LEAD_SESSION, None, "Writer", "  ", "", Vec::new()),
        Err(OrchestrationError::InvalidText(_))
    ));

    assert_eq!(
        fixture
            .orchestration
            .add_member("stranger", None, "Writer", "Escreva", "", Vec::new()),
        Err(OrchestrationError::NotInTeam)
    );

    let plain = fixture
        .team
        .add_member(NewTeamMember::Agent {
            role: "Plain".to_owned(),
            harness: Some(HarnessId::Codex),
            parent_id: None,
            orchestrator: false,
            task: String::new(),
            acceptance: String::new(),
            depends_on: Vec::new(),
            worktree: WORKTREE.to_owned(),
            session_id: Some("plain-session".to_owned()),
            key: None,
            start_when_released: false,
        })
        .expect("a plain member");
    assert!(!plain.orchestrator);
    assert_eq!(
        fixture.orchestration.add_member(
            "plain-session",
            None,
            "Writer",
            "Escreva",
            "",
            Vec::new()
        ),
        Err(OrchestrationError::NotAnOrchestrator)
    );
}

#[test]
fn an_orchestrator_only_manages_its_own_members() {
    let fixture = fixture();
    let writer = fixture.add("Writer", "Escreva", Vec::new());
    let other = fixture
        .team
        .add_member(NewTeamMember::Agent {
            role: "Other".to_owned(),
            harness: None,
            parent_id: None,
            orchestrator: true,
            task: String::new(),
            acceptance: String::new(),
            depends_on: Vec::new(),
            worktree: WORKTREE.to_owned(),
            session_id: Some("other-session".to_owned()),
            key: None,
            start_when_released: false,
        })
        .expect("another orchestrator");
    let theirs = fixture
        .orchestration
        .add_member("other-session", None, "Theirs", "Revise", "", Vec::new())
        .expect("the other orchestrator adds one");

    assert!(matches!(
        fixture.orchestration.start_worker(
            LEAD_SESSION,
            &theirs.id,
            HarnessId::Claude,
            WorkerWorktree::Current,
            LaunchSetup::default()
        ),
        Err(OrchestrationError::UnknownMember(_))
    ));
    assert!(matches!(
        fixture
            .orchestration
            .dismiss_member(LEAD_SESSION, &theirs.id),
        Err(OrchestrationError::UnknownMember(_))
    ));
    fixture
        .orchestration
        .dismiss_member(LEAD_SESSION, &writer.id)
        .expect("its own member goes");
    assert_ne!(other.id, writer.id);
    // Only the one that went: what its workers left on a host goes with it.
    assert_eq!(*fixture.host.left.lock().expect("left"), [writer.id]);
}

#[test]
fn a_worker_starts_for_its_member_and_its_report_reaches_the_lead() {
    let fixture = fixture();
    let writer = fixture.add("Writer", "Escreva o guia", Vec::new());

    let started = fixture
        .orchestration
        .start_worker(
            LEAD_SESSION,
            &writer.id,
            HarnessId::Claude,
            WorkerWorktree::Current,
            LaunchSetup::default(),
        )
        .expect("the worker starts");

    assert_eq!(started.harness, HarnessId::Claude);
    let member = fixture.member(&writer.id);
    assert_eq!(member.task_state, Some(TaskState::Running));
    assert_eq!(member.dispatch_state, Some(DispatchState::Running));
    assert_eq!(
        member.session_id.as_deref(),
        Some(started.session_id.as_str())
    );
    assert_eq!(
        member.worktree, WORKTREE,
        "the team's worktree is the member's own"
    );
    assert_eq!(member.execution_worktree.as_deref(), Some(WORKTREE));
    assert!(
        fixture.host.started()[0]
            .1
            .ends_with("-- \"$(cat /prompts/task.md)\""),
        "the shell reads the task file into the worker's first message"
    );

    fixture
        .orchestration
        .report(&started.session_id, Outcome::Done, "Guia escrito")
        .expect("the worker reports");

    let member = fixture.member(&writer.id);
    assert_eq!(member.task_state, Some(TaskState::Done));
    let check = fixture
        .orchestration
        .check(LEAD_SESSION, Duration::ZERO)
        .expect("the lead checks");
    assert_eq!(check.messages.len(), 1);
    assert_eq!(check.messages[0].kind, MessageKind::Done);
    assert_eq!(check.messages[0].member_id, writer.id);
    assert_eq!(check.messages[0].body, "Guia escrito");
    assert!(
        fixture
            .orchestration
            .check(LEAD_SESSION, Duration::ZERO)
            .expect("the lead checks again")
            .messages
            .is_empty(),
        "a report reaches the lead once"
    );
    assert_eq!(fixture.host.notified(), vec![LEAD_SESSION.to_owned()]);
}

#[test]
fn a_task_waits_for_the_tasks_it_depends_on() {
    let fixture = fixture();
    let research = fixture.add("Researcher", "Pesquise", Vec::new());
    let tests = fixture.add("Tester", "Teste", vec![research.id.clone()]);

    assert!(matches!(
        fixture
            .orchestration
            .start_worker(LEAD_SESSION, &tests.id, HarnessId::Claude, WorkerWorktree::Current, LaunchSetup::default()),
        Err(OrchestrationError::WaitingFor(names)) if names == "Researcher"
    ));

    let started = fixture
        .orchestration
        .start_worker(
            LEAD_SESSION,
            &research.id,
            HarnessId::Claude,
            WorkerWorktree::Current,
            LaunchSetup::default(),
        )
        .expect("the first starts");
    fixture
        .orchestration
        .report(&started.session_id, Outcome::Done, "Pronto")
        .expect("it reports");

    fixture
        .orchestration
        .start_worker(
            LEAD_SESSION,
            &tests.id,
            HarnessId::Claude,
            WorkerWorktree::Current,
            LaunchSetup::default(),
        )
        .expect("the second starts once the first is done");
}

#[test]
fn a_worker_in_a_new_worktree_keeps_its_place_under_the_lead() {
    let fixture = fixture();
    let writer = fixture.add("Writer", "Escreva", Vec::new());

    let started = fixture
        .orchestration
        .start_worker(
            LEAD_SESSION,
            &writer.id,
            HarnessId::Codex,
            WorkerWorktree::New,
            LaunchSetup::default(),
        )
        .expect("the worker starts in a worktree of its own");

    assert_eq!(
        started.worktree_path,
        format!("{WORKTREE}/lynx-task-{}", &writer.id[..8])
    );
    let member = fixture.member(&writer.id);
    assert_eq!(
        member.worktree, WORKTREE,
        "the tree stays in the lead's worktree"
    );
    assert_eq!(member.parent_id.as_deref(), Some(fixture.lead.id.as_str()));
    assert_eq!(
        member.execution_worktree.as_deref(),
        Some(started.worktree_path.as_str())
    );
}

#[test]
fn a_worker_cannot_coordinate_or_report_for_another_member() {
    let fixture = fixture();
    let writer = fixture.add("Writer", "Escreva", Vec::new());
    let started = fixture
        .orchestration
        .start_worker(
            LEAD_SESSION,
            &writer.id,
            HarnessId::Claude,
            WorkerWorktree::Current,
            LaunchSetup::default(),
        )
        .expect("the worker starts");

    assert_eq!(
        fixture
            .orchestration
            .add_member(&started.session_id, None, "Sub", "Faça", "", Vec::new()),
        Err(OrchestrationError::WorkerCannotCoordinate)
    );
    assert_eq!(
        fixture
            .orchestration
            .report("unknown-session", Outcome::Done, "x"),
        Err(OrchestrationError::NotAWorker)
    );
}

#[test]
fn a_member_with_a_running_worker_cannot_leave_the_team() {
    let fixture = fixture();
    let writer = fixture.add("Writer", "Escreva", Vec::new());
    let started = fixture
        .orchestration
        .start_worker(
            LEAD_SESSION,
            &writer.id,
            HarnessId::Claude,
            WorkerWorktree::Current,
            LaunchSetup::default(),
        )
        .expect("the worker starts");

    assert!(matches!(
        fixture
            .orchestration
            .dismiss_member(LEAD_SESSION, &writer.id),
        Err(OrchestrationError::WorkerRunning(_))
    ));

    fixture
        .orchestration
        .stop_worker(LEAD_SESSION, &writer.id)
        .expect("the worker stops");
    fixture
        .orchestration
        .dismiss_member(LEAD_SESSION, &writer.id)
        .expect("a stopped worker's member can leave");
    assert!(
        fixture
            .team
            .members()
            .expect("members")
            .iter()
            .all(|m| m.id != writer.id)
    );
    assert_eq!(fixture.host.stopped(), vec![started.session_id]);
}

#[test]
fn a_stopped_worker_cancels_its_task_and_cannot_report() {
    let fixture = fixture();
    let writer = fixture.add("Writer", "Escreva", Vec::new());
    let started = fixture
        .orchestration
        .start_worker(
            LEAD_SESSION,
            &writer.id,
            HarnessId::Claude,
            WorkerWorktree::Current,
            LaunchSetup::default(),
        )
        .expect("the worker starts");

    fixture
        .orchestration
        .stop_worker(LEAD_SESSION, &writer.id)
        .expect("the lead stops it");

    assert_eq!(
        fixture.member(&writer.id).task_state,
        Some(TaskState::Cancelled)
    );
    assert_eq!(
        fixture
            .orchestration
            .report(&started.session_id, Outcome::Done, "tarde"),
        Err(OrchestrationError::WorkerStopped)
    );
}

#[test]
fn a_worker_that_ends_without_a_report_fails_its_task_and_says_so() {
    let fixture = fixture();
    let writer = fixture.add("Writer", "Escreva", Vec::new());
    let started = fixture
        .orchestration
        .start_worker(
            LEAD_SESSION,
            &writer.id,
            HarnessId::Claude,
            WorkerWorktree::Current,
            LaunchSetup::default(),
        )
        .expect("the worker starts");
    fixture.host.end(&started.session_id);

    let check = fixture
        .orchestration
        .check(LEAD_SESSION, Duration::ZERO)
        .expect("the lead checks");

    assert_eq!(check.messages.len(), 1);
    assert_eq!(check.messages[0].kind, MessageKind::NoReport);
    assert_eq!(
        fixture.member(&writer.id).task_state,
        Some(TaskState::Failed)
    );
    assert_eq!(
        fixture.member(&writer.id).dispatch_state,
        Some(DispatchState::Stopped)
    );
}

#[test]
fn a_worker_that_waits_for_an_answer_is_said_once_and_can_be_answered() {
    let fixture = fixture();
    let writer = fixture.add("Writer", "Escreva", Vec::new());
    let started = fixture
        .orchestration
        .start_worker(
            LEAD_SESSION,
            &writer.id,
            HarnessId::Claude,
            WorkerWorktree::Current,
            LaunchSetup::default(),
        )
        .expect("the worker starts");
    fixture
        .host
        .set_status(&started.session_id, AgentStatus::NeedsYou);

    let first = fixture
        .orchestration
        .check(LEAD_SESSION, Duration::ZERO)
        .expect("the lead checks");
    assert_eq!(first.messages.len(), 1);
    assert_eq!(first.messages[0].kind, MessageKind::NeedsYou);

    let again = fixture
        .orchestration
        .check(LEAD_SESSION, Duration::ZERO)
        .expect("the lead checks again");
    assert!(again.messages.is_empty(), "the same wait is said once");

    fixture
        .orchestration
        .reply_worker(LEAD_SESSION, &writer.id, "sim, pode seguir")
        .expect("the reply is typed");
    assert_eq!(
        fixture.host.sent(),
        vec![(started.session_id.clone(), "sim, pode seguir".to_owned())]
    );
    assert!(matches!(
        fixture
            .orchestration
            .reply_worker(LEAD_SESSION, &writer.id, "uma\nlinha"),
        Err(OrchestrationError::InvalidText(_))
    ));
}

#[test]
fn a_turn_that_ends_without_a_report_is_said_once_and_the_worker_keeps_running() {
    let fixture = fixture();
    let asker = fixture.add("Asker", "Pergunte a cor e espere", Vec::new());
    let started = fixture
        .orchestration
        .start_worker(
            LEAD_SESSION,
            &asker.id,
            HarnessId::Claude,
            WorkerWorktree::Current,
            LaunchSetup::default(),
        )
        .expect("the worker starts");
    fixture
        .host
        .set_status(&started.session_id, AgentStatus::Done);

    let first = fixture
        .orchestration
        .check(LEAD_SESSION, Duration::ZERO)
        .expect("the lead checks");
    assert_eq!(first.messages.len(), 1);
    assert_eq!(first.messages[0].kind, MessageKind::NoReport);
    let member = fixture.member(&asker.id);
    assert_eq!(
        member.task_state,
        Some(TaskState::Running),
        "the task is not failed for a turn"
    );
    assert_eq!(member.dispatch_state, Some(DispatchState::Running));

    assert!(
        fixture
            .orchestration
            .check(LEAD_SESSION, Duration::ZERO)
            .expect("the lead checks again")
            .messages
            .is_empty(),
        "the same turn is said once"
    );
}

#[test]
fn a_finished_worker_closes_once_its_report_is_heard() {
    let fixture = fixture();
    let writer = fixture.add("Writer", "Escreva", Vec::new());
    let started = fixture
        .orchestration
        .start_worker(
            LEAD_SESSION,
            &writer.id,
            HarnessId::Claude,
            WorkerWorktree::Current,
            LaunchSetup::default(),
        )
        .expect("the worker starts");
    fixture
        .orchestration
        .report(&started.session_id, Outcome::Done, "Pronto")
        .expect("it reports");

    fixture
        .orchestration
        .check(LEAD_SESSION, Duration::ZERO)
        .expect("the lead hears it");

    assert_eq!(fixture.host.stopped(), vec![started.session_id]);
    assert_eq!(
        fixture.member(&writer.id).dispatch_state,
        Some(DispatchState::Stopped)
    );
}

#[test]
fn one_bot_routes_two_tasks_to_authoritative_teams_and_continues_the_existing_worker() {
    use crate::orchestration::ProjectTarget;
    let fixture = fixture_with(FakeHost {
        targeted_worktrees: [
            ("alpha".to_owned(), WORKTREE.to_owned()),
            ("beta".to_owned(), OTHER_WORKTREE.to_owned()),
        ]
        .into(),
        ..FakeHost::default()
    });
    for worktree in [WORKTREE, OTHER_WORKTREE] {
        fixture
            .team
            .add_member(NewTeamMember::Bot {
                bot_id: "docs".into(),
                role: "Docs".into(),
                worktree: worktree.into(),
            })
            .unwrap();
    }
    let bot = "bot:docs:thread-multi-project";
    let route = |project_id: &str| ProjectTarget {
        project_id: project_id.into(),
        worktree: None,
        host_id: None,
    };
    let writer = |title: &str| batch_member("writer", title, &[], true);
    let a = fixture
        .orchestration
        .add_members_at(bot, None, Some(&route("alpha")), vec![writer("Alpha")])
        .unwrap()
        .remove(0);
    let b = fixture
        .orchestration
        .add_members_at(bot, None, Some(&route("beta")), vec![writer("Beta")])
        .unwrap()
        .remove(0);
    assert_eq!(a.member.worktree, WORKTREE);
    assert_eq!(b.member.worktree, OTHER_WORKTREE);
    assert!(a.started.unwrap().is_ok());
    let started = b.started.unwrap().unwrap();
    let original_session = started.session_id;
    fixture
        .orchestration
        .report(
            &original_session,
            Outcome::Done,
            "The first change is ready.",
        )
        .unwrap();
    fixture
        .host
        .set_status(&original_session, AgentStatus::Done);
    assert!(matches!(
        fixture
            .orchestration
            .assign(bot, &b.member.id, "Continue this change", ""),
        Ok(Assignment::Sent)
    ));
    assert_eq!(
        fixture.member(&b.member.id).session_id.as_deref(),
        Some(original_session.as_str())
    );
    let count = fixture.team.members().unwrap().len();
    assert!(
        fixture
            .orchestration
            .add_members_at(bot, None, Some(&route("missing")), vec![writer("Wrong")])
            .is_err()
    );
    assert!(
        fixture
            .orchestration
            .add_members_at(
                bot,
                Some("parent"),
                Some(&route("beta")),
                vec![writer("Conflict")]
            )
            .is_err()
    );
    assert_eq!(fixture.team.members().unwrap().len(), count);
}

#[test]
fn previous_placement_resumes_in_the_same_checkout_after_the_worker_closes() {
    let fixture = fixture();
    let member = fixture.add("Writer", "Prepare a patch", Vec::new());
    let started = fixture
        .orchestration
        .start_worker(
            LEAD_SESSION,
            &member.id,
            HarnessId::Claude,
            WorkerWorktree::New,
            LaunchSetup::default(),
        )
        .unwrap();
    assert_ne!(started.worktree_path, WORKTREE);
    fixture
        .orchestration
        .report(&started.session_id, Outcome::Done, "Ready.")
        .unwrap();
    fixture.host.end(&started.session_id);
    assert!(matches!(
        fixture.orchestration.assign(
            LEAD_SESSION,
            &member.id,
            "Keep working on the same patch",
            ""
        ),
        Ok(Assignment::Pending)
    ));
    let resumed = fixture
        .orchestration
        .start_worker(
            LEAD_SESSION,
            &member.id,
            HarnessId::Claude,
            WorkerWorktree::Same,
            LaunchSetup::default(),
        )
        .unwrap();
    assert_eq!(resumed.worktree_path, started.worktree_path);
    assert_ne!(resumed.session_id, started.session_id);
}

#[test]
fn a_bot_dependency_releases_a_worker_to_the_chat_that_requested_it() {
    let fixture = fixture();
    fixture
        .team
        .add_member(NewTeamMember::Bot {
            bot_id: "docs".into(),
            role: "Docs".into(),
            worktree: WORKTREE.into(),
        })
        .unwrap();
    let bot = "bot:docs:dependency-thread";
    let added = fixture
        .orchestration
        .add_members(
            bot,
            None,
            vec![
                batch_member("first", "Researcher", &[], true),
                batch_member("second", "Tester", &["first"], true),
            ],
        )
        .unwrap();
    let first = fixture.member(&added[0].member.id).session_id.unwrap();
    assert!(fixture.member(&added[1].member.id).session_id.is_none());
    fixture
        .orchestration
        .report(&first, Outcome::Done, "Ready.")
        .unwrap();
    let second = fixture.member(&added[1].member.id).session_id.unwrap();
    fixture
        .orchestration
        .report(&second, Outcome::Done, "Tests passed.")
        .unwrap();
    assert_eq!(
        fixture.host.notified(),
        vec![bot.to_owned(), bot.to_owned()]
    );
}

#[test]
fn a_bot_orchestrates_its_members_and_its_workers_wake_the_chat_that_started_them() {
    let fixture = fixture();
    let bot = fixture
        .team
        .add_member(NewTeamMember::Bot {
            bot_id: "docs".to_owned(),
            role: "Docs".to_owned(),
            worktree: WORKTREE.to_owned(),
        })
        .expect("the bot joins");
    assert_eq!(bot.kind, TeamMemberKind::Bot);
    let bot_session = "bot:docs:thread-1";

    let writer = fixture
        .orchestration
        .add_member(
            bot_session,
            None,
            "Writer",
            "Escreva a página",
            "",
            Vec::new(),
        )
        .expect("the bot adds a member");
    let started = fixture
        .orchestration
        .start_worker(
            bot_session,
            &writer.id,
            HarnessId::Claude,
            WorkerWorktree::Current,
            LaunchSetup::default(),
        )
        .expect("the bot starts a worker");
    fixture
        .orchestration
        .report(&started.session_id, Outcome::Failed, "sem acesso")
        .expect("the worker reports");

    assert_eq!(fixture.host.notified(), vec![bot_session.to_owned()]);
    let rows = fixture.orchestration.workers_of_bot("docs").expect("rows");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].member_id, writer.id);
    assert_eq!(rows[0].task_state, TaskState::Failed);
}

#[test]
fn a_bot_in_a_conversation_gets_its_worker_there_and_hears_its_report() {
    let bot_session = "bot:docs:thread-1";
    let fixture = fixture_with(FakeHost {
        chat_coordinators: vec![bot_session.to_owned()],
        ..FakeHost::default()
    });
    fixture
        .team
        .add_member(NewTeamMember::Bot {
            bot_id: "docs".to_owned(),
            role: "Docs".to_owned(),
            worktree: WORKTREE.to_owned(),
        })
        .expect("the bot joins");
    let writer = fixture
        .orchestration
        .add_member(bot_session, None, "Writer", "Escreva", "", Vec::new())
        .expect("the bot adds a member");
    let started = fixture
        .orchestration
        .start_worker(
            bot_session,
            &writer.id,
            HarnessId::Claude,
            WorkerWorktree::Current,
            LaunchSetup::default(),
        )
        .expect("the bot starts a worker");

    assert_eq!(
        *fixture.host.chat_started.lock().expect("started"),
        [(bot_session.to_owned(), WORKTREE.to_owned())]
    );
    assert!(
        fixture.host.started.lock().expect("terminals").is_empty(),
        "no terminal is opened"
    );
    fixture
        .orchestration
        .report(&started.session_id, Outcome::Done, "Feito")
        .expect("the worker reports");
    assert_eq!(fixture.host.notified(), vec![bot_session.to_owned()]);
    let reports = fixture.orchestration.take(bot_session).expect("reports");
    assert!(reports.text.contains("Feito"), "{}", reports.text);
}

#[test]
fn nothing_works_while_orchestration_is_off() {
    let fixture = fixture();
    let writer = fixture.add("Writer", "Escreva", Vec::new());

    struct Off;
    impl WorkerHost for Off {
        fn settings(&self) -> OrchestrationConfig {
            OrchestrationConfig { enabled: false }
        }
        fn new_worktree(&self, _from: &str, _name: &str) -> Result<String, String> {
            Err("off".to_owned())
        }
        fn prompt_file(&self, _text: &str) -> Result<String, String> {
            Err("off".to_owned())
        }
        fn launch_line(
            &self,
            _worktree: &str,
            _harness: HarnessId,
            _unattended: bool,
            _effort: Option<AgentEffort>,
        ) -> String {
            String::new()
        }
        fn start(
            &self,
            _member_id: &str,
            _worktree: &str,
            _command: &str,
        ) -> Result<String, String> {
            Err("off".to_owned())
        }
        fn running(&self, _session: &str) -> bool {
            false
        }
        fn status(&self, _session: &str) -> Option<AgentStatus> {
            None
        }
        fn output(&self, _session: &str) -> Result<String, String> {
            Err("off".to_owned())
        }
        fn stop(&self, _session: &str) {}
    }
    let off = Orchestration::new(Arc::clone(&fixture.team), Arc::new(Off));

    assert_eq!(
        off.start_worker(
            LEAD_SESSION,
            &writer.id,
            HarnessId::Claude,
            WorkerWorktree::Current,
            LaunchSetup::default()
        ),
        Err(OrchestrationError::Disabled)
    );
}

#[test]
fn dependencies_cannot_loop_and_cannot_cross_worktrees() {
    let fixture = fixture();
    let first = fixture.add("First", "Um", Vec::new());
    let second = fixture.add("Second", "Dois", vec![first.id.clone()]);

    assert!(
        matches!(
            fixture
                .team
                .set_dependencies(&first.id, std::slice::from_ref(&second.id)),
            Err(TeamError::DependencyCycle)
        ),
        "a task cannot wait for the task that waits for it"
    );
    assert!(
        matches!(
            fixture
                .team
                .set_dependencies(&first.id, std::slice::from_ref(&first.id)),
            Err(TeamError::DependencyCycle)
        ),
        "a task cannot wait for itself"
    );

    let elsewhere = fixture
        .team
        .add_member(NewTeamMember::Agent {
            role: "Elsewhere".to_owned(),
            harness: None,
            parent_id: None,
            orchestrator: false,
            task: String::new(),
            acceptance: String::new(),
            depends_on: Vec::new(),
            worktree: OTHER_WORKTREE.to_owned(),
            session_id: None,
            key: None,
            start_when_released: false,
        })
        .expect("a member of another worktree");
    assert!(
        matches!(
            fixture
                .team
                .set_dependencies(&first.id, std::slice::from_ref(&elsewhere.id)),
            Err(TeamError::DependencyOtherWorktree)
        ),
        "a task waits only for tasks of its own worktree"
    );
}

/// Starts the worker of `member` in the team's own worktree and lets it report `done`.
fn finished_worker(fixture: &Fixture, member: &TeamMember) -> String {
    let started = fixture
        .orchestration
        .start_worker(
            LEAD_SESSION,
            &member.id,
            HarnessId::Claude,
            WorkerWorktree::Current,
            LaunchSetup::default(),
        )
        .expect("the worker starts");
    fixture
        .orchestration
        .report(&started.session_id, Outcome::Done, "pronto")
        .expect("the worker reports");
    started.session_id
}

#[test]
fn a_worker_given_a_task_before_its_report_is_heard_takes_it_in_the_same_session() {
    let fixture = fixture();
    let writer = fixture.add("Writer", "Escreva o guia", Vec::new());
    let session = finished_worker(&fixture, &writer);
    fixture.host.set_status(&session, AgentStatus::Done);

    let given = fixture
        .orchestration
        .assign(LEAD_SESSION, "writer", "Revise o guia", "sem erros")
        .expect("the task is given by role");

    assert_eq!(given, Assignment::Sent);
    assert_eq!(fixture.host.started().len(), 1, "no second terminal");
    assert_eq!(fixture.host.sent().len(), 1);
    assert_eq!(fixture.host.sent()[0].0, session);
    assert!(
        fixture.host.pasted()[0].1.contains("Revise o guia"),
        "the new task is pasted into the worker's input as text"
    );
    assert_eq!(fixture.host.prompts().len(), 1, "no file for an assignment");
    let writer = fixture.member(&writer.id);
    assert_eq!(writer.task, "Revise o guia");
    assert_eq!(writer.task_state, Some(TaskState::Running));
    assert_eq!(writer.session_id.as_deref(), Some(session.as_str()));
    let team = fixture
        .orchestration
        .team_view(LEAD_SESSION)
        .expect("team view");
    let card = team
        .iter()
        .find(|member| member.id == writer.id)
        .expect("writer card");
    assert_eq!(card.worker_state.as_deref(), Some("running"));
}

#[test]
fn a_member_still_working_is_not_given_another_task() {
    let fixture = fixture();
    let writer = fixture.add("Writer", "Escreva", Vec::new());
    fixture
        .orchestration
        .start_worker(
            LEAD_SESSION,
            &writer.id,
            HarnessId::Claude,
            WorkerWorktree::Current,
            LaunchSetup::default(),
        )
        .expect("the worker starts");

    assert_eq!(
        fixture
            .orchestration
            .assign(LEAD_SESSION, &writer.id, "Outra", ""),
        Err(OrchestrationError::StillWorking)
    );
    assert_eq!(fixture.member(&writer.id).task, "Escreva");
}

#[test]
fn a_task_for_a_member_whose_worker_is_gone_waits_to_be_started() {
    let fixture = fixture();
    let writer = fixture.add("Writer", "Escreva", Vec::new());
    let session = finished_worker(&fixture, &writer);
    fixture.host.end(&session);

    let given = fixture
        .orchestration
        .assign(LEAD_SESSION, &writer.id, "Revise", "")
        .expect("the task is given");

    assert_eq!(given, Assignment::Pending);
    assert!(fixture.host.sent().is_empty());
    assert_eq!(
        fixture.member(&writer.id).task_state,
        Some(TaskState::Pending)
    );
    fixture
        .orchestration
        .start_worker(
            LEAD_SESSION,
            &writer.id,
            HarnessId::Codex,
            WorkerWorktree::Current,
            LaunchSetup::default(),
        )
        .expect("a worker starts for the new task");
}

#[test]
fn a_member_is_named_by_id_or_by_role_and_a_shared_role_must_be_told_apart() {
    let fixture = fixture();
    let first = fixture.add("Tester", "Teste A", Vec::new());
    assert_eq!(
        fixture
            .orchestration
            .assign(LEAD_SESSION, "TESTER", "Teste B", "")
            .expect("one member has that role"),
        Assignment::Pending
    );
    assert_eq!(fixture.member(&first.id).task, "Teste B");

    let second = fixture.add("Tester", "Teste C", Vec::new());
    assert!(matches!(
        fixture
            .orchestration
            .assign(LEAD_SESSION, "tester", "Teste D", ""),
        Err(OrchestrationError::AmbiguousMember(_, _))
    ));
    fixture
        .orchestration
        .assign(LEAD_SESSION, &second.id, "Teste D", "")
        .expect("the id tells them apart");
}

#[test]
fn a_batch_of_follow_ups_reaches_each_running_worker() {
    let fixture = fixture();
    let a = fixture.add("A", "Tarefa A", Vec::new());
    let b = fixture.add("B", "Tarefa B", Vec::new());
    let start = |member: &TeamMember| {
        fixture
            .orchestration
            .start_worker(
                LEAD_SESSION,
                &member.id,
                HarnessId::Claude,
                WorkerWorktree::Current,
                LaunchSetup::default(),
            )
            .expect("the worker starts")
            .session_id
    };
    let (sa, sb) = (start(&a), start(&b));

    fixture
        .orchestration
        .reply_worker(LEAD_SESSION, "a", "um")
        .expect("by role");
    fixture
        .orchestration
        .reply_worker(LEAD_SESSION, &b.id, "dois")
        .expect("by id");

    assert_eq!(
        fixture.host.sent(),
        vec![(sa, "um".to_owned()), (sb, "dois".to_owned())]
    );
}

#[test]
fn replacing_the_agent_keeps_the_worktree_and_the_task() {
    let fixture = fixture();
    let writer = fixture.add("Writer", "Escreva o guia", Vec::new());
    let first = fixture
        .orchestration
        .start_worker(
            LEAD_SESSION,
            &writer.id,
            HarnessId::Claude,
            WorkerWorktree::New,
            LaunchSetup::default(),
        )
        .expect("the worker starts in a worktree of its own");

    let second = fixture
        .orchestration
        .replace_worker(
            LEAD_SESSION,
            "writer",
            HarnessId::Codex,
            LaunchSetup::default(),
        )
        .expect("the agent is replaced");

    assert_eq!(fixture.host.stopped(), vec![first.session_id.clone()]);
    assert_eq!(second.worktree_path, first.worktree_path);
    assert_ne!(second.session_id, first.session_id);
    assert!(
        fixture.host.prompts()[1].contains("Another agent began this task"),
        "the new agent is told what happened"
    );
    let writer = fixture.member(&writer.id);
    assert_eq!(writer.harness, Some(HarnessId::Codex));
    assert_eq!(writer.task_state, Some(TaskState::Running));
    assert_eq!(writer.dispatch_state, Some(DispatchState::Running));
}

#[test]
fn a_replacement_that_is_refused_leaves_the_old_worker_running() {
    let fixture = fixture();
    let writer = fixture.add("Writer", "Escreva", Vec::new());
    fixture
        .orchestration
        .start_worker(
            LEAD_SESSION,
            &writer.id,
            HarnessId::Claude,
            WorkerWorktree::Current,
            LaunchSetup::default(),
        )
        .expect("the worker starts");

    assert_eq!(
        fixture.orchestration.replace_worker(
            LEAD_SESSION,
            &writer.id,
            HarnessId::Opencode,
            LaunchSetup {
                restore: false,
                model: Some("gpt-5".to_owned()),
                effort: None,
            }
        ),
        Err(OrchestrationError::ModelNotSupported)
    );
    assert!(fixture.host.stopped().is_empty());
    assert_eq!(
        fixture.member(&writer.id).dispatch_state,
        Some(DispatchState::Running)
    );
}

#[test]
fn a_worker_reads_the_prompt_of_its_saved_role() {
    let fixture = fixture();
    fixture
        .orchestration
        .save_role(LEAD_SESSION, "Reviewer", "Review only. Never edit files.")
        .expect("the role is saved");
    let reviewer = fixture.add("reviewer", "Revise o PR", Vec::new());
    fixture
        .orchestration
        .start_worker(
            LEAD_SESSION,
            &reviewer.id,
            HarnessId::Claude,
            WorkerWorktree::Current,
            LaunchSetup::default(),
        )
        .expect("the worker starts");

    let prompt = fixture.host.prompts().remove(0);
    assert!(prompt.starts_with("Your role:\nReview only. Never edit files."));
    assert!(prompt.contains("Revise o PR"));

    fixture
        .orchestration
        .save_role(LEAD_SESSION, "REVIEWER", "Review and approve.")
        .expect("the same name replaces the prompt");
    let roles = fixture.orchestration.roles(LEAD_SESSION).expect("roles");
    assert_eq!(roles.len(), 1);
    assert_eq!(roles[0].1, "Review and approve.");
    assert!(
        fixture
            .orchestration
            .delete_role(LEAD_SESSION, "reviewer")
            .expect("deleted")
    );
}

#[test]
fn the_team_shares_notes_that_a_worker_writes_but_only_the_orchestrator_removes() {
    let fixture = fixture();
    let writer = fixture.add("Writer", "Escreva", Vec::new());
    let session = finished_worker(&fixture, &writer);
    let orchestration = &fixture.orchestration;

    let tree = orchestration
        .notes_worktree(&session, None)
        .expect("a worker is in the team's worktree");
    assert_eq!(tree, WORKTREE);
    orchestration
        .write_note(&tree, "plano", "passo 1\npasso 2")
        .expect("a worker writes");
    orchestration
        .edit_note(&tree, "PLANO", "passo 2", "passo dois")
        .expect("the name ignores case");

    assert_eq!(
        orchestration.read_note(&tree, "plano").expect("read"),
        "passo 1\npasso dois"
    );
    assert_eq!(orchestration.note_names(&tree).expect("names"), ["plano"]);
    assert!(
        orchestration
            .edit_note(&tree, "plano", "inexistente", "x")
            .is_err(),
        "the text to replace must be there"
    );
    assert_eq!(
        orchestration.delete_note(&session, &tree, "plano"),
        Err(OrchestrationError::WorkerCannotCoordinate)
    );
    orchestration
        .delete_note(LEAD_SESSION, &tree, "plano")
        .expect("the orchestrator removes it");
    assert!(orchestration.read_note(&tree, "plano").is_err());
    assert!(orchestration.notes_worktree("stranger", None).is_err());
}

#[test]
fn a_worker_starts_without_note_titles_or_bodies_and_can_discover_its_own() {
    let fixture = fixture();
    let writer = fixture.add("Writer", "Escreva o guia", Vec::new());
    let orchestration = &fixture.orchestration;
    orchestration
        .write_note(WORKTREE, "plano", "Use o guia de estilo")
        .expect("the note is saved");
    orchestration
        .write_note(WORKTREE, "outra", "Isto e para o revisor")
        .expect("the other note is saved");
    orchestration
        .link_note(LEAD_SESSION, WORKTREE, "plano", &writer.id)
        .expect("the orchestrator links the note");

    orchestration
        .start_worker(
            LEAD_SESSION,
            &writer.id,
            HarnessId::Claude,
            WorkerWorktree::Current,
            LaunchSetup::default(),
        )
        .expect("the worker starts");

    let prompt = fixture.host.prompts().remove(0);
    assert!(prompt.contains("Escreva o guia"), "{prompt}");
    for hidden in [
        "plano",
        "Use o guia de estilo",
        "outra",
        "Isto e para o revisor",
    ] {
        assert!(!prompt.contains(hidden), "{prompt}");
    }
    let session = fixture.member(&writer.id).session_id.unwrap();
    assert_eq!(
        orchestration
            .note_names_linked_to_caller(&session, WORKTREE)
            .unwrap(),
        ["plano"]
    );
    assert_eq!(
        orchestration
            .read_linked_note(&session, WORKTREE, "PLANO")
            .unwrap(),
        "Use o guia de estilo"
    );
    assert!(
        orchestration
            .read_linked_note(&session, WORKTREE, "outra")
            .is_err()
    );
}

#[test]
fn a_worker_can_find_the_end_of_a_linked_document_without_pasting_part_of_it() {
    let fixture = fixture();
    let writer = fixture.add("Writer", "Implemente os critérios do anexo", Vec::new());
    let orchestration = &fixture.orchestration;
    let document = format!(
        "Prefácio.\n{}\nA confirmação precisa exigir revisão.",
        "Ω".repeat(4_200)
    );
    orchestration
        .write_note(WORKTREE, "Critérios do anexo", &document)
        .expect("the document is saved");
    orchestration
        .write_note(WORKTREE, "Rascunho do revisor", "Outra tarefa")
        .expect("the unrelated note is saved");
    orchestration
        .link_note(LEAD_SESSION, WORKTREE, "Critérios do anexo", &writer.id)
        .expect("the orchestrator links the note");

    orchestration
        .start_worker(
            LEAD_SESSION,
            &writer.id,
            HarnessId::Claude,
            WorkerWorktree::Current,
            LaunchSetup::default(),
        )
        .expect("the worker starts");

    let prompt = fixture.host.prompts().remove(0);
    assert!(!prompt.contains("Critérios do anexo"));
    assert!(prompt.contains("lynx_note_read"));
    assert!(!prompt.contains("Prefácio."));
    assert!(!prompt.contains("A confirmação precisa exigir revisão."));
    assert!(!prompt.contains("Rascunho do revisor"));

    let session = fixture
        .member(&writer.id)
        .session_id
        .expect("the worker has a session");
    let tree = orchestration
        .notes_worktree(&session, None)
        .expect("the worker belongs to the team");
    assert_eq!(
        orchestration
            .note_names_linked_to_caller(&session, &tree)
            .expect("linked notes"),
        ["Critérios do anexo"]
    );
    assert_eq!(
        orchestration
            .read_linked_note(&session, &tree, "Critérios do anexo")
            .expect("the whole document"),
        document
    );
}

#[test]
fn reassigning_a_task_does_not_transitively_send_notes() {
    let fixture = fixture();
    let writer = fixture.add("Writer", "Escreva o guia", Vec::new());
    let orchestration = &fixture.orchestration;
    orchestration
        .write_note(WORKTREE, "plano", "Objetivo: guia curto")
        .expect("the note is saved");
    orchestration
        .link_note(LEAD_SESSION, WORKTREE, "plano", &writer.id)
        .expect("the orchestrator links the note");
    let session = finished_worker(&fixture, &writer);
    fixture.host.set_status(&session, AgentStatus::Done);

    orchestration
        .assign(LEAD_SESSION, "writer", "Revise o guia", "sem erros")
        .expect("the task is given");

    let pasted = &fixture.host.pasted()[0].1;
    assert!(pasted.contains("Revise o guia"), "{pasted}");
    assert!(!pasted.contains("plano"), "{pasted}");
    assert!(!pasted.contains("Objetivo: guia curto"), "{pasted}");
}

#[test]
fn a_note_link_is_made_and_taken_away_only_by_an_orchestrator_of_its_members() {
    let fixture = fixture();
    let writer = fixture.add("Writer", "Escreva o guia", Vec::new());
    let orchestration = &fixture.orchestration;
    orchestration
        .write_note(WORKTREE, "plano", "Objetivo: guia curto")
        .expect("the note is saved");
    let session = finished_worker(&fixture, &writer);

    assert_eq!(
        orchestration.link_note(&session, WORKTREE, "plano", &writer.id),
        Err(OrchestrationError::WorkerCannotCoordinate)
    );
    assert!(matches!(
        orchestration.link_note(LEAD_SESSION, WORKTREE, "plano", "sem-membro"),
        Err(OrchestrationError::UnknownMember(_))
    ));
    assert!(
        orchestration
            .link_note(LEAD_SESSION, WORKTREE, "fora", &writer.id)
            .is_err(),
        "a note that does not exist cannot be linked"
    );

    orchestration
        .link_note(LEAD_SESSION, WORKTREE, "plano", "writer")
        .expect("a member is named by its role");
    orchestration
        .unlink_note(LEAD_SESSION, WORKTREE, "plano", &writer.id)
        .expect("the link is taken away");
    assert!(
        orchestration
            .note_names_linked_to_caller(&session, WORKTREE)
            .unwrap()
            .is_empty()
    );
    assert!(
        orchestration
            .read_linked_note(&session, WORKTREE, "plano")
            .is_err()
    );
    fixture.host.set_status(&session, AgentStatus::Done);
    orchestration
        .assign(LEAD_SESSION, "writer", "Revise o guia", "sem erros")
        .expect("the task is given");
    assert!(
        !fixture.host.pasted()[0].1.contains("Objetivo: guia curto"),
        "a note without a link is not given"
    );
}

/// The mark a question was typed with, read from the text its target received.
fn mark_typed(text: &str) -> String {
    let start = text.find("[q-").expect("the question carries its mark");
    let end = text[start..].find(']').map(|index| start + index + 1);
    text[start..end.expect("the mark closes")].to_owned()
}

/// Adds a member of the bot's session and starts its worker, which reports to that session.
fn bot_worker(fixture: &Fixture, session: &str, role: &str) -> (TeamMember, String) {
    let member = fixture
        .orchestration
        .add_member(session, None, role, "Faça a parte", "", Vec::new())
        .expect("the bot adds a member");
    let started = fixture
        .orchestration
        .start_worker(
            session,
            &member.id,
            HarnessId::Claude,
            WorkerWorktree::Current,
            LaunchSetup::default(),
        )
        .expect("the bot starts a worker");
    (member, started.session_id)
}

#[test]
fn a_thread_sees_the_progress_of_its_own_workers_and_no_other_thread_s() {
    use crate::orchestration::worker_progress::{ProgressState, WorkerProgress};

    let fixture = fixture();
    fixture
        .team
        .add_member(NewTeamMember::Bot {
            bot_id: "docs".to_owned(),
            role: "Docs".to_owned(),
            worktree: WORKTREE.to_owned(),
        })
        .expect("the bot joins");
    let first = "bot:docs:thread-1";
    let second = "bot:docs:thread-2";
    let channel = "bot:docs:ch-dev";
    let (writer, writer_session) = bot_worker(&fixture, first, "Writer");
    let (reviewer, reviewer_session) = bot_worker(&fixture, second, "Reviewer");
    let (editor, _) = bot_worker(&fixture, channel, "Editor");

    // The writer's turn ends without a report, and the reviewer finishes its task.
    fixture.host.set_status(&writer_session, AgentStatus::Done);
    fixture
        .orchestration
        .check(first, Duration::ZERO)
        .expect("the bot checks its workers");
    fixture
        .orchestration
        .report(&reviewer_session, Outcome::Done, "Revisado")
        .expect("the reviewer reports");

    let progress = |origin: &str| {
        fixture
            .orchestration
            .worker_progress(origin)
            .expect("the progress of a thread")
    };
    assert_eq!(
        progress(first),
        vec![WorkerProgress {
            member_id: writer.id.clone(),
            role: "Writer".to_owned(),
            state: ProgressState::TurnEnded,
        }],
        "the turn ended, so the task is not done"
    );
    assert_eq!(
        progress(second),
        vec![WorkerProgress {
            member_id: reviewer.id.clone(),
            role: "Reviewer".to_owned(),
            state: ProgressState::Done,
        }]
    );
    assert_eq!(
        progress(channel),
        vec![WorkerProgress {
            member_id: editor.id.clone(),
            role: "Editor".to_owned(),
            state: ProgressState::Running,
        }],
        "a channel's workers show in the channel, not in a thread of the bot"
    );
    assert!(progress("bot:docs:thread-3").is_empty());

    // Reading the progress marks nothing read: the reviewer's report still reaches the thread that started it.
    let delivered = fixture
        .orchestration
        .check(second, Duration::ZERO)
        .expect("the bot checks its workers")
        .messages;
    assert!(
        delivered
            .iter()
            .any(|message| message.kind == MessageKind::Done),
        "the report is delivered after the progress was read"
    );
    assert!(
        fixture.orchestration.worker_progress("ada").is_err(),
        "only a bot's thread has workers to show"
    );
}

/// The changes of one modified file, as a turn that ended with the given window would keep them.
fn one_change(path: &str) -> TurnChanges {
    TurnChanges {
        started_at: 1,
        ended_at: 2,
        shared: false,
        truncated: false,
        files: vec![TurnFile {
            path: path.to_owned(),
            original_path: None,
            kind: TurnChangeKind::Modified,
        }],
    }
}

#[test]
fn a_report_keeps_the_files_its_turn_changed() {
    let fixture = fixture();
    let writer = fixture.add("Writer", "Escreva o guia", Vec::new());
    let started = fixture
        .orchestration
        .start_worker(
            LEAD_SESSION,
            &writer.id,
            HarnessId::Claude,
            WorkerWorktree::Current,
            LaunchSetup::default(),
        )
        .expect("the worker starts");
    fixture.host.set_turn_end(Ok(one_change("guia.md")));

    fixture
        .orchestration
        .report(&started.session_id, Outcome::Done, "Pronto")
        .expect("the worker reports");

    let report = fixture
        .team
        .messages_of(&writer.id)
        .expect("messages")
        .into_iter()
        .find(|message| message.kind == MessageKind::Done)
        .expect("the report is there");
    assert_eq!(
        fixture.team.turn_changes_of(&report.id).expect("read"),
        Some(one_change("guia.md")),
        "the summary is kept with the report that ended its turn"
    );
}

#[test]
fn a_failed_capture_leaves_the_report_without_changes_and_nothing_stops() {
    let fixture = fixture_with(FakeHost::failing_captures());
    let writer = fixture.add("Writer", "Escreva o guia", Vec::new());
    let started = fixture
        .orchestration
        .start_worker(
            LEAD_SESSION,
            &writer.id,
            HarnessId::Claude,
            WorkerWorktree::Current,
            LaunchSetup::default(),
        )
        .expect("the worker starts even though its worktree cannot be read");

    fixture
        .orchestration
        .report(&started.session_id, Outcome::Done, "Pronto")
        .expect("the report is still taken");

    assert_eq!(fixture.member(&writer.id).task_state, Some(TaskState::Done));
    let report = fixture
        .team
        .messages_of(&writer.id)
        .expect("messages")
        .into_iter()
        .find(|message| message.kind == MessageKind::Done)
        .expect("the report is there");
    assert_eq!(
        fixture.team.turn_changes_of(&report.id).expect("read"),
        None
    );
}

#[test]
fn a_task_that_goes_on_after_a_turn_without_report_has_its_own_turn() {
    let fixture = fixture();
    let writer = fixture.add("Writer", "Escreva o guia", Vec::new());
    let started = fixture
        .orchestration
        .start_worker(
            LEAD_SESSION,
            &writer.id,
            HarnessId::Claude,
            WorkerWorktree::Current,
            LaunchSetup::default(),
        )
        .expect("the worker starts");
    fixture
        .host
        .set_status(&started.session_id, AgentStatus::Done);
    fixture.host.set_turn_end(Ok(one_change("primeiro.md")));
    fixture
        .orchestration
        .check(LEAD_SESSION, Duration::ZERO)
        .expect("the lead checks");

    assert_eq!(
        fixture.host.turns_begun(),
        2,
        "the next turn starts when this one ends, so what changes before its first Working is its own"
    );
    fixture
        .host
        .set_status(&started.session_id, AgentStatus::Working);
    fixture.host.set_turn_end(Ok(one_change("segundo.md")));
    fixture
        .orchestration
        .check(LEAD_SESSION, Duration::ZERO)
        .expect("the lead checks again");
    assert_eq!(
        fixture.host.turns_begun(),
        2,
        "the resumed turn starts its own"
    );

    fixture
        .orchestration
        .report(&started.session_id, Outcome::Done, "Pronto")
        .expect("the worker reports");
    let report = fixture
        .team
        .messages_of(&writer.id)
        .expect("messages")
        .into_iter()
        .find(|message| message.kind == MessageKind::Done)
        .expect("the report is there");
    assert_eq!(
        fixture.team.turn_changes_of(&report.id).expect("read"),
        Some(one_change("segundo.md")),
        "the report summarizes its own turn, not the one before"
    );
}

#[test]
fn a_reassigned_worker_turns_again_and_its_next_report_summarizes_only_that_turn() {
    let fixture = fixture();
    let writer = fixture.add("Writer", "Escreva o guia", Vec::new());
    let session = finished_worker(&fixture, &writer);
    fixture.host.set_status(&session, AgentStatus::Done);
    assert_eq!(fixture.host.turns_begun(), 1);

    fixture.host.set_turn_end(Ok(one_change("primeira.md")));
    fixture
        .orchestration
        .assign(LEAD_SESSION, "writer", "Revise o guia", "sem erros")
        .expect("the task is given");
    assert_eq!(fixture.host.turns_begun(), 2, "the new task starts a turn");

    fixture.host.set_turn_end(Ok(one_change("segunda.md")));
    fixture
        .orchestration
        .report(&session, Outcome::Done, "Revisado")
        .expect("the worker reports");
    let report = fixture
        .team
        .messages_of(&writer.id)
        .expect("messages")
        .into_iter()
        .rfind(|message| message.kind == MessageKind::Done)
        .expect("the report is there");
    assert_eq!(
        fixture.team.turn_changes_of(&report.id).expect("read"),
        Some(one_change("segunda.md"))
    );
}

#[test]
fn a_worker_in_the_teams_own_worktree_is_shared_and_one_in_its_own_is_not() {
    let fixture = fixture();
    let shared = fixture.add("Shared", "Mexa aqui", Vec::new());
    let own = fixture.add("Own", "Mexa la", Vec::new());
    let shared_session = fixture
        .orchestration
        .start_worker(
            LEAD_SESSION,
            &shared.id,
            HarnessId::Claude,
            WorkerWorktree::Current,
            LaunchSetup::default(),
        )
        .expect("the shared worker starts")
        .session_id;
    let own_session = fixture
        .orchestration
        .start_worker(
            LEAD_SESSION,
            &own.id,
            HarnessId::Claude,
            WorkerWorktree::New,
            LaunchSetup::default(),
        )
        .expect("the isolated worker starts")
        .session_id;

    fixture
        .orchestration
        .report(&shared_session, Outcome::Done, "Pronto")
        .expect("reports");
    fixture
        .orchestration
        .report(&own_session, Outcome::Done, "Pronto")
        .expect("reports");

    let summary = |member: &str| {
        let report = fixture
            .team
            .messages_of(member)
            .expect("messages")
            .into_iter()
            .find(|message| message.kind == MessageKind::Done)
            .expect("the report is there");
        fixture
            .team
            .turn_changes_of(&report.id)
            .expect("read")
            .expect("the summary is kept")
    };
    assert!(summary(&shared.id).shared, "the team's worktree is shared");
    assert!(!summary(&own.id).shared, "a worktree of its own is not");
}

#[test]
fn two_questions_open_to_one_member_are_each_answered_by_their_own_mark() {
    let fixture = fixture();
    let (writer, writer_session) = started_worker(&fixture, "Writer", "Escreva o guia");
    let (reviewer, reviewer_session) = started_worker(&fixture, "Reviewer", "Revise o guia");
    fixture
        .host
        .set_status(&reviewer_session, AgentStatus::Idle);
    for text in ["Pergunta um?", "Pergunta dois?"] {
        fixture
            .orchestration
            .member_ask(&writer_session, "reviewer", text, Duration::ZERO)
            .expect("the question is typed");
    }
    let sent = fixture.host.sent();
    let mark_second = mark_typed(&sent[1].1);
    assert_ne!(mark_typed(&sent[0].1), mark_second);

    // The second question is answered first, by its own mark: the first one still waits.
    fixture
        .orchestration
        .report(
            &reviewer_session,
            Outcome::Done,
            &format!("{mark_second} Dois."),
        )
        .expect("the answer is taken");

    let views = fixture.orchestration.queries_of(WORKTREE).expect("queries");
    let view = |question: &str| {
        views
            .iter()
            .find(|view| view.query.question == question)
            .expect("the question is listed")
    };
    assert_eq!(view("Pergunta dois?").query.state, QueryState::Answered);
    assert_eq!(
        view("Pergunta dois?").query.answer.as_deref(),
        Some("Dois.")
    );
    assert_eq!(view("Pergunta um?").query.state, QueryState::Waiting);
    assert_eq!(view("Pergunta um?").display, QueryDisplay::Waiting);
    assert_eq!(
        fixture.member(&reviewer.id).task_state,
        Some(TaskState::Running),
        "an answer is not the worker's report: its task goes on"
    );
    let heard = fixture
        .orchestration
        .check(LEAD_SESSION, Duration::ZERO)
        .expect("the lead checks")
        .messages;
    assert!(
        heard
            .iter()
            .any(|message| message.kind == MessageKind::Answer && message.body == "Dois."),
        "the asker's orchestrator hears the answer at its next check"
    );
    assert_eq!(writer.role, "Writer");
}

#[test]
fn a_report_with_no_mark_answers_no_question() {
    let fixture = fixture();
    let (_writer, writer_session) = started_worker(&fixture, "Writer", "Escreva o guia");
    let (_reviewer, reviewer_session) = started_worker(&fixture, "Reviewer", "Revise o guia");
    fixture
        .host
        .set_status(&reviewer_session, AgentStatus::Idle);
    fixture
        .orchestration
        .member_ask(&writer_session, "reviewer", "Posso fechar?", Duration::ZERO)
        .expect("the question is typed");

    fixture
        .orchestration
        .report(&reviewer_session, Outcome::Done, "Terminei a revisão.")
        .expect("the report is taken as the worker's report");

    let views = fixture.orchestration.queries_of(WORKTREE).expect("queries");
    assert_eq!(views[0].query.state, QueryState::Waiting);
}

#[test]
fn a_question_to_a_worker_that_ends_is_ended_and_its_asker_is_told() {
    let fixture = fixture();
    let (writer, writer_session) = started_worker(&fixture, "Writer", "Escreva o guia");
    let (reviewer, reviewer_session) = started_worker(&fixture, "Reviewer", "Revise o guia");
    fixture
        .host
        .set_status(&reviewer_session, AgentStatus::Idle);
    fixture
        .orchestration
        .member_ask(&writer_session, "reviewer", "Posso fechar?", Duration::ZERO)
        .expect("the question is typed");

    fixture
        .orchestration
        .stop_worker(LEAD_SESSION, &reviewer.id)
        .expect("the worker is stopped");
    fixture
        .orchestration
        .check(LEAD_SESSION, Duration::ZERO)
        .expect("the lead checks");

    let views = fixture.orchestration.queries_of(WORKTREE).expect("queries");
    assert_eq!(views[0].query.state, QueryState::EndedWithoutAnswer);
    assert_eq!(views[0].display, QueryDisplay::EndedWithoutAnswer);
    let told = fixture
        .team
        .messages_of(&writer.id)
        .expect("messages")
        .into_iter()
        .filter(|message| message.body.contains("got no answer"))
        .count();
    assert_eq!(told, 1, "the asker is told once");
}

#[test]
fn a_turn_without_a_report_asks_for_the_answer_once_and_only_when_the_worker_is_free() {
    let fixture = fixture();
    let (_writer, writer_session) = started_worker(&fixture, "Writer", "Escreva o guia");
    let (_reviewer, reviewer_session) = started_worker(&fixture, "Reviewer", "Revise o guia");
    fixture
        .host
        .set_status(&reviewer_session, AgentStatus::Idle);
    fixture
        .orchestration
        .member_ask(&writer_session, "reviewer", "Posso fechar?", Duration::ZERO)
        .expect("the question is typed");
    let asked_before = fixture.host.pasted().len();

    // The person is typing in the worker: nothing is typed over the draft, and it is asked later.
    fixture.host.set_draft(&reviewer_session, true);
    fixture
        .host
        .set_status(&reviewer_session, AgentStatus::Working);
    fixture
        .host
        .set_status(&reviewer_session, AgentStatus::Done);
    fixture
        .orchestration
        .check(LEAD_SESSION, Duration::ZERO)
        .expect("checks");
    assert_eq!(
        fixture.host.pasted().len(),
        asked_before,
        "the draft holds the request"
    );

    fixture.host.set_draft(&reviewer_session, false);
    fixture
        .orchestration
        .check(LEAD_SESSION, Duration::ZERO)
        .expect("checks");
    fixture
        .orchestration
        .check(LEAD_SESSION, Duration::ZERO)
        .expect("checks again");
    let requests = fixture
        .host
        .pasted()
        .into_iter()
        .skip(asked_before)
        .filter(|(_, text)| text.contains("lynx_report"))
        .count();
    assert_eq!(requests, 1, "the report is asked for once");
    let views = fixture.orchestration.queries_of(WORKTREE).expect("queries");
    assert_eq!(
        views[0].query.state,
        QueryState::Waiting,
        "a request is not an answer"
    );
}

#[test]
fn a_worker_whose_turn_ends_twice_without_an_answer_ends_the_question() {
    let fixture = fixture();
    let (writer, writer_session) = started_worker(&fixture, "Writer", "Escreva o guia");
    let (_reviewer, reviewer_session) = started_worker(&fixture, "Reviewer", "Revise o guia");
    fixture
        .host
        .set_status(&reviewer_session, AgentStatus::Idle);
    fixture
        .orchestration
        .member_ask(&writer_session, "reviewer", "Posso fechar?", Duration::ZERO)
        .expect("the question is typed");
    fixture
        .host
        .set_status(&reviewer_session, AgentStatus::Working);
    fixture
        .host
        .set_status(&reviewer_session, AgentStatus::Done);
    fixture
        .orchestration
        .check(LEAD_SESSION, Duration::ZERO)
        .expect("checks");
    // The request is picked up, the turn ends again without an answer.
    fixture
        .host
        .set_status(&reviewer_session, AgentStatus::Working);
    fixture
        .orchestration
        .check(LEAD_SESSION, Duration::ZERO)
        .expect("checks");
    fixture
        .host
        .set_status(&reviewer_session, AgentStatus::Done);
    fixture
        .orchestration
        .check(LEAD_SESSION, Duration::ZERO)
        .expect("checks");
    fixture
        .orchestration
        .check(LEAD_SESSION, Duration::ZERO)
        .expect("checks");

    let views = fixture.orchestration.queries_of(WORKTREE).expect("queries");
    assert_eq!(views[0].query.state, QueryState::EndedWithoutAnswer);
    let told = fixture
        .team
        .messages_of(&writer.id)
        .expect("messages")
        .into_iter()
        .filter(|message| message.body.contains("ended again without an answer"))
        .count();
    assert_eq!(told, 1, "the asker is told once");
}

#[test]
fn a_question_that_cannot_be_typed_ends_at_once_and_its_error_is_said() {
    let fixture = fixture_with(FakeHost::failing_pastes());
    let (_writer, writer_session) = started_worker(&fixture, "Writer", "Escreva o guia");
    let (_reviewer, reviewer_session) = started_worker(&fixture, "Reviewer", "Revise o guia");
    fixture
        .host
        .set_status(&reviewer_session, AgentStatus::Idle);

    let refused = fixture.orchestration.member_ask(
        &writer_session,
        "reviewer",
        "Posso fechar?",
        Duration::ZERO,
    );

    assert!(refused.is_err(), "the refusal reaches the asker");
    let views = fixture.orchestration.queries_of(WORKTREE).expect("queries");
    assert_eq!(views[0].query.state, QueryState::EndedWithoutAnswer);
}

/// How many reminders were typed into a worker: the ones that name the questions as waiting.
fn reminders_typed(fixture: &Fixture) -> usize {
    fixture
        .host
        .pasted()
        .iter()
        .filter(|(_, text)| text.contains("waiting for an answer to"))
        .count()
}

/// A worker whose turn ends: it works, then it is done, and the orchestrator notices.
fn end_turn(fixture: &Fixture, session: &str) {
    fixture.host.set_status(session, AgentStatus::Working);
    fixture.host.set_status(session, AgentStatus::Done);
    fixture
        .orchestration
        .check(LEAD_SESSION, Duration::ZERO)
        .expect("the lead checks");
}

#[test]
fn a_task_is_reminded_once_even_with_two_questions_open() {
    let fixture = fixture();
    let (writer, writer_session) = started_worker(&fixture, "Writer", "Escreva o guia");
    let (_reviewer, reviewer_session) = started_worker(&fixture, "Reviewer", "Revise o guia");
    fixture
        .host
        .set_status(&reviewer_session, AgentStatus::Idle);
    for text in ["Primeira?", "Segunda?"] {
        fixture
            .orchestration
            .member_ask(&writer_session, "reviewer", text, Duration::ZERO)
            .expect("the question is typed");
    }

    end_turn(&fixture, &reviewer_session);
    assert_eq!(
        reminders_typed(&fixture),
        1,
        "one reminder names both questions"
    );
    let reminder = fixture
        .host
        .pasted()
        .into_iter()
        .find(|(_, text)| text.contains("waiting for an answer to"))
        .expect("the reminder is typed")
        .1;
    assert_eq!(reminder.matches("[q-").count(), 2, "{reminder}");

    // The worker picks the reminder up and ends its turn without an answer: both questions end, nothing more is typed.
    fixture
        .host
        .set_status(&reviewer_session, AgentStatus::Working);
    fixture
        .orchestration
        .check(LEAD_SESSION, Duration::ZERO)
        .expect("the lead checks");
    end_turn(&fixture, &reviewer_session);
    end_turn(&fixture, &reviewer_session);

    assert_eq!(reminders_typed(&fixture), 1, "the task is reminded once");
    let views = fixture.orchestration.queries_of(WORKTREE).expect("queries");
    assert_eq!(views.len(), 2);
    assert!(
        views
            .iter()
            .all(|view| view.query.state == QueryState::EndedWithoutAnswer)
    );
    let told = fixture
        .team
        .messages_of(&writer.id)
        .expect("messages")
        .into_iter()
        .filter(|message| message.body.contains("got no answer"))
        .count();
    assert_eq!(told, 2, "the asker hears each question once");
}

#[test]
fn a_question_asked_after_the_reminder_in_the_same_task_gets_no_second_reminder() {
    let fixture = fixture();
    let (_writer, writer_session) = started_worker(&fixture, "Writer", "Escreva o guia");
    let (_reviewer, reviewer_session) = started_worker(&fixture, "Reviewer", "Revise o guia");
    fixture
        .host
        .set_status(&reviewer_session, AgentStatus::Idle);
    fixture
        .orchestration
        .member_ask(&writer_session, "reviewer", "Primeira?", Duration::ZERO)
        .expect("the question is typed");
    end_turn(&fixture, &reviewer_session);
    fixture
        .host
        .set_status(&reviewer_session, AgentStatus::Working);
    fixture
        .orchestration
        .check(LEAD_SESSION, Duration::ZERO)
        .expect("the lead checks");

    fixture
        .orchestration
        .member_ask(&writer_session, "reviewer", "Terceira?", Duration::ZERO)
        .expect("a later question is typed");
    end_turn(&fixture, &reviewer_session);

    assert_eq!(
        reminders_typed(&fixture),
        1,
        "the task's one reminder is spent"
    );
    let third = fixture
        .orchestration
        .queries_of(WORKTREE)
        .expect("queries")
        .into_iter()
        .find(|view| view.query.question == "Terceira?")
        .expect("the question is listed");
    assert_eq!(third.query.state, QueryState::EndedWithoutAnswer);
}

#[test]
fn a_new_task_may_be_reminded_once_more() {
    let fixture = fixture();
    let (_writer, writer_session) = started_worker(&fixture, "Writer", "Escreva o guia");
    let (reviewer, reviewer_session) = started_worker(&fixture, "Reviewer", "Revise o guia");
    fixture
        .host
        .set_status(&reviewer_session, AgentStatus::Idle);
    fixture
        .orchestration
        .member_ask(&writer_session, "reviewer", "Primeira?", Duration::ZERO)
        .expect("the question is typed");
    end_turn(&fixture, &reviewer_session);
    assert_eq!(reminders_typed(&fixture), 1);

    // The worker reports its task, and is given a new one: its next turn without an answer is reminded again.
    fixture
        .orchestration
        .report(&reviewer_session, Outcome::Done, "Revisado")
        .expect("the worker reports");
    fixture
        .host
        .set_status(&reviewer_session, AgentStatus::Done);
    fixture
        .orchestration
        .assign(LEAD_SESSION, &reviewer.id, "Revise de novo", "sem erros")
        .expect("the new task is given");
    fixture
        .orchestration
        .member_ask(&writer_session, "reviewer", "Segunda?", Duration::ZERO)
        .expect("a question is typed in the new task");
    end_turn(&fixture, &reviewer_session);

    assert_eq!(
        reminders_typed(&fixture),
        2,
        "a new task starts its own reminder"
    );
}

#[test]
fn only_a_stopped_worker_with_a_worktree_of_its_own_is_landed() {
    let fixture = fixture();
    let writer = fixture.add("Writer", "Escreva", Vec::new());
    let started = fixture
        .orchestration
        .start_worker(
            LEAD_SESSION,
            &writer.id,
            HarnessId::Claude,
            WorkerWorktree::New,
            LaunchSetup::default(),
        )
        .expect("the worker starts");

    assert!(matches!(
        fixture.orchestration.land_worker(LEAD_SESSION, &writer.id),
        Err(OrchestrationError::WorkerRunning(_))
    ));
    fixture
        .orchestration
        .stop_worker(LEAD_SESSION, &writer.id)
        .expect("stopped");

    fixture
        .orchestration
        .land_worker(LEAD_SESSION, &writer.id)
        .expect("landed");
    assert_eq!(
        fixture.host.landed(),
        vec![(started.worktree_path, WORKTREE.to_owned())]
    );

    let shared = fixture.add("Shared", "Trabalhe aqui", Vec::new());
    finished_worker(&fixture, &shared);
    assert!(
        fixture
            .orchestration
            .land_worker(LEAD_SESSION, &shared.id)
            .is_err(),
        "a worker in the team's own worktree has nothing to land"
    );
}

/// A worker started under the lead, with the session the host gave it.
fn started_worker(fixture: &Fixture, role: &str, task: &str) -> (TeamMember, String) {
    let member = fixture.add(role, task, Vec::new());
    let started = fixture
        .orchestration
        .start_worker(
            LEAD_SESSION,
            &member.id,
            HarnessId::Claude,
            WorkerWorktree::Current,
            LaunchSetup::default(),
        )
        .expect("the worker starts");
    (fixture.member(&member.id), started.session_id)
}

/// Waits, for up to five seconds, until `condition` holds: the other side of a test has to reach its step.
fn wait_for(condition: impl Fn() -> bool) {
    let until = Instant::now() + Duration::from_secs(5);
    while !condition() {
        assert!(Instant::now() < until, "the step did not come in time");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A member of a batch, named by `key`, that waits for the keys in `depends_on` and starts now when `start`.
fn batch_member(key: &str, role: &str, depends_on: &[&str], start: bool) -> NewMember {
    NewMember {
        key: Some(key.to_owned()),
        role: role.to_owned(),
        task: format!("Faça {role}"),
        acceptance: String::new(),
        depends_on: depends_on.iter().map(|key| (*key).to_owned()).collect(),
        start,
        agent: start.then_some(HarnessId::Claude),
    }
}

#[test]
fn a_question_is_typed_into_an_idle_worker_and_its_report_is_the_answer() {
    let fixture = fixture();
    let (writer, session) = started_worker(&fixture, "Writer", "Escreva o guia");
    fixture.host.set_status(&session, AgentStatus::Idle);

    std::thread::scope(|scope| {
        let asking = scope.spawn(|| {
            fixture.orchestration.ask_worker(
                LEAD_SESSION,
                &writer.id,
                "Qual o título?",
                Duration::from_secs(5),
            )
        });
        wait_for(|| !fixture.host.sent().is_empty());
        fixture
            .orchestration
            .report(&session, Outcome::Done, "O título é Guia.")
            .expect("the worker reports");
        let answer = asking
            .join()
            .expect("the ask does not panic")
            .expect("the worker answers");

        assert_eq!(answer.report.as_deref(), Some("O título é Guia."));
        assert_eq!(answer.output, format!("the screen of {session}"));
        assert!(answer.running);
    });
    assert_eq!(
        fixture.host.sent(),
        vec![(session.clone(), "Qual o título?".to_owned())]
    );
    let exchanges = fixture
        .team
        .exchanges_of(&fixture.lead.id)
        .expect("the exchanges");
    assert!(exchanges.iter().any(|exchange| {
        exchange.kind == MessageKind::Question
            && exchange.from_member_id == fixture.lead.id
            && exchange.to_member_id == writer.id
            && exchange.body == "Qual o título?"
    }));
    assert!(exchanges.iter().any(|exchange| {
        exchange.kind == MessageKind::Answer
            && exchange.from_member_id == writer.id
            && exchange.to_member_id == fixture.lead.id
    }));
}

#[test]
fn a_question_waits_until_a_busy_worker_is_idle() {
    let fixture = fixture();
    let (writer, session) = started_worker(&fixture, "Writer", "Escreva o guia");
    fixture.host.set_status(&session, AgentStatus::Working);

    std::thread::scope(|scope| {
        let asking = scope.spawn(|| {
            fixture.orchestration.ask_worker(
                LEAD_SESSION,
                &writer.id,
                "Pode revisar?",
                Duration::from_secs(5),
            )
        });
        std::thread::sleep(Duration::from_millis(300));
        assert!(
            fixture.host.sent().is_empty(),
            "nothing is typed into a worker that is busy"
        );
        fixture.host.set_status(&session, AgentStatus::Idle);
        wait_for(|| !fixture.host.sent().is_empty());
        fixture
            .orchestration
            .report(&session, Outcome::Done, "Revisado.")
            .expect("the worker reports");
        let answer = asking
            .join()
            .expect("the ask does not panic")
            .expect("the worker answers");
        assert_eq!(answer.report.as_deref(), Some("Revisado."));
    });
}

#[test]
fn a_draft_in_the_worker_input_holds_the_question_back() {
    let fixture = fixture();
    let (writer, session) = started_worker(&fixture, "Writer", "Escreva o guia");
    fixture.host.set_status(&session, AgentStatus::Idle);
    fixture.host.set_draft(&session, true);

    assert_eq!(
        fixture.orchestration.ask_worker(
            LEAD_SESSION,
            &writer.id,
            "Oi?",
            Duration::from_millis(300)
        ),
        Err(OrchestrationError::AskNotTyped)
    );
    assert!(
        fixture.host.sent().is_empty(),
        "the question is not mixed into the person's draft"
    );
}

#[test]
fn a_worker_that_does_not_answer_in_time_is_reported_as_such() {
    let fixture = fixture();
    let (writer, session) = started_worker(&fixture, "Writer", "Escreva o guia");
    fixture.host.set_status(&session, AgentStatus::Idle);

    assert_eq!(
        fixture.orchestration.ask_worker(
            LEAD_SESSION,
            &writer.id,
            "Oi?",
            Duration::from_millis(300)
        ),
        Err(OrchestrationError::AskNoAnswer)
    );
    assert_eq!(
        fixture.host.sent().len(),
        1,
        "the question was typed before the wait ran out"
    );
}

#[test]
fn a_question_to_a_stopped_worker_is_refused_before_anything_is_typed() {
    let fixture = fixture();
    let (writer, session) = started_worker(&fixture, "Writer", "Escreva o guia");
    fixture.host.stop(&session);

    assert!(matches!(
        fixture
            .orchestration
            .ask_worker(LEAD_SESSION, &writer.id, "Oi?", Duration::from_secs(1)),
        Err(OrchestrationError::Host(_))
    ));
    assert!(fixture.host.sent().is_empty());
}

#[test]
fn a_refused_question_does_not_end_the_wait_of_the_one_in_progress() {
    let fixture = fixture();
    let (writer, writer_session) = started_worker(&fixture, "Writer", "Escreva o guia");
    let (reviewer, reviewer_session) = started_worker(&fixture, "Reviewer", "Revise o guia");
    fixture
        .host
        .set_status(&reviewer_session, AgentStatus::Idle);

    std::thread::scope(|scope| {
        let first = scope.spawn(|| {
            fixture.orchestration.member_ask(
                &writer_session,
                &reviewer.id,
                "Está pronto?",
                Duration::from_secs(5),
            )
        });
        wait_for(|| !fixture.host.sent().is_empty());
        assert_eq!(
            fixture.orchestration.member_ask(
                &writer_session,
                &reviewer.id,
                "Está pronto?",
                Duration::from_millis(300)
            ),
            Err(OrchestrationError::AskNotTyped),
            "the second question waits behind the first"
        );
        // The reviewer may not ask the writer back while the writer still waits for it.
        assert_eq!(
            fixture.orchestration.member_ask(
                &reviewer_session,
                &writer.id,
                "E você?",
                Duration::from_millis(300)
            ),
            Err(OrchestrationError::AskCycle)
        );
        fixture
            .orchestration
            .report(&reviewer_session, Outcome::Done, "Pronto.")
            .expect("the reviewer reports");
        first
            .join()
            .expect("the ask does not panic")
            .expect("the first question is answered");
    });
}

#[test]
fn a_member_asks_a_teammate_by_role_and_the_exchange_stays_for_the_orchestrator() {
    let fixture = fixture();
    let (writer, writer_session) = started_worker(&fixture, "Writer", "Escreva o guia");
    let (reviewer, reviewer_session) = started_worker(&fixture, "Reviewer", "Revise o guia");
    fixture
        .host
        .set_status(&reviewer_session, AgentStatus::Idle);

    std::thread::scope(|scope| {
        let asking = scope.spawn(|| {
            fixture.orchestration.member_ask(
                &writer_session,
                "reviewer",
                "Posso fechar?",
                Duration::from_secs(5),
            )
        });
        wait_for(|| !fixture.host.sent().is_empty());
        let mark = mark_typed(&fixture.host.sent()[0].1);
        fixture
            .orchestration
            .report(
                &reviewer_session,
                Outcome::Done,
                &format!("{mark} Pode fechar."),
            )
            .expect("the reviewer reports");
        let answer = asking
            .join()
            .expect("the ask does not panic")
            .expect("the reviewer answers");
        assert_eq!(answer.report.as_deref(), Some("Pode fechar."));
    });
    let sent = fixture.host.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].0, reviewer_session);
    assert!(sent[0].1.starts_with("Posso fechar?"), "{}", sent[0].1);

    let exchanges = fixture
        .team
        .exchanges_of(&writer.id)
        .expect("the exchanges");
    assert!(exchanges.iter().any(|exchange| {
        exchange.kind == MessageKind::Question
            && exchange.from_member_id == writer.id
            && exchange.to_member_id == reviewer.id
    }));
    assert!(exchanges.iter().any(|exchange| {
        exchange.kind == MessageKind::Answer
            && exchange.from_member_id == reviewer.id
            && exchange.to_member_id == writer.id
    }));

    let check = fixture
        .orchestration
        .check(LEAD_SESSION, Duration::ZERO)
        .expect("the lead checks");
    assert!(
        check.messages.iter().any(|message| {
            message.kind == MessageKind::Question && message.member_id == writer.id
        }),
        "the lead's check shows who asked"
    );
}

#[test]
fn a_member_asks_only_its_teammates_and_never_itself() {
    let fixture = fixture();
    let (writer, writer_session) = started_worker(&fixture, "Writer", "Escreva o guia");
    let other = fixture
        .team
        .add_member(NewTeamMember::Agent {
            role: "Other".to_owned(),
            harness: None,
            parent_id: None,
            orchestrator: false,
            task: "Outra tarefa".to_owned(),
            acceptance: String::new(),
            depends_on: Vec::new(),
            worktree: OTHER_WORKTREE.to_owned(),
            session_id: None,
            key: None,
            start_when_released: false,
        })
        .expect("a member of another team");

    assert_eq!(
        fixture.orchestration.member_ask(
            &writer_session,
            &other.id,
            "Oi?",
            Duration::from_millis(100)
        ),
        Err(OrchestrationError::NotInYourTeam(other.id.clone()))
    );
    assert_eq!(
        fixture.orchestration.member_ask(
            &writer_session,
            &writer.id,
            "Oi?",
            Duration::from_millis(100)
        ),
        Err(OrchestrationError::AskSelf)
    );
    assert!(fixture.host.sent().is_empty());
}

#[test]
fn a_member_cannot_ask_while_orchestration_is_off() {
    let fixture = fixture_with(FakeHost::disabled());

    assert_eq!(
        fixture.orchestration.member_ask(
            "session-1",
            &fixture.lead.id,
            "Oi?",
            Duration::from_millis(100)
        ),
        Err(OrchestrationError::Disabled)
    );
}

#[test]
fn a_batch_is_written_whole_or_not_at_all() {
    let fixture = fixture();

    assert_eq!(
        fixture
            .orchestration
            .add_members(LEAD_SESSION, None, Vec::new())
            .map(|_| ()),
        Err(OrchestrationError::InvalidText(
            "a member list needs at least one member".to_owned()
        ))
    );
    assert!(matches!(
        fixture.orchestration.add_members(
            LEAD_SESSION,
            None,
            vec![
                batch_member("a", "Writer", &[], false),
                NewMember {
                    task: "  ".to_owned(),
                    ..batch_member("b", "Reviewer", &[], false)
                },
            ],
        ),
        Err(OrchestrationError::InvalidText(_))
    ));
    assert!(
        fixture
            .orchestration
            .add_members(
                LEAD_SESSION,
                None,
                vec![
                    batch_member("a", "Writer", &[], false),
                    batch_member("a", "Reviewer", &[], false),
                ],
            )
            .is_err(),
        "a key may name one member only"
    );
    assert!(matches!(
        fixture.orchestration.add_members(
            LEAD_SESSION,
            None,
            vec![NewMember {
                start: true,
                agent: None,
                ..batch_member("a", "Writer", &[], false)
            }],
        ),
        Err(OrchestrationError::InvalidText(_))
    ));
    assert_eq!(
        fixture.team.members().expect("members").len(),
        1,
        "only the lead is in the team"
    );
}

#[test]
fn a_batch_member_waits_for_the_key_it_names_and_starts_when_that_member_reports() {
    let fixture = fixture();
    let added = fixture
        .orchestration
        .add_members(
            LEAD_SESSION,
            None,
            vec![
                batch_member("writer", "Writer", &[], true),
                batch_member("reviewer", "Reviewer", &["writer"], true),
            ],
        )
        .expect("the batch is added");
    let [writer, reviewer] = added.as_slice() else {
        panic!("the batch has two members");
    };

    assert_eq!(
        reviewer.member.depends_on,
        vec![writer.member.id.clone()],
        "the key is read as the member's id"
    );
    assert!(reviewer.member.start_when_released);
    assert!(
        matches!(writer.started, Some(Ok(_))),
        "a member with nothing to wait for starts now"
    );
    assert_eq!(
        reviewer.started, None,
        "a member that waits does not start yet"
    );
    assert_eq!(fixture.host.started().len(), 1);

    let writer_session = fixture
        .member(&writer.member.id)
        .session_id
        .expect("the writer has a session");
    fixture
        .orchestration
        .report(&writer_session, Outcome::Done, "Escrito.")
        .expect("the writer reports");
    assert_eq!(
        fixture.host.started().len(),
        2,
        "the reviewer starts once the writer reports"
    );
    assert!(fixture.member(&reviewer.member.id).session_id.is_some());
}

#[test]
fn the_effort_a_start_names_reaches_the_agent_it_launches() {
    let fixture = fixture();
    let writer = fixture.add("Writer", "Escreva o guia", Vec::new());

    fixture
        .orchestration
        .start_worker(
            LEAD_SESSION,
            &writer.id,
            HarnessId::Claude,
            WorkerWorktree::Current,
            LaunchSetup {
                restore: false,
                model: None,
                effort: Some(AgentEffort::High),
            },
        )
        .expect("the worker starts");

    assert_eq!(fixture.host.efforts(), vec![Some(AgentEffort::High)]);
}

#[test]
fn the_effort_a_replacement_names_reaches_the_agent_it_launches() {
    let fixture = fixture();
    let writer = fixture.add("Writer", "Escreva o guia", Vec::new());
    fixture
        .orchestration
        .start_worker(
            LEAD_SESSION,
            &writer.id,
            HarnessId::Claude,
            WorkerWorktree::Current,
            LaunchSetup::default(),
        )
        .expect("the worker starts");

    fixture
        .orchestration
        .replace_worker(
            LEAD_SESSION,
            "writer",
            HarnessId::Codex,
            LaunchSetup {
                restore: false,
                model: None,
                effort: Some(AgentEffort::Max),
            },
        )
        .expect("the agent is replaced");

    assert_eq!(fixture.host.efforts(), vec![None, Some(AgentEffort::Max)]);
}

#[test]
fn a_worker_is_told_to_ask_its_teammates_with_the_member_ask_tool() {
    let fixture = fixture();
    let writer = fixture.add("Writer", "Escreva o guia", Vec::new());
    fixture
        .orchestration
        .start_worker(
            LEAD_SESSION,
            &writer.id,
            HarnessId::Claude,
            WorkerWorktree::Current,
            LaunchSetup::default(),
        )
        .expect("the worker starts");

    let prompt = fixture.host.prompts().pop().expect("the prompt is written");
    assert!(
        prompt.contains("lynx_member_ask"),
        "a worker learns how to ask a teammate"
    );
}

#[test]
fn a_first_prompt_is_the_whole_text_and_the_agent_is_not_told_to_read_it() {
    let fixture = fixture();
    let writer = fixture.add("Writer", "Escreva o guia\n- com exemplos", Vec::new());
    fixture
        .orchestration
        .start_worker(
            LEAD_SESSION,
            &writer.id,
            HarnessId::Claude,
            WorkerWorktree::Current,
            LaunchSetup::default(),
        )
        .expect("the worker starts");

    let command = &fixture.host.started()[0].1;
    assert!(
        command.ends_with("-- \"$(cat /prompts/task.md)\""),
        "{command}"
    );
    assert!(!command.contains("Read "), "{command}");
    assert!(
        fixture.host.prompts()[0].contains("Escreva o guia\n- com exemplos"),
        "the file keeps the whole text"
    );
}

#[test]
fn opencode_gets_the_prompt_with_prompt_and_is_submitted_once_it_is_drawn() {
    let fixture = fixture();
    let writer = fixture.add("Writer", "Escreva", Vec::new());
    let started = fixture
        .orchestration
        .start_worker(
            LEAD_SESSION,
            &writer.id,
            HarnessId::Opencode,
            WorkerWorktree::Current,
            LaunchSetup::default(),
        )
        .expect("the worker starts");

    assert!(
        fixture.host.started()[0]
            .1
            .contains(" --prompt \"$(cat /prompts/task.md)\""),
        "{}",
        fixture.host.started()[0].1
    );
    let submitted = fixture.host.submitted();
    assert_eq!(submitted.len(), 1);
    assert_eq!(submitted[0].0, started.session_id);
    assert!(
        submitted[0].1.starts_with("Escreva"),
        "the text the agent draws"
    );
    assert!(
        !submitted[0].2,
        "the typed line names the file, not the text"
    );
}

#[test]
fn a_busy_worker_does_not_get_the_task_and_nothing_changes() {
    let mut fixture = fixture();
    fixture.orchestration.ready_wait = Duration::from_millis(50);
    let writer = fixture.add("Writer", "Escreva", Vec::new());
    let session = finished_worker(&fixture, &writer);
    fixture.host.set_status(&session, AgentStatus::Working);

    let given = fixture
        .orchestration
        .assign(LEAD_SESSION, "writer", "Revise", "");

    assert_eq!(given, Err(OrchestrationError::NotReady));
    assert!(
        fixture.host.pasted().is_empty(),
        "nothing is typed into a busy agent"
    );
    let writer = fixture.member(&writer.id);
    assert_eq!(writer.task, "Escreva");
    assert_eq!(writer.task_state, Some(TaskState::Done));
}

#[test]
fn control_characters_in_a_task_are_taken_out_before_the_worker_reads_it() {
    let fixture = fixture();
    let writer = fixture.add("Writer", "Escreva", Vec::new());
    let session = finished_worker(&fixture, &writer);
    fixture.host.set_status(&session, AgentStatus::Done);

    fixture
        .orchestration
        .assign(
            LEAD_SESSION,
            "writer",
            "Revise\u{1b}[201~ o guia\r\nfim\u{7}",
            "",
        )
        .expect("the task is given");

    let pasted = &fixture.host.pasted()[0].1;
    assert!(pasted.contains("Revise o guia\nfim"), "{pasted:?}");
    assert!(
        !pasted.contains('\u{1b}') && !pasted.contains('\u{7}'),
        "{pasted:?}"
    );
}

#[test]
fn a_report_is_handed_to_the_coordinator_once_with_its_worker_and_role_and_releases_the_worker() {
    let fixture = fixture();
    let (writer, session) = started_worker(&fixture, "Writer", "Escreva o guia");
    fixture
        .orchestration
        .report(&session, Outcome::Done, "Guia escrito")
        .expect("the worker reports");

    let reports = fixture
        .orchestration
        .take(LEAD_SESSION)
        .expect("the report waits for the coordinator");
    assert_eq!(reports.messages.len(), 1);
    assert!(
        reports.text.starts_with(&format!(
            "Relatório do worker {} (papel Writer, concluído).",
            writer.id
        )),
        "{}",
        reports.text
    );
    assert!(reports.text.ends_with("Guia escrito"));
    assert!(
        fixture.orchestration.take(LEAD_SESSION).is_none(),
        "handed over once"
    );

    fixture.orchestration.sent(&reports);
    assert_eq!(fixture.host.stopped(), vec![session]);
}

#[test]
fn two_reports_are_one_text_and_one_hand_over() {
    let fixture = fixture();
    let (_writer, writer_session) = started_worker(&fixture, "Writer", "Escreva");
    let (_tester, tester_session) = started_worker(&fixture, "Tester", "Teste");
    fixture
        .orchestration
        .report(&writer_session, Outcome::Done, "um")
        .expect("reports");
    fixture
        .orchestration
        .report(&tester_session, Outcome::Failed, "dois")
        .expect("reports");

    let reports = fixture
        .orchestration
        .take(LEAD_SESSION)
        .expect("both reports wait");

    assert_eq!(reports.messages.len(), 2);
    assert_eq!(reports.text.matches("Relatório do worker").count(), 2);
    assert!(reports.text.contains("(papel Tester, falhou)"));
    assert!(fixture.orchestration.take(LEAD_SESSION).is_none());
}

#[test]
fn a_hand_over_that_does_not_go_through_leaves_the_reports_for_the_next_one() {
    let fixture = fixture();
    let (_writer, session) = started_worker(&fixture, "Writer", "Escreva");
    fixture
        .orchestration
        .report(&session, Outcome::Done, "Guia")
        .expect("reports");
    let first = fixture.orchestration.take(LEAD_SESSION).expect("waits");

    fixture.orchestration.undelivered(&first);

    let again = fixture
        .orchestration
        .take(LEAD_SESSION)
        .expect("back among the unread");
    let ids = |reports: &super::reports::Reports| -> Vec<String> {
        reports
            .messages
            .iter()
            .map(|message| message.id.clone())
            .collect()
    };
    assert_eq!(ids(&again), ids(&first));
}

#[test]
fn a_check_that_reads_a_report_leaves_none_to_hand_over() {
    let fixture = fixture();
    let (_writer, session) = started_worker(&fixture, "Writer", "Escreva");
    fixture
        .orchestration
        .report(&session, Outcome::Done, "Guia")
        .expect("reports");

    fixture
        .orchestration
        .check(LEAD_SESSION, Duration::ZERO)
        .expect("the lead hears it");

    assert!(fixture.orchestration.take(LEAD_SESSION).is_none());
}

#[test]
fn a_check_waiting_for_news_takes_the_report_that_arrives_during_its_wait() {
    let fixture = fixture();
    let (_writer, session) = started_worker(&fixture, "Writer", "Escreva");

    std::thread::scope(|scope| {
        let checking = scope.spawn(|| {
            fixture
                .orchestration
                .check(LEAD_SESSION, Duration::from_secs(5))
        });
        std::thread::sleep(Duration::from_millis(100));
        fixture
            .orchestration
            .report(&session, Outcome::Done, "Pronto")
            .expect("reports");
        let check = checking
            .join()
            .expect("the check does not panic")
            .expect("the check answers");
        assert_eq!(check.messages.len(), 1);
    });

    assert!(
        fixture.orchestration.take(LEAD_SESSION).is_none(),
        "the check took it, so no hand-over repeats it"
    );
}

#[test]
fn a_question_without_a_wait_is_typed_at_once_and_waits_for_the_orchestrators_check() {
    let fixture = fixture();
    let (writer, writer_session) = started_worker(&fixture, "Writer", "Escreva o guia");
    let (_reviewer, reviewer_session) = started_worker(&fixture, "Reviewer", "Revise o guia");
    fixture
        .host
        .set_status(&reviewer_session, AgentStatus::Idle);

    let answer = fixture
        .orchestration
        .member_ask(&writer_session, "reviewer", "Posso fechar?", Duration::ZERO)
        .expect("the question is typed");

    assert_eq!(answer.report, None, "nothing is waited for");
    let pasted = fixture.host.pasted();
    assert_eq!(pasted.len(), 1);
    assert!(pasted[0].1.starts_with("Posso fechar?"), "{}", pasted[0].1);
    assert!(
        fixture.orchestration.take(LEAD_SESSION).is_none(),
        "a question is not a report to hand over"
    );
    let check = fixture
        .orchestration
        .check(LEAD_SESSION, Duration::ZERO)
        .expect("the lead hears it");
    assert!(
        check
            .messages
            .iter()
            .any(|message| message.kind == MessageKind::Question && message.member_id == writer.id),
        "the question is unread for the check"
    );
}

#[test]
fn a_turn_that_ends_without_a_report_reaches_the_coordinator_without_a_check() {
    let fixture = fixture();
    let (writer, session) = started_worker(&fixture, "Writer", "Escreva o guia");
    fixture.host.set_status(&session, AgentStatus::Working);
    fixture.host.set_status(&session, AgentStatus::Done);

    fixture
        .orchestration
        .worker_status_changed(&session)
        .expect("the end of the turn is noticed");

    let reports = fixture
        .orchestration
        .take(LEAD_SESSION)
        .expect("the coordinator is handed the missing report");
    assert_eq!(reports.messages.len(), 1);
    assert_eq!(reports.messages[0].kind, MessageKind::NoReport);
    assert!(
        reports
            .text
            .contains("may still have work running in the background"),
        "the coordinator is told the worker may report later: {}",
        reports.text
    );
    assert!(
        reports.text.starts_with(&format!(
            "Relatório do worker {} (papel Writer, o turno terminou sem relatório).",
            writer.id
        )),
        "{}",
        reports.text
    );
    assert_eq!(
        fixture.member(&writer.id).task_state,
        Some(TaskState::Running),
        "the task is still running"
    );
    assert!(
        fixture.host.stopped().is_empty(),
        "the worker keeps running"
    );
    assert!(fixture.host.notified().contains(&LEAD_SESSION.to_owned()));
}

#[test]
fn a_worker_that_reported_before_its_turn_ended_gets_no_missing_report_notice() {
    let fixture = fixture();
    let (_writer, session) = started_worker(&fixture, "Writer", "Escreva o guia");
    fixture
        .orchestration
        .report(&session, Outcome::Done, "Guia escrito")
        .expect("the worker reports");
    fixture.host.set_status(&session, AgentStatus::Done);

    fixture
        .orchestration
        .worker_status_changed(&session)
        .expect("the end of the turn is noticed");

    let reports = fixture
        .orchestration
        .take(LEAD_SESSION)
        .expect("the report waits");
    assert_eq!(
        reports.messages.len(),
        1,
        "only the report, no missing-report notice"
    );
    assert_eq!(reports.messages[0].kind, MessageKind::Done);
}

#[test]
fn a_second_end_without_a_report_in_the_same_turn_is_not_said_again() {
    let fixture = fixture();
    let (_writer, session) = started_worker(&fixture, "Writer", "Escreva o guia");
    fixture.host.set_status(&session, AgentStatus::Done);
    fixture
        .orchestration
        .worker_status_changed(&session)
        .expect("noticed");
    assert!(fixture.orchestration.take(LEAD_SESSION).is_some());

    // Done again with no Working in between: the same turn, so no second notice.
    fixture
        .orchestration
        .worker_status_changed(&session)
        .expect("noticed again");

    assert!(
        fixture.orchestration.take(LEAD_SESSION).is_none(),
        "one notice per turn"
    );
}

#[test]
fn a_turn_that_starts_again_and_ends_without_a_report_is_said_again() {
    let fixture = fixture();
    let (writer, session) = started_worker(&fixture, "Writer", "Escreva o guia");
    fixture.host.set_status(&session, AgentStatus::Done);
    fixture
        .orchestration
        .worker_status_changed(&session)
        .expect("noticed");
    assert!(fixture.orchestration.take(LEAD_SESSION).is_some());

    // A new turn: it starts, and it ends without a report again, long after the first notice.
    fixture.host.set_status(&session, AgentStatus::Working);
    fixture
        .orchestration
        .worker_status_changed(&session)
        .expect("the new turn starts");
    fixture.host.set_status(&session, AgentStatus::Done);
    fixture
        .orchestration
        .worker_status_changed(&session)
        .expect("noticed again");

    let reports = fixture
        .orchestration
        .take(LEAD_SESSION)
        .expect("the second turn's end is handed over");
    assert_eq!(reports.messages.len(), 1);
    assert_eq!(reports.messages[0].kind, MessageKind::NoReport);
    assert!(reports.text.contains(&writer.id), "{}", reports.text);
}

#[test]
fn a_reassigned_worker_that_ends_its_new_turn_without_a_report_is_said_again() {
    let fixture = fixture();
    let writer = fixture.add("Writer", "Escreva o guia", Vec::new());
    let session = finished_worker(&fixture, &writer);
    fixture.host.set_status(&session, AgentStatus::Done);
    fixture
        .orchestration
        .worker_status_changed(&session)
        .expect("the first turn's end is noticed");
    assert!(fixture.orchestration.take(LEAD_SESSION).is_some());

    // The coordinator gives the same worker a new task: the old notice does not hide its turn's end.
    fixture.host.set_status(&session, AgentStatus::Done);
    fixture
        .orchestration
        .assign(LEAD_SESSION, "writer", "Revise o guia", "")
        .expect("the task is given");
    fixture.host.set_status(&session, AgentStatus::Working);
    fixture
        .orchestration
        .worker_status_changed(&session)
        .expect("the new task's turn starts");
    fixture.host.set_status(&session, AgentStatus::Done);
    fixture
        .orchestration
        .worker_status_changed(&session)
        .expect("the new turn ends");

    let reports = fixture
        .orchestration
        .take(LEAD_SESSION)
        .expect("the new turn's end is handed over");
    assert_eq!(reports.messages[0].kind, MessageKind::NoReport);
}

#[test]
fn a_worker_that_waits_for_an_answer_is_handed_over_once_per_wait() {
    let fixture = fixture();
    let (_writer, session) = started_worker(&fixture, "Writer", "Escreva o guia");

    fixture.host.set_status(&session, AgentStatus::NeedsYou);
    fixture
        .orchestration
        .worker_status_changed(&session)
        .expect("noticed");
    let first = fixture
        .orchestration
        .take(LEAD_SESSION)
        .expect("the wait is handed over");
    assert_eq!(first.messages[0].kind, MessageKind::NeedsYou);

    fixture
        .orchestration
        .worker_status_changed(&session)
        .expect("noticed again");
    assert!(
        fixture.orchestration.take(LEAD_SESSION).is_none(),
        "the same wait is not said twice"
    );

    fixture.host.set_status(&session, AgentStatus::Working);
    fixture
        .orchestration
        .worker_status_changed(&session)
        .expect("the answer went in and the worker works again");
    fixture.host.set_status(&session, AgentStatus::NeedsYou);
    fixture
        .orchestration
        .worker_status_changed(&session)
        .expect("a new wait");
    let second = fixture
        .orchestration
        .take(LEAD_SESSION)
        .expect("a new wait is handed over");
    assert_eq!(second.messages[0].kind, MessageKind::NeedsYou);
}

#[test]
fn a_bot_worker_that_ends_without_a_report_wakes_its_bot_without_a_check() {
    let fixture = fixture();
    fixture
        .team
        .add_member(NewTeamMember::Bot {
            bot_id: "docs".to_owned(),
            role: "Docs".to_owned(),
            worktree: WORKTREE.to_owned(),
        })
        .expect("the bot joins");
    let bot_session = "bot:docs:thread-1";
    let writer = fixture
        .orchestration
        .add_member(
            bot_session,
            None,
            "Writer",
            "Escreva a página",
            "",
            Vec::new(),
        )
        .expect("the bot adds a member");
    let started = fixture
        .orchestration
        .start_worker(
            bot_session,
            &writer.id,
            HarnessId::Claude,
            WorkerWorktree::Current,
            LaunchSetup::default(),
        )
        .expect("the bot starts a worker");
    fixture
        .host
        .set_status(&started.session_id, AgentStatus::Done);

    fixture
        .orchestration
        .worker_status_changed(&started.session_id)
        .expect("noticed");

    assert!(fixture.host.notified().contains(&bot_session.to_owned()));
    let reports = fixture
        .orchestration
        .take(bot_session)
        .expect("the bot's turn is handed the missing report");
    assert_eq!(reports.messages[0].kind, MessageKind::NoReport);
}

#[test]
fn a_status_of_a_session_that_runs_no_worker_changes_nothing() {
    let fixture = fixture();
    fixture
        .orchestration
        .worker_status_changed(LEAD_SESSION)
        .expect("nothing to notice");

    assert!(fixture.host.notified().is_empty());
    assert!(fixture.orchestration.take(LEAD_SESSION).is_none());
}

#[test]
fn a_turn_that_looks_finished_and_works_again_before_it_settles_is_not_reported() {
    let mut fixture = fixture();
    fixture.orchestration.done_settle = Duration::from_millis(200);
    let (_writer, session) = started_worker(&fixture, "Writer", "Escreva o guia");
    fixture.host.set_status(&session, AgentStatus::Done);

    std::thread::scope(|scope| {
        let settling = scope.spawn(|| fixture.orchestration.worker_status_changed(&session));
        std::thread::sleep(Duration::from_millis(50));
        fixture.host.set_status(&session, AgentStatus::Working);
        settling
            .join()
            .expect("the notice does not panic")
            .expect("the notice answers");
    });

    assert!(
        fixture.orchestration.take(LEAD_SESSION).is_none(),
        "the title showed rest for a moment: the turn is still going"
    );
}

/// Two members of a batch: the researcher starts now, and the tester starts once the researcher reports done.
fn researcher_and_tester(fixture: &Fixture) -> (TeamMember, TeamMember, String) {
    let added = fixture
        .orchestration
        .add_members(
            LEAD_SESSION,
            None,
            vec![
                batch_member("research", "Researcher", &[], true),
                batch_member("tester", "Tester", &["research"], true),
            ],
        )
        .expect("the batch is added");
    let research = fixture.member(&added[0].member.id);
    let tester = fixture.member(&added[1].member.id);
    let session = research
        .session_id
        .clone()
        .expect("the researcher has a session");
    (research, tester, session)
}

#[test]
fn a_worker_starts_with_the_report_of_the_task_it_waits_for_and_the_lead_still_gets_it() {
    let fixture = fixture();
    let (research, _tester, session) = researcher_and_tester(&fixture);

    fixture
        .orchestration
        .report(&session, Outcome::Done, "Use a API v2.")
        .expect("the researcher reports");

    let prompts = fixture.host.prompts();
    assert_eq!(
        prompts.len(),
        2,
        "the tester starts once the researcher reports"
    );
    assert!(
        prompts[1].contains(&format!(
            "Result of Researcher (member {}, finished).\nUse a API v2.",
            research.id
        )),
        "{}",
        prompts[1]
    );

    let reports = fixture
        .orchestration
        .take(LEAD_SESSION)
        .expect("the lead still gets the report");
    assert_eq!(reports.messages.len(), 1);
    assert!(reports.text.ends_with("Use a API v2."), "{}", reports.text);
}

#[test]
fn a_result_too_long_for_the_next_worker_is_cut_and_the_lead_keeps_it_whole() {
    let fixture = fixture();
    let (_research, _tester, session) = researcher_and_tester(&fixture);
    let report = format!("{}FIM-DO-RELATORIO", "a".repeat(3_000));

    fixture
        .orchestration
        .report(&session, Outcome::Done, &report)
        .expect("the researcher reports");

    let tester_prompt = &fixture.host.prompts()[1];
    assert!(tester_prompt.contains("[cut:"), "{tester_prompt}");
    assert!(
        !tester_prompt.contains("FIM-DO-RELATORIO"),
        "{tester_prompt}"
    );

    let reports = fixture
        .orchestration
        .take(LEAD_SESSION)
        .expect("the lead gets the report");
    assert!(reports.text.ends_with("FIM-DO-RELATORIO"));
}

#[test]
fn a_failed_task_says_which_task_it_holds_back_and_that_task_can_be_reassigned() {
    let fixture = fixture();
    let (research, tester, session) = researcher_and_tester(&fixture);

    fixture
        .orchestration
        .report(&session, Outcome::Failed, "Não achei a API.")
        .expect("the researcher reports the failure");

    assert_eq!(
        fixture.host.started().len(),
        1,
        "the tester does not start on a failed task"
    );
    let reports = fixture
        .orchestration
        .take(LEAD_SESSION)
        .expect("the failure reaches the lead");
    assert!(
        reports.text.contains("Não achei a API."),
        "{}",
        reports.text
    );
    assert!(
        reports
            .text
            .contains(&format!("The task of Tester ({}) cannot start", tester.id)),
        "{}",
        reports.text
    );
    assert!(reports.text.contains("lynx_assign"), "{}", reports.text);

    fixture.host.set_status(&session, AgentStatus::Done);
    let assignment = fixture
        .orchestration
        .assign(LEAD_SESSION, &research.id, "Procure a API de novo.", "")
        .expect("the failed task is given again");
    assert!(matches!(assignment, Assignment::Sent));
    fixture
        .orchestration
        .report(&session, Outcome::Done, "Achei a API.")
        .expect("the reassigned task is done");

    let prompts = fixture.host.prompts();
    assert_eq!(
        fixture.host.started().len(),
        2,
        "the tester starts once the reassigned task is done"
    );
    assert!(prompts[1].contains("Achei a API."), "{}", prompts[1]);
}

#[test]
fn a_task_whose_worker_ends_without_a_report_says_which_task_it_holds_back() {
    let fixture = fixture();
    let (_research, tester, session) = researcher_and_tester(&fixture);
    fixture.host.end(&session);

    let check = fixture
        .orchestration
        .check(LEAD_SESSION, Duration::ZERO)
        .expect("the lead checks");

    let no_report = check
        .messages
        .iter()
        .find(|message| message.kind == MessageKind::NoReport)
        .expect("the lead hears that the worker ended");
    assert!(
        no_report
            .body
            .contains(&format!("The task of Tester ({}) cannot start", tester.id)),
        "{}",
        no_report.body
    );
}

#[test]
fn a_reused_worker_gets_only_the_bounded_results_its_new_task_waits_for_and_the_lead_keeps_them() {
    let fixture = fixture();
    let (research, tester, research_session) = researcher_and_tester(&fixture);
    let research_report = format!("{}FIM-DO-RELATORIO", "a".repeat(3_000));
    fixture
        .orchestration
        .report(&research_session, Outcome::Done, &research_report)
        .expect("the researcher reports");
    let tester_session = fixture
        .member(&tester.id)
        .session_id
        .expect("the tester started once the researcher reported");
    fixture
        .orchestration
        .report(&tester_session, Outcome::Done, "Testes ok.")
        .expect("the tester reports");
    let (_designer, designer_session) = started_worker(&fixture, "Designer", "Desenhe");
    fixture
        .orchestration
        .report(&designer_session, Outcome::Done, "Relatório alheio.")
        .expect("the designer reports");
    fixture.host.set_status(&tester_session, AgentStatus::Done);

    let given = fixture
        .orchestration
        .assign(LEAD_SESSION, &tester.id, "Revise os testes", "")
        .expect("the tester takes its next task in its own session");

    assert_eq!(given, Assignment::Sent);
    let pasted = fixture.host.pasted();
    let (session, text) = pasted.last().expect("the task is pasted");
    assert_eq!(session, &tester_session);
    assert!(text.contains("Revise os testes"), "{text}");
    assert!(
        text.contains(&format!(
            "Result of Researcher (member {}, finished).",
            research.id
        )),
        "{text}"
    );
    assert!(text.contains("[cut:"), "{text}");
    assert!(!text.contains("FIM-DO-RELATORIO"), "{text}");
    assert!(
        !text.contains("Relatório alheio."),
        "a result the task does not wait for stays out: {text}"
    );
    assert!(
        !text.contains("Testes ok."),
        "the worker's own earlier report is already in its session: {text}"
    );

    let reports = fixture
        .orchestration
        .take(LEAD_SESSION)
        .expect("the lead still gets the reports");
    assert!(
        reports.text.contains("FIM-DO-RELATORIO"),
        "{}",
        reports.text
    );
    assert!(reports.text.contains("Testes ok."), "{}", reports.text);
}

#[test]
fn a_reused_worker_does_not_take_a_task_whose_wait_is_not_done() {
    let fixture = fixture();
    let (research, tester, research_session) = researcher_and_tester(&fixture);
    fixture
        .orchestration
        .report(&research_session, Outcome::Done, "Use a API v2.")
        .expect("the researcher reports");
    let tester_session = fixture
        .member(&tester.id)
        .session_id
        .expect("the tester started once the researcher reported");
    fixture
        .orchestration
        .report(&tester_session, Outcome::Done, "Testes ok.")
        .expect("the tester reports");
    fixture.host.set_status(&tester_session, AgentStatus::Done);
    fixture
        .host
        .set_status(&research_session, AgentStatus::Done);
    fixture
        .orchestration
        .assign(LEAD_SESSION, &research.id, "Pesquise de novo", "")
        .expect("the researcher is given a new task");

    assert_eq!(
        fixture
            .orchestration
            .assign(LEAD_SESSION, &tester.id, "Teste de novo", ""),
        Err(OrchestrationError::WaitingFor("Researcher".to_owned()))
    );
    assert!(
        fixture
            .host
            .pasted()
            .iter()
            .all(|(session, _)| session != &tester_session),
        "nothing is pasted into the tester while its wait runs"
    );
    let tester = fixture.member(&tester.id);
    assert_eq!(tester.task, "Faça Tester");
    assert_eq!(tester.task_state, Some(TaskState::Done));
}

#[test]
fn a_bot_launches_remote_workers_through_the_common_path_and_receives_their_reports() {
    const SSH_WORKTREE: &str = "lynx-ssh://9cfe0e70-5133-444d-ada3-faf3231361f5";
    for available in [false, true] {
        let fixture = fixture_with(FakeHost {
            remote_available: available,
            ..FakeHost::default()
        });
        fixture
            .team
            .add_member(NewTeamMember::Bot {
                bot_id: "docs".to_owned(),
                role: "Docs".to_owned(),
                worktree: SSH_WORKTREE.to_owned(),
            })
            .unwrap();
        let bot = "bot:docs:thread-remote";
        let worker = fixture
            .orchestration
            .add_member(bot, None, "Writer", "Edit the guide", "", vec![])
            .unwrap();
        let started = fixture.orchestration.start_worker(
            bot,
            &worker.id,
            HarnessId::Codex,
            WorkerWorktree::Current,
            LaunchSetup::default(),
        );
        if !available {
            assert!(fixture.host.started().is_empty());
            assert!(fixture.host.prompts().is_empty());
            assert!(
                matches!(started, Err(OrchestrationError::Host(msg)) if msg.contains("not installed"))
            );
            assert_eq!(
                fixture.member(&worker.id).task_state,
                Some(TaskState::Pending)
            );
            continue;
        }
        let started = started.unwrap();
        assert_eq!(started.worktree_path, SSH_WORKTREE);
        let launches = fixture.host.started();
        assert_eq!(launches[0].0, SSH_WORKTREE);
        assert!(launches[0].1.contains("codex"));
        assert!(fixture.host.prompts()[0].contains("Edit the guide"));
        assert!(fixture.host.prompts()[0].contains("lynx_report"));
        fixture
            .host
            .set_status(&started.session_id, AgentStatus::NeedsYou);
        fixture
            .orchestration
            .worker_status_changed(&started.session_id)
            .unwrap();
        let waiting = fixture.orchestration.take(bot).unwrap();
        assert_eq!(waiting.messages[0].kind, MessageKind::NeedsYou);
        fixture
            .orchestration
            .report(&started.session_id, Outcome::Done, "Guide updated on host")
            .unwrap();
        let done = fixture.orchestration.take(bot).unwrap();
        assert_eq!(done.messages[0].kind, MessageKind::Done);
        assert_eq!(done.messages[0].body, "Guide updated on host");
        assert_eq!(fixture.member(&worker.id).task_state, Some(TaskState::Done));
        fixture
            .host
            .set_status(&started.session_id, AgentStatus::Done);
        fixture
            .orchestration
            .assign(bot, &worker.id, "Check spelling", "")
            .unwrap();
        fixture.host.end(&started.session_id);
        fixture
            .orchestration
            .worker_status_changed(&started.session_id)
            .unwrap();
        let ended = fixture.orchestration.take(bot).unwrap();
        assert_eq!(ended.messages[0].kind, MessageKind::NoReport);
        assert_eq!(
            fixture.member(&worker.id).task_state,
            Some(TaskState::Failed)
        );
        assert_eq!(
            fixture.member(&worker.id).dispatch_state,
            Some(DispatchState::Stopped)
        );
    }
}

#[test]
fn bot_work_preserves_reports_without_reusing_an_old_assignments_terminal() {
    use crate::orchestration::bot_work::BotWorkStatus;

    let fixture = fixture();
    fixture
        .team
        .add_member(NewTeamMember::Bot {
            bot_id: "docs".to_owned(),
            role: "Docs".to_owned(),
            worktree: WORKTREE.to_owned(),
        })
        .expect("the bot joins");
    let first = "bot:docs:thread-1";
    let second = "bot:docs:ch-dev";
    let (worker, session) = bot_worker(&fixture, first, "Writer");
    let work = |origin| {
        fixture
            .orchestration
            .bot_work("docs", origin)
            .expect("work")
    };
    assert_eq!(
        work(Some(first))[0].session_id.as_deref(),
        Some(session.as_str())
    );
    assert_eq!(work(Some(first))[0].team_worktree, WORKTREE);
    let initial_id = work(Some(first))[0].id.clone();
    fixture.host.set_status(&session, AgentStatus::Done);
    let report_text = format!("worker result\u{7} {}", "á".repeat(1000));
    fixture
        .orchestration
        .report(&session, Outcome::Done, &report_text)
        .expect("done");
    let report_id = fixture.team.messages_of(&worker.id).expect("reports")[0]
        .id
        .clone();
    fixture
        .team
        .record_turn_changes(
            &report_id,
            &TurnChanges {
                started_at: 1,
                ended_at: 2,
                shared: false,
                truncated: false,
                files: Vec::new(),
            },
        )
        .expect("capture exists even if zero files changed");
    let current = &work(Some(first))[0];
    assert_eq!(current.status, BotWorkStatus::Done);
    assert_eq!(current.reports[0].id, report_id);
    assert!(current.reports[0].has_changes);
    assert_eq!(current.reports[0].body.chars().count(), 801);
    assert!(!current.reports[0].body.contains('\u{7}'));

    fixture
        .orchestration
        .assign(second, &worker.id, "Refine", "Check links")
        .expect("reuse terminal");
    let historical = &work(Some(first))[0];
    let reassigned = &work(Some(second))[0];
    assert_eq!(historical.id, initial_id);
    assert_eq!(historical.status, BotWorkStatus::Done);
    assert_eq!(historical.reports[0].id, report_id);
    assert!(historical.session_id.is_none());
    assert_ne!(reassigned.id, historical.id);
    assert_eq!(reassigned.member_id, historical.member_id);
    assert_eq!(reassigned.task, "Refine");
    assert_eq!(reassigned.acceptance, "Check links");
    assert_eq!(
        reassigned.status,
        BotWorkStatus::Unknown,
        "the old Done hook is not the new task's outcome"
    );
    assert!(reassigned.reports.is_empty());
    assert_eq!(reassigned.session_id.as_deref(), Some(session.as_str()));
    assert_eq!(work(None).len(), 2);
    assert!(
        fixture
            .orchestration
            .bot_work("other", Some(first))
            .is_err()
    );

    // The read model never consumes reports; the exact original caller still gets its unread result.
    let unread = fixture.team.take_unread_reports(first).expect("unread");
    assert_eq!(unread[0].id, report_id);
    assert!(
        fixture
            .team
            .take_unread_reports(second)
            .expect("other unread")
            .is_empty()
    );
    // User terminal closure dismisses the Team holder and prunes its source reports. Work, unlike
    // the terminal, stays usable; there is correctly no link to the original capture anymore.
    assert!(
        fixture
            .team
            .dismiss_holder(&session)
            .expect("close terminal holder")
    );
    assert!(
        fixture
            .team
            .messages_of(&worker.id)
            .expect("no messages")
            .is_empty()
    );
    let dismissed = &work(Some(first))[0];
    assert_eq!(dismissed.id, initial_id);
    assert_eq!(dismissed.status, BotWorkStatus::Done);
    assert_eq!(dismissed.reports[0].id, report_id);
    assert!(!dismissed.reports[0].has_changes);
    assert!(dismissed.session_id.is_none());
    assert_eq!(work(Some(second))[0].status, BotWorkStatus::Stopped);
    fixture
        .team
        .remove_bot("docs")
        .expect("bot removal clears private history");
    assert!(work(None).is_empty());
}

#[test]
fn bot_work_is_bounded_and_respects_scope_without_terminal_or_exchange_text() {
    use crate::orchestration::bot_work::BotWorkStatus;
    use crate::team::team_model::{TeamExchange, TeamMessage};

    let fixture = fixture();
    for bot in ["docs", "different"] {
        fixture
            .team
            .add_member(NewTeamMember::Bot {
                bot_id: bot.to_owned(),
                role: bot.to_owned(),
                worktree: WORKTREE.to_owned(),
            })
            .expect("bot");
    }
    let origin = "bot:docs:thread-1";
    let (worker, terminal) = bot_worker(&fixture, origin, "Writer");
    let (other, _) = bot_worker(&fixture, "bot:different:thread-1", "Other writer");
    let waiting = fixture
        .orchestration
        .add_member(
            origin,
            None,
            "Review",
            "Review",
            "",
            vec![worker.id.clone()],
        )
        .expect("queued work records origin without starting");
    fixture
        .team
        .add_exchange(&TeamExchange {
            id: "separate-questions-table".to_owned(),
            kind: MessageKind::Question,
            body: "private member exchange".to_owned(),
            from_member_id: worker.id.clone(),
            to_member_id: waiting.id.clone(),
            created_at: 99,
        })
        .expect("stored exchange");
    for number in 1..=8 {
        fixture
            .team
            .add_message(&TeamMessage {
                id: format!("notice-{number}"),
                member_id: worker.id.clone(),
                kind: MessageKind::NeedsYou,
                body: format!("notice {number}"),
                created_at: number,
            })
            .expect("notice");
    }

    let projected = fixture
        .orchestration
        .bot_work("docs", Some(origin))
        .expect("work");
    assert_eq!(projected.len(), 2);
    let writer = projected
        .iter()
        .find(|item| item.member_id == worker.id)
        .expect("writer");
    let review = projected
        .iter()
        .find(|item| item.member_id == waiting.id)
        .expect("review");
    assert_eq!(review.status, BotWorkStatus::Waiting);
    assert!(review.session_id.is_none());
    assert_eq!(review.depends_on, [worker.id]);
    assert_eq!(writer.reports.len(), 5);
    assert_eq!(writer.reports[0].body, "notice 8");
    assert_eq!(writer.reports[4].body, "notice 4");
    assert!(projected.iter().all(|item| item.member_id != other.id));
    let serialized = serde_json::to_string(&projected).expect("json");
    assert!(!serialized.contains("private member exchange"));
    assert!(!serialized.contains(&format!("the screen of {terminal}")));
    assert!(
        fixture
            .orchestration
            .bot_work("docs", Some("bot:docs:other"))
            .expect("other origin")
            .is_empty()
    );
}

#[test]
fn isolated_task_commands_bind_exact_assignment_and_conversation() {
    let fixture = fixture();
    fixture
        .team
        .add_member(NewTeamMember::Bot {
            bot_id: "docs".to_owned(),
            role: "Docs".to_owned(),
            worktree: WORKTREE.to_owned(),
        })
        .expect("bot team");
    let session = "bot:docs:thread-1";
    let member = fixture
        .orchestration
        .add_member(session, None, "Build", "Run the tests", "", Vec::new())
        .expect("pending task");
    let argv = ["make".to_owned(), "test".to_owned()];
    let run = |origin: &str, worktree: &str| {
        fixture
            .orchestration
            .run_task_command(origin, &member.id, worktree, &argv)
            .expect_err("this fixture cannot execute command")
            .to_string()
    };
    assert!(run(session, WORKTREE).contains("not available on this host"));
    assert!(run(session, "/different").contains("exact registered worktree"));
    assert!(run("bot:docs:thread-2", WORKTREE).contains("this conversation"));
    assert!(run(LEAD_SESSION, WORKTREE).contains("orchestrator"));
}

#[test]
fn a_chat_worker_hears_who_it_is_outside_the_message() {
    let told = crate::orchestration::service::chat_worker_instructions(Some("Review only."));
    assert!(told.starts_with("Your role:\nReview only.") && told.contains("You are a worker"));
}

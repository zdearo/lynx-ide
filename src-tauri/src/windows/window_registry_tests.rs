use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::persistence::AppDatabase;

use super::window_error::WindowError;
use super::window_host::{NewWindowRequest, SharedWindowHost, WindowGeometry, WindowHost};
use super::window_labels::MAIN_WINDOW_LABEL;
use super::window_models::{WindowClaim, WindowClaimKind, WindowSnapshot};
use super::window_ownership::WindowOwnershipContext;
use super::window_registry::{WINDOW_READY_TIMEOUT, WindowRegistry};
use super::window_store::WindowStore;

#[derive(Default)]
struct FakeHostState {
    created: Vec<NewWindowRequest>,
    focused: Vec<String>,
    destroyed: Vec<String>,
    geometries: Vec<(String, WindowGeometry)>,
    fail_create: HashSet<String>,
}

struct FakeHost {
    state: Mutex<FakeHostState>,
}

impl FakeHost {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(FakeHostState::default()),
        })
    }

    fn fail_create(&self, label: &str) {
        self.state
            .lock()
            .expect("state")
            .fail_create
            .insert(label.to_owned());
    }

    fn snapshot(&self) -> (Vec<String>, Vec<String>, Vec<String>) {
        let state = self.state.lock().expect("state");
        (
            state.created.iter().map(|r| r.label.clone()).collect(),
            state.focused.clone(),
            state.destroyed.clone(),
        )
    }
}

impl WindowHost for FakeHost {
    fn create(&self, request: &NewWindowRequest) -> Result<(), WindowError> {
        let mut state = self.state.lock().expect("state");
        if state.fail_create.contains(&request.label) {
            return Err(WindowError::Host("create failed".to_owned()));
        }
        state.created.push(request.clone());
        Ok(())
    }

    fn focus(&self, label: &str) -> Result<(), WindowError> {
        self.state
            .lock()
            .expect("state")
            .focused
            .push(label.to_owned());
        Ok(())
    }

    fn destroy(&self, label: &str) {
        self.state
            .lock()
            .expect("state")
            .destroyed
            .push(label.to_owned());
    }

    fn apply_geometry(&self, label: &str, geometry: WindowGeometry) -> Result<(), WindowError> {
        self.state
            .lock()
            .expect("state")
            .geometries
            .push((label.to_owned(), geometry));
        Ok(())
    }
}

fn context() -> WindowOwnershipContext {
    let mut context = WindowOwnershipContext::default();
    context
        .project_workspace
        .insert("p1".to_owned(), "ws1".to_owned());
    context
        .worktree_project
        .insert("/repo".to_owned(), "p1".to_owned());
    context
        .worktree_project
        .insert("/repo/feat".to_owned(), "p1".to_owned());
    context
        .terminal_worktree
        .insert("term-1".to_owned(), "/repo/feat".to_owned());
    context
}

struct Fixture {
    _dir: tempfile::TempDir,
    database: Arc<AppDatabase>,
    host: Arc<FakeHost>,
    registry: WindowRegistry,
}

fn fixture() -> Fixture {
    fixture_with_context(context())
}

fn fixture_with_context(context: WindowOwnershipContext) -> Fixture {
    let dir = tempfile::tempdir().expect("temp dir");
    let database = Arc::new(AppDatabase::open(&dir.path().join("app.db")).expect("db"));
    let host = FakeHost::new();
    let shared: SharedWindowHost = host.clone();
    let registry = WindowRegistry::new(
        WindowStore::new(Arc::clone(&database)),
        shared,
        Arc::new(move || context.clone()),
    )
    .expect("registry");
    Fixture {
        _dir: dir,
        database,
        host,
        registry,
    }
}

fn claim(kind: WindowClaimKind, id: &str) -> WindowClaim {
    WindowClaim {
        kind,
        id: id.to_owned(),
    }
}

fn window<'a>(snapshot: &'a WindowSnapshot, label: &str) -> &'a super::window_models::WindowInfo {
    snapshot
        .windows
        .iter()
        .find(|window| window.label == label)
        .expect("window in snapshot")
}

fn created_label(fixture: &Fixture) -> String {
    let state = fixture.host.state.lock().expect("state");
    state.created.last().expect("created window").label.clone()
}

#[test]
fn moving_to_a_new_window_is_pending_until_the_destination_is_ready() {
    let fixture = fixture();
    let claim = claim(WindowClaimKind::Workspace, "ws1");
    let moved = fixture
        .registry
        .move_claim(MAIN_WINDOW_LABEL, claim.clone(), None, Instant::now())
        .expect("move");
    assert!(moved.changed);
    let label = created_label(&fixture);
    assert_eq!(window(&moved.snapshot, &label).claims, vec![]);
    assert_eq!(window(&moved.snapshot, MAIN_WINDOW_LABEL).claims, vec![]);
    let (created, _, _) = fixture.host.snapshot();
    assert_eq!(created, vec![label.clone()]);

    let ready = fixture.registry.ready(&label, &label).expect("ready");
    assert!(ready.changed);
    assert_eq!(window(&ready.snapshot, &label).claims, vec![claim.clone()]);
    assert_eq!(window(&ready.snapshot, MAIN_WINDOW_LABEL).claims, vec![]);

    let main = fixture
        .registry
        .snapshot(MAIN_WINDOW_LABEL)
        .expect("snapshot");
    assert_eq!(window(&main, &label).claims, vec![claim]);
}

#[test]
fn moving_to_an_existing_ready_window_commits_at_once() {
    let fixture = fixture();
    let first = claim(WindowClaimKind::Project, "p1");
    let _moved = fixture
        .registry
        .move_claim(MAIN_WINDOW_LABEL, first.clone(), None, Instant::now())
        .expect("move");
    let label = created_label(&fixture);
    fixture.registry.ready(&label, &label).expect("ready");

    let second = claim(WindowClaimKind::Bot, "bot-1");
    let outcome = fixture
        .registry
        .move_claim(
            MAIN_WINDOW_LABEL,
            second.clone(),
            Some(label.clone()),
            Instant::now(),
        )
        .expect("move existing");
    assert_eq!(
        window(&outcome.snapshot, &label).claims,
        vec![first, second]
    );
}

#[test]
fn hierarchy_authorizes_detaching_a_worktree_and_a_terminal() {
    let fixture = fixture();
    let workspace = claim(WindowClaimKind::Workspace, "ws1");
    let _moved = fixture
        .registry
        .move_claim(MAIN_WINDOW_LABEL, workspace, None, Instant::now())
        .expect("workspace window");
    let workspace_window = created_label(&fixture);
    fixture
        .registry
        .ready(&workspace_window, &workspace_window)
        .expect("ready");

    let worktree = claim(WindowClaimKind::Worktree, "/repo/feat");
    assert_eq!(
        fixture.registry.resolved_claim_owner(&worktree),
        workspace_window
    );
    let _detached = fixture
        .registry
        .move_claim(&workspace_window, worktree.clone(), None, Instant::now())
        .expect("detach worktree");
    let worktree_window = created_label(&fixture);
    fixture
        .registry
        .ready(&worktree_window, &worktree_window)
        .expect("ready worktree");
    assert_eq!(
        fixture.registry.claim_owner(&worktree),
        Some(worktree_window.clone())
    );

    let terminal = claim(WindowClaimKind::Terminal, "term-1");
    let _terminal_moved = fixture
        .registry
        .move_claim(&worktree_window, terminal.clone(), None, Instant::now())
        .expect("detach terminal");
    let terminal_window = created_label(&fixture);
    fixture
        .registry
        .ready(&terminal_window, &terminal_window)
        .expect("ready terminal");
    assert_eq!(
        fixture.registry.owner_of_terminal("term-1"),
        Some(terminal_window)
    );
}

#[test]
fn another_window_cannot_move_a_claim_it_does_not_own() {
    let fixture = fixture();
    let a = claim(WindowClaimKind::Workspace, "ws1");
    let _moved = fixture
        .registry
        .move_claim(MAIN_WINDOW_LABEL, a, None, Instant::now())
        .expect("window a");
    let window_a = created_label(&fixture);
    fixture.registry.ready(&window_a, &window_a).expect("ready");

    let b = claim(WindowClaimKind::Bot, "bot-1");
    let _moved = fixture
        .registry
        .move_claim(MAIN_WINDOW_LABEL, b.clone(), None, Instant::now())
        .expect("window b");
    let window_b = created_label(&fixture);
    fixture.registry.ready(&window_b, &window_b).expect("ready");

    let error = fixture
        .registry
        .move_claim(
            &window_b,
            claim(WindowClaimKind::Workspace, "ws1"),
            None,
            Instant::now(),
        )
        .expect_err("unauthorized");
    assert!(matches!(error, WindowError::Unauthorized(_)));
}

#[test]
fn timeout_rolls_back_an_explicit_claim_to_its_source_and_destroys_the_new_window() {
    let fixture = fixture();
    let claim = claim(WindowClaimKind::Workspace, "ws1");
    let _first = fixture
        .registry
        .move_claim(MAIN_WINDOW_LABEL, claim.clone(), None, Instant::now())
        .expect("first window");
    let source = created_label(&fixture);
    fixture
        .registry
        .ready(&source, &source)
        .expect("ready source");

    let _pending = fixture
        .registry
        .move_claim(&source, claim.clone(), None, Instant::now())
        .expect("pending move");
    let failed = created_label(&fixture);
    assert_eq!(fixture.registry.claim_owner(&claim), None);
    let expired = fixture
        .registry
        .expire_due(Instant::now() + WINDOW_READY_TIMEOUT + Duration::from_secs(1))
        .expect("expire");
    assert_eq!(expired, vec![failed.clone()]);
    assert_eq!(fixture.registry.claim_owner(&claim), Some(source));
    let (_, _, destroyed) = fixture.host.snapshot();
    assert!(destroyed.contains(&failed));
}

#[test]
fn timeout_rolls_back_an_implicit_hierarchy_claim_to_its_hierarchy_owner() {
    let fixture = fixture();
    let _moved = fixture
        .registry
        .move_claim(
            MAIN_WINDOW_LABEL,
            claim(WindowClaimKind::Workspace, "ws1"),
            None,
            Instant::now(),
        )
        .expect("workspace window");
    let workspace_window = created_label(&fixture);
    fixture
        .registry
        .ready(&workspace_window, &workspace_window)
        .expect("ready");

    let worktree = claim(WindowClaimKind::Worktree, "/repo/feat");
    let _pending = fixture
        .registry
        .move_claim(&workspace_window, worktree.clone(), None, Instant::now())
        .expect("pending worktree");
    let failed = created_label(&fixture);
    assert_eq!(fixture.registry.claim_owner(&worktree), None);

    let expired = fixture
        .registry
        .expire_due(Instant::now() + WINDOW_READY_TIMEOUT + Duration::from_secs(1))
        .expect("expire");
    assert_eq!(expired, vec![failed]);
    assert_eq!(fixture.registry.claim_owner(&worktree), None);
    assert_eq!(
        fixture.registry.resolved_claim_owner(&worktree),
        workspace_window
    );
}

#[test]
fn closing_a_secondary_returns_claims_to_its_parent_then_main() {
    let fixture = fixture();
    let first = claim(WindowClaimKind::Workspace, "ws1");
    let _moved = fixture
        .registry
        .move_claim(MAIN_WINDOW_LABEL, first.clone(), None, Instant::now())
        .expect("parent window");
    let parent = created_label(&fixture);
    fixture.registry.ready(&parent, &parent).expect("ready");

    let child_claim = claim(WindowClaimKind::Worktree, "/repo/feat");
    let _child_moved = fixture
        .registry
        .move_claim(&parent, child_claim.clone(), None, Instant::now())
        .expect("child window");
    let child = created_label(&fixture);
    fixture.registry.ready(&child, &child).expect("ready child");

    let closed = fixture.registry.window_closed(&child).expect("close child");
    assert!(closed);
    assert_eq!(
        fixture.registry.claim_owner(&child_claim),
        Some(parent.clone())
    );

    let closed = fixture
        .registry
        .window_closed(&parent)
        .expect("close parent");
    assert!(closed);
    assert_eq!(
        fixture.registry.claim_owner(&first),
        Some(MAIN_WINDOW_LABEL.to_owned())
    );
    assert_eq!(
        fixture.registry.claim_owner(&child_claim),
        Some(MAIN_WINDOW_LABEL.to_owned())
    );
}

#[test]
fn release_returns_claims_to_the_parent_and_destroy_finishes_the_cleanup() {
    let fixture = fixture();
    let _moved = fixture
        .registry
        .move_claim(
            MAIN_WINDOW_LABEL,
            claim(WindowClaimKind::Workspace, "ws1"),
            None,
            Instant::now(),
        )
        .expect("window");
    let label = created_label(&fixture);
    fixture.registry.ready(&label, &label).expect("ready");

    let released = fixture.registry.release(&label, &label).expect("release");
    assert!(released.changed);
    assert_eq!(
        fixture
            .registry
            .claim_owner(&claim(WindowClaimKind::Workspace, "ws1")),
        Some(MAIN_WINDOW_LABEL.to_owned())
    );
    let again = fixture
        .registry
        .release(&label, &label)
        .expect("release again");
    assert!(!again.changed);
    assert!(fixture.registry.window_closed(&label).expect("closed"));
    let snapshot = fixture
        .registry
        .snapshot(MAIN_WINDOW_LABEL)
        .expect("snapshot");
    assert!(snapshot.windows.iter().all(|window| window.label != label));
}

#[test]
fn closing_a_parent_reparents_its_children_to_main() {
    let fixture = fixture();
    let _parent_moved = fixture
        .registry
        .move_claim(
            MAIN_WINDOW_LABEL,
            claim(WindowClaimKind::Workspace, "ws1"),
            None,
            Instant::now(),
        )
        .expect("parent");
    let parent = created_label(&fixture);
    fixture
        .registry
        .ready(&parent, &parent)
        .expect("ready parent");
    let child_claim = claim(WindowClaimKind::Worktree, "/repo/feat");
    let _child_moved = fixture
        .registry
        .move_claim(&parent, child_claim.clone(), None, Instant::now())
        .expect("child");
    let child = created_label(&fixture);
    fixture.registry.ready(&child, &child).expect("ready child");

    fixture
        .registry
        .window_closed(&parent)
        .expect("close parent");
    fixture.registry.window_closed(&child).expect("close child");
    assert_eq!(
        fixture.registry.claim_owner(&child_claim),
        Some(MAIN_WINDOW_LABEL.to_owned())
    );
}

#[test]
fn moved_and_resized_geometry_is_persisted_and_restored() {
    let fixture = fixture();
    let _moved = fixture
        .registry
        .move_claim(
            MAIN_WINDOW_LABEL,
            claim(WindowClaimKind::Workspace, "ws1"),
            None,
            Instant::now(),
        )
        .expect("window");
    let label = created_label(&fixture);
    fixture.registry.ready(&label, &label).expect("ready");
    fixture
        .registry
        .update_position(&label, 120, 80)
        .expect("pos");
    fixture
        .registry
        .update_size(&label, 900, 600)
        .expect("size");

    let database = Arc::clone(&fixture.database);
    let host = FakeHost::new();
    let shared: SharedWindowHost = host.clone();
    let registry = WindowRegistry::new(WindowStore::new(database), shared, Arc::new(context))
        .expect("restored registry");
    let restored = registry
        .restore(Instant::now() + Duration::from_secs(1))
        .expect("restore");
    assert!(restored);
    let snapshot = registry.snapshot(MAIN_WINDOW_LABEL).expect("snapshot");
    let restored_window = window(&snapshot, &label);
    assert_eq!(
        restored_window.claims,
        vec![claim(WindowClaimKind::Workspace, "ws1")]
    );
    {
        let state = host.state.lock().expect("state");
        let request = state
            .created
            .iter()
            .find(|request| request.label == label)
            .expect("created restored window");
        assert_eq!(request.geometry.x, Some(120));
        assert_eq!(request.geometry.y, Some(80));
        assert_eq!(request.geometry.width, Some(900));
        assert_eq!(request.geometry.height, Some(600));
    }

    let expired = registry
        .expire_due(Instant::now() + WINDOW_READY_TIMEOUT + Duration::from_secs(5))
        .expect("expire restored");
    assert_eq!(expired, vec![label]);
    assert_eq!(
        registry.claim_owner(&claim(WindowClaimKind::Workspace, "ws1")),
        Some(MAIN_WINDOW_LABEL.to_owned())
    );
}

#[test]
fn a_failed_restore_returns_claims_to_main() {
    let fixture = fixture();
    let _moved = fixture
        .registry
        .move_claim(
            MAIN_WINDOW_LABEL,
            claim(WindowClaimKind::Workspace, "ws1"),
            None,
            Instant::now(),
        )
        .expect("window");
    let label = created_label(&fixture);
    fixture.registry.ready(&label, &label).expect("ready");

    let host = FakeHost::new();
    host.fail_create(&label);
    let shared: SharedWindowHost = host.clone();
    let registry = WindowRegistry::new(
        WindowStore::new(Arc::clone(&fixture.database)),
        shared,
        Arc::new(context),
    )
    .expect("registry");
    registry
        .restore(Instant::now() + Duration::from_secs(1))
        .expect("restore");
    assert_eq!(
        registry.claim_owner(&claim(WindowClaimKind::Workspace, "ws1")),
        Some(MAIN_WINDOW_LABEL.to_owned())
    );
    let snapshot = registry.snapshot(MAIN_WINDOW_LABEL).expect("snapshot");
    assert!(snapshot.windows.iter().all(|window| window.label != label));
}

#[test]
fn untrusted_callers_and_invalid_arguments_are_refused() {
    let fixture = fixture();
    let error = fixture
        .registry
        .snapshot("browser")
        .expect_err("browser is not an app window");
    assert!(matches!(error, WindowError::UntrustedWindow(_)));

    let error = fixture
        .registry
        .move_claim(
            MAIN_WINDOW_LABEL,
            claim(WindowClaimKind::Workspace, "ws1"),
            Some("browser".to_owned()),
            Instant::now(),
        )
        .expect_err("browser target");
    assert!(matches!(error, WindowError::InvalidArgument(_)));

    let error = fixture
        .registry
        .move_claim(
            MAIN_WINDOW_LABEL,
            claim(WindowClaimKind::Workspace, ""),
            None,
            Instant::now(),
        )
        .expect_err("empty claim");
    assert!(matches!(error, WindowError::InvalidClaim(_)));
}

#[test]
fn focus_uses_the_host_and_window_ready_is_private_to_the_window() {
    let fixture = fixture();
    let _moved = fixture
        .registry
        .move_claim(
            MAIN_WINDOW_LABEL,
            claim(WindowClaimKind::Bot, "bot-1"),
            None,
            Instant::now(),
        )
        .expect("window");
    let label = created_label(&fixture);
    fixture
        .registry
        .focus(MAIN_WINDOW_LABEL, &label)
        .expect("focus");
    let (_, focused, _) = fixture.host.snapshot();
    assert_eq!(focused, vec![label.clone()]);

    let error = fixture
        .registry
        .ready(MAIN_WINDOW_LABEL, &label)
        .expect_err("main cannot mark another window ready");
    assert!(matches!(error, WindowError::Unauthorized(_)));
}

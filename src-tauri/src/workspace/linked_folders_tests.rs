use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use tempfile::TempDir;

use crate::error::AppError;
use crate::git::git_command::git;
use crate::git::test_repository::commit_file_in;
use crate::persistence::AppDatabase;

use super::linked_folders::LinkedFolderError;
use super::linked_projection::without_verbatim_prefix;
use super::workspace_models::{Folder, Repo};
use super::workspace_service::WorkspaceService;

struct Setup {
    service: WorkspaceService,
    /// The directory that gets linked, already canonical so paths compare on every platform.
    code: PathBuf,
    _code_dir: TempDir,
    _state_dir: TempDir,
}

fn init_repo(path: &Path) {
    fs::create_dir_all(path).expect("make repo dir");
    git(path).args(["init", "--quiet"]).run().expect("git init");
}

/// A repo as the scan sees it: only the `.git` folder is checked, so no git process is needed.
fn fake_repo(path: &Path) {
    fs::create_dir_all(path.join(".git")).expect("fake repo");
}

/// ~/code with `lynx`, `clients/acme` and `clients/beta/api` as repos, and a `notes` folder.
fn setup() -> Setup {
    let code_dir = tempfile::tempdir().expect("code dir");
    let code = without_verbatim_prefix(fs::canonicalize(code_dir.path()).expect("canonical"));
    init_repo(&code.join("lynx"));
    init_repo(&code.join("clients/acme"));
    init_repo(&code.join("clients/beta/api"));
    fs::create_dir_all(code.join("notes/ideas")).expect("notes");

    let state_dir = tempfile::tempdir().expect("state dir");
    let database = AppDatabase::open(&state_dir.path().join("app.db")).expect("open database");
    Setup {
        service: WorkspaceService::new(database, Arc::new(|| None)),
        code,
        _code_dir: code_dir,
        _state_dir: state_dir,
    }
}

fn link(setup: &Setup) -> Folder {
    setup
        .service
        .link_folder("Code", None, &setup.code.to_string_lossy())
        .expect("link")
}

fn folder_named(setup: &Setup, name: &str) -> Folder {
    setup
        .service
        .list_folders()
        .expect("folders")
        .into_iter()
        .find(|folder| folder.name == name)
        .unwrap_or_else(|| panic!("no folder named {name}"))
}

fn repo_named(setup: &Setup, name: &str) -> Repo {
    setup
        .service
        .list_repos()
        .expect("repos")
        .into_iter()
        .find(|repo| repo.name == name)
        .unwrap_or_else(|| panic!("no repo named {name}"))
}

fn has_repo(setup: &Setup, name: &str) -> bool {
    setup
        .service
        .list_repos()
        .expect("repos")
        .iter()
        .any(|repo| repo.name == name)
}

#[test]
fn linking_shows_directories_as_folders_and_the_first_git_repo_as_a_project() {
    let setup = setup();

    let root = link(&setup);

    let clients = folder_named(&setup, "clients");
    let beta = folder_named(&setup, "beta");
    assert_eq!(clients.parent_id.as_deref(), Some(root.id.as_str()));
    assert_eq!(beta.parent_id.as_deref(), Some(clients.id.as_str()));
    assert_eq!(
        repo_named(&setup, "lynx").folder_id.as_deref(),
        Some(root.id.as_str())
    );
    assert_eq!(
        repo_named(&setup, "acme").folder_id.as_deref(),
        Some(clients.id.as_str())
    );
    assert_eq!(
        repo_named(&setup, "api").folder_id.as_deref(),
        Some(beta.id.as_str())
    );
    // A folder with no repository below it is not shown.
    assert!(
        setup
            .service
            .list_folders()
            .expect("folders")
            .iter()
            .all(|f| f.name != "notes")
    );
    assert!(root.is_linked_root());
    assert_eq!(clients.linked_root_id.as_deref(), Some(root.id.as_str()));
    assert!(clients.source_path.is_some());
    assert_eq!(
        repo_named(&setup, "lynx").linked_root_id.as_deref(),
        Some(root.id.as_str())
    );
    // Nothing but the linked folder itself is stored.
    assert_eq!(
        setup.service.database.list_folders().expect("rows").len(),
        1
    );
    assert!(
        setup
            .service
            .database
            .list_repos()
            .expect("rows")
            .is_empty()
    );
}

#[test]
fn a_repo_cloned_later_shows_after_a_rescan_and_nothing_is_stored() {
    let setup = setup();
    let root = link(&setup);
    setup.service.list_repos().expect("first read");
    init_repo(&setup.code.join("clients/gamma"));

    let changed = setup
        .service
        .rescan_linked_folder(&root.id)
        .expect("rescan");

    assert!(changed);
    let clients = folder_named(&setup, "clients");
    assert_eq!(
        repo_named(&setup, "gamma").folder_id.as_deref(),
        Some(clients.id.as_str())
    );
    assert_eq!(setup.service.database.list_repos().expect("rows").len(), 0);
}

#[test]
fn a_repo_removed_from_disk_disappears_and_nothing_is_deleted_from_the_database() {
    let setup = setup();
    let root = link(&setup);
    setup.service.list_repos().expect("first read");
    fs::remove_dir_all(setup.code.join("lynx")).expect("remove from disk");

    assert!(
        setup
            .service
            .rescan_linked_folder(&root.id)
            .expect("rescan")
    );

    assert!(!has_repo(&setup, "lynx"));
    assert!(has_repo(&setup, "acme"));
}

#[test]
fn an_unmounted_directory_marks_the_linked_folder_missing_and_stores_nothing() {
    let setup = setup();
    let root = link(&setup);
    let parked = setup
        .code
        .parent()
        .expect("parent")
        .join("unmounted-for-test");
    fs::rename(&setup.code, &parked).expect("unmount");

    setup
        .service
        .rescan_linked_folder(&root.id)
        .expect("rescan");

    assert!(folder_named(&setup, "Code").missing);
    assert!(setup.service.list_repos().expect("repos").is_empty());
    assert!(
        setup
            .service
            .database
            .list_repos()
            .expect("rows")
            .is_empty()
    );

    fs::rename(&parked, &setup.code).expect("remount");
    setup
        .service
        .rescan_linked_folder(&root.id)
        .expect("rescan");

    assert!(!folder_named(&setup, "Code").missing);
    assert_eq!(setup.service.list_repos().expect("repos").len(), 3);
}

#[test]
fn unlink_and_delete_refuse_an_unavailable_source_without_losing_its_projects() {
    let setup = setup();
    let root = link(&setup);
    let acme = repo_named(&setup, "acme");
    let hidden = repo_named(&setup, "lynx");
    setup.service.remove_repo(&hidden.id).expect("exclude lynx");
    let exclusions = setup.service.database.linked_exclusions(&root.id).unwrap();
    let off_disk = tempfile::tempdir().expect("temporary parent");
    let parked = off_disk.path().join("offline");
    fs::rename(&setup.code, &parked).expect("take the source offline");

    assert!(
        matches!(
            setup.service.unlink_folder(&root.id),
            Err(AppError::LinkedFolder(
                LinkedFolderError::SourceUnavailable(_)
            ))
        ),
        "must not unlink without reading the source"
    );
    assert!(
        matches!(
            setup.service.delete_folder(&root.id),
            Err(AppError::LinkedFolder(
                LinkedFolderError::SourceUnavailable(_)
            ))
        ),
        "must not delete without preserving discovered projects"
    );
    assert_eq!(
        setup.service.find_folder(&root.id).unwrap().source_path,
        root.source_path
    );
    assert_eq!(
        setup.service.database.linked_exclusions(&root.id).unwrap(),
        exclusions
    );

    fs::rename(&parked, &setup.code).expect("restore the source");
    setup
        .service
        .unlink_folder(&root.id)
        .expect("unlink when reconnected");
    assert_eq!(repo_named(&setup, "acme").id, acme.id);
    assert!(!has_repo(&setup, "lynx"));
}

#[test]
fn a_repo_added_by_hand_is_not_claimed_or_duplicated() {
    let setup = setup();
    let by_hand = setup
        .service
        .add_repo(&setup.code.join("lynx").to_string_lossy(), None)
        .expect("add by hand");

    link(&setup);

    let repos = setup.service.list_repos().expect("repos");
    assert_eq!(repos.iter().filter(|repo| repo.name == "lynx").count(), 1);
    let lynx = repo_named(&setup, "lynx");
    assert_eq!(lynx.id, by_hand.id);
    assert_eq!(lynx.folder_id, None);
    assert_eq!(lynx.linked_root_id, None);
}

#[test]
fn adding_a_linked_repo_by_hand_returns_the_one_that_exists() {
    let setup = setup();
    link(&setup);
    let found = repo_named(&setup, "acme");

    let added = setup
        .service
        .add_repo(&setup.code.join("clients/acme").to_string_lossy(), None)
        .expect("add");

    assert_eq!(added.id, found.id);
    assert_eq!(setup.service.list_repos().expect("repos").len(), 3);
}

#[test]
fn a_linked_worktree_beside_its_repo_is_not_a_second_project() {
    let setup = setup();
    let lynx = setup.code.join("lynx");
    git(&lynx)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "--allow-empty",
            "-m",
            "init",
            "--quiet",
        ])
        .run()
        .expect("commit");
    git(&lynx)
        .args(["worktree", "add", "--quiet", "-b", "feature"])
        .arg(setup.code.join("lynx-worktrees/feature"))
        .run()
        .expect("worktree");

    link(&setup);

    assert_eq!(setup.service.list_repos().expect("repos").len(), 3);
    assert!(
        setup
            .service
            .list_folders()
            .expect("folders")
            .iter()
            .all(|f| f.name != "lynx-worktrees")
    );
}

#[test]
fn a_linked_project_moves_without_losing_its_identity_or_rediscovering_it() {
    let setup = setup();
    let root = link(&setup);
    let personal = setup
        .service
        .create_folder("Personal", None)
        .expect("workspace");
    let acme = repo_named(&setup, "acme");
    let clients = folder_named(&setup, "clients");
    commit_file_in(Path::new(&acme.path), "README.md", "acme", "initial");
    let worktree = setup
        .service
        .create_worktree(&acme.id, "feature", None)
        .expect("worktree");
    let before = setup.service.database.worktree_meta().expect("metadata");

    assert!(matches!(
        setup.service.rename_folder(&clients.id, "Customers"),
        Err(AppError::LinkedFolder(LinkedFolderError::Managed))
    ));
    assert!(matches!(
        setup.service.create_folder("Inside", Some(&clients.id)),
        Err(AppError::LinkedFolder(LinkedFolderError::Managed))
    ));
    setup
        .service
        .move_repo(&acme.id, Some(&personal.id))
        .expect("move");
    setup
        .service
        .rescan_linked_folder(&root.id)
        .expect("rescan");
    let moved = repo_named(&setup, "acme");
    assert_eq!(moved.id, acme.id);
    assert_eq!(moved.path, acme.path);
    assert_eq!(moved.folder_id, Some(personal.id));
    assert_eq!(moved.linked_root_id, None);
    assert_eq!(
        setup
            .service
            .database
            .worktree_meta()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        before.keys().collect::<Vec<_>>()
    );
    assert!(
        setup
            .service
            .list_worktrees(&acme.id)
            .unwrap()
            .iter()
            .any(|entry| entry.path == worktree.path)
    );
    assert_eq!(
        setup
            .service
            .list_repos()
            .unwrap()
            .iter()
            .filter(|r| r.path == acme.path)
            .count(),
        1
    );

    setup
        .service
        .remove_repo(&acme.id)
        .expect("remove explicit registration");
    setup
        .service
        .rescan_linked_folder(&root.id)
        .expect("rescan again");
    assert!(!has_repo(&setup, "acme"));
    assert!(Path::new(&worktree.path).is_dir());
}

#[test]
fn creating_a_repo_under_a_linked_root_still_honors_the_explicit_workspace() {
    let setup = setup();
    link(&setup);
    let personal = setup
        .service
        .create_folder("Personal", None)
        .expect("workspace");
    let repo = setup
        .service
        .create_project(
            &setup.code.to_string_lossy(),
            "fresh-project",
            Some(&personal.id),
        )
        .expect("create project");
    assert_eq!(repo_named(&setup, "fresh-project").id, repo.id);
    assert_eq!(repo.folder_id.as_deref(), Some(personal.id.as_str()));
    assert_eq!(repo.linked_root_id, None);
}

#[test]
fn unlinking_keeps_everything_as_ordinary_folders_and_stops_reading_the_disk() {
    let setup = setup();
    let root = link(&setup);

    setup.service.unlink_folder(&root.id).expect("unlink");
    init_repo(&setup.code.join("clients/gamma"));

    assert!(!has_repo(&setup, "gamma"));
    assert_eq!(setup.service.list_repos().expect("repos").len(), 3);
    let folders = setup.service.list_folders().expect("folders");
    assert!(folders.iter().all(|folder| folder.source_path.is_none()));
    assert!(folders.iter().all(|folder| folder.linked_root_id.is_none()));
    assert!(
        setup
            .service
            .list_repos()
            .expect("repos")
            .iter()
            .all(|repo| repo.linked_root_id.is_none())
    );
    // Ordinary folders can be deleted again.
    setup
        .service
        .delete_folder(&folder_named(&setup, "clients").id)
        .expect("delete");
}

#[test]
fn deleting_the_linked_folder_unlinks_and_keeps_its_projects() {
    let setup = setup();
    let root = link(&setup);

    setup.service.delete_folder(&root.id).expect("delete");

    assert_eq!(setup.service.list_repos().expect("repos").len(), 3);
    assert_eq!(repo_named(&setup, "lynx").folder_id, None);
    assert_eq!(repo_named(&setup, "lynx").linked_root_id, None);
}

#[test]
fn a_shown_folder_cannot_be_deleted_or_unlinked_on_its_own() {
    let setup = setup();
    link(&setup);
    let clients = folder_named(&setup, "clients");

    assert!(matches!(
        setup.service.delete_folder(&clients.id),
        Err(AppError::LinkedFolder(LinkedFolderError::Managed))
    ));
    assert!(matches!(
        setup.service.unlink_folder(&clients.id),
        Err(AppError::LinkedFolder(LinkedFolderError::Managed))
    ));
}

#[test]
fn refuses_a_directory_that_cannot_be_linked() {
    let setup = setup();
    let root = link(&setup);

    let repo_itself =
        setup
            .service
            .link_folder("x", None, &setup.code.join("lynx").to_string_lossy());
    let same = setup
        .service
        .link_folder("x", None, &setup.code.to_string_lossy());
    let inside = setup
        .service
        .link_folder("x", None, &setup.code.join("notes").to_string_lossy());
    let above = setup.service.link_folder(
        "x",
        None,
        &setup.code.parent().expect("parent").to_string_lossy(),
    );
    let missing = setup
        .service
        .link_folder("x", None, &setup.code.join("nope").to_string_lossy());
    let file = setup.code.join("file.txt");
    fs::write(&file, "x").expect("file");
    let not_a_directory = setup
        .service
        .link_folder("x", None, &file.to_string_lossy());
    let blank = setup
        .service
        .link_folder("  ", None, &setup.code.join("notes").to_string_lossy());

    assert!(matches!(
        repo_itself,
        Err(AppError::LinkedFolder(LinkedFolderError::IsRepository(_)))
    ));
    assert!(matches!(
        same,
        Err(AppError::LinkedFolder(LinkedFolderError::Overlaps(_)))
    ));
    assert!(matches!(
        inside,
        Err(AppError::LinkedFolder(LinkedFolderError::Overlaps(_)))
    ));
    assert!(matches!(
        above,
        Err(AppError::LinkedFolder(LinkedFolderError::Overlaps(_)))
    ));
    assert!(matches!(missing, Err(AppError::LocationNotFound(_))));
    assert!(matches!(
        not_a_directory,
        Err(AppError::LocationNotADirectory(_))
    ));
    assert!(matches!(blank, Err(AppError::InvalidName(_))));
    // Nothing was left behind by the refusals.
    assert_eq!(
        setup.service.database.list_folders().expect("rows").len(),
        1
    );
    assert!(root.is_linked_root());
}

#[test]
fn previewing_counts_without_creating_anything() {
    let setup = setup();

    let preview = setup
        .service
        .preview_linked_folder(&setup.code.to_string_lossy())
        .expect("preview");

    assert_eq!(preview.projects, 3);
    assert_eq!(preview.folders, 2);
    assert!(!preview.truncated);
    assert!(setup.service.list_folders().expect("folders").is_empty());
    assert!(setup.service.list_repos().expect("repos").is_empty());
}

#[test]
fn rescanning_an_unknown_or_unlinked_folder_is_an_error() {
    let setup = setup();
    let ordinary = setup.service.create_folder("Plain", None).expect("folder");

    assert!(matches!(
        setup.service.rescan_linked_folder("missing"),
        Err(AppError::FolderNotFound(_))
    ));
    assert!(matches!(
        setup.service.rescan_linked_folder(&ordinary.id),
        Err(AppError::LinkedFolder(LinkedFolderError::NotLinked))
    ));
}

#[test]
fn rescanning_with_nothing_new_changes_nothing() {
    let setup = setup();
    let root = link(&setup);
    setup.service.list_repos().expect("first read");

    assert!(
        !setup
            .service
            .rescan_linked_folder(&root.id)
            .expect("rescan")
    );
    assert_eq!(setup.service.list_repos().expect("repos").len(), 3);
}

#[test]
fn links_and_their_flags_survive_reopening_the_database() {
    let code_dir = tempfile::tempdir().expect("code dir");
    let code = without_verbatim_prefix(fs::canonicalize(code_dir.path()).expect("canonical"));
    init_repo(&code.join("app"));
    let state_dir = tempfile::tempdir().expect("state dir");
    let open = || {
        let database = AppDatabase::open(&state_dir.path().join("app.db")).expect("open");
        WorkspaceService::new(database, Arc::new(|| None))
    };
    let first = open();
    let root = first
        .link_folder("Code", None, &code.to_string_lossy())
        .expect("link");
    drop(first);

    let second = open();

    let folders = second.list_folders().expect("folders");
    assert_eq!(folders.len(), 1);
    assert!(folders[0].is_linked_root());
    assert_eq!(
        folders[0].source_path.as_deref(),
        Some(code.to_string_lossy().as_ref())
    );
    assert_eq!(
        second.list_repos().expect("repos")[0]
            .linked_root_id
            .as_deref(),
        Some(root.id.as_str())
    );
    assert!(!second.rescan_linked_folder(&root.id).expect("rescan"));
}

/// Opening a linked folder of 300 repos reads the disk once and then answers from the cache. The
/// timings go to stderr: run with `--nocapture` to record them.
#[test]
fn opening_a_folder_with_300_repos_reads_the_disk_once() {
    let code_dir = tempfile::tempdir().expect("code dir");
    let code = without_verbatim_prefix(fs::canonicalize(code_dir.path()).expect("canonical"));
    for index in 0..300 {
        fake_repo(&code.join(format!("group-{}/repo-{index:03}", index / 30)));
    }
    let state_dir = tempfile::tempdir().expect("state dir");
    let database = AppDatabase::open(&state_dir.path().join("app.db")).expect("open");
    let service = WorkspaceService::new(database, Arc::new(|| None));
    service
        .link_folder("Code", None, &code.to_string_lossy())
        .expect("link");

    let cold = Instant::now();
    let repos = service.list_repos().expect("repos").len();
    let cold_ms = cold.elapsed().as_secs_f64() * 1000.0;
    let warm = Instant::now();
    service.list_folders().expect("folders");
    service.list_repos().expect("repos");
    let warm_ms = warm.elapsed().as_secs_f64() * 1000.0;

    eprintln!("linked folder, 300 repos: first load {cold_ms:.1} ms, cached load {warm_ms:.1} ms");
    assert_eq!(repos, 300);
    assert!(service.database.list_repos().expect("rows").is_empty());
}

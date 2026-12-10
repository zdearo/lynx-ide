use super::*;

use std::fs;
use std::path::{Path, PathBuf};

fn git(path: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(path)
        .args(args)
        .output()
        .expect("Git fixture");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn repo(parent: &Path, name: &str) -> PathBuf {
    let path = parent.join(name);
    fs::create_dir(&path).unwrap();
    git(&path, &["init", "-b", "main"]);
    fs::write(path.join("file.txt"), "base\n").unwrap();
    git(&path, &["add", "."]);
    git(
        &path,
        &[
            "-c",
            "user.name=Lynx Test",
            "-c",
            "user.email=lynx@example.test",
            "commit",
            "-m",
            "Fixture",
        ],
    );
    path
}

fn helper<T: DeserializeOwned>(request: Request<'_>) -> Result<T, String> {
    let mut command = Command::new("sh");
    command.arg("-c").arg(helper_command());
    run_request(&mut command, &request, Duration::from_secs(10))
}

fn inspect(path: &Path) -> RemoteCheckout {
    helper(Request::InspectCheckout {
        path: path.to_str().unwrap(),
    })
    .unwrap()
}

fn read(checkout: &RemoteCheckout, path: &str) -> Result<RemoteFileDocument, String> {
    helper(Request::ReadFile { checkout, path })
}

fn save(
    checkout: &RemoteCheckout,
    path: &str,
    revision: &str,
    content: &str,
) -> Result<RemoteFileDocument, String> {
    helper(Request::SaveFile {
        checkout,
        path,
        expected_revision: revision,
        content,
    })
}

#[test]
fn real_git_checkout_file_save_status_and_diff_use_the_same_remote_path() {
    let fixture = tempfile::tempdir().unwrap();
    let repo = repo(fixture.path(), "repo '$(false)'");
    let checkout = inspect(&repo);
    assert_eq!(checkout.branch.as_deref(), Some("main"));
    assert_eq!(checkout.head, git(&repo, &["rev-parse", "HEAD"]));
    fs::create_dir(repo.join("subdir")).unwrap();
    let entries: Vec<RemoteFileEntry> = helper(Request::ListDirectory {
        checkout: &checkout,
        path: "",
    })
    .unwrap();
    assert_eq!(
        entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect::<Vec<_>>(),
        ["subdir", "file.txt"]
    );

    let old = read(&checkout, "file.txt").unwrap();
    let updated = save(&checkout, "file.txt", &old.revision, "changed naïve\n").unwrap();
    assert_ne!(old.revision, updated.revision);
    assert_eq!(read(&checkout, "file.txt").unwrap(), updated);

    let status: Vec<RemoteGitFile> = helper(Request::GitStatus {
        checkout: &checkout,
    })
    .unwrap();
    assert_eq!(status.len(), 1);
    assert_eq!(status[0].path, "file.txt");
    assert_eq!(
        (
            status[0].index_status.as_str(),
            status[0].worktree_status.as_str()
        ),
        (" ", "M")
    );
    let diff: String = helper(Request::GitDiff {
        checkout: &checkout,
        path: Some("file.txt"),
        staged: false,
    })
    .unwrap();
    assert!(diff.contains("-base\n+changed naïve\n"));

    git(&repo, &["add", "file.txt"]);
    let status: Vec<RemoteGitFile> = helper(Request::GitStatus {
        checkout: &checkout,
    })
    .unwrap();
    assert_eq!(
        (
            status[0].index_status.as_str(),
            status[0].worktree_status.as_str()
        ),
        ("M", " ")
    );
    let staged: String = helper(Request::GitDiff {
        checkout: &checkout,
        path: Some("file.txt"),
        staged: true,
    })
    .unwrap();
    assert!(staged.contains("-base\n+changed naïve\n"));
}

#[test]
fn stale_drafts_and_untrusted_paths_cannot_overwrite_remote_bytes() {
    let fixture = tempfile::tempdir().unwrap();
    let repo = repo(fixture.path(), "repo");
    let checkout = inspect(&repo);
    let original = read(&checkout, "file.txt").unwrap();

    fs::write(repo.join("file.txt"), "worker already updated this\n").unwrap();
    assert!(
        save(&checkout, "file.txt", &original.revision, "stale")
            .unwrap_err()
            .contains("changed")
    );
    assert_eq!(
        fs::read_to_string(repo.join("file.txt")).unwrap(),
        "worker already updated this\n"
    );

    let outside = fixture.path().join("secret");
    fs::write(&outside, "not in repo\n").unwrap();
    std::os::unix::fs::symlink(fixture.path(), repo.join("dir-link")).unwrap();
    std::os::unix::fs::symlink(&outside, repo.join("file-link")).unwrap();
    for path in [
        "../secret",
        "/etc/passwd",
        ".git/config",
        "file-link",
        "dir-link/secret",
    ] {
        assert!(read(&checkout, path).is_err(), "opened {path}");
        assert!(
            save(&checkout, path, &original.revision, "wrong target").is_err(),
            "saved {path}"
        );
    }
    let entries: Vec<RemoteFileEntry> = helper(Request::ListDirectory {
        checkout: &checkout,
        path: "",
    })
    .unwrap();
    assert_eq!(
        entries
            .iter()
            .filter(|entry| entry.kind == RemoteFileKind::Symlink)
            .count(),
        2
    );
    assert_eq!(fs::read_to_string(outside).unwrap(), "not in repo\n");
}

#[test]
fn worktrees_stay_bound_to_one_checkout_and_new_branches_do_not_change_the_original() {
    let fixture = tempfile::tempdir().unwrap();
    let repo = repo(fixture.path(), "repo");
    let checkout = inspect(&repo);
    let linked = fixture.path().join("linked ' ; $(false)");
    let child: RemoteCheckout = helper(Request::CreateWorktree {
        checkout: &checkout,
        path: linked.to_str().unwrap(),
        branch: "feature/remote",
    })
    .unwrap();
    assert_eq!(child.git_common_dir, checkout.git_common_dir);
    assert_eq!(child.git_identity, checkout.git_identity);
    assert_eq!(child.head, checkout.head);
    assert_eq!(child.branch.as_deref(), Some("feature/remote"));
    assert_eq!(read(&child, "file.txt").unwrap().content, "base\n");
    assert_eq!(git(&repo, &["branch", "--show-current"]), "main");

    let worktrees: Vec<RemoteWorktree> = helper(Request::ListWorktrees {
        checkout: &checkout,
    })
    .unwrap();
    assert_eq!(worktrees.len(), 2);
    assert!(worktrees.iter().any(|worktree| worktree.path == child.path));
    let unrelated = fixture.path().join("unrelated");
    fs::create_dir(&unrelated).unwrap();
    git(&unrelated, &["init", "-b", "main"]);
    let mismatched = RemoteCheckout {
        path: unrelated.to_str().unwrap().to_owned(),
        ..child
    };
    assert!(
        read(&mismatched, "file.txt")
            .unwrap_err()
            .contains("no longer belongs")
    );

    // The exact same directory string is not sufficient to trust a replacement .git.
    fs::rename(repo.join(".git"), fixture.path().join("old-git")).unwrap();
    git(&repo, &["init", "-b", "main"]);
    assert!(
        read(&checkout, "file.txt")
            .unwrap_err()
            .contains("no longer belongs")
    );
}

#[test]
fn remote_requests_do_not_execute_repository_helpers_or_interpret_git_pathspecs() {
    let fixture = tempfile::tempdir().unwrap();
    let repo = repo(fixture.path(), "repo");
    let checkout = inspect(&repo);
    let marker = fixture.path().join("helper-ran");
    let trap = format!("touch {}", shell_word(marker.to_str().unwrap()));
    git(&repo, &["config", "filter.fixture.clean", &trap]);
    git(&repo, &["config", "filter.fixture.required", "true"]);
    git(&repo, &["config", "diff.external", &trap]);
    git(&repo, &["config", "core.fsmonitor", &trap]);
    fs::write(repo.join(".gitattributes"), "*.txt filter=fixture\n").unwrap();
    fs::write(repo.join("file.txt"), "change\n").unwrap();

    let status: Vec<RemoteGitFile> = helper(Request::GitStatus {
        checkout: &checkout,
    })
    .unwrap();
    assert!(status.iter().any(|entry| entry.path == "file.txt"));
    let diff: String = helper(Request::GitDiff {
        checkout: &checkout,
        path: Some(":(glob)*.txt"),
        staged: false,
    })
    .unwrap();
    assert!(diff.is_empty());
    assert!(!marker.exists());
}

#[test]
fn command_shell_quoting_and_output_cap_hold_for_untrusted_names_and_peers() {
    let token = "/repo with 'quotes'; $(false)\n";
    let output = Command::new("sh")
        .arg("-c")
        .arg(format!("printf %s {}", shell_word(token)))
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, token.as_bytes());

    let mut command = Command::new("sh");
    command.args(["-c", "yes unbounded"]);
    let error = run_capped(&mut command, vec![], Duration::from_secs(3)).unwrap_err();
    assert!(error.contains("size limit"), "{error}");
}

/// Run only against e2e/remote/ssh-fixture.py (fresh disposable hosts). Put the fixture's
/// SSH shim first in PATH, and set LYNX_REMOTE_SSH_FIXTURE to the path of fixture.json.
#[test]
#[ignore = "requires the disposable two-host SSH fixture"]
fn ssh_checkouts_keep_their_own_state_across_one_host_disconnect() {
    #[derive(Deserialize)]
    struct Fixture {
        hosts: std::collections::BTreeMap<String, TestHost>,
    }
    #[derive(Deserialize)]
    struct TestHost {
        alias: String,
        root: PathBuf,
    }

    fn wait_for(path: &Path, expected: &str) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if fs::read_to_string(path).is_ok_and(|value| value.trim() == expected) {
                return;
            }
            thread::sleep(Duration::from_millis(35));
        }
        panic!("SSH fixture never became {expected}");
    }

    let manifest =
        PathBuf::from(std::env::var_os("LYNX_REMOTE_SSH_FIXTURE").expect("fixture path"));
    let dir = manifest.parent().unwrap();
    let fixture: Fixture = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    let alpha = &fixture.hosts["alpha"];
    let beta = &fixture.hosts["beta"];
    assert_eq!(alpha.alias, "lynx-fixture-alpha");
    assert_eq!(beta.alias, "lynx-fixture-beta");
    assert_eq!(alpha.root, dir.join("alpha/checkout"));
    assert_eq!(beta.root, dir.join("beta/checkout"));

    let checkout = inspect_checkout(&alpha.alias, alpha.root.to_str().unwrap()).unwrap();
    let other = inspect_checkout(&beta.alias, beta.root.to_str().unwrap()).unwrap();
    assert_ne!(checkout.git_identity, other.git_identity);
    assert_eq!(checkout.branch.as_deref(), Some("main"));
    assert_eq!(other.branch.as_deref(), Some("main"));
    let files = list_directory(&alpha.alias, &checkout, "").unwrap();
    assert!(files.iter().any(|entry| entry.path == "README.md"));
    let file = read_file(&alpha.alias, &checkout, "README.md").unwrap();
    assert_eq!(file.content, "# Fixture alpha\n");
    assert_eq!(
        read_file(&beta.alias, &other, "README.md").unwrap().content,
        "# Fixture beta\n"
    );
    let edited = save_file(
        &alpha.alias,
        &checkout,
        "README.md",
        &file.revision,
        "Alpha edited by Lynx\n",
    )
    .unwrap();
    assert_ne!(edited.revision, file.revision);
    assert!(
        save_file(
            &alpha.alias,
            &checkout,
            "README.md",
            &file.revision,
            "A stale editor"
        )
        .unwrap_err()
        .contains("changed")
    );
    let status = git_status(&alpha.alias, &checkout).unwrap();
    assert_eq!(status.len(), 1);
    assert_eq!(status[0].path, "README.md");
    assert!(
        git_diff(&alpha.alias, &checkout, None, false)
            .unwrap()
            .contains("+Alpha edited by Lynx")
    );
    assert!(git_status(&beta.alias, &other).unwrap().is_empty());
    let new_tree = alpha.root.with_file_name("linked remote tree");
    let child = create_worktree(
        &alpha.alias,
        &checkout,
        new_tree.to_str().unwrap(),
        "fixture/remote-tree",
    )
    .unwrap();
    assert_eq!(child.git_identity, checkout.git_identity);
    assert_eq!(child.branch.as_deref(), Some("fixture/remote-tree"));
    assert_eq!(list_worktrees(&alpha.alias, &child).unwrap().len(), 2);
    assert_eq!(list_worktrees(&beta.alias, &other).unwrap().len(), 1);

    let pause = dir.join("alpha.offline");
    struct Resume(PathBuf);
    impl Drop for Resume {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }
    let resume = Resume(pause.clone());
    fs::write(&pause, "").unwrap();
    wait_for(&dir.join("alpha.state"), "offline");
    assert!(read_file(&alpha.alias, &checkout, "README.md").is_err());
    assert_eq!(
        read_file(&beta.alias, &other, "README.md").unwrap().content,
        "# Fixture beta\n"
    );
    drop(resume);
    wait_for(&dir.join("alpha.state"), "online");
    assert_eq!(
        read_file(&alpha.alias, &checkout, "README.md").unwrap(),
        edited
    );
    assert_eq!(list_worktrees(&alpha.alias, &checkout).unwrap().len(), 2);
}

#[test]
fn terminal_bootstrap_uses_remote_cwd_and_one_stable_tmux_session() {
    use std::os::unix::fs::PermissionsExt;

    let fixture = tempfile::tempdir().unwrap();
    let repo = repo(fixture.path(), "repo ' $(false) #{}");
    let checkout = inspect(&repo);
    let invocation = terminal_invocation("fixture", &checkout, "test-123").unwrap();
    assert!(invocation.args.contains(&"-tt".to_owned()));
    assert!(
        invocation
            .args
            .contains(&"ClearAllForwardings=yes".to_owned())
    );
    assert!(terminal_invocation("fixture", &checkout, "--flag; touch x").is_err());

    // Exercise the exact shell bootstrap with an argv observer, not a real tmux session.
    let tmux = fixture.path().join("tmux");
    fs::write(&tmux, "#!/bin/sh\npwd -P\nprintf '%s\\n' \"$@\"\n").unwrap();
    fs::set_permissions(&tmux, fs::Permissions::from_mode(0o700)).unwrap();
    let paths = std::env::join_paths(
        [fixture.path().to_owned()]
            .into_iter()
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let output = Command::new("sh")
        .env("PATH", paths)
        .arg("-c")
        .arg(invocation.args.last().unwrap())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let mut lines = stdout.lines();
    assert_eq!(lines.next(), Some(checkout.path.as_str()));
    assert_eq!(
        lines.collect::<Vec<_>>(),
        [
            "-L",
            "lynx-ide",
            "-f",
            "/dev/null",
            "new-session",
            "-A",
            "-s",
            "lynx-test-123"
        ]
    );
}

#[test]
#[ignore = "requires the disposable two-host authenticated SSH fixture"]
fn normal_worktree_views_use_ssh_and_conflicts_never_overwrite() {
    use serde_json::{Value, json};

    let fixture: Value = serde_json::from_slice(
        &fs::read(std::env::var("LYNX_REMOTE_SSH_FIXTURE").unwrap()).unwrap(),
    )
    .unwrap();
    let alpha = fixture["hosts"]["alpha"]["alias"].as_str().unwrap();
    let beta = fixture["hosts"]["beta"]["alias"].as_str().unwrap();
    let checkout =
        inspect_checkout(alpha, fixture["hosts"]["alpha"]["root"].as_str().unwrap()).unwrap();
    let other = inspect_checkout(beta, fixture["hosts"]["beta"]["root"].as_str().unwrap()).unwrap();
    let path = "canvas-ui-shared-test.txt";
    let call = |action, value| ui::<Value>(alpha, &checkout, action, value);
    let listing = call("directory", json!({"path": ""})).unwrap();
    assert!(
        listing["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["name"] == "README.md")
    );
    assert_eq!(
        call(
            "create",
            json!({"directory": "", "name": path, "folder": false})
        )
        .unwrap(),
        path
    );
    let read = call("read", json!({"path": path})).unwrap();
    assert_eq!(read["content"], "");
    let hash = read["hash"].as_str().unwrap();
    assert_eq!(
        call(
            "write",
            json!({"path": path, "content": "from canvas\n", "expectedHash": hash})
        )
        .unwrap()["content"],
        "from canvas\n",
    );
    let err = crate::error::IpcError::from(
        call(
            "write",
            json!({"path": path, "content": "stale edit\n", "expectedHash": hash}),
        )
        .unwrap_err(),
    );
    assert_eq!(err.kind, crate::error::IpcErrorKind::FileChanged);
    let peer_error = crate::error::IpcError::from(
        ui::<Value>(beta, &other, "read", json!({"path": path})).unwrap_err(),
    );
    assert_eq!(peer_error.kind, crate::error::IpcErrorKind::PathNotFound);
    let status = call("status", json!(null)).unwrap();
    assert!(
        status["status"]
            .as_str()
            .unwrap()
            .contains(&format!("?? {path}\0"))
    );
    assert_eq!(
        call(
            "diff",
            json!({"path": path, "source": {"kind": "unstaged"}})
        )
        .unwrap(),
        json!({"original": null, "modified": "from canvas\n"}),
    );
    call("stage", json!({"paths": [path]})).unwrap();
    let staged = call("status", json!(null)).unwrap();
    assert!(
        staged["status"]
            .as_str()
            .unwrap()
            .contains(&format!("A  {path}\0"))
    );
    assert!(
        staged["stagedCounts"]
            .as_str()
            .unwrap()
            .contains(&format!("1\t0\t{path}\0"))
    );
    assert_eq!(
        call("diff", json!({"path": path, "source": {"kind": "staged"}})).unwrap(),
        json!({"original": null, "modified": "from canvas\n"}),
    );
    call("unstage", json!({"paths": [path]})).unwrap();
    call("delete", json!({"path": path})).unwrap();
    assert!(call("read", json!({"path": "../outside.txt"})).is_err());
    let log = call("history", json!({"limit": 20})).unwrap();
    assert_eq!(log[0]["author"], "Fixture");
    assert!(
        call("commitFiles", json!({"hash": log[0]["hash"]}))
            .unwrap()
            .is_array()
    );
}

#[test]
#[ignore = "requires the disposable two-host SSH fixture with --allow-git-write"]
fn desktop_git_transport_commits_with_ssh_identity_and_publishes_one_branch() {
    use crate::changes::branch_sync::BranchSync;
    use serde_json::{Value, json};

    let fixture_file = std::env::var_os("LYNX_REMOTE_SSH_FIXTURE").expect("fixture path");
    let fixture: Value = serde_json::from_slice(&fs::read(fixture_file).unwrap()).unwrap();
    let origin = &fixture["gitOrigin"];
    assert_eq!(origin["writable"], true);
    let url = origin["url"].as_str().unwrap();
    assert!(url.starts_with("fixture@lynx-fixture-origin:"));
    let origin_path = Path::new(origin["root"].as_str().unwrap());
    let alpha = fixture["hosts"]["alpha"]["alias"].as_str().unwrap();
    let local = tempfile::tempdir().unwrap();
    let root = local.path();
    git(root, &["init", "-b", "main"]);
    git(root, &["remote", "add", "origin", url]);
    let original = git(origin_path, &["rev-parse", "refs/heads/main"]);
    let branch = "feature/native-ssh-git";
    let remote = super::super::bootstrap::create_worktree(alpha, root, "origin/main", branch)
        .expect("remote bootstrap uses the disposable Git origin");
    let dry: BranchSync = super::git(alpha, &remote, "branch", json!({})).unwrap();
    assert_eq!(dry.branch.as_deref(), Some(branch));
    assert!(dry.upstream.is_none());
    fs::write(
        Path::new(&remote.path).join("from-remote.txt"),
        "remote file\n",
    )
    .unwrap();
    super::ui::<()>(
        alpha,
        &remote,
        "stage",
        json!({ "paths": ["from-remote.txt"] }),
    )
    .unwrap();
    super::git::<()>(
        alpha,
        &remote,
        "commit",
        json!({"message": "Git panel\n", "amend": false, "allowPushed": false}),
    )
    .unwrap();
    let head = git(Path::new(&remote.path), &["rev-parse", "HEAD"]);
    assert_ne!(head, original);
    assert_eq!(
        git(Path::new(&remote.path), &["log", "-1", "--format=%an"]),
        "SSH Fixture alpha"
    );
    super::git::<()>(alpha, &remote, "push", json!({})).expect("push exact registered branch");
    let published: BranchSync = super::git(alpha, &remote, "branch", json!({})).unwrap();
    assert_eq!(
        published.upstream.as_deref(),
        Some("origin/feature/native-ssh-git")
    );
    assert_eq!((published.ahead, published.behind), (0, 0));
    assert_eq!(
        git(origin_path, &["rev-parse", "refs/heads/main"]),
        original
    );
    assert_eq!(
        git(
            origin_path,
            &["rev-parse", "refs/heads/feature/native-ssh-git"]
        ),
        head
    );
    let error = super::git::<()>(
        alpha,
        &remote,
        "commit",
        json!({"message": "Unsafe rewrite\n", "amend": true, "allowPushed": false}),
    )
    .unwrap_err();
    assert!(matches!(
        error,
        crate::error::AppError::RemoteWorktree {
            kind: crate::error::IpcErrorKind::ChangeRefused,
            ..
        }
    ));
}

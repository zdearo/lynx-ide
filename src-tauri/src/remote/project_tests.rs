use super::*;

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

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
    command
        .arg("-c")
        .arg(format!("exec python3 -I -u -c {}", shell_word(HELPER)));
    run_request(&mut command, &request, Duration::from_secs(10))
}

fn inspect(path: &Path) -> RemoteCheckout {
    helper(Request::InspectCheckout {
        path: path.to_str().unwrap(),
    })
    .unwrap()
}

const UI_HELPER: &str = concat!(include_str!("ui.py"), "\n", include_str!("project.py"));

/// Run one worktreeUi operation against the local fixture repository, without SSH.
fn ui_local(checkout: &RemoteCheckout, action: &'static str, args: Value) -> Result<Value, String> {
    let request = UiRequest {
        operation: "worktreeUi",
        checkout,
        action,
        args,
    };
    let mut command = Command::new("sh");
    command
        .arg("-c")
        .arg(format!("exec python3 -I -u -c {}", shell_word(UI_HELPER)));
    let output = run_capped(
        &mut command,
        serde_json::to_vec(&request).unwrap(),
        Duration::from_secs(10),
    )?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    // Same envelope as production: the helper wraps the UI result in `result` or `error`.
    match serde_json::from_slice(&output.stdout) {
        Ok(Response::Result(UiResult::Data(value))) => Ok(value),
        Ok(Response::Result(UiResult::Error(error))) => Err(error.message),
        Ok(Response::Error(message)) => Err(message),
        Err(error) => Err(error.to_string()),
    }
}

fn read_local(checkout: &RemoteCheckout, path: &str) -> Result<Value, String> {
    ui_local(checkout, "read", json!({ "path": path }))
}

fn write_local(
    checkout: &RemoteCheckout,
    path: &str,
    hash: &str,
    content: &str,
) -> Result<Value, String> {
    ui_local(
        checkout,
        "write",
        json!({ "path": path, "content": content, "expectedHash": hash }),
    )
}

#[test]
fn real_git_checkout_file_save_status_and_diff_use_the_same_remote_path() {
    let fixture = tempfile::tempdir().unwrap();
    let repo = repo(fixture.path(), "repo '$(false)'");
    let checkout = inspect(&repo);
    assert_eq!(checkout.branch.as_deref(), Some("main"));
    assert_eq!(checkout.head, git(&repo, &["rev-parse", "HEAD"]));
    fs::create_dir(repo.join("subdir")).unwrap();
    let entries = ui_local(&checkout, "directory", json!({ "path": "" })).unwrap();
    let names: Vec<&str> = entries["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["subdir", "file.txt"]);

    let old = read_local(&checkout, "file.txt").unwrap();
    let updated = write_local(
        &checkout,
        "file.txt",
        old["hash"].as_str().unwrap(),
        "changed naïve\n",
    )
    .unwrap();
    assert_ne!(old["hash"], updated["hash"]);
    assert_eq!(read_local(&checkout, "file.txt").unwrap(), updated);

    let status = ui_local(&checkout, "status", json!(null)).unwrap();
    assert!(status["status"].as_str().unwrap().contains(" M file.txt"));
    let diff = ui_local(
        &checkout,
        "diff",
        json!({ "path": "file.txt", "source": { "kind": "unstaged" } }),
    )
    .unwrap();
    assert_eq!(diff["original"], "base\n");
    assert_eq!(diff["modified"], "changed naïve\n");

    git(&repo, &["add", "file.txt"]);
    let status = ui_local(&checkout, "status", json!(null)).unwrap();
    assert!(status["status"].as_str().unwrap().contains("M  file.txt"));
    let staged = ui_local(
        &checkout,
        "diff",
        json!({ "path": "file.txt", "source": { "kind": "staged" } }),
    )
    .unwrap();
    assert_eq!(staged["original"], "base\n");
    assert_eq!(staged["modified"], "changed naïve\n");
}

#[test]
fn stale_drafts_and_untrusted_paths_cannot_overwrite_remote_bytes() {
    let fixture = tempfile::tempdir().unwrap();
    let repo = repo(fixture.path(), "repo");
    let checkout = inspect(&repo);
    let original = read_local(&checkout, "file.txt").unwrap();

    fs::write(repo.join("file.txt"), "worker already updated this\n").unwrap();
    assert!(
        write_local(
            &checkout,
            "file.txt",
            original["hash"].as_str().unwrap(),
            "stale"
        )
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
        assert!(read_local(&checkout, path).is_err(), "opened {path}");
        assert!(
            write_local(
                &checkout,
                path,
                original["hash"].as_str().unwrap(),
                "wrong target"
            )
            .is_err(),
            "saved {path}"
        );
    }
    let entries = ui_local(&checkout, "directory", json!({ "path": "" })).unwrap();
    assert_eq!(
        entries["entries"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|entry| entry["symlink"] == true)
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
    assert_eq!(read_local(&child, "file.txt").unwrap()["content"], "base\n");
    assert_eq!(git(&repo, &["branch", "--show-current"]), "main");

    assert_eq!(git(&repo, &["worktree", "list"]).lines().count(), 2);
    let unrelated = fixture.path().join("unrelated");
    fs::create_dir(&unrelated).unwrap();
    git(&unrelated, &["init", "-b", "main"]);
    let mismatched = RemoteCheckout {
        path: unrelated.to_str().unwrap().to_owned(),
        ..child.clone()
    };
    assert!(
        read_local(&mismatched, "file.txt")
            .unwrap_err()
            .contains("no longer belongs")
    );

    // The exact same directory string is not sufficient to trust a replacement .git.
    fs::rename(repo.join(".git"), fixture.path().join("old-git")).unwrap();
    git(&repo, &["init", "-b", "main"]);
    assert!(
        read_local(&checkout, "file.txt")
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

    let status = ui_local(&checkout, "status", json!(null)).unwrap();
    assert!(status["status"].as_str().unwrap().contains("file.txt"));
    let diff = ui_local(
        &checkout,
        "diff",
        json!({ "path": "file.txt", "source": { "kind": "unstaged" } }),
    )
    .unwrap();
    assert_eq!(diff["modified"], "change\n");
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
    let listing = ui::<Value>(&alpha.alias, &checkout, "directory", json!({ "path": "" })).unwrap();
    assert!(
        listing["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["name"] == "README.md")
    );
    let file = ui::<Value>(
        &alpha.alias,
        &checkout,
        "read",
        json!({ "path": "README.md" }),
    )
    .unwrap();
    assert_eq!(file["content"], "# Fixture alpha\n");
    assert_eq!(
        ui::<Value>(&beta.alias, &other, "read", json!({ "path": "README.md" })).unwrap()["content"],
        "# Fixture beta\n"
    );
    let edited = ui::<Value>(
        &alpha.alias,
        &checkout,
        "write",
        json!({
            "path": "README.md",
            "content": "Alpha edited by Lynx\n",
            "expectedHash": file["hash"],
        }),
    )
    .unwrap();
    assert_ne!(edited["hash"], file["hash"]);
    assert!(
        ui::<Value>(
            &alpha.alias,
            &checkout,
            "write",
            json!({
                "path": "README.md",
                "content": "A stale editor",
                "expectedHash": file["hash"],
            }),
        )
        .is_err()
    );
    let status = ui::<Value>(&alpha.alias, &checkout, "status", json!(null)).unwrap();
    assert!(status["status"].as_str().unwrap().contains("README.md"));
    let diff = ui::<Value>(
        &alpha.alias,
        &checkout,
        "diff",
        json!({ "path": "README.md", "source": { "kind": "unstaged" } }),
    )
    .unwrap();
    assert!(
        diff["modified"]
            .as_str()
            .unwrap()
            .contains("Alpha edited by Lynx")
    );
    let beta_status = ui::<Value>(&beta.alias, &other, "status", json!(null)).unwrap();
    assert_eq!(beta_status["status"], "");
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
    assert_eq!(git(&alpha.root, &["worktree", "list"]).lines().count(), 2);
    assert_eq!(git(&beta.root, &["worktree", "list"]).lines().count(), 1);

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
    assert!(
        ui::<Value>(
            &alpha.alias,
            &checkout,
            "read",
            json!({ "path": "README.md" })
        )
        .is_err()
    );
    assert_eq!(
        ui::<Value>(&beta.alias, &other, "read", json!({ "path": "README.md" })).unwrap()["content"],
        "# Fixture beta\n"
    );
    drop(resume);
    wait_for(&dir.join("alpha.state"), "online");
    assert_eq!(
        ui::<Value>(
            &alpha.alias,
            &checkout,
            "read",
            json!({ "path": "README.md" })
        )
        .unwrap(),
        edited
    );
    assert_eq!(git(&alpha.root, &["worktree", "list"]).lines().count(), 2);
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
    use lynx_core::changes::branch_sync::BranchSync;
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

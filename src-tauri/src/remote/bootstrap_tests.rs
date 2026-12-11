use super::*;
use crate::remote::server_fixture;
use lynx_core::files::file_content::FileText;
use lynx_server::rpc::Operation;
use serde::Deserialize;
use std::collections::HashMap;
use std::fs;

#[test]
fn origins_cannot_carry_credentials_or_select_unsafe_git_transports() {
    for valid in [
        "https://git.example/team/project.git",
        "ssh://git@git.example:2222/team/project.git",
        "ssh://git@[::1]:2222/team/project.git",
        "git@git.example:team/project.git",
    ] {
        assert_eq!(validate_origin(valid), Ok(valid), "{valid}");
    }
    for invalid in [
        "https://alice:token@git.example/team/project.git",
        "https://token@git.example/team/project.git",
        "ssh://git:token@git.example/project.git",
        "ssh://-oProxyCommand@git.example/project.git",
        "https://git.example/repo?token=value",
        "https://git.example/repo#fragment",
        "https:///git.example/repo",
        "https://git.example/aa/../repo",
        "https://git.example/%2fetc",
        "file:///home/alice/repo",
        "ext::echo hello",
        "http://git.example/team/project.git",
        "./repo",
        "/tmp/repo",
        "git@git.example:repo with spaces",
    ] {
        assert_eq!(
            validate_origin(invalid).unwrap_err(),
            "Choose a direct HTTPS or SSH Git origin, without a password, token, query, or fragment.",
            "{invalid}"
        );
    }
}

fn command(path: &Path, args: &[&str]) -> String {
    git(path).args(args).timeout(LOCAL_TIMEOUT).run().unwrap()
}

fn local_copy(repo: &Path, origin: &str) {
    command(repo, &["init", "-q", "-b", "main"]);
    fs::write(repo.join("README.md"), "Local base\n").unwrap();
    command(repo, &["add", "--", "README.md"]);
    command(
        repo,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.test",
            "commit",
            "-qm",
            "initial",
        ],
    );
    command(repo, &["remote", "add", "origin", origin]);
}

#[test]
fn local_branch_pins_the_exact_commit_without_leaking_checkout_content() {
    let temp = tempfile::tempdir().unwrap();
    let url = "git@git.example:project.git";
    local_copy(temp.path(), url);
    let commit = command(temp.path(), &["rev-parse", "HEAD"]);
    assert_eq!(
        local_origin_and_base(temp.path(), "main").unwrap(),
        (url.to_owned(), "main", Some(commit)),
    );
    assert_eq!(
        local_origin_and_base(temp.path(), "origin/main").unwrap(),
        (url.to_owned(), "main", None),
    );
    assert!(local_origin_and_base(temp.path(), "upstream/main").is_err());
    assert!(local_origin_and_base(temp.path(), "HEAD").is_err());
    assert!(validate_branch(temp.path(), "-unsafe").is_err());
    command(
        temp.path(),
        &[
            "config",
            "--add",
            "remote.origin.url",
            "https://example.test/elsewhere",
        ],
    );
    assert!(local_origin_and_base(temp.path(), "main").is_err());
}

#[derive(Deserialize)]
struct GitOrigin {
    url: String,
    root: std::path::PathBuf,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fixture {
    git_origin: GitOrigin,
    hosts: HashMap<String, Host>,
}

#[derive(Deserialize)]
struct Host {
    alias: String,
    home: std::path::PathBuf,
}

#[test]
#[ignore = "requires tests launched through the disposable two-host SSH fixture with --allow-git-origin"]
fn two_hosts_clone_and_create_published_worktrees_without_uploading() {
    let fixture: Fixture = serde_json::from_slice(
        &fs::read(std::env::var_os("LYNX_REMOTE_SSH_FIXTURE").expect("fixture path")).unwrap(),
    )
    .unwrap();
    let url = fixture.git_origin.url;
    let local = tempfile::tempdir().unwrap();
    let local_path = local.path();
    command(local_path, &["clone", "--quiet", "--", &url, "."]);
    let original = command(local_path, &["rev-parse", "HEAD"]);
    let origin_before = command(&fixture.git_origin.root, &["show-ref"]);
    let alpha_fixture = &fixture.hosts["alpha"];
    let beta_fixture = &fixture.hosts["beta"];
    let state = server_fixture::state(&local.path().join("lynx-profile"));
    let alpha_host = state
        .hosts
        .save(None, "Alpha", &alpha_fixture.alias, None)
        .unwrap();
    let beta_host = state
        .hosts
        .save(None, "Beta", &beta_fixture.alias, None)
        .unwrap();
    let alpha = state.endpoint(&alpha_host).unwrap();
    let beta = state.endpoint(&beta_host).unwrap();
    let clone = || {
        alpha.call::<RemoteCheckout>(Request::Clone {
            origin: url.clone(),
        })
    };

    let alpha_main = clone().unwrap();
    assert!(Path::new(&alpha_main.path).starts_with(&alpha_fixture.home));
    assert_eq!(alpha_main.branch.as_deref(), Some("main"));
    assert_eq!(alpha_main.head, original);
    assert_eq!(clone().unwrap(), alpha_main);
    let document: FileText = alpha
        .call(Request::Worktree {
            checkout: alpha_main.clone(),
            operation: Operation::Read {
                path: "README.md".into(),
            },
        })
        .unwrap();
    assert_eq!(document.content, "# Fixture origin\n");

    let alpha_child = create_worktree(&alpha, local_path, "main", "feature/alpha").unwrap();
    assert_eq!(alpha_child.head, original);
    assert_eq!(alpha_child.git_identity, alpha_main.git_identity);
    assert_eq!(
        create_worktree(&alpha, local_path, "main", "feature/alpha").unwrap(),
        alpha_child
    );
    assert!(
        create_worktree(&alpha, local_path, "origin/main", "feature/alpha")
            .unwrap_err()
            .contains("another base")
    );

    let beta_child = create_worktree(&beta, local_path, "origin/main", "feature/beta").unwrap();
    assert!(Path::new(&beta_child.path).starts_with(&beta_fixture.home));
    assert_eq!(beta_child.head, original);
    assert_ne!(alpha_child.git_identity, beta_child.git_identity);

    fs::write(local_path.join("unpublished.txt"), "Do not copy me").unwrap();
    command(local_path, &["add", "--", "unpublished.txt"]);
    command(
        local_path,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.test",
            "commit",
            "-qm",
            "local only",
        ],
    );
    assert!(
        create_worktree(&alpha, local_path, "main", "feature/unpublished")
            .unwrap_err()
            .contains("not published")
    );
    let published_again =
        create_worktree(&alpha, local_path, "origin/main", "feature/from-origin").unwrap();
    assert_eq!(published_again.head, original);
    assert!(
        alpha
            .call::<FileText>(Request::Worktree {
                checkout: published_again,
                operation: Operation::Read {
                    path: "unpublished.txt".into()
                },
            })
            .is_err()
    );
    assert_eq!(
        command(&fixture.git_origin.root, &["show-ref"]),
        origin_before
    );

    // A replaced managed config must not redirect even an otherwise valid origin request.
    command(
        Path::new(&alpha_main.git_common_dir),
        &[
            "config",
            "--local",
            "remote.origin.url",
            "git@elsewhere.example:another.git",
        ],
    );
    let rejected = clone();
    // Other SSH integration scenarios can reuse this managed fixture clone.
    command(
        Path::new(&alpha_main.git_common_dir),
        &["config", "--local", "remote.origin.url", &url],
    );
    assert!(
        rejected
            .unwrap_err()
            .to_string()
            .contains("no longer belongs")
    );
}

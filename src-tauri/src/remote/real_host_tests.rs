//! Opt-in check against a real SSH host: `LYNX_REMOTE_REAL_HOST=<alias> cargo test real_host -- --ignored`.
//! It writes only `/tmp/lynx-test-*` and the Lynx Server directory on that host.

use lynx_core::changes::change_list::ChangedFile;
use lynx_core::files::{directory_listing::DirectoryListing, file_content::FileText};
use lynx_server::rpc::Operation;

use super::{hosts::RemoteHost, server_connection::ConnectionStatus, server_fixture, ssh};

fn on_host(alias: &str, script: &str) -> String {
    let output = ssh::command(alias)
        .unwrap()
        .args(["-o", "ClearAllForwardings=yes", "--", alias, script])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{script}: {} {} {}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

#[test]
#[ignore = "needs LYNX_REMOTE_REAL_HOST, an SSH alias of a disposable Linux host with git"]
fn real_host_runs_worktree_operations_and_reconnects() {
    let alias = std::env::var("LYNX_REMOTE_REAL_HOST").expect("LYNX_REMOTE_REAL_HOST");
    let host = RemoteHost {
        id: uuid::Uuid::new_v4().to_string(),
        label: "Real host".into(),
        alias: alias.clone(),
        server_directory: None,
        status: ConnectionStatus::default(),
        connection_detail: None,
    };
    let repo = format!("/tmp/lynx-test-{}", uuid::Uuid::new_v4().simple());
    on_host(
        &alias,
        &format!(
            "set -e; mkdir -p {repo}; cd {repo}; git init -q -b main; git config user.name 'Lynx Test'; \
             git config user.email test@example.invalid; git config commit.gpgSign false; \
             printf 'before\\n' > readme.txt; git add readme.txt; git commit -qm Initial"
        ),
    );

    let result = std::panic::catch_unwind(|| {
        let checkout = server_fixture::inspect(&host, &repo).unwrap();
        let listing: DirectoryListing = server_fixture::call(
            &host,
            &checkout,
            Operation::Directory {
                path: String::new(),
            },
        )
        .unwrap();
        assert!(
            serde_json::to_string(&listing)
                .unwrap()
                .contains("readme.txt")
        );
        let path = String::from("readme.txt");
        let read: FileText =
            server_fixture::call(&host, &checkout, Operation::Read { path: path.clone() }).unwrap();
        assert_eq!(read.content, "before\n");
        let _: FileText = server_fixture::call(
            &host,
            &checkout,
            Operation::Write {
                path: path.clone(),
                content: "after\n".into(),
                expected_hash: Some(read.hash),
            },
        )
        .unwrap();
        let (changes, _): (Vec<ChangedFile>, Option<String>) =
            server_fixture::call(&host, &checkout, Operation::Status).unwrap();
        assert_eq!(changes[0].path, path);
        let _: () =
            server_fixture::call(&host, &checkout, Operation::Stage { paths: vec![path] }).unwrap();
        let _: () = server_fixture::call(
            &host,
            &checkout,
            Operation::Commit {
                summary: "Update README".into(),
                description: String::new(),
                amend: false,
                allow_pushed: false,
            },
        )
        .unwrap();
        assert_eq!(
            on_host(&alias, &format!("git -C {repo} log -1 --format=%s")),
            "Update README"
        );

        // The server dies under the app: the next call reconnects on its own.
        on_host(&alias, "pkill -f '[l]ynx-server --stdio' || true");
        let (changes, _): (Vec<ChangedFile>, Option<String>) =
            server_fixture::call(&host, &checkout, Operation::Status).unwrap();
        assert!(changes.is_empty());
    });
    on_host(&alias, &format!("rm -rf {repo}"));
    if let Err(panic) = result {
        std::panic::resume_unwind(panic);
    }
}

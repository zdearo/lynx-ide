//! Offline tests for an owner-configured GitHub trigger. The verified trigger supplies only a full
//! commit SHA; project, checkout and argv come from the owner's profile, not the event or a bot.

use serde::{Deserialize, Serialize};
use specta::Type;

use super::{bot_access::RegisteredRepos, worktree_command};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CheckProfile {
    /// Registry ID, never a name or webhook repository path.
    pub project_id: String,
    /// Exact key of a registered local checkout used only as an object source.
    pub worktree: String,
    /// Executable and preconfigured literal arguments. No event interpolation.
    pub argv: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CheckResult {
    pub sha: String,
    pub passed: bool,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// The caller verifies the signed event, repository identity and current owner authorization.
/// Never construct a profile from the event. Check output is local evidence, not a reply template:
/// tracked source and test logs may contain private data.
pub fn run(
    repos: &dyn RegisteredRepos,
    profile: &CheckProfile,
    expected_sha: &str,
) -> Result<CheckResult, String> {
    if !is_full_oid(expected_sha.as_bytes()) {
        return Err("An exact full commit SHA is required for trigger checks.".into());
    }
    worktree_command::validate_argv(&profile.argv)?;
    if !repos
        .repos()
        .iter()
        .any(|repo| repo.id == profile.project_id)
    {
        return Err("The check profile's project is not registered.".into());
    }
    let worktrees = repos.project_worktrees(&profile.project_id)?;
    let registered =
        super::bot_access::target_worktree(&worktrees, Some(&profile.worktree), Some("local"))?;
    if registered.destination.is_some() {
        return Err("Trigger checks require a registered local checkout.".into());
    }
    // No unisolated path on any OS, even if a profile had previously worked there.
    worktree_command::inspect()?;
    #[cfg(not(target_os = "linux"))]
    return Err("Trigger checks are unavailable without Linux isolation.".into());
    #[cfg(target_os = "linux")]
    linux::run(
        std::path::Path::new(&registered.path),
        profile,
        expected_sha,
    )
}

fn is_full_oid(value: &[u8]) -> bool {
    matches!(value.len(), 40 | 64)
        && value
            .iter()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(byte))
}

#[cfg(target_os = "linux")]
mod linux {
    use std::fs;
    use std::io::{self, BufRead, BufReader, Read, Write};
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, Instant};

    use super::*;

    const GIT: &str = "/usr/bin/git";
    const PREPARE_LIMIT: Duration = Duration::from_secs(30);
    const MAX_TREE_BYTES: usize = 8 * 1024 * 1024;
    const MAX_FILES: usize = 25_000;
    const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
    const MAX_CHECKOUT_BYTES: u64 = 256 * 1024 * 1024;
    const MAX_TEXT_BYTES: usize = 16 * 1024;

    pub(super) fn run(
        source: &Path,
        profile: &CheckProfile,
        expected_sha: &str,
    ) -> Result<CheckResult, String> {
        let temp = tempfile::Builder::new()
            .prefix("lynx-trigger-check-")
            .tempdir()
            .map_err(|_| "Could not create a private checkout for trigger checks.")?;
        let output = {
            let snapshot = temp.path().join("checkout");
            fs::create_dir(&snapshot).map_err(materialize_error)?;
            let snapshot = snapshot.canonicalize().map_err(materialize_error)?;
            materialize(source, expected_sha, &snapshot)?;
            worktree_command::run(&snapshot, &profile.argv)?
        };
        Ok(CheckResult {
            sha: expected_sha.into(),
            passed: output.status.success(),
            exit_code: output.status.code(),
            stdout: bounded_text(&output.stdout),
            stderr: bounded_text(&output.stderr),
        })
    }

    fn bounded_text(bytes: &[u8]) -> String {
        let text = String::from_utf8_lossy(bytes);
        let mut end = text.len().min(MAX_TEXT_BYTES);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text[..end].to_owned()
    }

    struct Entry<'a> {
        path: PathBuf,
        oid: &'a str,
        size: u64,
        executable: bool,
    }

    fn git(source: &Path) -> Command {
        let mut command = Command::new(GIT);
        command
            .current_dir("/")
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("LANG", "C")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_ALLOW_PROTOCOL", "")
            .env("GIT_TERMINAL_PROMPT", "0")
            .args(["--no-replace-objects", "-c", "protocol.allow=never"])
            .arg("-C")
            .arg(source);
        command
    }

    fn materialize(source: &Path, sha: &str, dest: &Path) -> Result<(), String> {
        let deadline = Instant::now() + PREPARE_LIMIT;
        if source.canonicalize().ok().as_deref() != Some(source) || !source.is_dir() {
            return Err("The registered checkout is not its original directory.".into());
        }
        let root = capture(
            git(source).args(["rev-parse", "--show-toplevel"]),
            deadline,
            8192,
        )?;
        // Git appends a line terminator. Do not trim whitespace in directory names.
        if root.strip_suffix(b"\n") != Some(source.as_os_str().as_encoded_bytes()) {
            return Err("Git did not resolve the exact registered checkout.".into());
        }
        // A 64-hex string is a ref name in a SHA-1 repo (not an object ID), and vice versa.
        // Require the repository's native full object ID length before giving Git a revision.
        let format = capture(
            git(source).args(["rev-parse", "--show-object-format"]),
            deadline,
            16,
        )?;
        let oid_len = match format.as_slice() {
            b"sha1\n" => 40,
            b"sha256\n" => 64,
            _ => return Err("Git reported an unsupported object format.".into()),
        };
        if sha.len() != oid_len {
            return Err("The PR commit SHA does not match this repository's object format.".into());
        }
        let kind = capture(git(source).args(["cat-file", "-t", sha]), deadline, 64)
            .map_err(|error| format!("The exact PR commit is not available locally. {error}"))?;
        if kind != b"commit\n" {
            return Err("The supplied SHA is not a commit; no test ran.".into());
        }
        let listing = capture(
            git(source).args(["ls-tree", "-r", "-l", "-z", "--full-tree", sha]),
            deadline,
            MAX_TREE_BYTES,
        )?;
        let entries = parse_tree(&listing, oid_len)?;
        // Raw Git blobs, not checkout/clone/archive: no filters, hooks, attributes, .git,
        // untracked/dirty local files, fetched packages or nested Git repository metadata.
        with_git(
            git(source).args(["cat-file", "--batch"]),
            deadline,
            |mut input, mut output| {
                for entry in entries {
                    if Instant::now() >= deadline {
                        return Err("Preparing the disposable checkout timed out.".into());
                    }
                    writeln!(input, "{}", entry.oid).map_err(materialize_error)?;
                    input.flush().map_err(materialize_error)?;
                    let mut header = Vec::new();
                    output
                        .by_ref()
                        .take(128)
                        .read_until(b'\n', &mut header)
                        .map_err(materialize_error)?;
                    if header != format!("{} blob {}\n", entry.oid, entry.size).as_bytes() {
                        return Err("Git returned a different object; no test ran.".into());
                    }
                    let target = dest.join(entry.path);
                    let parent = target.parent().ok_or("The snapshot file is invalid.")?;
                    fs::create_dir_all(parent).map_err(materialize_error)?;
                    let mut file = fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(target)
                        .map_err(materialize_error)?;
                    if io::copy(&mut output.by_ref().take(entry.size), &mut file)
                        .map_err(materialize_error)?
                        != entry.size
                    {
                        return Err("Git returned a truncated object; no test ran.".into());
                    }
                    let mut newline = [0];
                    output.read_exact(&mut newline).map_err(materialize_error)?;
                    if newline[0] != b'\n' {
                        return Err("Git returned an invalid object boundary; no test ran.".into());
                    }
                    file.set_permissions(fs::Permissions::from_mode(if entry.executable {
                        0o700
                    } else {
                        0o600
                    }))
                    .map_err(materialize_error)?;
                }
                drop(input);
                Ok(())
            },
        )
    }

    fn parse_tree(listing: &[u8], oid_len: usize) -> Result<Vec<Entry<'_>>, String> {
        if listing.is_empty() {
            return Ok(vec![]);
        }
        let body = listing
            .strip_suffix(&[0])
            .ok_or("The commit tree is incomplete.")?;
        let invalid = "The commit has an invalid tree entry.";
        let mut total_size = 0;
        let mut entries = Vec::new();
        for line in body.split(|byte| *byte == 0) {
            if entries.len() == MAX_FILES {
                return Err("The commit has too many files for a trigger check.".into());
            }
            let tab = line.iter().position(|b| *b == b'\t').ok_or(invalid)?;
            let mut fields = line[..tab]
                .split(|byte| byte.is_ascii_whitespace())
                .filter(|field| !field.is_empty());
            let mode = fields.next().ok_or(invalid)?;
            let kind = fields.next().ok_or(invalid)?;
            let oid = fields.next().ok_or(invalid)?;
            let size = fields.next().ok_or(invalid)?;
            if fields.next().is_some() || oid.len() != oid_len || !is_full_oid(oid) {
                return Err(invalid.into());
            }
            if kind != b"blob" || !matches!(mode, b"100644" | b"100755") {
                return Err(
                    "Trigger checks do not materialize symlinks, submodules or special files."
                        .into(),
                );
            }
            let size: u64 = std::str::from_utf8(size)
                .ok()
                .and_then(|size| size.parse().ok())
                .ok_or(invalid)?;
            if size > MAX_FILE_BYTES {
                return Err("A file is too large for the disposable checkout.".into());
            }
            total_size += size;
            if total_size > MAX_CHECKOUT_BYTES {
                return Err("The commit is too large for the disposable checkout.".into());
            }
            let name = std::str::from_utf8(&line[tab + 1..])
                .map_err(|_| "Trigger checks require UTF-8 source paths.")?;
            if name.chars().any(|c| c.is_control() || c == '\\')
                || name.split('/').any(|part| {
                    part.is_empty()
                        || matches!(part, "." | "..")
                        || part.eq_ignore_ascii_case(".git")
                })
            {
                return Err("The commit contains an unsafe path; no test ran.".into());
            }
            entries.push(Entry {
                path: PathBuf::from(name),
                oid: std::str::from_utf8(oid).map_err(|_| invalid)?,
                size,
                executable: mode == b"100755",
            });
        }
        Ok(entries)
    }

    fn capture(cmd: &mut Command, deadline: Instant, max: usize) -> Result<Vec<u8>, String> {
        with_git(cmd, deadline, |input, output| {
            drop(input);
            let mut bytes = Vec::new();
            output
                .take(max as u64 + 1)
                .read_to_end(&mut bytes)
                .map_err(materialize_error)?;
            if bytes.len() > max {
                return Err("Git returned data over the disposable checkout limit.".into());
            }
            Ok(bytes)
        })
    }

    fn with_git<T>(
        cmd: &mut Command,
        deadline: Instant,
        read: impl FnOnce(ChildStdin, BufReader<ChildStdout>) -> Result<T, String>,
    ) -> Result<T, String> {
        if Instant::now() >= deadline {
            return Err("Preparing the disposable checkout timed out.".into());
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "Could not read the exact commit using /usr/bin/git.")?;
        // These handles exist because the command above always creates both pipes.
        let input = child.stdin.take();
        let stdout = child.stdout.take();
        let (Some(input), Some(stdout)) = (input, stdout) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Could not read the exact commit using /usr/bin/git.".into());
        };
        let output = BufReader::new(stdout);
        let (cancel, cancelled) = mpsc::channel();
        let monitor = thread::spawn(move || wait_git(child, deadline, cancelled));
        let result = read(input, output);
        if result.is_err() {
            let _ = cancel.send(());
        }
        let status = monitor
            .join()
            .map_err(|_| "Could not monitor the isolated checkout preparation.")??;
        result.and_then(|value| {
            if status.success() {
                Ok(value)
            } else {
                Err("Git could not read the exact local commit; no test ran.".into())
            }
        })
    }

    fn wait_git(
        mut child: Child,
        deadline: Instant,
        cancel: mpsc::Receiver<()>,
    ) -> Result<ExitStatus, String> {
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return Ok(status),
                Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("Could not monitor Git during checkout preparation.".into());
                }
                Ok(None) => {}
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Preparing the disposable checkout timed out.".into());
            }
            match cancel.recv_timeout(remaining.min(Duration::from_millis(25))) {
                Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                    let _ = child.kill();
                    return child.wait().map_err(materialize_error);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    }

    fn materialize_error(_: io::Error) -> String {
        "Could not prepare a disposable checkout for trigger checks.".into()
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::bots::bot_access::RepoRef;
        use crate::workspace::workspace_models::{WorktreeDestination, WorktreeInfo};

        const REPO_ID: &str = "owner-project-registry-id";

        fn run_git(root: &Path, argv: &[&str]) -> String {
            let output = git(root)
                .args([
                    "-c",
                    "user.email=checks@lynx.invalid",
                    "-c",
                    "user.name=Lynx Checks",
                    "-c",
                    "commit.gpgsign=false",
                ])
                .args(argv)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{argv:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8(output.stdout)
                .unwrap()
                .trim_end_matches('\n')
                .to_owned()
        }

        fn fixture() -> (tempfile::TempDir, PathBuf, String) {
            let root = tempfile::tempdir().unwrap();
            let checkout = root.path().join("source");
            fs::create_dir_all(checkout.join("checks")).unwrap();
            run_git(&checkout, &["init", "-q", "--object-format=sha1"]);
            fs::write(checkout.join("exact-only"), "approved revision\n").unwrap();
            fs::write(
                checkout.join(".gitattributes"),
                b"exact-only export-ignore\n",
            )
            .unwrap();
            fs::write(checkout.join("index name.txt"), b"version one").unwrap();
            fs::write(
                checkout.join("checks/run.sh"),
                "#!/bin/sh\nset -eu\ntest \"$HOME\" = /tmp/home\ntest ! -e .git\ntest ! -e untracked\ntest \"$(cat exact-only)\" = 'approved revision'\nprintf '%s\\n' verified\n",
            )
            .unwrap();
            fs::set_permissions(
                checkout.join("checks/run.sh"),
                fs::Permissions::from_mode(0o755),
            )
            .unwrap();
            run_git(&checkout, &["add", "--", "."]);
            run_git(&checkout, &["commit", "-qm", "approved version"]);
            let sha = run_git(&checkout, &["rev-parse", "HEAD"]);
            fs::write(checkout.join("exact-only"), b"new HEAD").unwrap();
            run_git(&checkout, &["commit", "-qam", "later version"]);
            fs::write(checkout.join("exact-only"), b"dirty worktree").unwrap();
            fs::write(checkout.join("untracked"), b"local untracked file").unwrap();
            (root, checkout.canonicalize().unwrap(), sha)
        }

        struct Registry(Vec<WorktreeInfo>);
        impl RegisteredRepos for Registry {
            fn repos(&self) -> Vec<RepoRef> {
                vec![RepoRef {
                    id: REPO_ID.into(),
                    name: "Owner project".into(),
                }]
            }
            fn folders_of(&self, _: &str) -> Vec<PathBuf> {
                vec![]
            }
            fn project_worktrees(&self, _: &str) -> Result<Vec<WorktreeInfo>, String> {
                Ok(self.0.clone())
            }
        }

        fn registered(path: &Path) -> WorktreeInfo {
            WorktreeInfo {
                path: path.to_str().unwrap().into(),
                name: "source".into(),
                branch: None,
                head: None,
                base_ref: None,
                is_main: true,
                locked: false,
                prunable: false,
                destination: None,
            }
        }

        fn profile(path: &Path) -> CheckProfile {
            CheckProfile {
                project_id: REPO_ID.into(),
                worktree: path.to_str().unwrap().into(),
                argv: vec!["/bin/sh".into(), "./checks/run.sh".into()],
            }
        }

        #[test]
        fn materializes_the_exact_commit_not_the_current_branch_or_working_files() {
            let (temp, source, sha) = fixture();
            let target = temp.path().join("snapshot");
            fs::create_dir(&target).unwrap();
            materialize(&source, &sha, &target).unwrap();
            assert_eq!(
                fs::read(target.join("exact-only")).unwrap(),
                b"approved revision\n"
            );
            assert_eq!(
                fs::read(target.join("index name.txt")).unwrap(),
                b"version one"
            );
            assert!(target.join(".gitattributes").is_file());
            assert_eq!(
                fs::metadata(target.join("checks/run.sh"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o700
            );
            assert!(!target.join(".git").exists());
            assert!(!target.join("untracked").exists());
            assert_eq!(
                fs::read(source.join("exact-only")).unwrap(),
                b"dirty worktree"
            );
        }

        #[test]
        fn refuses_missing_objects_and_tree_ids_without_snapshotting_another_version() {
            let (temp, source, sha) = fixture();
            let target = temp.path().join("snapshot");
            fs::create_dir(&target).unwrap();
            assert!(
                materialize(&source, &"0".repeat(40), &target)
                    .unwrap_err()
                    .contains("not available locally")
            );
            let hex_ref = "1".repeat(64);
            run_git(
                &source,
                &["update-ref", &format!("refs/heads/{hex_ref}"), "HEAD"],
            );
            assert!(
                materialize(&source, &hex_ref, &target)
                    .unwrap_err()
                    .contains("object format")
            );
            let tree = run_git(&source, &["rev-parse", &format!("{sha}^{{tree}}")]);
            assert!(
                materialize(&source, &tree, &target)
                    .unwrap_err()
                    .contains("not a commit")
            );
            assert_eq!(fs::read_dir(&target).unwrap().count(), 0);
        }

        #[test]
        fn profile_cannot_use_unregistered_or_remote_checkouts_or_symbolic_revisions() {
            let (temp, source, sha) = fixture();
            let valid = profile(&source);
            let registry = Registry(vec![registered(&source)]);
            assert!(
                super::super::run(&registry, &valid, "HEAD")
                    .unwrap_err()
                    .contains("full commit SHA")
            );
            let wrong_project = CheckProfile {
                project_id: "another project".into(),
                ..valid.clone()
            };
            assert!(
                super::super::run(&registry, &wrong_project, &sha)
                    .unwrap_err()
                    .contains("not registered")
            );
            let wrong_path = profile(temp.path());
            assert!(
                super::super::run(&registry, &wrong_path, &sha)
                    .unwrap_err()
                    .contains("exactly one registered checkout")
            );
            let remote = Registry(vec![WorktreeInfo {
                destination: Some(WorktreeDestination {
                    host_id: "ssh-west".into(),
                    label: "Remote".into(),
                    path: "/srv/project".into(),
                }),
                ..registered(&source)
            }]);
            assert!(
                super::super::run(&remote, &valid, &sha)
                    .unwrap_err()
                    .contains("exactly one registered checkout")
            );
        }

        #[test]
        fn only_plain_bounded_regular_tracked_files_are_materialized() {
            let oid = "1".repeat(40);
            let malformed = [
                format!("120000 blob {oid} 1\tout\0"),
                format!("160000 commit {oid} -\tsubmodule\0"),
                format!("100644 blob {oid} 1\t../outside\0"),
                format!("100644 blob {oid} 1\t.GIT/config\0"),
                format!("100644 blob {oid} {}\tlarge\0", MAX_FILE_BYTES + 1),
            ];
            for line in malformed {
                assert!(parse_tree(line.as_bytes(), oid.len()).is_err(), "{line:?}");
            }
            assert_eq!(
                bounded_text(&vec![255; MAX_TEXT_BYTES]).len(),
                MAX_TEXT_BYTES / 3 * 3
            );
        }

        #[test]
        fn git_preparation_is_time_bounded() {
            let result = capture(
                Command::new("/usr/bin/sleep").arg("5"),
                Instant::now() + Duration::from_millis(80),
                64,
            );
            assert!(result.unwrap_err().contains("timed out"));
        }

        #[test]
        fn actual_runner_uses_private_home_or_refuses_without_fallback() {
            let (_temp, source, sha) = fixture();
            let profile = profile(&source);
            let registry = Registry(vec![registered(&source)]);
            let result = super::super::run(&registry, &profile, &sha);
            match worktree_command::inspect() {
                Ok(()) => {
                    let result = result.unwrap();
                    assert_eq!(result.sha, sha);
                    assert_eq!(result.exit_code, Some(0));
                    assert!(result.passed);
                    assert_eq!(result.stdout, "verified\n");
                }
                Err(error) => {
                    assert_eq!(result.unwrap_err(), error);
                    eprintln!(
                        "Isolation unavailable; verified refusal at the actual trigger runner entry"
                    );
                }
            }
            assert_eq!(
                fs::read(source.join("exact-only")).unwrap(),
                b"dirty worktree"
            );
        }
    }
}

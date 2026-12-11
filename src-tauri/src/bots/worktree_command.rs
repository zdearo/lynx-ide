//! A bounded, offline command runner. It does not inherit host credentials or bind a host home.

use std::path::Path;
use std::process::Output;

const MAX_ARGS: usize = 40;
const MAX_ARG: usize = 4096;

pub fn validate_argv(argv: &[String]) -> Result<(), String> {
    let program = argv.first().map(String::as_str).unwrap_or_default();
    if program.is_empty()
        || program.starts_with('-')
        || argv.len() > MAX_ARGS
        || argv
            .iter()
            .any(|arg| arg.len() > MAX_ARG || arg.chars().any(char::is_control))
    {
        return Err(
            "Supply an executable and up to 39 literal arguments without control characters."
                .into(),
        );
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub fn inspect() -> Result<(), String> {
    Err(
        "Worktree command isolation requires Linux and Bubblewrap on the computer running Lynx."
            .into(),
    )
}

#[cfg(not(target_os = "linux"))]
pub fn run(_: &Path, _: &[String]) -> Result<Output, String> {
    inspect()?;
    Err(
        "Worktree command isolation requires Linux and Bubblewrap on the computer running Lynx."
            .into(),
    )
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::fs;
    use std::io::{self, Read};
    use std::os::linux::fs::MetadataExt;
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};

    const WRAPPER: &str = "/usr/bin/bwrap";
    const MAX_OUTPUT: u64 = 16 * 1024;
    const TIMEOUT: Duration = Duration::from_secs(60);
    const MAX_ENTRIES: usize = 150_000;

    fn command() -> Result<Command, String> {
        if !Path::new(WRAPPER).is_file() {
            return Err(
                "Bubblewrap (/usr/bin/bwrap) isn't installed; no command was started.".into(),
            );
        }
        let mut cmd = Command::new(WRAPPER);
        cmd.current_dir("/").env_clear().args([
            "--unshare-all",
            "--unshare-user",
            "--disable-userns",
            "--die-with-parent",
            "--new-session",
            "--cap-drop",
            "ALL",
            "--ro-bind",
            "/usr",
            "/usr",
            "--proc",
            "/proc",
            "--dev",
            "/dev",
            "--tmpfs",
            "/tmp",
            "--dir",
            "/tmp/home",
            "--dir",
            "/work",
            "--clearenv",
            "--setenv",
            "PATH",
            "/usr/bin:/bin",
            "--setenv",
            "HOME",
            "/tmp/home",
            "--setenv",
            "TMPDIR",
            "/tmp",
            "--setenv",
            "LANG",
            "C.UTF-8",
        ]);
        for system in ["/bin", "/sbin", "/lib", "/lib32", "/lib64"] {
            let p = Path::new(system);
            if let Ok(target) = p.read_link() {
                cmd.arg("--symlink").arg(target).arg(system);
            } else if p.is_dir() {
                cmd.args(["--ro-bind", system, system]);
            }
        }
        Ok(cmd)
    }

    pub fn inspect() -> Result<(), String> {
        let status = read_output(
            command()?.args(["--", "/usr/bin/true"]),
            Duration::from_secs(3),
        )?;
        if !status.status.success() {
            return Err(
                "The operating system refused isolated namespaces. No fallback to host access."
                    .into(),
            );
        }
        Ok(())
    }

    pub fn run(worktree: &Path, argv: &[String]) -> Result<Output, String> {
        validate_argv(argv)?;
        let real = worktree
            .canonicalize()
            .map_err(|_| "The registered worktree no longer exists.")?;
        if real != worktree || !real.is_dir() || real.parent().is_none() {
            return Err(
                "The registered worktree must still be the original, exact directory.".into(),
            );
        }
        verify_tree(&real)?;
        inspect()?;
        let mut cmd = command()?;
        cmd.arg("--bind")
            .arg(&real)
            .args(["/work", "--chdir", "/work", "--"]);
        cmd.args(argv);
        read_output(&mut cmd, TIMEOUT)
    }

    // No duplicated writable host inodes or nested bind mounts enter the namespace.
    // Ordinary symbolic links are resolved by the child namespace, where host paths do not exist.
    fn verify_tree(root: &Path) -> Result<(), String> {
        let mounts = fs::read_to_string("/proc/self/mountinfo")
            .map_err(|_| "Cannot verify the host mount boundaries.")?;
        for line in mounts.lines() {
            let Some(mount) = line.split_whitespace().nth(4) else {
                continue;
            };
            let path = mount
                .replace("\\040", " ")
                .replace("\\011", "\t")
                .replace("\\012", "\n")
                .replace("\\134", "\\");
            let path = Path::new(&path);
            if path != root && path.starts_with(root) {
                return Err(
                    "The worktree contains another mount, which cannot enter the sandbox.".into(),
                );
            }
        }
        let safe_err = |_| "Could not verify the worktree contents.".to_owned();
        let mut pending = vec![root.to_path_buf()];
        let mut seen = 0;
        // (device, inode) -> (links counted inside the tree, link count on disk).
        let mut links: std::collections::HashMap<(u64, u64), (u64, u64)> =
            std::collections::HashMap::new();
        while let Some(dir) = pending.pop() {
            for entry in fs::read_dir(&dir).map_err(safe_err)? {
                let entry = entry.map_err(safe_err)?;
                // `.git` is the host's own metadata (a local clone hard-links its objects
                // there): it never enters the namespace as work, so it costs no budget.
                if dir.as_path() == root && entry.file_name() == ".git" {
                    continue;
                }
                seen += 1;
                if seen > MAX_ENTRIES {
                    return Err(
                        "The worktree is too large to validate for isolated commands.".into(),
                    );
                }
                let meta = fs::symlink_metadata(entry.path()).map_err(safe_err)?;
                if meta.is_dir() {
                    pending.push(entry.path());
                } else if !meta.file_type().is_symlink() {
                    if !meta.is_file() {
                        return Err(
                            "The worktree contains a special file; no command was started.".into(),
                        );
                    }
                    let counted = links
                        .entry((meta.st_dev(), meta.st_ino()))
                        .or_insert((0, meta.st_nlink()));
                    counted.0 += 1;
                }
            }
        }
        // A hard link is safe only when every link is inside the tree: an outside link
        // would let the sandboxed command write a host file through the shared inode.
        if links
            .values()
            .any(|(inside, total)| *total > 1 && inside < total)
        {
            return Err(
                "The worktree contains a hard link to a file outside it; no command was started."
                    .into(),
            );
        }
        Ok(())
    }

    fn read_output(cmd: &mut Command, timeout: Duration) -> Result<Output, String> {
        let mut child = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("Could not start the isolated command: {error}"))?;
        fn bounded(mut pipe: impl Read) -> Vec<u8> {
            let mut prefix = Vec::new();
            let _ = pipe.by_ref().take(MAX_OUTPUT).read_to_end(&mut prefix);
            let _ = io::copy(&mut pipe, &mut io::sink());
            prefix
        }
        let out = child
            .stdout
            .take()
            .map(|pipe| thread::spawn(move || bounded(pipe)));
        let err = child
            .stderr
            .take()
            .map(|pipe| thread::spawn(move || bounded(pipe)));
        let started = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if started.elapsed() < timeout => thread::sleep(Duration::from_millis(25)),
                Ok(None) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(
                        "The isolated command reached its time limit and was stopped.".into(),
                    );
                }
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("Could not monitor the isolated command: {error}"));
                }
            }
        };
        let finish = |pipe: Option<thread::JoinHandle<Vec<u8>>>| {
            pipe.and_then(|t| t.join().ok()).unwrap_or_default()
        };
        Ok(Output {
            status,
            stdout: finish(out),
            stderr: finish(err),
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn external_hardlink_is_refused_before_launch() {
            let root = tempfile::tempdir().unwrap();
            let working = root.path().join("work");
            fs::create_dir(&working).unwrap();
            let host = root.path().join("host-secret");
            fs::write(&host, "not shared").unwrap();
            fs::hard_link(host, working.join("hard-link")).unwrap();
            assert!(verify_tree(&working).unwrap_err().contains("hard link"));
        }

        #[test]
        fn real_namespace_isolates_symlinks_and_drops_host_environment_when_supported() {
            let supported = inspect().is_ok();
            let root = tempfile::tempdir().unwrap();
            let working = root.path().join("work");
            fs::create_dir(&working).unwrap();
            let host = root.path().join("host-secret");
            fs::write(&host, "not shared").unwrap();
            std::os::unix::fs::symlink(&host, working.join("outside")).unwrap();
            let output = run(
                &working.canonicalize().unwrap(),
                &[
                    "sh".into(),
                    "-c".into(),
                    "test ! -r outside && test \"$HOME\" = /tmp/home && echo success > marker"
                        .into(),
                ],
            );
            if !supported {
                assert!(
                    output.is_err(),
                    "a failed namespace cannot fall back to a normal shell"
                );
                assert!(!working.join("marker").exists());
                eprintln!(
                    "Bubblewrap namespaces unavailable: verified refusal without worktree changes"
                );
                return;
            }
            let output = output.unwrap();
            assert!(output.status.success(), "{:?}", output.stderr);
            assert_eq!(
                fs::read_to_string(working.join("marker")).unwrap(),
                "success\n"
            );
            assert_eq!(fs::read_to_string(host).unwrap(), "not shared");
        }
    }
}

#[cfg(target_os = "linux")]
pub use linux::{inspect, run};

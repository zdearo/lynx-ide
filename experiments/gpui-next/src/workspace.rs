//! Read-only Git/worktree and bounded file access for the native workbench.
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::BTreeSet,
    fs::File,
    io::Read,
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

pub const MAX_FILES: usize = 4_000;
pub const MAX_TEXT_BYTES: usize = 256 * 1024;
const MAX_GIT_BYTES: usize = 4 * 1024 * 1024;
const GIT_TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Debug, Clone)]
pub struct Repository {
    pub root: PathBuf,
    pub name: String,
    pub worktrees: Vec<Worktree>,
}

#[derive(Debug, Clone)]
pub struct Worktree {
    pub path: PathBuf,
    pub branch: String,
    pub main: bool,
}

#[derive(Debug, Clone)]
pub struct Change {
    pub path: PathBuf,
    pub index: char,
    pub working: char,
}

#[derive(Debug, Clone, Default)]
pub struct WorktreeFiles {
    pub files: Vec<PathBuf>,
    pub changes: Vec<Change>,
    pub truncated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffSide {
    Working,
    Staged,
}

impl Repository {
    pub fn open(path: &Path) -> Result<Self> {
        let path = path.canonicalize().context("resolve project path")?;
        let bytes = git(
            &path,
            &["rev-parse", "--path-format=absolute", "--show-toplevel"],
            None,
        )?;
        let root = PathBuf::from(str::from_utf8(&bytes)?.trim_end_matches(['\r', '\n']))
            .canonicalize()
            .context("resolve Git root")?;
        let listing = git(&root, &["worktree", "list", "--porcelain", "-z"], None)?;
        let worktrees = parse_worktrees(&listing);
        ensure!(
            !worktrees.is_empty(),
            "Git returned no accessible worktrees"
        );
        let project_root = worktrees
            .first()
            .map_or(root, |worktree| worktree.path.clone());
        let name = project_root.file_name().map_or_else(
            || project_root.display().to_string(),
            |basename| basename.to_string_lossy().into_owned(),
        );
        Ok(Self {
            root: project_root,
            name,
            worktrees,
        })
    }
}

impl WorktreeFiles {
    pub fn read(root: &Path) -> Result<Self> {
        let listed = git(
            root,
            &[
                "ls-files",
                "-z",
                "--cached",
                "--others",
                "--exclude-standard",
            ],
            None,
        )?;
        let mut seen = BTreeSet::new();
        for entry in listed.split(|byte| *byte == 0) {
            if let Some(path) = parse_path(entry) {
                seen.insert(path);
            }
            // Bound both the list and its allocations. Keep Git's stable order before sorting.
            if seen.len() > MAX_FILES {
                break;
            }
        }
        let truncated = seen.len() > MAX_FILES;
        let status = git(
            root,
            &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
            None,
        )?;
        Ok(Self {
            files: seen.into_iter().take(MAX_FILES).collect(),
            changes: parse_status(&status),
            truncated,
        })
    }
}

pub fn read_text(root: &Path, relative: &Path) -> Result<String> {
    let absolute = checked_path(root, relative)?;
    let file = File::open(absolute).context("open worktree file")?;
    let mut bytes = Vec::new();
    file.take((MAX_TEXT_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= MAX_TEXT_BYTES,
        "File exceeds the 256 KiB preview limit"
    );
    ensure!(!bytes.contains(&0), "Binary files cannot be previewed");
    String::from_utf8(bytes).context("File is not UTF-8")
}

pub fn checked_path(root: &Path, relative: &Path) -> Result<PathBuf> {
    ensure!(
        valid_relative(relative),
        "Path is not a worktree-relative file"
    );
    let root = root.canonicalize().context("resolve worktree")?;
    let path = root.join(relative).canonicalize().context("resolve file")?;
    ensure!(
        path.starts_with(&root) && path.is_file(),
        "Path leaves the worktree or is not a regular file"
    );
    ensure!(
        path.strip_prefix(&root).is_ok_and(valid_relative),
        "Git administrative data is not a workspace file"
    );
    Ok(path)
}

pub fn read_diff(root: &Path, relative: &Path, side: DiffSide) -> Result<String> {
    ensure!(
        valid_relative(relative),
        "Path is not a worktree-relative file"
    );
    let mut args = vec!["diff", "--no-ext-diff", "--no-textconv", "--no-color"];
    if side == DiffSide::Staged {
        args.push("--cached");
    }
    // A literal path means names containing '[' or '*' are not interpreted as pathspecs.
    args.push("--");
    let bytes = git(root, &args, Some(relative))?;
    let clipped = bytes.len() > MAX_TEXT_BYTES;
    let mut output =
        String::from_utf8_lossy(&bytes[..bytes.len().min(MAX_TEXT_BYTES)]).into_owned();
    if clipped {
        output.push_str("\n\n[Diff truncated at 256 KiB]");
    }
    Ok(output)
}

fn parse_worktrees(bytes: &[u8]) -> Vec<Worktree> {
    let mut result = Vec::new();
    let mut candidate: Option<Worktree> = None;
    for field in bytes.split(|byte| *byte == 0) {
        if field.is_empty() {
            if let Some(candidate) = candidate.take() {
                result.push(candidate);
            }
        } else if let Some(path) = field.strip_prefix(b"worktree ") {
            if let Ok(text) = str::from_utf8(path)
                && let Ok(path) = Path::new(text).canonicalize()
            {
                candidate = Some(Worktree {
                    path,
                    branch: "Detached HEAD".into(),
                    main: result.is_empty(),
                });
            }
        } else if let Some(branch) = field.strip_prefix(b"branch refs/heads/")
            && let Some(entry) = candidate.as_mut()
        {
            entry.branch = String::from_utf8_lossy(branch).into_owned();
        }
    }
    if let Some(candidate) = candidate {
        result.push(candidate);
    }
    result
}

fn parse_status(bytes: &[u8]) -> Vec<Change> {
    let mut entries = bytes.split(|byte| *byte == 0);
    let mut changes = Vec::new();
    while let Some(entry) = entries.next() {
        if entry.len() < 4 || entry[2] != b' ' {
            continue;
        }
        let index = char::from(entry[0]);
        let working = char::from(entry[1]);
        if matches!(index, 'R' | 'C') || matches!(working, 'R' | 'C') {
            let _ = entries.next();
        }
        if let Some(path) = parse_path(&entry[3..]) {
            changes.push(Change {
                path,
                index,
                working,
            });
        }
        if changes.len() == MAX_FILES {
            break;
        }
    }
    changes
}

fn parse_path(bytes: &[u8]) -> Option<PathBuf> {
    let path = PathBuf::from(str::from_utf8(bytes).ok()?);
    valid_relative(&path).then_some(path)
}

fn valid_relative(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && path.components().all(
            |part| matches!(part, Component::Normal(name) if !name.eq_ignore_ascii_case(".git")),
        )
}

/// A bounded child; stdout and stderr are independently drained. No command is sent through a shell.
fn git(root: &Path, args: &[&str], path: Option<&Path>) -> Result<Vec<u8>> {
    let mut overrides = vec![
        ("core.fsmonitor".to_owned(), "false"),
        ("submodule.recurse".to_owned(), "false"),
    ];
    if matches!(args.first(), Some(&("diff" | "status"))) {
        // Even read-only diff/status can run active clean or process filters from Git config.
        // The Files panel is a raw worktree view: turn off configured filter executables.
        let filter_keys = bounded_git(
            root,
            &[
                "config",
                "--null",
                "--name-only",
                "--get-regexp",
                r"^filter\..*\.(clean|smudge|process|required)$",
            ],
            None,
            &overrides,
            true,
        )?;
        let keys = filter_keys
            .split(|byte| *byte == 0)
            .filter(|key| !key.is_empty());
        for key in keys.collect::<BTreeSet<_>>() {
            ensure!(
                overrides.len() < 256,
                "Too many Git filters for a safe workspace scan"
            );
            let key = str::from_utf8(key).context("Git filter key is not UTF-8")?;
            let value = if key.ends_with(".required") {
                "false"
            } else {
                ""
            };
            overrides.push((key.to_owned(), value));
        }
    }
    bounded_git(root, args, path, &overrides, false)
}

fn bounded_git(
    root: &Path,
    args: &[&str],
    path: Option<&Path>,
    overrides: &[(String, &str)],
    no_match_ok: bool,
) -> Result<Vec<u8>> {
    let mut command = Command::new("git");
    command
        .current_dir(root)
        .arg("--no-pager")
        .arg("--literal-pathspecs")
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_CONFIG_PARAMETERS")
        .env("GIT_CONFIG_COUNT", overrides.len().to_string())
        .env("GIT_NO_LAZY_FETCH", "1")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_EXTERNAL_DIFF")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (index, (key, value)) in overrides.iter().enumerate() {
        command
            .env(format!("GIT_CONFIG_KEY_{index}"), key)
            .env(format!("GIT_CONFIG_VALUE_{index}"), value);
    }
    if let Some(path) = path {
        command.arg(path);
    }
    let mut child = command.spawn().context("start Git")?;
    let stdout = collect(
        child.stdout.take().context("Git stdout missing")?,
        MAX_GIT_BYTES,
    );
    let stderr = collect(child.stderr.take().context("Git stderr missing")?, 8_192);
    let deadline = Instant::now() + GIT_TIMEOUT;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!("Git request timed out");
        }
        thread::sleep(Duration::from_millis(8));
    };
    let (out, capped) =
        stdout.recv_timeout(deadline.saturating_duration_since(Instant::now()))??;
    let (err, _) = stderr.recv_timeout(deadline.saturating_duration_since(Instant::now()))??;
    ensure!(!capped, "Git result exceeds the 4 MiB safety limit");
    if !status.success() && !(no_match_ok && status.code() == Some(1)) {
        bail!("Git: {}", String::from_utf8_lossy(&err).trim());
    }
    Ok(out)
}

fn collect(
    reader: impl Read + Send + 'static,
    limit: usize,
) -> mpsc::Receiver<Result<(Vec<u8>, bool)>> {
    let (sender, receiver) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let result = (|| {
            let mut output = Vec::new();
            reader.take((limit + 1) as u64).read_to_end(&mut output)?;
            let capped = output.len() > limit;
            output.truncate(limit);
            Ok((output, capped))
        })();
        let _ = sender.send(result);
    });
    receiver
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn reads_a_real_worktree_file_and_distinguishes_staged_from_unstaged() -> Result<()> {
        let repo = tempfile::tempdir()?;
        let root = repo.path();
        git(root, &["init", "-b", "main"], None)?;
        fs::write(root.join(".gitignore"), "ignored.log\n")?;
        fs::write(root.join("file [1].txt"), "staged\n")?;
        fs::write(root.join("ignored.log"), "do not list\n")?;
        git(root, &["add", "--", "file [1].txt"], None)?;
        fs::write(root.join("file [1].txt"), "working\n")?;
        let repository = Repository::open(root)?;
        assert_eq!(repository.worktrees[0].branch, "main");
        let files = WorktreeFiles::read(root)?;
        assert!(!files.files.contains(&PathBuf::from("ignored.log")));
        let file = Path::new("file [1].txt");
        let change = files
            .changes
            .iter()
            .find(|entry| entry.path == file)
            .context("status")?;
        assert_eq!((change.index, change.working), ('A', 'M'));
        assert_eq!(read_text(root, file)?, "working\n");
        assert!(read_diff(root, file, DiffSide::Staged)?.contains("+staged"));
        assert!(read_diff(root, file, DiffSide::Working)?.contains("+working"));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn status_and_diff_do_not_start_project_configured_scripts() -> Result<()> {
        let repo = tempfile::tempdir()?;
        let root = repo.path();
        git(root, &["init", "-b", "main"], None)?;
        fs::write(root.join("file.txt"), "original\n")?;
        fs::write(
            root.join(".gitattributes"),
            "*.txt filter=marker diff=marker\n",
        )?;
        git(root, &["add", "--", "file.txt", ".gitattributes"], None)?;
        fs::write(root.join("file.txt"), "changed in worktree\n")?;
        git(
            root,
            &["config", "filter.marker.clean", "touch filter-ran; cat"],
            None,
        )?;
        git(root, &["config", "filter.marker.required", "true"], None)?;
        git(
            root,
            &["config", "diff.marker.textconv", "touch textconv-ran"],
            None,
        )?;
        git(
            root,
            &["config", "diff.marker.command", "touch ext-diff-ran"],
            None,
        )?;
        let hook = root.join("fake-fsmonitor");
        fs::write(&hook, "#!/bin/sh\ntouch fsmonitor-ran\n")?;
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&hook, fs::Permissions::from_mode(0o755))?;
        }
        git(
            root,
            &[
                "config",
                "core.fsmonitor",
                hook.to_str().context("non-UTF8 fixture path")?,
            ],
            None,
        )?;
        let config_path = root.join(".git/config");
        let config_before = fs::read(&config_path)?;
        assert!(!WorktreeFiles::read(root)?.changes.is_empty());
        assert!(
            read_diff(root, Path::new("file.txt"), DiffSide::Working)?
                .contains("+changed in worktree")
        );
        assert!(!root.join("filter-ran").exists());
        assert!(!root.join("fsmonitor-ran").exists());
        assert!(!root.join("textconv-ran").exists());
        assert!(!root.join("ext-diff-ran").exists());
        assert_eq!(fs::read(config_path)?, config_before);
        Ok(())
    }

    #[test]
    fn renames_do_not_treat_the_old_path_as_another_status_entry() {
        let changes = parse_status(b"R  newer.txt\0 M leading-space-old-name\0?? actual.txt\0");
        assert_eq!(changes.len(), 2);
        assert_eq!(changes[0].path, Path::new("newer.txt"));
        assert_eq!(changes[1].path, Path::new("actual.txt"));
    }

    #[test]
    fn administrative_paths_traversal_and_binary_are_rejected() -> Result<()> {
        let root = tempfile::tempdir()?;
        fs::create_dir(root.path().join(".git"))?;
        fs::write(root.path().join(".git/config"), "hidden")?;
        fs::write(root.path().join("binary.dat"), [0, 1, 2])?;
        assert!(read_text(root.path(), Path::new(".git/config")).is_err());
        assert!(read_text(root.path(), Path::new("../data.txt")).is_err());
        assert!(read_text(root.path(), Path::new("binary.dat")).is_err());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_leaving_the_worktree_are_rejected() -> Result<()> {
        let root = tempfile::tempdir()?;
        let outside = tempfile::tempdir()?;
        fs::write(outside.path().join("private"), "not part of workspace")?;
        std::os::unix::fs::symlink(outside.path().join("private"), root.path().join("alias"))?;
        assert!(read_text(root.path(), Path::new("alias")).is_err());
        Ok(())
    }
}

use std::fs::{self, File};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use lynx_core::git::git_command::{GitCommand, GitError, git};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::rpc::{RemoteCheckout, validate_origin};

#[derive(Debug, thiserror::Error)]
pub(crate) enum CheckoutError {
    #[error("{0}")]
    Refused(&'static str),
    #[error(transparent)]
    Git(#[from] GitError),
    #[error("remote checkout I/O: {0}")]
    Io(#[from] io::Error),
    #[error("remote checkout record: {0}")]
    Json(#[from] serde_json::Error),
}

fn absolute(value: &str) -> Result<&Path, CheckoutError> {
    if !value.starts_with('/')
        || value.starts_with("//")
        || value.len() > 4096
        || value.contains('\0')
    {
        return Err(CheckoutError::Refused(
            "Choose an absolute path on the remote host.",
        ));
    }
    Ok(Path::new(value))
}

fn utf8(path: &Path) -> Result<String, CheckoutError> {
    path.to_str()
        .map(str::to_owned)
        .ok_or(CheckoutError::Refused("This remote path is not UTF-8."))
}

fn metadata_git(root: &Path) -> GitCommand<'_> {
    git(root)
        .args(["-c", "core.fsmonitor=false"])
        .timeout(Duration::from_secs(12))
}

fn identity(path: &Path) -> Result<(PathBuf, String), CheckoutError> {
    if metadata_git(path)
        .args(["rev-parse", "--show-toplevel"])
        .run()?
        != utf8(path)?
    {
        return Err(CheckoutError::Refused(
            "Choose the root of a Git checkout, not a subdirectory.",
        ));
    }
    // Relative to cwd on Git 2.25 when the common directory is inside the checkout.
    let common = metadata_git(path)
        .args(["rev-parse", "--git-common-dir"])
        .run()?;
    let common = path.join(common).canonicalize()?;
    let metadata = fs::metadata(&common)?;
    if !metadata.is_dir() {
        return Err(CheckoutError::Refused(
            "The Git common directory is no longer a directory.",
        ));
    }
    Ok((common, format!("{}:{}", metadata.dev(), metadata.ino())))
}

pub(crate) fn inspect(path: &str) -> Result<RemoteCheckout, CheckoutError> {
    let path = absolute(path)?.canonicalize()?;
    let (common, git_identity) = identity(&path)?;
    let branch = optional_git(&path, &["symbolic-ref", "--quiet", "--short", "HEAD"])?;
    let head =
        optional_git(&path, &["rev-parse", "--verify", "--quiet", "HEAD"])?.unwrap_or_default();
    Ok(RemoteCheckout {
        path: utf8(&path)?,
        git_common_dir: utf8(&common)?,
        git_identity,
        branch,
        head,
    })
}

fn optional_git(root: &Path, args: &[&str]) -> Result<Option<String>, CheckoutError> {
    match metadata_git(root).args(args).run() {
        Ok(value) => Ok(Some(value)),
        Err(GitError::Failed { stderr, .. }) if stderr.is_empty() => Ok(None),
        Err(error) => Err(error.into()),
    }
}

pub(crate) fn bound(checkout: &RemoteCheckout) -> Result<&Path, CheckoutError> {
    let root = absolute(&checkout.path)?;
    if root.canonicalize()? == root {
        let (common, identity) = identity(root)?;
        if common == absolute(&checkout.git_common_dir)? && identity == checkout.git_identity {
            return Ok(root);
        }
    }
    Err(CheckoutError::Refused(
        "This worktree no longer belongs to the registered remote checkout.",
    ))
}

fn branch_name(root: &Path, branch: &str) -> Result<(), CheckoutError> {
    if branch.is_empty()
        || branch.len() > 256
        || branch.starts_with('-')
        || branch == "HEAD"
        || metadata_git(root)
            .args(["check-ref-format", &format!("refs/heads/{branch}")])
            .run()
            .is_err()
    {
        return Err(CheckoutError::Refused("Choose a valid named Git branch."));
    }
    Ok(())
}

pub(crate) fn worktree_git_options(root: &Path) -> Result<Vec<String>, CheckoutError> {
    let mut options = [
        "-c",
        "core.hooksPath=/dev/null",
        "-c",
        "core.fsmonitor=false",
    ]
    .map(str::to_owned)
    .to_vec();
    let keys = match metadata_git(root)
        .args([
            "config",
            "--null",
            "--name-only",
            "--get-regexp",
            r"^filter\..*\.(clean|smudge|process|required)$",
        ])
        .run()
    {
        Ok(keys) => keys,
        Err(GitError::Failed { stderr, .. }) if stderr.is_empty() => String::new(),
        Err(error) => return Err(error.into()),
    };
    for key in keys.split_terminator('\0') {
        let value = if key.ends_with(".required") {
            "false"
        } else {
            ""
        };
        options.extend(["-c".to_owned(), format!("{key}={value}")]);
    }
    Ok(options)
}

fn worktree_git(root: &Path) -> Result<GitCommand<'_>, CheckoutError> {
    Ok(git(root)
        .args(worktree_git_options(root)?)
        .timeout(Duration::from_secs(35)))
}

pub(crate) fn create(
    root: &Path,
    path: &str,
    branch: &str,
) -> Result<RemoteCheckout, CheckoutError> {
    branch_name(root, branch)?;
    let path = absolute(path)?;
    let name = path
        .file_name()
        .ok_or(CheckoutError::Refused("Choose a new worktree directory."))?;
    let parent = path
        .parent()
        .ok_or(CheckoutError::Refused(
            "Choose a worktree with a parent directory.",
        ))?
        .canonicalize()?;
    let path = parent.join(name);
    if path.starts_with(root)
        || path
            .components()
            .any(|component| component.as_os_str() == ".git")
        || path.symlink_metadata().is_ok()
    {
        return Err(CheckoutError::Refused(
            "Choose a new directory outside the current worktree.",
        ));
    }
    worktree_git(root)?
        .args(["worktree", "add", "-b", branch, "--"])
        .arg(&path)
        .arg("HEAD")
        .run()?;
    inspect(&utf8(&path)?)
}

fn digest(value: &str) -> String {
    format!("{:x}", Sha256::digest(value.as_bytes()))
}

fn private_directory(parent: &Path, name: &str) -> Result<PathBuf, CheckoutError> {
    let path = parent.join(name);
    match fs::DirBuilder::new().mode(0o700).create(&path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error.into()),
    }
    let metadata = path.symlink_metadata()?;
    if !metadata.is_dir()
        || metadata.uid() != rustix::process::geteuid().as_raw()
        || metadata.mode() & 0o022 != 0
    {
        return Err(CheckoutError::Refused(
            "The managed Lynx directory must be private to your remote account.",
        ));
    }
    Ok(path)
}

fn network(root: &Path) -> GitCommand<'_> {
    git(root).args([
        "-c", "protocol.allow=never",
        "-c", "protocol.https.allow=always",
        "-c", "protocol.ssh.allow=always",
        "-c", "http.followRedirects=false",
        "-c", "http.sslVerify=true",
        "-c", "submodule.recurse=false",
        "-c", "core.hooksPath=/dev/null",
        "-c", "core.sshCommand=ssh -oBatchMode=yes -oStrictHostKeyChecking=yes -oClearAllForwardings=yes -oForwardAgent=no -oForwardX11=no -oGSSAPIDelegateCredentials=no -oPermitLocalCommand=no -oControlMaster=no -oControlPath=none",
    ]).timeout(Duration::from_secs(65))
}

const NETWORK_ERROR: CheckoutError = CheckoutError::Refused(
    "The SSH host could not read the Git origin. Check repository access and trusted SSH keys on that host.",
);

#[derive(Deserialize, Serialize, PartialEq, Eq)]
struct Intent<'a> {
    branch: Option<&'a str>,
    base: Option<&'a str>,
    commit: Option<&'a str>,
}

pub(crate) fn acquire(
    origin: &str,
    base: Option<&str>,
    exact: Option<&str>,
    branch: Option<&str>,
) -> Result<RemoteCheckout, CheckoutError> {
    validate_origin(origin).map_err(|_| {
        CheckoutError::Refused(
            "Choose a direct HTTPS or SSH Git origin without embedded credentials.",
        )
    })?;
    let home = std::env::var_os("HOME")
        .filter(|home| Path::new(home).is_absolute())
        .ok_or(CheckoutError::Refused(
            "The SSH account does not have a usable home directory.",
        ))?;
    let home = PathBuf::from(home).canonicalize()?;
    let managed = private_directory(&home, ".lynx-remote-workspaces")?;
    // Keep the existing cache names so imported checkouts and retried acquisitions agree.
    let label = origin
        .trim_end_matches('/')
        .rsplit(['/', ':'])
        .next()
        .unwrap_or("project");
    let label = label
        .strip_suffix(".git")
        .filter(|name| !name.is_empty())
        .unwrap_or(label);
    let workspace = private_directory(
        &managed,
        &format!("{}-{}", slug(label), &digest(origin)[..24]),
    )?;
    let lock = File::open(&workspace)?;
    rustix::fs::flock(&lock, rustix::fs::FlockOperation::NonBlockingLockExclusive).map_err(
        |_| {
            CheckoutError::Refused(
                "Another checkout is being prepared on this host. Try again shortly.",
            )
        },
    )?;

    for name in [base, branch].into_iter().flatten() {
        branch_name(&workspace, name)?;
    }
    let intent = Intent {
        branch,
        base,
        commit: exact,
    };
    let leaf = branch.map_or_else(
        || "project".to_owned(),
        |name| format!("work-{}", slug(name)),
    );
    let target = private_directory(&workspace, "worktrees")?.join(&leaf);
    let marker = workspace.join(format!("{leaf}.json"));
    let repo = workspace.join("repo.git");
    if target.symlink_metadata().is_ok() {
        validate_repository(&repo, origin)?;
        if !read_intent(&marker, &intent)? {
            return Err(CheckoutError::Refused(
                "This branch already has a remote worktree prepared from another base.",
            ));
        }
        let checkout = inspect(&utf8(&target)?)?;
        if checkout.path == utf8(&target)?
            && checkout.git_common_dir == utf8(&repo)?
            && branch.is_none_or(|branch| checkout.branch.as_deref() == Some(branch))
        {
            return Ok(checkout);
        }
        return Err(CheckoutError::Refused(
            "The managed worktree path already belongs to another checkout.",
        ));
    }

    let requested = base.map_or_else(|| "HEAD".to_owned(), |name| format!("refs/heads/{name}"));
    let probe = tempfile::tempdir_in(&workspace)?;
    let output = network(probe.path())
        .arg(format!("--git-dir={}/isolated.git", utf8(probe.path())?))
        .args(["ls-remote", "--symref", "--", origin, &requested])
        .run()
        .map_err(|_| NETWORK_ERROR)?;
    let mut published = requested.as_str();
    let mut hash = "";
    for (value, name) in output.lines().filter_map(|line| line.split_once('\t')) {
        if name == requested {
            if let Some(reference) = value.strip_prefix("ref: ") {
                published = reference;
            } else if valid_hash(value) {
                hash = value;
            }
        }
    }
    let published_name = published
        .strip_prefix("refs/heads/")
        .filter(|_| !hash.is_empty())
        .ok_or(CheckoutError::Refused(
            "Choose a branch published on origin.",
        ))?;
    branch_name(&workspace, published_name)?;

    if !repo.try_exists()? {
        let temporary = tempfile::tempdir_in(&workspace)?;
        let pending = temporary.path().join("repo.git");
        let mut init =
            metadata_git(temporary.path()).args(["init", "--bare", "--template=", "--quiet"]);
        if hash.len() == 64 {
            init = init.arg("--object-format=sha256");
        }
        init.arg(&pending).run()?;
        metadata_git(&pending)
            .args(["config", "--local", "remote.origin.url", origin])
            .run()?;
        metadata_git(&pending)
            .args([
                "config",
                "--local",
                "remote.origin.fetch",
                "+refs/heads/*:refs/remotes/origin/*",
            ])
            .run()?;
        fs::rename(&pending, &repo)?;
    }
    validate_repository(&repo, origin)?;
    let tracking = format!("refs/remotes/origin/{published_name}");
    let refspec = format!("+{published}:{tracking}");
    network(&repo)
        .args([
            "fetch",
            "--quiet",
            "--no-tags",
            "--no-recurse-submodules",
            "--no-write-fetch-head",
            "--",
            origin,
            &refspec,
        ])
        .run()
        .map_err(|_| NETWORK_ERROR)?;
    let tip = metadata_git(&repo)
        .args(["rev-parse", "--verify", &format!("{tracking}^{{commit}}")])
        .run()?;
    let start = if let Some(exact) = exact {
        if !valid_hash(exact)
            || metadata_git(&repo)
                .args(["merge-base", exact, &tip])
                .run()
                .ok()
                .as_deref()
                != Some(exact)
        {
            return Err(CheckoutError::Refused(
                "The selected local branch has commits not published on origin. Publish them or choose the origin branch.",
            ));
        }
        exact
    } else {
        &tip
    };

    let pending = tempfile::NamedTempFile::new_in(&workspace)?;
    serde_json::to_writer(
        pending.as_file(),
        &serde_json::json!({
            "operation": if branch.is_none() { "cloneProject" } else { "bootstrapWorktree" },
            "branch": branch, "base": base, "commit": exact
        }),
    )?;
    pending.as_file().sync_all()?;
    pending.persist(&marker).map_err(|err| err.error)?;
    let name = branch.unwrap_or(published_name);
    if branch.is_none() {
        metadata_git(&repo)
            .args([
                "config",
                "--local",
                &format!("branch.{name}.remote"),
                "origin",
            ])
            .run()?;
        metadata_git(&repo)
            .args([
                "config",
                "--local",
                &format!("branch.{name}.merge"),
                published,
            ])
            .run()?;
        metadata_git(&repo)
            .args(["symbolic-ref", "refs/remotes/origin/HEAD", &tracking])
            .run()?;
    }
    worktree_git(&repo)?
        .args(["worktree", "add", "--no-track", "-b", name, "--"])
        .arg(&target)
        .arg(start)
        .run()?;
    inspect(&utf8(&target)?)
}

fn validate_repository(repo: &Path, origin: &str) -> Result<(), CheckoutError> {
    if !repo.symlink_metadata()?.is_dir()
        || !repo.join("config").symlink_metadata()?.is_file()
        || !repo.join("HEAD").symlink_metadata()?.is_file()
        || !repo.join("objects").symlink_metadata()?.is_dir()
        || !repo.join("objects/info").symlink_metadata()?.is_dir()
        || ["alternates", "http-alternates"].into_iter().any(|name| {
            repo.join("objects/info")
                .join(name)
                .symlink_metadata()
                .is_ok()
        })
    {
        return Err(CheckoutError::Refused(
            "The managed Git repository metadata changed.",
        ));
    }
    if metadata_git(repo)
        .args([
            "config",
            "--no-includes",
            "--local",
            "--get",
            "remote.origin.url",
        ])
        .run()?
        != origin
    {
        return Err(CheckoutError::Refused(
            "The managed repository no longer belongs to the configured Git origin.",
        ));
    }
    let config = metadata_git(repo)
        .args(["config", "--no-includes", "--null", "--file"])
        .arg(repo.join("config"))
        .arg("--list")
        .run()?;
    let mut seen = std::collections::HashSet::new();
    for entry in config.split_terminator('\0') {
        let Some((key, value)) = entry.split_once('\n') else {
            return Err(CheckoutError::Refused(
                "The managed Git configuration changed.",
            ));
        };
        let permitted = match key {
            "core.bare" => value == "true",
            "core.filemode" | "core.logallrefupdates" => matches!(value, "true" | "false"),
            "core.repositoryformatversion" => matches!(value, "0" | "1"),
            "extensions.objectformat" => value == "sha256",
            "remote.origin.url" => value == origin,
            "remote.origin.fetch" => value == "+refs/heads/*:refs/remotes/origin/*",
            _ => key
                .strip_prefix("branch.")
                .and_then(|key| key.rsplit_once('.'))
                .is_some_and(|(branch, setting)| match setting {
                    "remote" => value == "origin",
                    "merge" => value.strip_prefix("refs/heads/") == Some(branch),
                    _ => false,
                }),
        };
        if !permitted || !seen.insert(key) {
            return Err(CheckoutError::Refused(
                "The managed Git configuration changed.",
            ));
        }
    }
    if !["core.bare", "remote.origin.url", "remote.origin.fetch"]
        .into_iter()
        .all(|key| seen.contains(key))
    {
        return Err(CheckoutError::Refused(
            "The managed repository no longer belongs to the configured Git origin.",
        ));
    }
    Ok(())
}

fn read_intent(marker: &Path, intent: &Intent<'_>) -> Result<bool, CheckoutError> {
    if !marker.symlink_metadata()?.is_file() || marker.metadata()?.len() > 8192 {
        return Err(CheckoutError::Refused(
            "The managed worktree record changed.",
        ));
    }
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(marker)?)?;
    Ok(saved
        == serde_json::json!({
            "operation": if intent.branch.is_none() { "cloneProject" } else { "bootstrapWorktree" },
            "branch": intent.branch, "base": intent.base, "commit": intent.commit
        }))
}

fn slug(value: &str) -> String {
    let name: String = value
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let name = name.trim_matches(['.', '-']);
    let name = if name.is_empty() {
        "workspace"
    } else {
        &name[..name.len().min(48)]
    };
    format!("{name}-{}", &digest(value)[..16])
}

pub(crate) fn valid_hash(value: &str) -> bool {
    matches!(value.len(), 40 | 64)
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

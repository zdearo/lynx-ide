//! Prepares the per-owner confined folder for an authorized download and waits for the host to
//! publish its result file. A simple file name is written inside the folder, never over an existing
//! file, with a temporary name until the host finishes and cleans up on errors or timeouts.

use std::fs::{self, DirBuilder};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::Value;
use sha2::{Digest, Sha256};

use super::super::super::page_owner::PageOwner;
use super::super::Caller;
use lynx_browser_protocol::file_name::valid_file_name;

pub(super) const MAX_DOWNLOAD_BYTES: u64 = 100 * 1024 * 1024;
pub(super) const HOST_TIMEOUT_MS: u64 = 30_000;
const WAIT_TIMEOUT: Duration = Duration::from_secs(35);
const POLL: Duration = Duration::from_millis(25);

pub(super) struct PreparedDownload {
    pub token: String,
    pub directory: PathBuf,
    pub final_path: PathBuf,
    pub result_path: PathBuf,
    pub temp_path: PathBuf,
}

pub(super) struct Downloaded {
    pub path: PathBuf,
    pub bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WaitInterrupt {
    PermissionRevoked,
    PersonInControl,
    PrivacyChanged,
    PageClosed,
    AccessRevoked,
    SiteNotAllowed,
}

pub(super) enum WaitOutcome {
    Done(Result<Downloaded, String>),
    TimedOut,
}

pub(super) enum WaitResult {
    Outcome(WaitOutcome),
    Interrupted(WaitInterrupt),
}

pub(super) fn prepare(
    lynx_home: &Path,
    owner: &PageOwner,
    file_name: &str,
    caller: &Caller,
) -> Result<PreparedDownload, String> {
    if owner.is_personal() {
        return Err("personal pages are private; agents cannot download from them".to_owned());
    }
    valid_file_name(file_name)?;
    let base = lynx_home.join("browser-downloads");
    ensure_private_dir(&base)?;
    let directory = base.join(owner_key(owner));
    ensure_private_dir(&directory)?;
    let directory = fs::canonicalize(&directory)
        .map_err(|error| format!("the downloads folder is not usable: {error}"))?;
    let metadata = fs::symlink_metadata(&directory)
        .map_err(|error| format!("the downloads folder is not usable: {error}"))?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err("the downloads folder is not a plain directory".to_owned());
    }
    if directory.to_str().is_none() {
        return Err("the downloads folder path is not valid text".to_owned());
    }
    let final_path = directory.join(file_name);
    if fs::symlink_metadata(&final_path).is_ok() {
        return Err("the file already exists; choose another name".to_owned());
    }
    let mut attempts = 0;
    let (token, result_path, temp_path) = loop {
        attempts += 1;
        let token = new_token(caller, owner);
        let result = directory.join(format!(".lynx-dl-{token}.json"));
        let temp = directory.join(format!(".lynx-dl-{token}.part"));
        if fs::symlink_metadata(&result).is_err() && fs::symlink_metadata(&temp).is_err() {
            break (token, result, temp);
        }
        if attempts >= 8 {
            return Err("could not reserve a download slot in the downloads folder".to_owned());
        }
    };
    Ok(PreparedDownload {
        token,
        directory,
        final_path,
        result_path,
        temp_path,
    })
}

/// A host's answer about a download, once it has one.
pub(super) type Arrival = Box<dyn FnMut() -> Option<Result<Downloaded, String>>>;

/// Waits for this computer's result file, or for `arrival` when the page is on a host.
pub(super) fn wait_until(
    prepared: &PreparedDownload,
    mut arrival: Option<&mut Arrival>,
    mut check: impl FnMut() -> Result<(), WaitInterrupt>,
) -> WaitResult {
    let started = Instant::now();
    loop {
        if let Err(reason) = check() {
            return WaitResult::Interrupted(reason);
        }
        if let Some(arrival) = arrival.as_mut() {
            if let Some(result) = arrival() {
                return WaitResult::Outcome(WaitOutcome::Done(result));
            }
            if started.elapsed() >= WAIT_TIMEOUT {
                return WaitResult::Outcome(WaitOutcome::TimedOut);
            }
            std::thread::sleep(POLL);
            continue;
        }
        match fs::read(&prepared.result_path) {
            Ok(bytes) => {
                let _ = fs::remove_file(&prepared.result_path);
                return WaitResult::Outcome(WaitOutcome::Done(parse_result(&bytes, prepared)));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                let _ = fs::remove_file(&prepared.result_path);
                return WaitResult::Outcome(WaitOutcome::Done(Err(format!(
                    "could not read the download result: {error}"
                ))));
            }
        }
        if started.elapsed() >= WAIT_TIMEOUT {
            return WaitResult::Outcome(WaitOutcome::TimedOut);
        }
        std::thread::sleep(POLL);
    }
}

pub(super) fn cleanup(prepared: &PreparedDownload) {
    let _ = fs::remove_file(&prepared.result_path);
    let _ = fs::remove_file(&prepared.temp_path);
}

fn parse_result(bytes: &[u8], prepared: &PreparedDownload) -> Result<Downloaded, String> {
    let value: Value = serde_json::from_slice(bytes)
        .map_err(|_| "the download result was not readable".to_owned())?;
    if value.get("ok").and_then(Value::as_bool) != Some(true) {
        let message = value
            .get("message")
            .and_then(Value::as_str)
            .filter(|message| !message.is_empty())
            .unwrap_or("the download failed");
        let _ = fs::remove_file(&prepared.temp_path);
        return Err(message.to_owned());
    }
    let reported = value
        .get("path")
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .ok_or_else(|| "the download result named no file".to_owned())?;
    if reported != prepared.final_path {
        return Err("the download wrote an unexpected file".to_owned());
    }
    let metadata = fs::symlink_metadata(&prepared.final_path)
        .map_err(|error| format!("the downloaded file is not there: {error}"))?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err("the downloaded file is not a regular file".to_owned());
    }
    if metadata.len() > MAX_DOWNLOAD_BYTES {
        return Err("the downloaded file is larger than the 100 MiB limit".to_owned());
    }
    Ok(Downloaded {
        path: prepared.final_path.clone(),
        bytes: metadata.len(),
    })
}

pub(super) fn owner_key(owner: &PageOwner) -> String {
    let mut hash = Sha256::new();
    hash.update(b"lynx-browser-transfer-owner-v1\0");
    match owner {
        PageOwner::Personal => {
            hash.update(b"personal\0");
        }
        PageOwner::Workspace { worktree_path } => {
            hash.update(b"workspace\0");
            hash.update((worktree_path.len() as u64).to_be_bytes());
            hash.update(worktree_path.as_bytes());
        }
        PageOwner::Bot { id } => {
            hash.update(b"bot\0");
            hash.update((id.len() as u64).to_be_bytes());
            hash.update(id.as_bytes());
        }
    }
    hex(hash.finalize().as_slice())
}

fn new_token(caller: &Caller, owner: &PageOwner) -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let mut hash = Sha256::new();
    hash.update(b"lynx-browser-transfer-token-v1\0");
    hash.update(nanos.to_be_bytes());
    hash.update(count.to_be_bytes());
    hash.update(std::process::id().to_be_bytes());
    hash.update((caller.session.len() as u64).to_be_bytes());
    hash.update(caller.session.as_bytes());
    hash.update(owner_key(owner).as_bytes());
    let digest = hash.finalize();
    hex(&digest.as_slice()[..16])
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn ensure_private_dir(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                return Err("the downloads folder is not a plain directory".to_owned());
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            if let Some(parent) = path.parent()
                && fs::symlink_metadata(parent).is_err()
            {
                fs::create_dir_all(parent)
                    .map_err(|error| format!("could not create the downloads folder: {error}"))?;
            }
            #[cfg_attr(not(unix), allow(unused_mut))]
            let mut builder = DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(path) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    let metadata = fs::symlink_metadata(path)
                        .map_err(|error| format!("the downloads folder is not usable: {error}"))?;
                    if metadata.file_type().is_symlink() || !metadata.is_dir() {
                        return Err("the downloads folder is not a plain directory".to_owned());
                    }
                }
                Err(error) => {
                    return Err(format!("could not create the downloads folder: {error}"));
                }
            }
        }
        Err(error) => {
            return Err(format!("the downloads folder is not usable: {error}"));
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let metadata = fs::symlink_metadata(path)
            .map_err(|error| format!("the downloads folder is not usable: {error}"))?;
        if metadata.permissions().mode() & 0o777 != 0o700 {
            fs::set_permissions(path, fs::Permissions::from_mode(0o700))
                .map_err(|error| format!("could not protect the downloads folder: {error}"))?;
        }
    }
    Ok(())
}

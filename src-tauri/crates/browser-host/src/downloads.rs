//! Explicit, confined downloads for the agent's `browser_download` tool. A download is only
//! allowed after the app arms it for one page and one call; every other download keeps being
//! blocked. Files are written to a temporary name inside the armed directory and only linked to
//! their simple final name after a complete, site-checked transfer within size and time limits.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use cef::*;
use lynx_browser_protocol::message::PageId;
use serde_json::json;

const MAX_LIMIT_BYTES: u64 = 512 * 1024 * 1024;
const MIN_TIMEOUT_MS: u64 = 100;
const MAX_TIMEOUT_MS: u64 = 120_000;

struct Armed {
    token: String,
    file_name: String,
    directory: PathBuf,
    allowed_sites: Vec<String>,
    max_bytes: u64,
    deadline: Instant,
    approved: bool,
}

struct Active {
    token: String,
    item_id: u32,
    allowed_sites: Vec<String>,
    final_path: PathBuf,
    temp_path: PathBuf,
    result_path: PathBuf,
    max_bytes: u64,
    deadline: Instant,
    callback: Option<DownloadItemCallback>,
}

#[derive(Default)]
struct Downloads {
    armed: HashMap<PageId, Armed>,
    active: HashMap<PageId, Active>,
}

thread_local! {
    static DOWNLOADS: RefCell<Downloads> = RefCell::new(Downloads::default());
}

fn with<R>(read: impl FnOnce(&mut Downloads) -> R) -> R {
    DOWNLOADS.with(|state| read(&mut state.borrow_mut()))
}

pub fn arm(
    page: PageId,
    token: String,
    file_name: String,
    directory: String,
    allowed_sites: Vec<String>,
    max_bytes: u64,
    timeout_ms: u64,
) {
    let Ok(directory) = valid_directory(&directory) else {
        return;
    };
    if !valid_token(&token) {
        return;
    }
    let result = result_path(&directory, &token);
    if let Err(message) = valid_file_name(&file_name) {
        write_result(&result, false, None, 0, &message);
        return;
    }
    let final_path = directory.join(&file_name);
    if fs::symlink_metadata(&final_path).is_ok() {
        write_result(
            &result,
            false,
            None,
            0,
            "the file already exists; choose another name",
        );
        return;
    }
    let armed = Armed {
        token,
        file_name,
        directory,
        allowed_sites,
        max_bytes: max_bytes.clamp(1, MAX_LIMIT_BYTES),
        deadline: Instant::now()
            + Duration::from_millis(timeout_ms.clamp(MIN_TIMEOUT_MS, MAX_TIMEOUT_MS)),
        approved: false,
    };
    let previous = with(|state| state.armed.insert(page, armed));
    if let Some(previous) = previous {
        write_result(
            &result_path(&previous.directory, &previous.token),
            false,
            None,
            0,
            "another download replaced this call",
        );
    }
}

pub fn cancel(page: PageId, token: &str) {
    let action = with(|state| {
        if state.armed.get(&page).is_some_and(|arm| arm.token == token) {
            if let Some(arm) = state.armed.remove(&page) {
                return Some((
                    result_path(&arm.directory, &arm.token),
                    None,
                    None,
                    "the download was cancelled".to_owned(),
                ));
            }
        }
        if state
            .active
            .get(&page)
            .is_some_and(|active| active.token == token)
        {
            if let Some(active) = state.active.remove(&page) {
                return Some((
                    active.result_path,
                    active.callback,
                    Some(active.temp_path),
                    "the download was cancelled".to_owned(),
                ));
            }
        }
        None
    });
    if let Some((result_path, callback, temp_path, message)) = action {
        if let Some(callback) = callback {
            callback.cancel();
        }
        if let Some(path) = temp_path {
            let _ = remove_file_if_exists(&path);
        }
        write_result(&result_path, false, None, 0, &message);
    }
}

/// Whether a download from `url` may start on `page`. Without an arm from an explicit tool call
/// the answer is no, as it always was; a refused armed call gets its failure result written.
pub fn can_download(page: PageId, url: &str) -> bool {
    enum Decision {
        None,
        Approved,
        Refused(PathBuf, String),
    }
    let decision = with(|state| {
        let Some(arm) = state.armed.get_mut(&page) else {
            return Decision::None;
        };
        if arm.approved {
            return Decision::None;
        }
        let refusal = if Instant::now() >= arm.deadline {
            Some("the download took too long".to_owned())
        } else if !url_allowed(&arm.allowed_sites, url) {
            Some("the download address is not on the list of sites the user allows".to_owned())
        } else {
            None
        };
        if let Some(message) = refusal {
            if let Some(arm) = state.armed.remove(&page) {
                return Decision::Refused(result_path(&arm.directory, &arm.token), message);
            }
            return Decision::None;
        }
        arm.approved = true;
        Decision::Approved
    });
    match decision {
        Decision::None => false,
        Decision::Approved => true,
        Decision::Refused(path, message) => {
            write_result(&path, false, None, 0, &message);
            false
        }
    }
}

/// Chooses the temporary path and tells the engine to continue. Not executing the callback
/// cancels the download, which is what a refusal here does.
pub fn before_download(
    page: PageId,
    item_id: u32,
    url: Option<&CefString>,
    original_url: Option<&CefString>,
    callback: Option<&mut BeforeDownloadCallback>,
) {
    let url = url.map(ToString::to_string).unwrap_or_default();
    let original = original_url.map(ToString::to_string).unwrap_or_default();
    let has_callback = callback.is_some();
    let prepared = with(|state| {
        let Some(arm) = state.armed.remove(&page) else {
            return Err(None);
        };
        if !arm.approved {
            return Err(Some((
                result_path(&arm.directory, &arm.token),
                "this download was not authorized by a tool call".to_owned(),
            )));
        }
        let result = result_path(&arm.directory, &arm.token);
        let refusal = if Instant::now() >= arm.deadline {
            Some("the download took too long".to_owned())
        } else if !url_allowed(&arm.allowed_sites, &url)
            || (!original.is_empty() && !url_allowed(&arm.allowed_sites, &original))
        {
            Some("the download redirected to a site the user does not allow".to_owned())
        } else if state.active.contains_key(&page) {
            Some("the page already has a download in progress".to_owned())
        } else {
            None
        };
        if let Some(message) = refusal {
            return Err(Some((result, message)));
        }
        let final_path = arm.directory.join(&arm.file_name);
        if fs::symlink_metadata(&final_path).is_ok() {
            return Err(Some((
                result,
                "the file already exists; choose another name".to_owned(),
            )));
        }
        let temp_path = arm.directory.join(format!(".lynx-dl-{}.part", arm.token));
        if fs::symlink_metadata(&temp_path).is_ok() || fs::symlink_metadata(&result).is_ok() {
            return Err(Some((
                result,
                "a stale transfer file is in the way".to_owned(),
            )));
        }
        if !has_callback {
            return Err(Some((
                result,
                "the engine did not provide a download callback".to_owned(),
            )));
        }
        state.active.insert(
            page,
            Active {
                token: arm.token,
                item_id,
                allowed_sites: arm.allowed_sites,
                final_path,
                temp_path: temp_path.clone(),
                result_path: result.clone(),
                max_bytes: arm.max_bytes,
                deadline: arm.deadline,
                callback: None,
            },
        );
        Ok((temp_path, result))
    });
    match prepared {
        Ok((temp_path, result_path)) => {
            let Some(path) = temp_path.to_str() else {
                let _ = remove_file_if_exists(&temp_path);
                let active = with(|state| state.active.remove(&page));
                if let Some(active) = active {
                    write_result(
                        &active.result_path,
                        false,
                        None,
                        0,
                        "the download path is not valid text",
                    );
                } else {
                    write_result(
                        &result_path,
                        false,
                        None,
                        0,
                        "the download path is not valid text",
                    );
                }
                return;
            };
            if let Some(callback) = callback {
                callback.cont(Some(&CefString::from(path)), 0);
            } else {
                let _ = remove_file_if_exists(&temp_path);
                let active = with(|state| state.active.remove(&page));
                if let Some(active) = active {
                    write_result(
                        &active.result_path,
                        false,
                        None,
                        0,
                        "the engine did not provide a download callback",
                    );
                }
            }
        }
        Err(Some((result_path, message))) => {
            write_result(&result_path, false, None, 0, &message);
        }
        Err(None) => {}
    }
}

enum UpdateAction {
    Ignore,
    Cancel {
        callback: Option<DownloadItemCallback>,
        temp_path: PathBuf,
        result_path: PathBuf,
        message: String,
    },
    Fail {
        temp_path: PathBuf,
        result_path: PathBuf,
        message: String,
    },
    Finish,
}

#[expect(
    clippy::too_many_arguments,
    reason = "an engine download update names its fields"
)]
pub fn updated(
    page: PageId,
    item_id: u32,
    url: Option<&CefString>,
    original_url: Option<&CefString>,
    received: i64,
    total: i64,
    complete: bool,
    canceled: bool,
    interrupted: bool,
    callback: Option<&mut DownloadItemCallback>,
) {
    let url = url.map(ToString::to_string).unwrap_or_default();
    let original = original_url.map(ToString::to_string).unwrap_or_default();
    let action = with(|state| {
        let snapshot = {
            let Some(active) = state.active.get_mut(&page) else {
                return UpdateAction::Ignore;
            };
            if active.item_id != item_id {
                return UpdateAction::Ignore;
            }
            if active.callback.is_none()
                && let Some(callback) = callback
            {
                active.callback = Some(callback.clone());
            }
            (
                active.allowed_sites.clone(),
                active.max_bytes,
                active.deadline,
            )
        };
        let (allowed_sites, max_bytes, deadline) = snapshot;
        let received = u64::try_from(received).unwrap_or(0);
        let total = u64::try_from(total).unwrap_or(0);
        let over_size = received > max_bytes || total > max_bytes;
        let allowed = url_allowed(&allowed_sites, &url)
            && (original.is_empty() || url_allowed(&allowed_sites, &original));
        if Instant::now() >= deadline || over_size || !allowed {
            let message = if !allowed {
                "the download redirected to a site the user does not allow".to_owned()
            } else if over_size {
                format!("the download is larger than the {max_bytes} byte limit")
            } else {
                "the download took too long".to_owned()
            };
            let Some(active) = state.active.remove(&page) else {
                return UpdateAction::Ignore;
            };
            return UpdateAction::Cancel {
                callback: active.callback,
                temp_path: active.temp_path,
                result_path: active.result_path,
                message,
            };
        }
        if complete && !canceled && !interrupted {
            return UpdateAction::Finish;
        }
        if canceled || interrupted {
            let message = if canceled {
                "the download was cancelled".to_owned()
            } else {
                "the download was interrupted".to_owned()
            };
            let Some(active) = state.active.remove(&page) else {
                return UpdateAction::Ignore;
            };
            return UpdateAction::Fail {
                temp_path: active.temp_path,
                result_path: active.result_path,
                message,
            };
        }
        UpdateAction::Ignore
    });
    match action {
        UpdateAction::Ignore => {}
        UpdateAction::Cancel {
            callback,
            temp_path,
            result_path,
            message,
        } => {
            if let Some(callback) = callback {
                callback.cancel();
            }
            let _ = remove_file_if_exists(&temp_path);
            write_result(&result_path, false, None, 0, &message);
        }
        UpdateAction::Fail {
            temp_path,
            result_path,
            message,
        } => {
            let _ = remove_file_if_exists(&temp_path);
            write_result(&result_path, false, None, 0, &message);
        }
        UpdateAction::Finish => finish(page),
    }
}

fn finish(page: PageId) {
    let active = with(|state| state.active.remove(&page));
    let Some(active) = active else {
        return;
    };
    let size = match fs::symlink_metadata(&active.temp_path) {
        Ok(meta) if meta.is_file() && !meta.file_type().is_symlink() => meta.len(),
        _ => {
            write_result(
                &active.result_path,
                false,
                None,
                0,
                "the downloaded file did not appear",
            );
            return;
        }
    };
    if size > active.max_bytes {
        let _ = remove_file_if_exists(&active.temp_path);
        write_result(
            &active.result_path,
            false,
            None,
            size,
            &format!(
                "the download is larger than the {} byte limit",
                active.max_bytes
            ),
        );
        return;
    }
    match finalize_without_overwrite(&active.temp_path, &active.final_path) {
        Ok(()) => {
            let _ = remove_file_if_exists(&active.temp_path);
            if let Some(path) = active.final_path.to_str() {
                write_result(&active.result_path, true, Some(path), size, "");
            } else {
                write_result(
                    &active.result_path,
                    false,
                    None,
                    0,
                    "the downloaded file path is not valid text",
                );
            }
        }
        Err(message) => {
            let _ = remove_file_if_exists(&active.temp_path);
            write_result(&active.result_path, false, None, 0, &message);
        }
    }
}

fn finalize_without_overwrite(temp: &Path, final_path: &Path) -> Result<(), String> {
    match fs::hard_link(temp, final_path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            Err("the file already exists; choose another name".to_owned())
        }
        Err(_) => {
            let mut input = fs::File::open(temp)
                .map_err(|error| format!("could not read the downloaded file: {error}"))?;
            let mut output = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(final_path)
                .map_err(|error| match error.kind() {
                    std::io::ErrorKind::AlreadyExists => {
                        "the file already exists; choose another name".to_owned()
                    }
                    _ => format!("could not save the downloaded file: {error}"),
                })?;
            if let Err(error) = std::io::copy(&mut input, &mut output).and_then(|_| output.flush())
            {
                drop(output);
                let _ = fs::remove_file(final_path);
                return Err(format!("could not save the downloaded file: {error}"));
            }
            Ok(())
        }
    }
}

/// Cancels transfers whose deadline passed, even if the engine sends no further progress updates.
pub fn tick() {
    let expired: Vec<(DownloadItemCallback, PathBuf, PathBuf)> = with(|state| {
        let now = Instant::now();
        let pages: Vec<PageId> = state
            .active
            .iter()
            .filter(|(_, active)| now >= active.deadline)
            .map(|(page, _)| *page)
            .collect();
        pages
            .into_iter()
            .filter_map(|page| {
                if state
                    .active
                    .get(&page)
                    .is_some_and(|active| active.callback.is_none())
                {
                    return None;
                }
                let active = state.active.remove(&page)?;
                let callback = active.callback?;
                Some((callback, active.temp_path, active.result_path))
            })
            .collect()
    });
    for (callback, temp_path, result_path) in expired {
        callback.cancel();
        let _ = remove_file_if_exists(&temp_path);
        write_result(&result_path, false, None, 0, "the download took too long");
    }
}

/// Drops a page's armed transfer, cancels its active one and removes the partial file.
pub fn forget_page(page: PageId) {
    let (armed, active) = with(|state| (state.armed.remove(&page), state.active.remove(&page)));
    if let Some(armed) = armed {
        write_result(
            &result_path(&armed.directory, &armed.token),
            false,
            None,
            0,
            "the page was closed",
        );
    }
    if let Some(active) = active {
        if let Some(callback) = active.callback {
            callback.cancel();
        }
        let _ = remove_file_if_exists(&active.temp_path);
        write_result(&active.result_path, false, None, 0, "the page was closed");
    }
}

pub fn forget_all() {
    let (armed, active) = with(|state| {
        (
            std::mem::take(&mut state.armed),
            std::mem::take(&mut state.active),
        )
    });
    for (_, arm) in armed {
        write_result(
            &result_path(&arm.directory, &arm.token),
            false,
            None,
            0,
            "the browser stopped",
        );
    }
    for (_, active) in active {
        if let Some(callback) = active.callback {
            callback.cancel();
        }
        let _ = remove_file_if_exists(&active.temp_path);
        write_result(&active.result_path, false, None, 0, "the browser stopped");
    }
}

fn url_allowed(allowed: &[String], address: &str) -> bool {
    let Some(host) = host_of(address) else {
        return false;
    };
    if allowed.is_empty() {
        return true;
    }
    allowed.iter().any(|entry| {
        let entry = entry.trim().trim_start_matches("*.").to_ascii_lowercase();
        !entry.is_empty() && (host == entry || host.ends_with(&format!(".{entry}")))
    })
}

fn host_of(address: &str) -> Option<String> {
    let trimmed = address.trim();
    let inner = trimmed.strip_prefix("blob:").unwrap_or(trimmed);
    let (scheme, rest) = inner.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let host = if let Some(rest) = authority.strip_prefix('[') {
        rest.split(']').next().unwrap_or_default()
    } else {
        authority.split(':').next().unwrap_or_default()
    };
    if host.is_empty() {
        return None;
    }
    Some(host.to_ascii_lowercase())
}

fn valid_token(token: &str) -> bool {
    (16..=64).contains(&token.len())
        && token
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn valid_file_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.len() > 128 {
        return Err("fileName must be a simple name of 1 to 128 characters".to_owned());
    }
    if name == "." || name == ".." || name.starts_with('.') {
        return Err("fileName must be a simple name, not a hidden or relative path".to_owned());
    }
    if name.ends_with('.') || name.ends_with(' ') {
        return Err("fileName must not end with a dot or a space".to_owned());
    }
    if name.chars().any(|character| {
        character.is_control()
            || matches!(
                character,
                '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'
            )
    }) {
        return Err("fileName must be a simple file name without path separators".to_owned());
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit()
            && stem.as_bytes()[3] != b'0');
    if reserved {
        return Err("fileName is reserved by the operating system".to_owned());
    }
    let path = Path::new(name);
    let components: Vec<_> = path.components().collect();
    if components.len() != 1 || !matches!(components[0], Component::Normal(_)) {
        return Err("fileName must be a simple file name".to_owned());
    }
    Ok(())
}

fn valid_directory(directory: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(directory);
    if !path.is_absolute() {
        return Err("the download directory is not absolute".to_owned());
    }
    if path
        .components()
        .any(|component| matches!(component, Component::ParentDir | Component::CurDir))
    {
        return Err("the download directory is not plain".to_owned());
    }
    let metadata = fs::symlink_metadata(&path)
        .map_err(|error| format!("the download directory is not usable: {error}"))?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err("the download directory is not a plain directory".to_owned());
    }
    let canonical = fs::canonicalize(&path)
        .map_err(|error| format!("the download directory is not usable: {error}"))?;
    if canonical != path {
        return Err("the download directory is not canonical".to_owned());
    }
    Ok(canonical)
}

fn result_path(directory: &Path, token: &str) -> PathBuf {
    directory.join(format!(".lynx-dl-{token}.json"))
}

fn remove_file_if_exists(path: &Path) -> std::io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn write_result(path: &Path, ok: bool, file: Option<&str>, bytes: u64, message: &str) {
    let Some(directory) = path.parent() else {
        return;
    };
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return;
    };
    let temp = directory.join(format!("{name}.tmp"));
    let body = json!({
        "ok": ok,
        "path": file,
        "bytes": bytes,
        "message": message,
    })
    .to_string();
    let _ = remove_file_if_exists(&temp);
    let written = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .and_then(|mut file| file.write_all(body.as_bytes()))
        .and_then(|()| fs::rename(&temp, path));
    if written.is_err() {
        let _ = remove_file_if_exists(&temp);
    }
}

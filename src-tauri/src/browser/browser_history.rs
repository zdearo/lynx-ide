//! Persisted navigation history for persistent browser profiles. Entries are keyed by the same
//! opaque owner/profile identity as the engine profile, never by a live page or tab id, and hold
//! only a sanitized web address, a sanitized title and visit counters.

use serde::{Deserialize, Serialize};
use specta::Type;
use url::Url;

use super::browser_registry::{display_title, persisted_address};

/// At most this many distinct addresses are kept for each owner/profile identity.
pub(crate) const MAX_BROWSER_HISTORY_ENTRIES: u32 = 500;
const PROFILE_KEY_CHARS: usize = 64;

/// One persisted history row as the interface sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BrowserHistoryEntry {
    pub url: String,
    pub title: String,
    pub visited_at: u32,
    pub visits: u32,
}

/// The opaque profile identity is a lowercase SHA-256 hex digest.
pub(crate) fn valid_history_profile_key(profile_key: &str) -> bool {
    profile_key.len() == PROFILE_KEY_CHARS
        && profile_key
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// What may be kept as a history address: only an http(s) page, with user info, query and fragment
/// removed by the same rule used for persisted tabs. Blank and non-web addresses are not history.
pub(crate) fn history_address(address: &str) -> Option<String> {
    let parsed = Url::parse(address).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let clean = persisted_address(address);
    let parsed_clean = Url::parse(&clean).ok()?;
    if !matches!(parsed_clean.scheme(), "http" | "https") || parsed_clean.host_str().is_none() {
        return None;
    }
    Some(clean)
}

/// A page title is useful history metadata only while it is plain text. Titles carrying an address,
/// an email-like login or credential material are dropped instead of being stored.
pub(crate) fn history_title(input: &str) -> Option<String> {
    let title = display_title(input);
    if title.is_empty() || title_looks_private(&title) {
        return None;
    }
    Some(title)
}

fn title_looks_private(title: &str) -> bool {
    let lower = title.to_lowercase();
    if title.contains('@')
        || lower.contains("://")
        || lower.contains("www.")
        || lower.starts_with("http:")
        || lower.starts_with("https:")
        || lower.contains("mailto:")
        || lower.contains("javascript:")
        || lower.contains("data:")
    {
        return true;
    }
    const CREDENTIAL_MARKERS: [&str; 22] = [
        "password=",
        "password:",
        "passwd=",
        "passwd:",
        "pwd=",
        "pwd:",
        "token=",
        "token:",
        "secret=",
        "secret:",
        "api_key=",
        "api_key:",
        "apikey=",
        "apikey:",
        "session=",
        "session:",
        "sessionid=",
        "session_id=",
        "authorization=",
        "authorization:",
        "bearer ",
        "credit card",
    ];
    CREDENTIAL_MARKERS
        .iter()
        .any(|marker| lower.contains(marker))
}

//! The ChatGPT sign-in kept between runs. The tokens are secrets, so the file is private to its
//! owner and stays out of `config.json`.

use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::private_file;

use super::chatgpt_protocol::{Identity, REGISTRATION_CLIENT};

/// The client OpenAI issued, the host this install reports as, and the session if one is open.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Credentials {
    pub client_id: String,
    pub host_id: String,
    /// Kept without tokens so reauthorization still validates the original account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<Identity>,
    /// A later, explicit reconnect can ask for plan permission that was previously withheld.
    #[serde(default)]
    pub plan_consent_missing: bool,
    pub session: Option<Session>,
    /// A rotated grant awaiting verification of the replacement ID token. Never used for inference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_refresh: Option<PendingRefresh>,
}

impl Credentials {
    pub fn issued_client(&self) -> Option<&str> {
        let value = self.client_id.as_str();
        valid_client_id(value).then_some(value)
    }

    pub fn identity(&self) -> Option<Identity> {
        self.account.clone().or_else(|| {
            self.session.as_ref().map(|session| Identity {
                subject: session.subject.clone(),
                email: session.email.clone(),
            })
        })
    }

    pub fn clear_session(&mut self) {
        self.account = self.identity();
        self.session = None;
        self.pending_refresh = None;
    }
}

pub fn valid_client_id(value: &str) -> bool {
    value != REGISTRATION_CLIENT
        && !value.is_empty()
        && value.len() <= 200
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

/// One signed-in account and its tokens.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub subject: String,
    pub email: Option<String>,
    pub id_token: String,
    pub access_token: String,
    pub refresh_token: String,
    /// Unix seconds when the access token stops working.
    pub expires_at: i64,
    pub scope: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub earliest_refresh_at: Option<i64>,
}

/// A consumed refresh grant has already rotated even if publishing keys cannot be read right now.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingRefresh {
    pub session: Session,
    pub received_at: i64,
}

/// None when the file is missing or broken, so a broken file starts the sign-in over.
pub fn read(file: &Path) -> Option<Credentials> {
    serde_json::from_str(&fs::read_to_string(file).ok()?).ok()
}

pub fn write(file: &Path, credentials: &Credentials) -> io::Result<()> {
    private_file::write(file, serde_json::to_string(credentials)?.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn credentials() -> Credentials {
        Credentials {
            client_id: "oaiapp_test".to_owned(),
            host_id: "urn:uuid:test".to_owned(),
            account: None,
            plan_consent_missing: false,
            session: Some(Session {
                subject: "user-1".to_owned(),
                email: Some("dev@example.com".to_owned()),
                id_token: "id".to_owned(),
                access_token: "access".to_owned(),
                refresh_token: "refresh".to_owned(),
                expires_at: 1_800_003_600,
                scope: "chatgpt.tokens.use.direct".to_owned(),
                earliest_refresh_at: None,
            }),
            pending_refresh: None,
        }
    }

    #[test]
    fn saved_credentials_read_back() {
        let dir = tempfile::tempdir().expect("temp dir");
        let file = dir.path().join("bots").join("chatgpt.json");

        write(&file, &credentials()).expect("write");

        assert!(read(&file) == Some(credentials()));
    }

    #[test]
    fn a_missing_or_broken_file_reads_as_nothing() {
        let dir = tempfile::tempdir().expect("temp dir");
        let file = dir.path().join("chatgpt.json");
        assert!(read(&file).is_none());

        fs::write(&file, "not json").expect("write");
        assert!(read(&file).is_none());
    }

    #[test]
    fn clearing_an_old_session_keeps_the_validated_identity_but_no_tokens() {
        let mut saved = credentials();
        saved.clear_session();
        assert!(saved.session.is_none());
        assert!(saved.pending_refresh.is_none());
        assert_eq!(saved.issued_client(), Some("oaiapp_test"));
        assert_eq!(
            saved.identity().map(|entry| entry.subject).as_deref(),
            Some("user-1")
        );
    }

    #[cfg(unix)]
    #[test]
    fn only_the_owner_can_read_the_file() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("temp dir");
        let file = dir.path().join("chatgpt.json");

        write(&file, &credentials()).expect("write");

        let mode = fs::metadata(&file).expect("metadata").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

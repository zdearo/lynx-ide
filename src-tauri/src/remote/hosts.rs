//! The profile's named SSH destinations. Keys and authentication stay in OpenSSH.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;
use uuid::Uuid;

use super::registry::{Registry, RegistryError};
use super::server_connection::ConnectionStatus;

const FORMAT_VERSION: u8 = 1;
const MAX_LABEL_LENGTH: usize = 80;
const MAX_HOSTS: usize = 256;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoteHost {
    pub id: String,
    pub label: String,
    pub alias: String,
    #[serde(default)]
    pub server_directory: Option<String>,
    #[serde(default)]
    pub status: ConnectionStatus,
    #[serde(default)]
    pub connection_detail: Option<String>,
}

#[derive(Deserialize)]
struct HostDocument {
    version: u8,
    hosts: Vec<RemoteHost>,
}

#[derive(Debug, thiserror::Error)]
pub(super) enum HostError {
    #[error("Remote host registry is invalid: {0}. It was not changed")]
    InvalidDocument(String),
    #[error("Enter a host name of 1–{MAX_LABEL_LENGTH} characters without control characters")]
    InvalidLabel,
    #[error("Enter a plain SSH host alias (letters, digits, dots, underscores or hyphens)")]
    InvalidAlias,
    #[error("Enter an absolute Linux path for Server directory")]
    InvalidDirectory,
    #[error("An existing host's SSH alias cannot be changed. Add a new host instead")]
    ChangedAlias,
    #[error("That SSH alias is already saved")]
    DuplicateAlias,
    #[error("No remote host has that ID")]
    NotFound,
    #[error("At most {MAX_HOSTS} remote hosts can be saved")]
    Limit,
}

pub(super) fn read_legacy(file: &Path) -> Result<Vec<RemoteHost>, RegistryError> {
    let Some(bytes) = super::registry::read_legacy(file)? else {
        return Ok(Vec::new());
    };
    let document: HostDocument = serde_json::from_slice(&bytes)
        .map_err(|error| HostError::InvalidDocument(error.to_string()))?;
    validate_document(&document)?;
    Ok(document.hosts)
}

pub(super) struct HostRegistry(pub(super) std::sync::Arc<Registry>);

impl HostRegistry {
    pub(super) fn list(&self) -> Result<Vec<RemoteHost>, String> {
        self.0.hosts().map_err(|error| error.to_string())
    }

    pub(super) fn get(&self, id: &str) -> Result<RemoteHost, String> {
        self.list()?
            .into_iter()
            .find(|host| host.id == id)
            .ok_or_else(|| HostError::NotFound.to_string())
    }

    pub(super) fn save(
        &self,
        id: Option<&str>,
        label: &str,
        alias: &str,
        directory: Option<&str>,
    ) -> Result<RemoteHost, String> {
        self.save_host(id, label, alias, directory)
            .map_err(|error| error.to_string())
    }

    fn save_host(
        &self,
        id: Option<&str>,
        label: &str,
        alias: &str,
        directory: Option<&str>,
    ) -> Result<RemoteHost, RegistryError> {
        let label = label.trim();
        let alias = alias.trim();
        let directory = directory.map(str::trim).filter(|value| !value.is_empty());
        if !valid_label(label) {
            return Err(HostError::InvalidLabel.into());
        }
        if !super::ssh::valid_alias(alias) {
            return Err(HostError::InvalidAlias.into());
        }
        if directory.is_some_and(|value| {
            !value.starts_with('/')
                || value.starts_with("//")
                || value.len() > 4096
                || value.chars().any(char::is_control)
                || Path::new(value)
                    .components()
                    .any(|part| part == std::path::Component::ParentDir)
        }) {
            return Err(HostError::InvalidDirectory.into());
        }
        let mut db = self.0.connection()?;
        let transaction = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let hosts = super::registry::read_hosts(&transaction)?;
        let id = if let Some(id) = id {
            let host = hosts
                .iter()
                .find(|host| host.id == id)
                .ok_or(HostError::NotFound)?;
            if host.alias != alias {
                return Err(HostError::ChangedAlias.into());
            }
            id.to_owned()
        } else {
            if hosts.len() >= MAX_HOSTS {
                return Err(HostError::Limit.into());
            }
            if hosts
                .iter()
                .any(|host| host.alias.eq_ignore_ascii_case(alias))
            {
                return Err(HostError::DuplicateAlias.into());
            }
            Uuid::new_v4().to_string()
        };
        let host = RemoteHost {
            id,
            label: label.to_owned(),
            alias: alias.to_owned(),
            server_directory: directory.map(str::to_owned),
            status: ConnectionStatus::Offline,
            connection_detail: None,
        };
        super::registry::write_host(&transaction, &host)?;
        transaction.commit()?;
        Ok(host)
    }

    pub(super) fn remove(&self, id: &str) -> Result<bool, String> {
        (|| -> Result<_, RegistryError> {
            Ok(self
                .0
                .connection()?
                .execute("DELETE FROM remote_hosts WHERE id = ?1", [id])?
                != 0)
        })()
        .map_err(|error| error.to_string())
    }
}

fn valid_label(label: &str) -> bool {
    !label.trim().is_empty()
        && label.chars().count() <= MAX_LABEL_LENGTH
        && !label.chars().any(char::is_control)
}

fn validate_document(document: &HostDocument) -> Result<(), HostError> {
    let invalid = |reason: &str| HostError::InvalidDocument(reason.to_owned());
    if document.version != FORMAT_VERSION {
        return Err(invalid("unknown format version"));
    }
    if document.hosts.len() > MAX_HOSTS {
        return Err(invalid("too many hosts"));
    }
    let mut ids = HashSet::new();
    let mut aliases = HashSet::new();
    for host in &document.hosts {
        if Uuid::parse_str(&host.id)
            .ok()
            .is_none_or(|id| id.hyphenated().to_string() != host.id)
            || !valid_label(&host.label)
            || !super::ssh::valid_alias(&host.alias)
        {
            return Err(invalid("invalid host entry"));
        }
        if !ids.insert(&host.id) || !aliases.insert(host.alias.to_ascii_lowercase()) {
            return Err(invalid("duplicate host entry"));
        }
    }
    Ok(())
}

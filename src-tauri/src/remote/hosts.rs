//! The profile's named SSH destinations. Keys and authentication stay in OpenSSH.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use uuid::Uuid;

const FORMAT_VERSION: u8 = 1;
const MAX_LABEL_LENGTH: usize = 80;
const MAX_HOSTS: usize = 256;
const MAX_FILE_BYTES: u64 = 256 * 1024;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoteHost {
    pub id: String,
    pub label: String,
    pub alias: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HostDocument {
    version: u8,
    hosts: Vec<RemoteHost>,
}

#[derive(Debug, thiserror::Error)]
enum HostError {
    #[error("Remote host registry is unavailable")]
    Unavailable,
    #[error("Could not {operation} the remote host registry: {source}")]
    Io {
        operation: &'static str,
        source: io::Error,
    },
    #[error("Remote host registry is invalid: {0}. It was not changed")]
    InvalidDocument(String),
    #[error("Could not encode the remote host registry: {0}")]
    Encode(serde_json::Error),
    #[error("Enter a host name of 1–{MAX_LABEL_LENGTH} characters without control characters")]
    InvalidLabel,
    #[error("Enter a plain SSH host alias (letters, digits, dots, underscores or hyphens)")]
    InvalidAlias,
    #[error("An existing host's SSH alias cannot be changed. Add a new host instead")]
    ChangedAlias,
    #[error("That SSH alias is already saved")]
    DuplicateAlias,
    #[error("No remote host has that ID")]
    NotFound,
    #[error("At most {MAX_HOSTS} remote hosts can be saved")]
    Limit,
}

pub struct HostRegistry {
    file: PathBuf,
    gate: Mutex<()>,
}

impl HostRegistry {
    pub fn new(path: PathBuf) -> Self {
        Self {
            file: path,
            gate: Mutex::new(()),
        }
    }

    pub fn list(&self) -> Result<Vec<RemoteHost>, String> {
        self.with_hosts(|hosts| Ok(hosts.clone()))
    }

    pub fn get(&self, id: &str) -> Result<RemoteHost, String> {
        self.with_hosts(|hosts| {
            hosts
                .iter()
                .find(|host| host.id == id)
                .cloned()
                .ok_or(HostError::NotFound)
        })
    }

    pub fn save(&self, id: Option<&str>, label: &str, alias: &str) -> Result<RemoteHost, String> {
        let label = label.trim();
        let alias = alias.trim();
        self.with_hosts(|hosts| {
            if !valid_label(label) {
                return Err(HostError::InvalidLabel);
            }
            if !super::ssh::valid_alias(alias) {
                return Err(HostError::InvalidAlias);
            }

            let host = if let Some(id) = id {
                let host = hosts
                    .iter_mut()
                    .find(|host| host.id == id)
                    .ok_or(HostError::NotFound)?;
                if host.alias != alias {
                    return Err(HostError::ChangedAlias);
                }
                if host.label == label {
                    return Ok(host.clone());
                }
                host.label = label.to_owned();
                host.clone()
            } else {
                if hosts.len() >= MAX_HOSTS {
                    return Err(HostError::Limit);
                }
                if hosts
                    .iter()
                    .any(|host| host.alias.eq_ignore_ascii_case(alias))
                {
                    return Err(HostError::DuplicateAlias);
                }
                let host = RemoteHost {
                    id: Uuid::new_v4().to_string(),
                    label: label.to_owned(),
                    alias: alias.to_owned(),
                };
                hosts.push(host.clone());
                host
            };
            self.write(hosts)?;
            Ok(host)
        })
    }

    pub fn remove(&self, id: &str) -> Result<bool, String> {
        self.with_hosts(|hosts| {
            let Some(index) = hosts.iter().position(|host| host.id == id) else {
                return Ok(false);
            };
            hosts.remove(index);
            self.write(hosts)?;
            Ok(true)
        })
    }

    fn with_hosts<T>(
        &self,
        work: impl FnOnce(&mut Vec<RemoteHost>) -> Result<T, HostError>,
    ) -> Result<T, String> {
        let _lock = self
            .gate
            .lock()
            .map_err(|_| HostError::Unavailable.to_string())?;
        let mut hosts = self.read().map_err(|error| error.to_string())?;
        work(&mut hosts).map_err(|error| error.to_string())
    }

    fn read(&self) -> Result<Vec<RemoteHost>, HostError> {
        let io_error = |source| HostError::Io {
            operation: "read",
            source,
        };
        let metadata = match fs::symlink_metadata(&self.file) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(io_error(error)),
        };
        if !metadata.is_file() {
            return Err(HostError::InvalidDocument("not a regular file".into()));
        }
        let mut bytes = Vec::new();
        File::open(&self.file)
            .map_err(io_error)?
            .take(MAX_FILE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(io_error)?;
        if bytes.len() as u64 > MAX_FILE_BYTES {
            return Err(HostError::InvalidDocument("file is too large".into()));
        }
        let document: HostDocument = serde_json::from_slice(&bytes)
            .map_err(|error| HostError::InvalidDocument(error.to_string()))?;
        validate_document(&document)?;
        Ok(document.hosts)
    }

    fn write(&self, hosts: &[RemoteHost]) -> Result<(), HostError> {
        let bytes = serde_json::to_vec_pretty(&HostDocument {
            version: FORMAT_VERSION,
            hosts: hosts.to_vec(),
        })
        .map_err(HostError::Encode)?;
        write_atomically(&self.file, &bytes).map_err(|source| HostError::Io {
            operation: "save",
            source,
        })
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

fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    // NamedTempFile opens a fresh adjacent file with permission 0600 on Unix.
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiple_hosts_reload_and_renaming_preserves_the_id() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("profile").join("remote-hosts.json");
        let hosts = HostRegistry::new(file.clone());
        assert!(hosts.list().unwrap().is_empty());
        assert!(!file.exists());
        let desktop = hosts.save(None, " Gaming PC ", " game-pc ").unwrap();
        let laptop = hosts.save(None, "Laptop", "dev-laptop").unwrap();
        assert_ne!(desktop.id, laptop.id);
        assert_eq!(desktop.label, "Gaming PC");
        assert_eq!(desktop.alias, "game-pc");
        let renamed = hosts
            .save(Some(&desktop.id), "Linux builder", &desktop.alias)
            .unwrap();
        assert_eq!(renamed.id, desktop.id);
        assert_eq!(renamed.alias, desktop.alias);
        let restarted = HostRegistry::new(file);
        assert_eq!(restarted.list().unwrap(), [renamed.clone(), laptop.clone()]);
        assert_eq!(restarted.get(&renamed.id).unwrap(), renamed);
        assert!(restarted.remove(&desktop.id).unwrap());
        assert!(!restarted.remove(&desktop.id).unwrap());
        assert!(restarted.get(&desktop.id).is_err());
        assert_eq!(restarted.list().unwrap(), [laptop]);
        assert_ne!(
            restarted.save(None, "Re-added", "game-pc").unwrap().id,
            desktop.id,
        );
    }

    #[test]
    fn invalid_or_duplicate_changes_leave_saved_hosts_intact() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("remote-hosts.json");
        let hosts = HostRegistry::new(file.clone());
        let host = hosts.save(None, "Computer", "remote-pc").unwrap();
        let saved = fs::read(&file).unwrap();
        assert!(hosts.save(None, "Duplicate", "REMOTE-PC").is_err());
        assert!(hosts.save(None, "Bad label\u{7}", "other").is_err());
        assert!(
            hosts
                .save(None, "Options are not hosts", "-oProxyCommand")
                .is_err()
        );
        assert!(hosts.save(Some(&host.id), "Computer", "new-alias").is_err());
        assert!(hosts.save(Some("missing"), "Missing", "pc").is_err());
        assert_eq!(fs::read(&file).unwrap(), saved);
        assert_eq!(hosts.list().unwrap(), [host]);
    }

    #[test]
    fn corruption_is_reported_and_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("remote-hosts.json");
        let hosts = HostRegistry::new(file.clone());
        for invalid in [
            "{partial",
            r#"{"version":2,"hosts":[]}"#,
            r#"{"version":1,"hosts":[{"id":"x","label":"Test","alias":"build-pc"}]}"#,
        ] {
            fs::write(&file, invalid).unwrap();
            assert!(hosts.list().unwrap_err().contains("not changed"));
            assert!(hosts.save(None, "Computer", "build-pc").is_err());
            assert!(hosts.remove("missing").is_err());
            assert_eq!(fs::read_to_string(&file).unwrap(), invalid);
        }
    }

    #[test]
    fn simultaneous_updates_do_not_drop_hosts() {
        let dir = tempfile::tempdir().unwrap();
        let hosts = HostRegistry::new(dir.path().join("remote-hosts.json"));
        std::thread::scope(|scope| {
            for index in 0..16 {
                let hosts = &hosts;
                scope.spawn(move || {
                    hosts
                        .save(
                            None,
                            &format!("Computer {index}"),
                            &format!("build-{index}"),
                        )
                        .unwrap();
                });
            }
        });
        assert_eq!(hosts.list().unwrap().len(), 16);
    }

    #[cfg(unix)]
    #[test]
    fn writes_are_owner_only_and_do_not_follow_a_registry_symlink() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("remote-hosts.json");
        let hosts = HostRegistry::new(file.clone());
        let host = hosts.save(None, "Computer", "remote-pc").unwrap();
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
        hosts.save(Some(&host.id), "Renamed", &host.alias).unwrap();
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let other = dir.path().join("victim");
        fs::rename(&file, &other).unwrap();
        let saved = fs::read(&other).unwrap();
        symlink(&other, &file).unwrap();
        assert!(hosts.list().is_err());
        assert!(hosts.save(None, "Other PC", "other-pc").is_err());
        assert_eq!(fs::read(other).unwrap(), saved);
    }
}

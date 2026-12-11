use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, MutexGuard};

use lynx_server::rpc::RemoteCheckout;
use rusqlite::{Connection, TransactionBehavior, params};
use serde::Deserialize;
use uuid::Uuid;

use super::hosts::{self, HostError, RemoteHost};
use super::{MAX_CHECKOUTS, RemoteWorkspace};
use crate::persistence::AppDatabase;

const MAX_LEGACY_BYTES: u64 = 256 * 1024;

#[derive(Debug, thiserror::Error)]
pub(super) enum RegistryError {
    #[error("Remote registry: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("Could not import remote registry: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Could not import remote registry: {0}")]
    Io(#[from] io::Error),
    #[error(transparent)]
    Host(#[from] HostError),
    #[error("The remote checkout list is invalid. It was not changed.")]
    InvalidCheckouts,
}

pub(super) struct Registry {
    database: Arc<AppDatabase>,
    legacy: PathBuf,
    archived: std::sync::atomic::AtomicBool,
}

impl Registry {
    pub(super) fn new(database: Arc<AppDatabase>, legacy: PathBuf) -> Self {
        Self {
            database,
            legacy,
            archived: false.into(),
        }
    }

    pub(super) fn connection(&self) -> Result<MutexGuard<'_, Connection>, RegistryError> {
        use std::sync::atomic::Ordering;
        let mut connection = self.database.lock();
        if self.archived.load(Ordering::Relaxed) {
            return Ok(connection);
        }
        let hosts_path = self.legacy.join("hosts.json");
        let checkouts_path = self.legacy.join("checkouts.json");
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let imported: bool = transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM remote_registry_import)",
            [],
            |row| row.get(0),
        )?;
        if !imported {
            for host in hosts::read_legacy(&hosts_path)? {
                write_host(&transaction, &host)?;
            }
            for workspace in read_checkouts(&checkouts_path)? {
                write_checkout(&transaction, &workspace)?;
            }
            transaction.execute("INSERT INTO remote_registry_import(id) VALUES (1)", [])?;
        }
        transaction.commit()?;

        // The commit comes first so an interruption can only leave a backup to rename.
        let mut archived = true;
        for path in [&hosts_path, &checkouts_path] {
            let backup = path.with_extension("json.migrated");
            if let Err(error) = fs::rename(path, backup)
                && error.kind() != io::ErrorKind::NotFound
            {
                archived = false;
                log::warn!(
                    "Could not archive legacy remote registry {}: {error}",
                    path.display()
                );
            }
        }
        self.archived.store(archived, Ordering::Relaxed);
        Ok(connection)
    }

    pub(super) fn hosts(&self) -> Result<Vec<RemoteHost>, RegistryError> {
        let database = self.connection()?;
        read_hosts(&database)
    }

    pub(super) fn checkouts(&self) -> Result<Vec<RemoteWorkspace>, RegistryError> {
        let database = self.connection()?;
        let mut query = database.prepare("SELECT id, host_id, path, git_common_dir, git_identity,
            branch, head, linked_repo_id, scope_id, display_name FROM remote_checkouts ORDER BY rowid")?;
        Ok(query
            .query_map([], |row| {
                Ok(RemoteWorkspace {
                    id: row.get(0)?,
                    host_id: row.get(1)?,
                    checkout: RemoteCheckout {
                        path: row.get(2)?,
                        git_common_dir: row.get(3)?,
                        git_identity: row.get(4)?,
                        branch: row.get(5)?,
                        head: row.get(6)?,
                    },
                    linked_repo_id: row.get(7)?,
                    scope_id: row.get(8)?,
                    display_name: row.get(9)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?)
    }

    pub(super) fn store_checkouts(
        &self,
        workspaces: &[RemoteWorkspace],
    ) -> Result<(), RegistryError> {
        let mut database = self.connection()?;
        let transaction = database.transaction()?;
        transaction.execute("DELETE FROM remote_checkouts", [])?;
        for workspace in workspaces {
            write_checkout(&transaction, workspace)?;
        }
        transaction.commit()?;
        Ok(())
    }
}

pub(super) fn write_host(connection: &Connection, host: &RemoteHost) -> rusqlite::Result<()> {
    connection.execute(
        "INSERT INTO remote_hosts (id, label, alias, server_directory)
        VALUES (?1, ?2, ?3, ?4) ON CONFLICT(id) DO UPDATE SET label = excluded.label,
        server_directory = excluded.server_directory",
        params![host.id, host.label, host.alias, host.server_directory],
    )?;
    Ok(())
}

pub(super) fn read_hosts(connection: &Connection) -> Result<Vec<RemoteHost>, RegistryError> {
    let mut query = connection
        .prepare("SELECT id, label, alias, server_directory FROM remote_hosts ORDER BY rowid")?;
    Ok(query
        .query_map([], |row| {
            Ok(RemoteHost {
                id: row.get(0)?,
                label: row.get(1)?,
                alias: row.get(2)?,
                server_directory: row.get(3)?,
                status: Default::default(),
                connection_detail: None,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?)
}

fn write_checkout(connection: &Connection, workspace: &RemoteWorkspace) -> rusqlite::Result<()> {
    let checkout = &workspace.checkout;
    connection.execute("INSERT INTO remote_checkouts (id, host_id, path, git_common_dir, git_identity,
        branch, head, linked_repo_id, scope_id, display_name) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![workspace.id, workspace.host_id, checkout.path, checkout.git_common_dir, checkout.git_identity,
            checkout.branch, checkout.head, workspace.linked_repo_id, workspace.scope_id, workspace.display_name])?;
    Ok(())
}

pub(super) fn read_legacy(path: &Path) -> Result<Option<Vec<u8>>, RegistryError> {
    match path.symlink_metadata() {
        Ok(metadata) if metadata.is_file() && metadata.len() <= MAX_LEGACY_BYTES => {}
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Expected a bounded regular registry file.",
            )
            .into());
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_LEGACY_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_LEGACY_BYTES {
        return Err(
            io::Error::new(io::ErrorKind::InvalidData, "Legacy registry is too large.").into(),
        );
    }
    Ok(Some(bytes))
}

#[derive(Deserialize)]
struct CheckoutDocument {
    version: u8,
    workspaces: Vec<RemoteWorkspace>,
}

fn read_checkouts(file: &Path) -> Result<Vec<RemoteWorkspace>, RegistryError> {
    let Some(bytes) = read_legacy(file)? else {
        return Ok(Vec::new());
    };
    let document: CheckoutDocument = serde_json::from_slice(&bytes)?;
    let mut ids = BTreeSet::new();
    if document.version != 1
        || document.workspaces.len() > MAX_CHECKOUTS
        || document.workspaces.iter().any(|workspace| {
            Uuid::parse_str(&workspace.id).is_err()
                || Uuid::parse_str(&workspace.host_id).is_err()
                || !ids.insert(&workspace.id)
        })
    {
        return Err(RegistryError::InvalidCheckouts);
    }
    Ok(document.workspaces)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::hosts::HostRegistry;

    #[test]
    fn imports_hosts_and_checkouts_once_and_preserves_existing_ids() {
        let temp = tempfile::tempdir().unwrap();
        let database = Arc::new(AppDatabase::open(&temp.path().join("app.db")).unwrap());
        let hosts = temp.path().join("hosts.json");
        let checkouts = temp.path().join("checkouts.json");
        let host = Uuid::new_v4().to_string();
        let workspace = Uuid::new_v4().to_string();
        fs::write(
            &hosts,
            serde_json::to_vec(&serde_json::json!({
                "version": 1, "hosts": [{ "id": host, "alias": "builder", "label": "Build" }]
            }))
            .unwrap(),
        )
        .unwrap();
        fs::write(&checkouts, serde_json::to_vec(&serde_json::json!({
            "version": 1, "workspaces": [{
                "id": workspace, "hostId": host, "checkout": {
                    "path": "/remote/work", "gitCommonDir": "/remote/work/.git", "gitIdentity": "1:2",
                    "head": "", "branch": "main"
                }, "displayName": "Imported"
            }]
        })).unwrap()).unwrap();

        let registry = Arc::new(Registry::new(
            Arc::clone(&database),
            temp.path().to_path_buf(),
        ));
        let hosts_registry = HostRegistry(Arc::clone(&registry));
        assert_eq!(hosts_registry.get(&host).unwrap().server_directory, None);
        let imported = &registry.checkouts().unwrap()[0];
        assert_eq!(imported.id, workspace);
        assert_eq!(imported.host_id, host);
        assert_eq!(imported.display_name.as_deref(), Some("Imported"));
        assert!(hosts.with_extension("json.migrated").is_file());
        assert!(checkouts.with_extension("json.migrated").is_file());
        assert!(!hosts.exists());
        assert!(!checkouts.exists());
        assert!(hosts_registry.remove(&host).is_err());

        hosts_registry
            .save(Some(&host), "Renamed", "builder", Some("/opt/lynx"))
            .unwrap();
        let reopened = Registry::new(database, temp.path().to_path_buf());
        assert_eq!(
            reopened.hosts().unwrap()[0].server_directory.as_deref(),
            Some("/opt/lynx")
        );
        assert_eq!(reopened.checkouts().unwrap().len(), 1);
    }

    #[test]
    fn rejected_checkout_import_keeps_both_legacy_files_and_allows_retry() {
        let temp = tempfile::tempdir().unwrap();
        let database = Arc::new(AppDatabase::open(&temp.path().join("app.db")).unwrap());
        let host = Uuid::new_v4().to_string();
        let hosts = temp.path().join("hosts.json");
        let checkouts = temp.path().join("checkouts.json");
        fs::write(
            &hosts,
            serde_json::to_vec(&serde_json::json!({
                "version": 1, "hosts": [{ "id": host, "alias": "builder", "label": "Build" }]
            }))
            .unwrap(),
        )
        .unwrap();
        fs::write(&checkouts, "{partial").unwrap();

        let registry = Registry::new(database, temp.path().to_path_buf());
        assert!(registry.hosts().is_err());
        assert!(hosts.is_file());
        assert_eq!(fs::read_to_string(&checkouts).unwrap(), "{partial");

        fs::write(&checkouts, r#"{"version":1,"workspaces":[]}"#).unwrap();
        assert_eq!(registry.hosts().unwrap()[0].id, host);
        assert!(!hosts.exists());
        assert!(!checkouts.exists());
    }
}

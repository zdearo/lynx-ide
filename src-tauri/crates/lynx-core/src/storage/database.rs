//! The app's SQLite file: opening, migrating and the one connection to it.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, ErrorCode};

use super::schema_migrations::{self, MigrationError};

#[derive(Debug, thiserror::Error)]
pub enum DatabaseError {
    #[error("could not prepare the app data directory {path}: {source}")]
    DataDirectory {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("app database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    Migration(#[from] MigrationError),
    #[error("invalid stored data: {0}")]
    InvalidData(String),
}

/// App state in a single SQLite file. One connection behind a mutex is enough
/// while all writers live in this process; revisit when the PTY daemon (a second
/// process) starts writing, which WAL mode already tolerates.
pub struct Database {
    connection: Mutex<Connection>,
}

impl Database {
    pub fn open(path: &Path) -> Result<Self, DatabaseError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|source| DatabaseError::DataDirectory {
                path: parent.to_owned(),
                source,
            })?;
        }

        let connection = match open_and_migrate(path) {
            Err(DatabaseError::Sqlite(error)) if is_not_a_database(&error) => {
                // Keep the unreadable file for recovery instead of overwriting it.
                set_aside(path)?;
                open_and_migrate(path)?
            }
            other => other?,
        };
        Ok(Self {
            connection: Mutex::new(connection),
        })
    }

    pub fn lock(&self) -> MutexGuard<'_, Connection> {
        // Each statement is atomic in SQLite, so a poisoned lock holds no half-applied state.
        self.connection
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

fn open_and_migrate(path: &Path) -> Result<Connection, DatabaseError> {
    let mut connection = Connection::open(path)?;
    connection.busy_timeout(Duration::from_secs(5))?;
    // A transaction that reads and then writes fails at once, ignoring the timeout, when another
    // connection wrote in between; taking the write lock at the start waits instead.
    connection.set_transaction_behavior(rusqlite::TransactionBehavior::Immediate);
    // WAL lets readers and a writer overlap and is safe with NORMAL syncing.
    connection
        .pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get::<_, String>(0))?;
    connection.pragma_update(None, "synchronous", "NORMAL")?;
    connection.pragma_update(None, "foreign_keys", true)?;
    schema_migrations::migrate(&mut connection)?;
    Ok(connection)
}

fn is_not_a_database(error: &rusqlite::Error) -> bool {
    matches!(
        error,
        rusqlite::Error::SqliteFailure(failure, _) if failure.code == ErrorCode::NotADatabase
    )
}

fn set_aside(path: &Path) -> Result<(), DatabaseError> {
    let seconds = now_seconds();
    for suffix in ["", "-wal", "-shm"] {
        let mut source = path.as_os_str().to_owned();
        source.push(suffix);
        let source = PathBuf::from(source);
        if !source.exists() {
            continue;
        }
        let mut target = path.as_os_str().to_owned();
        target.push(format!(".corrupt-{seconds}{suffix}"));
        fs::rename(&source, PathBuf::from(target)).map_err(|error| {
            DatabaseError::DataDirectory {
                path: source,
                source: error,
            }
        })?;
    }
    Ok(())
}

pub fn now_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_transaction_that_reads_first_waits_for_another_writer_instead_of_failing() {
        let folder = tempfile::tempdir().expect("folder");
        let path = folder.path().join("app.db");
        let first = Database::open(&path).expect("database");
        let second = Database::open(&path).expect("database");
        first
            .lock()
            .execute_batch("CREATE TABLE t (x INTEGER)")
            .expect("table");
        let mut connection = first.lock();
        let reading = connection.transaction().expect("transaction");
        let count: i64 = reading
            .query_row("SELECT count(*) FROM t", [], |row| row.get(0))
            .expect("read");
        let other =
            std::thread::spawn(move || second.lock().execute("INSERT INTO t VALUES (1)", []));
        std::thread::sleep(Duration::from_millis(100));
        reading
            .execute("INSERT INTO t VALUES (?1)", [count])
            .expect("write after the read");
        reading.commit().expect("commit");
        other
            .join()
            .expect("thread")
            .expect("the other writer waited");
    }
}

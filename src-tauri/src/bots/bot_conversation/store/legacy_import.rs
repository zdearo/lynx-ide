//! Opening the database: creating it, migrating v1 to v2, and importing the legacy JSON once.

use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use rusqlite::{Connection, TransactionBehavior};

use crate::unix_secs::UnixSecs;

use super::super::{BotError, ChatMessage, LEGACY_CONVERSATION_FILE};
use super::schema::{
    DATABASE_FILE, SCHEMA, SCHEMA_VERSION, connect, create_private, insert_or_ignore, migrate_v1,
    version,
};

pub(crate) fn legacy_time(dir: &Path) -> Result<Option<UnixSecs>, BotError> {
    match fs::metadata(dir.join(LEGACY_CONVERSATION_FILE)) {
        Ok(meta) => Ok(Some(UnixSecs::from_system_time(meta.modified()?))),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

pub(crate) fn open(dir: &Path, create: bool) -> Result<Option<Connection>, BotError> {
    let file = dir.join(DATABASE_FILE);
    if !file.try_exists()? {
        if !create && !dir.join(LEGACY_CONVERSATION_FILE).try_exists()? {
            return Ok(None);
        }
        if create {
            fs::create_dir_all(dir)?;
        }
        create_private(&file)?;
    }
    let mut db = connect(&file)?;
    if version(&db)? != SCHEMA_VERSION {
        initialize(dir, &mut db)?;
    }
    Ok(Some(db))
}

/// Import, schema version and timestamp become visible together. The JSON is never rewritten or replayed.
fn initialize(dir: &Path, db: &mut Connection) -> Result<(), BotError> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    match version(&tx)? {
        SCHEMA_VERSION => {}
        1 => {
            migrate_v1(&tx)?;
            tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        }
        0 => {
            let legacy = match fs::read_to_string(dir.join(LEGACY_CONVERSATION_FILE)) {
                Ok(text) => serde_json::from_str::<Vec<ChatMessage>>(&text)?,
                Err(error) if error.kind() == ErrorKind::NotFound => Vec::new(),
                Err(error) => return Err(error.into()),
            };
            tx.execute_batch(SCHEMA)?;
            for (slot, message) in (1_i64..).zip(&legacy) {
                insert_or_ignore(&tx, (slot, 0), message)?;
            }
            let time = legacy_time(dir)?.unwrap_or_default();
            tx.execute(
                "INSERT INTO conversation_metadata(id, updated_at) VALUES (1, ?1)",
                [time.get()],
            )?;
            tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        }
        _ => return Err(BotError::ConversationVersion),
    }
    tx.commit()?;
    Ok(())
}

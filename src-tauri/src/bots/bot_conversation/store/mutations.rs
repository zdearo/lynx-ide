//! Writing the conversation: appends, whole rewrites and inserting a reply next to its target.

use std::path::Path;

use rusqlite::{TransactionBehavior, params};

use super::super::{BotError, ChatMessage};
use super::legacy_import::open;
use super::schema::{insert, next_slot, position_of, touch};

fn write_transaction(
    dir: &Path,
    change: impl FnOnce(&rusqlite::Connection) -> Result<bool, BotError>,
) -> Result<(), BotError> {
    let Some(mut db) = open(dir, true)? else {
        return Err(BotError::Io(std::io::Error::other(
            "missing conversation database",
        )));
    };
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if change(&tx)? {
        touch(&tx)?;
    }
    tx.commit()?;
    Ok(())
}

pub(crate) fn append(dir: &Path, messages: &[ChatMessage]) -> Result<(), BotError> {
    write_transaction(dir, |db| {
        let mut slot = next_slot(db)?;
        let mut changed = false;
        for message in messages {
            if position_of(db, &message.id)?.is_none() {
                insert(db, (slot, 0), message)?;
                slot += 1;
                changed = true;
            }
        }
        Ok(changed)
    })
}

pub(crate) fn write(dir: &Path, messages: &[ChatMessage]) -> Result<(), BotError> {
    write_transaction(dir, |db| {
        db.execute("DELETE FROM messages", [])?;
        for (slot, message) in (1_i64..).zip(messages) {
            insert(db, (slot, 0), message)?;
        }
        Ok(true)
    })
}

pub(crate) fn insert_next_to(
    dir: &Path,
    target_id: &str,
    message: &ChatMessage,
    after: bool,
) -> Result<(), BotError> {
    write_transaction(dir, |db| {
        if position_of(db, &message.id)?.is_some() {
            return Ok(false);
        }
        let Some((slot, placement)) = position_of(db, target_id)? else {
            insert(db, (next_slot(db)?, 0), message)?;
            return Ok(true);
        };
        let insertion = placement + i64::from(after);
        // Shift only the replies in this slot. The temporary negative positions avoid key collisions.
        db.execute(
            "UPDATE messages SET placement = -(placement + 1) WHERE slot = ?1 AND placement >= ?2",
            params![slot, insertion],
        )?;
        db.execute(
            "UPDATE messages SET placement = -placement WHERE slot = ?1 AND placement < 0",
            [slot],
        )?;
        insert(db, (slot, insertion), message)?;
        Ok(true)
    })
}

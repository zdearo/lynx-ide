//! Reading windows of the conversation, always through the published-request rule.

use std::path::Path;

use rusqlite::{OptionalExtension, params};

use crate::unix_secs::UnixSecs;

use super::super::{BotError, ChatMessage, ConversationPage};
use super::legacy_import::{legacy_time, open};
use super::schema::{
    DATABASE_FILE, MAX_PAGE, PUBLISHED_REQUEST, Position, SCHEMA_VERSION, chat_rows, connect,
    position_of, version,
};

pub(crate) fn read(dir: &Path) -> Result<Vec<ChatMessage>, BotError> {
    let Some(db) = open(dir, false)? else {
        return Ok(Vec::new());
    };
    chat_rows(
        &db,
        "SELECT body FROM messages ORDER BY slot, placement",
        [],
    )
}

pub(crate) fn published_history(dir: &Path) -> Result<Vec<ChatMessage>, BotError> {
    let Some(db) = open(dir, false)? else {
        return Ok(Vec::new());
    };
    chat_rows(
        &db,
        &format!(
            "SELECT m.body FROM messages AS m WHERE {PUBLISHED_REQUEST} ORDER BY m.slot, m.placement"
        ),
        [],
    )
}

/// Called only with no live answer, before a retry can reuse its reply ID. A request
/// from an unfinished attempt must not attach itself to a later answer by that ID.
/// Requests whose reply settled (stopped or failed included) are published, not discarded.
pub(crate) fn discard_unpublished_requests(dir: &Path) -> Result<(), BotError> {
    // Restart recovery must not eagerly import every legacy history.
    if !dir.join(DATABASE_FILE).try_exists()? {
        return Ok(());
    }
    if let Some(db) = open(dir, false)? {
        let discarded = db.execute(
            &format!("DELETE FROM messages AS m WHERE m.pending = 1 AND NOT {PUBLISHED_REQUEST}"),
            [],
        )?;
        if discarded > 0 {
            log::warn!(
                "discarded {discarded} access request(s) whose reply never landed in {}",
                dir.display()
            );
        }
    }
    Ok(())
}

pub(crate) fn page(
    dir: &Path,
    before: Option<&str>,
    limit: u32,
) -> Result<ConversationPage, BotError> {
    let Some(mut db) = open(dir, false)? else {
        if before.is_some() {
            return Err(BotError::UnknownHistoryCursor);
        }
        return Ok(ConversationPage {
            messages: Vec::new(),
            older_cursor: None,
            newer_cursor: None,
            pending_requests: Vec::new(),
        });
    };
    let tx = db.transaction()?;
    let upper = before
        .map(|id| position_of(&tx, id)?.ok_or(BotError::UnknownHistoryCursor))
        .transpose()?
        .unwrap_or((i64::MAX, i64::MAX));
    let limit = limit.clamp(1, MAX_PAGE);
    let mut rows = before_position(&tx, upper, limit + 1)?;
    let has_older = rows.len() > limit as usize;
    if has_older {
        rows.pop();
    }
    rows.reverse();
    let result = complete_page(&tx, rows, has_older, before.is_some())?;
    tx.commit()?;
    Ok(result)
}

fn before_position(
    db: &rusqlite::Connection,
    upper: Position,
    limit: u32,
) -> Result<Vec<ChatMessage>, BotError> {
    chat_rows(
        db,
        &format!(
            "SELECT m.body FROM messages AS m WHERE (m.slot, m.placement) < (?1, ?2)
         AND {PUBLISHED_REQUEST} ORDER BY m.slot DESC, m.placement DESC LIMIT ?3"
        ),
        params![upper.0, upper.1, limit],
    )
}

fn after_position(
    db: &rusqlite::Connection,
    lower: Position,
    limit: u32,
) -> Result<Vec<ChatMessage>, BotError> {
    chat_rows(
        db,
        &format!(
            "SELECT m.body FROM messages AS m WHERE (m.slot, m.placement) > (?1, ?2)
         AND {PUBLISHED_REQUEST} ORDER BY m.slot, m.placement LIMIT ?3"
        ),
        params![lower.0, lower.1, limit],
    )
}

pub(crate) fn page_after(
    dir: &Path,
    after: &str,
    limit: u32,
) -> Result<ConversationPage, BotError> {
    let mut db = open(dir, false)?.ok_or(BotError::UnknownHistoryCursor)?;
    let tx = db.transaction()?;
    let cursor = position_of(&tx, after)?.ok_or(BotError::UnknownHistoryCursor)?;
    let limit = limit.clamp(1, MAX_PAGE);
    let mut rows = after_position(&tx, cursor, limit + 1)?;
    let has_newer = rows.len() > limit as usize;
    rows.truncate(limit as usize);
    let result = complete_page(&tx, rows, true, has_newer)?;
    tx.commit()?;
    Ok(result)
}

pub(crate) fn page_around(
    dir: &Path,
    message: &str,
    limit: u32,
) -> Result<ConversationPage, BotError> {
    let mut db = open(dir, false)?.ok_or(BotError::UnknownHistoryCursor)?;
    let tx = db.transaction()?;
    let (slot, placement, body): (i64, i64, String) = tx
        .query_row(
            &format!(
                "SELECT m.slot, m.placement, m.body FROM messages AS m
                 WHERE m.id = ?1 AND {PUBLISHED_REQUEST}"
            ),
            [message],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?
        .ok_or(BotError::UnknownHistoryCursor)?;
    let limit = limit.clamp(1, MAX_PAGE);
    let mut preceding = before_position(&tx, (slot, placement), limit)?;
    let nominal_older = (limit / 2).min(preceding.len() as u32);
    let space = limit - nominal_older - 1;
    let mut following = after_position(&tx, (slot, placement), space + 1)?;
    let has_newer = following.len() > space as usize;
    following.truncate(space as usize);
    let take_older = limit as usize - following.len() - 1;
    let has_older = preceding.len() > take_older;
    preceding.truncate(take_older);
    preceding.reverse();
    preceding.push(serde_json::from_str(&body)?);
    preceding.extend(following);
    let result = complete_page(&tx, preceding, has_older, has_newer)?;
    tx.commit()?;
    Ok(result)
}

fn complete_page(
    db: &rusqlite::Connection,
    rows: Vec<ChatMessage>,
    has_older: bool,
    has_newer: bool,
) -> Result<ConversationPage, BotError> {
    let older_cursor = if has_older {
        rows.first().map(|row| row.id.clone())
    } else {
        None
    };
    let newer_cursor = has_newer
        .then(|| rows.last().map(|row| row.id.clone()))
        .flatten();
    let pending_requests = chat_rows(
        db,
        &format!(
            "SELECT m.body FROM messages AS m WHERE m.pending = 1
         AND {PUBLISHED_REQUEST} ORDER BY m.slot, m.placement"
        ),
        [],
    )?
    .into_iter()
    .filter(|request| !rows.iter().any(|row| row.id == request.id))
    .collect();
    Ok(ConversationPage {
        messages: rows,
        older_cursor,
        newer_cursor,
        pending_requests,
    })
}

pub(crate) fn latest_visible(dir: &Path) -> Result<Option<ChatMessage>, BotError> {
    let Some(db) = open(dir, false)? else {
        return Ok(None);
    };
    let body = db
        .query_row(
            &format!(
                "SELECT m.body FROM messages AS m WHERE m.visible = 1
         AND {PUBLISHED_REQUEST}
         AND instr(m.body, '\"private\":{{') = 0 ORDER BY m.slot DESC, m.placement DESC LIMIT 1"
            ),
            [],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    body.map(|body| Ok(serde_json::from_str::<ChatMessage>(&body)?))
        .transpose()
}

/// Listing threads does not create or migrate a database; opening its history does.
/// A v1 file still answers from its metadata table until the first open migrates it.
pub(crate) fn updated_at(dir: &Path) -> Result<Option<UnixSecs>, BotError> {
    let file = dir.join(DATABASE_FILE);
    if !file.try_exists()? {
        return legacy_time(dir);
    }
    let db = connect(&file)?;
    match version(&db)? {
        0 => legacy_time(dir),
        1 | SCHEMA_VERSION => Ok(Some(UnixSecs::new(db.query_row(
            "SELECT updated_at FROM conversation_metadata WHERE id = 1",
            [],
            |row| row.get(0),
        )?))),
        _ => Err(BotError::ConversationVersion),
    }
}

//! The conversation database layout: schema v2 carries, as columns, what v1 read out of the
//! JSON body (`author`, `stopped`, the request's `afterReply`, whether a request is present).

use std::fs::OpenOptions;
use std::io::ErrorKind;
use std::path::Path;

use rusqlite::{Connection, OpenFlags, OptionalExtension, params};

use crate::bots::bot_access::AccessState;
use crate::unix_secs::UnixSecs;

use super::super::{Author, BotError, ChatMessage};

pub(crate) const DATABASE_FILE: &str = "conversation.sqlite3";
pub(crate) const SCHEMA_VERSION: u32 = 2;
pub(crate) const MAX_PAGE: u32 = 100;
pub(crate) type Position = (i64, i64);

pub(crate) const SCHEMA: &str = "
    CREATE TABLE messages (
        slot        INTEGER NOT NULL,
        placement   INTEGER NOT NULL,
        id          TEXT NOT NULL UNIQUE,
        body        TEXT NOT NULL,
        pending     INTEGER NOT NULL,
        visible     INTEGER NOT NULL,
        author      TEXT NOT NULL,
        stopped     INTEGER NOT NULL,
        after_reply TEXT,
        has_request INTEGER NOT NULL,
        PRIMARY KEY (slot, placement)
    ) WITHOUT ROWID;
    CREATE INDEX pending_messages ON messages (slot, placement) WHERE pending = 1;
    CREATE INDEX visible_messages ON messages (slot, placement) WHERE visible = 1;
    CREATE TABLE conversation_metadata (
        id         INTEGER PRIMARY KEY CHECK (id = 1),
        updated_at INTEGER NOT NULL
    );";

// The one published rule, over columns (the Rust mirror is `reply_settles`): a pending
// request anchored to a reply is published once that reply has settled — the bot's answer,
// stopped or not, or the error placeholder — and only a reply that never landed hides it.
pub(crate) const PUBLISHED_REQUEST: &str = "(m.pending = 0
    OR m.after_reply IS NULL
    OR EXISTS (
        SELECT 1 FROM messages AS reply
        WHERE reply.id = m.after_reply
          AND reply.has_request = 0
          AND reply.author IN ('bot', 'error')
    ))";

pub(crate) fn connect(file: &Path) -> Result<Connection, BotError> {
    Ok(Connection::open_with_flags(
        file,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?)
}

/// The empty database file is private even before SQLite starts its first transaction.
pub(crate) fn create_private(file: &Path) -> Result<(), BotError> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    match options.open(file) {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error.into()),
    }
}

pub(crate) fn version(db: &Connection) -> Result<u32, rusqlite::Error> {
    db.pragma_query_value(None, "user_version", |row| row.get(0))
}

/// v1 -> v2: add the columns and fill them from the JSON bodies already stored.
pub(crate) fn migrate_v1(tx: &Connection) -> Result<(), BotError> {
    tx.execute_batch(
        "ALTER TABLE messages ADD COLUMN author TEXT NOT NULL DEFAULT 'bot';
         ALTER TABLE messages ADD COLUMN stopped INTEGER NOT NULL DEFAULT 0;
         ALTER TABLE messages ADD COLUMN after_reply TEXT;
         ALTER TABLE messages ADD COLUMN has_request INTEGER NOT NULL DEFAULT 0;",
    )?;
    tx.execute(
        "UPDATE messages SET
            author = coalesce(json_extract(body, '$.author'), 'user'),
            stopped = coalesce(json_extract(body, '$.stopped'), 0),
            after_reply = json_extract(body, '$.request.afterReply'),
            has_request = json_extract(body, '$.request') IS NOT NULL",
        [],
    )?;
    Ok(())
}

fn author_name(author: Author) -> &'static str {
    match author {
        Author::User => "user",
        Author::Bot => "bot",
        Author::Error => "error",
    }
}

pub(crate) fn insert(
    db: &Connection,
    position: Position,
    message: &ChatMessage,
) -> Result<(), BotError> {
    insert_row(db, position, message, false)
}

/// Legacy import only: a repeated id in the old JSON is skipped, not fatal to the thread.
pub(crate) fn insert_or_ignore(
    db: &Connection,
    position: Position,
    message: &ChatMessage,
) -> Result<(), BotError> {
    insert_row(db, position, message, true)
}

fn insert_row(
    db: &Connection,
    (slot, placement): Position,
    message: &ChatMessage,
    or_ignore: bool,
) -> Result<(), BotError> {
    let pending = message
        .request
        .as_ref()
        .is_some_and(|request| request.state == AccessState::Pending);
    let visible = message.author != Author::Error
        && (!message.text.trim().is_empty() || message.image.is_some());
    let sql = format!(
        "INSERT {} INTO messages(slot, placement, id, body, pending, visible, author, stopped, after_reply, has_request)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        if or_ignore { "OR IGNORE" } else { "" }
    );
    db.prepare_cached(&sql)?.execute(params![
        slot,
        placement,
        message.id,
        serde_json::to_string(message)?,
        pending,
        visible,
        author_name(message.author),
        message.stopped,
        message
            .request
            .as_ref()
            .and_then(|request| request.after_reply.as_deref()),
        message.request.is_some(),
    ])?;
    Ok(())
}

pub(crate) fn touch(db: &Connection) -> Result<(), BotError> {
    db.execute(
        "UPDATE conversation_metadata SET updated_at = max(updated_at, ?1) WHERE id = 1",
        [UnixSecs::now().get()],
    )?;
    Ok(())
}

pub(crate) fn next_slot(db: &Connection) -> Result<i64, BotError> {
    Ok(db.query_row(
        "SELECT coalesce(max(slot), 0) + 1 FROM messages",
        [],
        |row| row.get(0),
    )?)
}

pub(crate) fn position_of(db: &Connection, id: &str) -> Result<Option<Position>, BotError> {
    Ok(db
        .query_row(
            "SELECT slot, placement FROM messages WHERE id = ?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}

pub(crate) fn chat_rows(
    db: &Connection,
    sql: &str,
    parameters: impl rusqlite::Params,
) -> Result<Vec<ChatMessage>, BotError> {
    let mut query = db.prepare_cached(sql)?;
    query
        .query_map(parameters, |row| row.get::<_, String>(0))?
        .map(|row| Ok(serde_json::from_str(&row?)?))
        .collect()
}

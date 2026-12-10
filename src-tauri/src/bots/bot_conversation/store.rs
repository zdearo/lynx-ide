use std::fs::{self, OpenOptions};
use std::io::ErrorKind;
use std::path::Path;

use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};

use crate::bots::bot_access::AccessState;
use crate::unix_secs::UnixSecs;

use super::{Author, BotError, ChatMessage, ConversationPage, LEGACY_CONVERSATION_FILE};

const DATABASE_FILE: &str = "conversation.sqlite3";
const SCHEMA_VERSION: u32 = 1;
const MAX_PAGE: u32 = 100;
const SCHEMA: &str = "
    CREATE TABLE messages (
        slot      INTEGER NOT NULL,
        placement INTEGER NOT NULL,
        id        TEXT NOT NULL UNIQUE,
        body      TEXT NOT NULL,
        pending   INTEGER NOT NULL,
        visible   INTEGER NOT NULL,
        PRIMARY KEY (slot, placement)
    ) WITHOUT ROWID;
    CREATE INDEX pending_messages ON messages (slot, placement) WHERE pending = 1;
    CREATE INDEX visible_messages ON messages (slot, placement) WHERE visible = 1;
    CREATE TABLE conversation_metadata (
        id         INTEGER PRIMARY KEY CHECK (id = 1),
        updated_at INTEGER NOT NULL
    );";

// Older decisions and requests outside a direct reply keep their existing behavior.
// For pending requests attached to a reply, SQLite must see a completed answer before
// they can enter a history page, a preview or the pending inbox.
const PUBLISHED_REQUEST: &str = "(m.pending = 0
    OR json_extract(m.body, '$.request.afterReply') IS NULL
    OR EXISTS (
        SELECT 1 FROM messages AS reply
        WHERE reply.id = json_extract(m.body, '$.request.afterReply')
          AND json_extract(reply.body, '$.author') = 'bot'
          AND coalesce(json_extract(reply.body, '$.stopped'), 0) = 0
          AND json_extract(reply.body, '$.request') IS NULL
    ))";

type Position = (i64, i64);

fn connect(file: &Path) -> Result<Connection, BotError> {
    Ok(Connection::open_with_flags(
        file,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?)
}

/// The empty database file is private even before SQLite starts its first transaction.
fn create_private(file: &Path) -> Result<(), BotError> {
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

fn legacy_time(dir: &Path) -> Result<Option<UnixSecs>, BotError> {
    match fs::metadata(dir.join(LEGACY_CONVERSATION_FILE)) {
        Ok(meta) => Ok(Some(UnixSecs::from_system_time(meta.modified()?))),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn open(dir: &Path, create: bool) -> Result<Option<Connection>, BotError> {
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

fn version(db: &Connection) -> Result<u32, rusqlite::Error> {
    db.pragma_query_value(None, "user_version", |row| row.get(0))
}

/// Import, schema version and timestamp become visible together. The JSON is never rewritten or replayed.
fn initialize(dir: &Path, db: &mut Connection) -> Result<(), BotError> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    match version(&tx)? {
        SCHEMA_VERSION => {}
        0 => {
            let legacy = match fs::read_to_string(dir.join(LEGACY_CONVERSATION_FILE)) {
                Ok(text) => serde_json::from_str::<Vec<ChatMessage>>(&text)?,
                Err(error) if error.kind() == ErrorKind::NotFound => Vec::new(),
                Err(error) => return Err(error.into()),
            };
            tx.execute_batch(SCHEMA)?;
            for (slot, message) in (1_i64..).zip(&legacy) {
                insert(&tx, (slot, 0), message)?;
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

fn insert(
    db: &Connection,
    (slot, placement): Position,
    message: &ChatMessage,
) -> Result<(), BotError> {
    let pending = message
        .request
        .as_ref()
        .is_some_and(|request| request.state == AccessState::Pending);
    let visible = message.author != Author::Error
        && (!message.text.trim().is_empty() || message.image.is_some());
    db.prepare_cached(
        "INSERT INTO messages(slot, placement, id, body, pending, visible)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?
    .execute(params![
        slot,
        placement,
        message.id,
        serde_json::to_string(message)?,
        pending,
        visible
    ])?;
    Ok(())
}

fn touch(db: &Connection) -> Result<(), BotError> {
    db.execute(
        "UPDATE conversation_metadata SET updated_at = max(updated_at, ?1) WHERE id = 1",
        [UnixSecs::now().get()],
    )?;
    Ok(())
}

fn next_slot(db: &Connection) -> Result<i64, BotError> {
    Ok(db.query_row(
        "SELECT coalesce(max(slot), 0) + 1 FROM messages",
        [],
        |row| row.get(0),
    )?)
}

fn position_of(db: &Connection, id: &str) -> Result<Option<Position>, BotError> {
    Ok(db
        .query_row(
            "SELECT slot, placement FROM messages WHERE id = ?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}

fn chat_rows(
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

pub(super) fn read(dir: &Path) -> Result<Vec<ChatMessage>, BotError> {
    let Some(db) = open(dir, false)? else {
        return Ok(Vec::new());
    };
    chat_rows(
        &db,
        "SELECT body FROM messages ORDER BY slot, placement",
        [],
    )
}

pub(super) fn published_history(dir: &Path) -> Result<Vec<ChatMessage>, BotError> {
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
pub(super) fn discard_unpublished_requests(dir: &Path) -> Result<(), BotError> {
    // Restart recovery must not eagerly import every legacy history.
    if !dir.join(DATABASE_FILE).try_exists()? {
        return Ok(());
    }
    if let Some(db) = open(dir, false)? {
        db.execute(
            &format!("DELETE FROM messages AS m WHERE m.pending = 1 AND NOT {PUBLISHED_REQUEST}"),
            [],
        )?;
    }
    Ok(())
}

pub(super) fn page(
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
    db: &Connection,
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
    db: &Connection,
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

pub(super) fn page_after(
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

pub(super) fn page_around(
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
    db: &Connection,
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

pub(super) fn latest_visible(dir: &Path) -> Result<Option<ChatMessage>, BotError> {
    let Some(db) = open(dir, false)? else {
        return Ok(None);
    };
    let body = db
        .query_row(
            &format!(
                "SELECT m.body FROM messages AS m WHERE m.visible = 1
         AND {PUBLISHED_REQUEST} ORDER BY m.slot DESC, m.placement DESC LIMIT 1"
            ),
            [],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    body.map(|body| Ok(serde_json::from_str(&body)?))
        .transpose()
}

/// Listing threads does not create or migrate a database; opening its history does.
pub(super) fn updated_at(dir: &Path) -> Result<Option<UnixSecs>, BotError> {
    let file = dir.join(DATABASE_FILE);
    if !file.try_exists()? {
        return legacy_time(dir);
    }
    let db = connect(&file)?;
    match version(&db)? {
        0 => legacy_time(dir),
        SCHEMA_VERSION => Ok(Some(UnixSecs::new(db.query_row(
            "SELECT updated_at FROM conversation_metadata WHERE id = 1",
            [],
            |row| row.get(0),
        )?))),
        _ => Err(BotError::ConversationVersion),
    }
}

fn write_transaction(
    dir: &Path,
    change: impl FnOnce(&Connection) -> Result<bool, BotError>,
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

pub(super) fn append(dir: &Path, messages: &[ChatMessage]) -> Result<(), BotError> {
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

pub(super) fn write(dir: &Path, messages: &[ChatMessage]) -> Result<(), BotError> {
    write_transaction(dir, |db| {
        db.execute("DELETE FROM messages", [])?;
        for (slot, message) in (1_i64..).zip(messages) {
            insert(db, (slot, 0), message)?;
        }
        Ok(true)
    })
}

pub(super) fn insert_next_to(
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

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use crate::bots::bot_access::{AccessRequest, AccessState};
    use crate::bots::bot_image::ChatImage;
    use crate::bots::confidential_ledger::{self, Ledger};

    use super::super::{insert_after, insert_before};
    use super::*;

    fn chat(id: usize) -> ChatMessage {
        ChatMessage::with_id(&format!("message-{id}"), Author::User, &id.to_string())
    }

    #[test]
    fn only_completed_replies_publish_anchored_pending_requests() {
        let dir = TempDir::new().expect("dir");
        let result = |name, author| ChatMessage::with_id(name, author, "answer");
        let request = |id, reply: Option<&str>| {
            ChatMessage::with_id(id, Author::Bot, "request").requesting(AccessRequest {
                after_reply: reply.map(str::to_owned),
                ..AccessRequest::default()
            })
        };
        let completed = result("completed", Author::Bot);
        let confirmed_card = request("settled", Some(&completed.id));
        let old_unanchored_card = request("unanchored", None);
        let stopped = result("stopped", Author::Bot).stopped();
        let failed = result("failed", Author::Error);
        let hidden = request("orphan-wake", Some("no-answer"));
        let interrupted = [
            request("stopped-request", Some(&stopped.id)),
            request("failed-request", Some(&failed.id)),
            hidden.clone(),
        ];
        append(
            dir.path(),
            &[
                completed.clone(),
                confirmed_card.clone(),
                old_unanchored_card.clone(),
                stopped.clone(),
                failed.clone(),
            ],
        )
        .expect("published history");
        append(dir.path(), &interrupted).expect("unpublished history");

        let page = page(dir.path(), None, 1).expect("last visible row");
        assert_eq!(page.messages.as_slice(), std::slice::from_ref(&failed));
        assert_eq!(
            page.pending_requests,
            [confirmed_card.clone(), old_unanchored_card.clone()]
        );
        assert_eq!(
            latest_visible(dir.path()).expect("preview"),
            Some(stopped.clone())
        );
        assert!(matches!(
            page_around(dir.path(), &hidden.id, 20),
            Err(BotError::UnknownHistoryCursor)
        ));

        discard_unpublished_requests(dir.path()).expect("discard incomplete attempts");
        assert_eq!(
            read(dir.path()).expect("remaining messages"),
            [
                completed,
                confirmed_card,
                old_unanchored_card,
                stopped,
                failed
            ]
        );
    }

    #[test]
    fn initial_read_does_not_create_a_file_and_invalid_cursor_is_refused() {
        let dir = TempDir::new().expect("dir");
        assert_eq!(page(dir.path(), None, 100).expect("empty").messages, []);
        assert!(!dir.path().join(DATABASE_FILE).exists());
        assert!(matches!(
            page(dir.path(), Some("missing"), 30),
            Err(BotError::UnknownHistoryCursor)
        ));
    }

    #[test]
    fn legacy_import_is_atomic_and_happens_once_after_reopen() {
        let dir = TempDir::new().expect("dir");
        let legacy_path = dir.path().join(LEGACY_CONVERSATION_FILE);
        let mut attachment = chat(2).spoken_by("ada").stopped();
        attachment.image = Some(ChatImage {
            id: "5025d8970f0f4bf29121a6cb257442b3".to_owned(),
            name: "scene.png".to_owned(),
            width: 640,
            height: 480,
            provider: Some("claude".to_owned()),
        });
        let original = vec![
            chat(1),
            attachment,
            chat(3).requesting(AccessRequest::default()),
        ];
        let mut ledger = Ledger::default();
        ledger.mark(&original[1].id);
        confidential_ledger::write(dir.path(), &ledger).expect("marks");
        fs::write(&legacy_path, serde_json::to_vec(&original).expect("json")).expect("legacy");
        let before = updated_at(dir.path()).expect("clock");
        assert!(!dir.path().join(DATABASE_FILE).exists());

        // An interrupted migration can leave a zero-version SQLite file and no committed rows.
        let file = dir.path().join(DATABASE_FILE);
        create_private(&file).expect("private DB");
        assert_eq!(read(dir.path()).expect("import"), original);
        assert_eq!(
            confidential_ledger::read(dir.path()).expect("marks"),
            ledger
        );
        assert_eq!(updated_at(dir.path()).expect("clock"), before);
        assert_eq!(
            version(&connect(&file).expect("connect")).expect("version"),
            1
        );
        append(dir.path(), &[chat(4), chat(3)]).expect("new write and duplicate");
        let mut expected = original.clone();
        expected.push(chat(4));
        assert_eq!(
            read(dir.path())
                .expect("reopen")
                .into_iter()
                .map(|message| (message.id, message.text))
                .collect::<Vec<_>>(),
            expected
                .into_iter()
                .map(|message| (message.id, message.text))
                .collect::<Vec<_>>()
        );
        assert_eq!(
            serde_json::from_slice::<Vec<ChatMessage>>(&fs::read(legacy_path).expect("legacy"))
                .expect("legacy untouched"),
            original
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&file).expect("metadata").permissions().mode() & 0o777,
                0o600
            );
        }
    }

    #[test]
    fn two_openers_import_once_and_a_writer_keeps_its_append() {
        let dir = TempDir::new().expect("dir");
        let original = [chat(1), chat(2)];
        fs::write(
            dir.path().join(LEGACY_CONVERSATION_FILE),
            serde_json::to_vec(&original).expect("json"),
        )
        .expect("legacy");
        let next = chat(3);
        let barrier = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            let reader = scope.spawn(|| {
                barrier.wait();
                let observed = read(dir.path()).expect("loaded");
                assert_eq!(observed[..2], original);
            });
            barrier.wait();
            append(dir.path(), std::slice::from_ref(&next)).expect("append");
            reader.join().expect("reader");
        });
        assert_eq!(
            read(dir.path()).expect("saved"),
            [original[0].clone(), original[1].clone(), next]
        );
    }

    #[test]
    fn page_cursor_tracks_the_anchor_after_insert_and_append() {
        let dir = TempDir::new().expect("dir");
        let messages = (1..=215).map(chat).collect::<Vec<_>>();
        append(dir.path(), &messages).expect("save");
        let recent = page(dir.path(), None, 4000).expect("latest page");
        assert_eq!(recent.messages, messages[115..]);
        let cursor = recent.older_cursor.expect("older");
        assert_eq!(cursor, "message-116");
        insert_after(dir.path(), "message-113", &chat(216)).expect("first insert");
        insert_after(dir.path(), "message-113", &chat(217)).expect("second insert");
        insert_after(dir.path(), "message-217", &chat(218)).expect("nested insert");
        append(dir.path(), &[chat(219)]).expect("appended at tail");
        let older = page(dir.path(), Some(&cursor), 6).expect("older");
        assert_eq!(
            older
                .messages
                .iter()
                .map(|message| message.text.as_str())
                .collect::<Vec<_>>(),
            ["113", "217", "218", "216", "114", "115"]
        );
        let earliest = page(dir.path(), Some(&messages[1].id), 30).expect("first");
        assert_eq!(earliest.messages, messages[..1]);
        assert_eq!(earliest.older_cursor, None);
    }

    #[test]
    fn paging_forward_from_an_older_anchor_does_not_skip_or_repeat_messages() {
        let dir = TempDir::new().expect("dir");
        let messages = (1..=17).map(chat).collect::<Vec<_>>();
        append(dir.path(), &messages).expect("saved");
        let first = page_around(dir.path(), "message-5", 6).expect("anchor");
        let cursor = first.newer_cursor.as_deref().expect("next cursor");
        assert_eq!(cursor, "message-7");
        insert_after(dir.path(), cursor, &chat(18)).expect("insert");
        let next = page_after(dir.path(), cursor, 6).expect("next");
        assert_eq!(next.messages[0].id, "message-18");
        assert_eq!(next.messages[1..], messages[7..12]);
        let tail =
            page_after(dir.path(), next.newer_cursor.as_deref().expect("next"), 6).expect("tail");
        assert_eq!(tail.messages, messages[12..]);
        assert_eq!(tail.newer_cursor, None);
        assert!(matches!(
            page_after(dir.path(), "not-present", 6),
            Err(BotError::UnknownHistoryCursor)
        ));
    }

    #[test]
    fn insert_before_keeps_follow_up_order_and_is_idempotent() {
        let dir = TempDir::new().expect("dir");
        let request = chat(2).requesting(AccessRequest::default());
        let reply = chat(3);
        let later = chat(4);
        append(dir.path(), &[chat(1), request.clone(), later.clone()]).expect("saved");
        insert_before(dir.path(), &request.id, &reply).expect("insert before");
        insert_before(dir.path(), &request.id, &reply).expect("retry");
        assert_eq!(
            page(dir.path(), Some(&request.id), 1)
                .expect("page")
                .messages,
            [reply]
        );
        assert_eq!(
            page(dir.path(), None, 2).expect("latest").messages,
            [request, later]
        );
    }

    #[test]
    fn a_jump_to_a_saved_message_keeps_its_neighbours_in_order() {
        let dir = TempDir::new().expect("dir");
        let mut messages = (1..=11).map(chat).collect::<Vec<_>>();
        messages[5] = messages[5].clone().requesting(AccessRequest::default());
        append(dir.path(), &messages).expect("saved");

        let middle = page_around(dir.path(), &messages[5].id, 5).expect("middle window");
        assert_eq!(middle.messages, messages[3..8]);
        assert_eq!(
            middle.older_cursor.as_deref(),
            Some(messages[3].id.as_str())
        );
        assert!(middle.pending_requests.is_empty());

        for (anchor, expected) in [(0, &messages[..5]), (10, &messages[6..])] {
            let window = page_around(dir.path(), &messages[anchor].id, 5).expect("edge window");
            assert_eq!(window.messages, expected);
            assert_eq!(window.pending_requests, [messages[5].clone()]);
        }
        let only = page_around(dir.path(), &messages[5].id, 1).expect("one row window");
        assert_eq!(only.messages, [messages[5].clone()]);
        assert!(matches!(
            page_around(dir.path(), "bad", 5),
            Err(BotError::UnknownHistoryCursor)
        ));
    }

    #[test]
    fn pending_requests_outside_the_window_are_not_silently_dropped() {
        let dir = TempDir::new().expect("dir");
        let request = chat(1).requesting(AccessRequest::default());
        append(dir.path(), &[request.clone(), chat(2), chat(3)]).expect("saved");
        let recent = page(dir.path(), None, 2).expect("latest");
        assert_eq!(
            recent.pending_requests.as_slice(),
            std::slice::from_ref(&request)
        );
        let oldest = page(dir.path(), recent.older_cursor.as_deref(), 2).expect("oldest");
        assert_eq!(oldest.messages.as_slice(), std::slice::from_ref(&request));
        assert!(oldest.pending_requests.is_empty());

        let mut history = read(dir.path()).expect("read");
        history[0].request.as_mut().expect("request").state = AccessState::Approved;
        write(dir.path(), &history).expect("approved");
        assert!(
            page(dir.path(), None, 2)
                .expect("latest")
                .pending_requests
                .is_empty()
        );
        assert_eq!(history, read(dir.path()).expect("history"));
    }

    #[test]
    fn failed_replacement_and_incompatible_schema_leave_messages_untouched() {
        let dir = TempDir::new().expect("dir");
        let message = chat(1);
        append(dir.path(), std::slice::from_ref(&message)).expect("saved");
        assert!(write(dir.path(), &[chat(2), chat(2)]).is_err());
        assert_eq!(read(dir.path()).expect("read"), [message]);

        let db = connect(&dir.path().join(DATABASE_FILE)).expect("database");
        db.pragma_update(None, "user_version", SCHEMA_VERSION + 1)
            .expect("newer schema");
        assert!(matches!(
            read(dir.path()),
            Err(BotError::ConversationVersion)
        ));
        assert!(matches!(
            append(dir.path(), &[chat(3)]),
            Err(BotError::ConversationVersion)
        ));
        assert_eq!(
            db.query_row("SELECT count(*) FROM messages", [], |row| row
                .get::<_, u32>(0))
                .expect("count"),
            1
        );
    }

    #[test]
    fn latest_preview_skips_blank_and_error_messages() {
        let dir = TempDir::new().expect("dir");
        let newest = ChatMessage::new(Author::Bot, "Uma resposta.");
        append(
            dir.path(),
            &[
                ChatMessage::new(Author::User, "Uma pergunta."),
                newest.clone(),
                ChatMessage::new(Author::Error, "it failed"),
                ChatMessage::new(Author::Bot, " "),
            ],
        )
        .expect("saved");
        assert_eq!(latest_visible(dir.path()).expect("preview"), Some(newest));
    }
}

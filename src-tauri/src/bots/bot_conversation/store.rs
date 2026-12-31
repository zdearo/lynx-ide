//! The conversation store, split by concern: `schema` (layout and the published rule),
//! `legacy_import` (opening, the v1 migration and the JSON import), `paging` (reads) and
//! `mutations` (writes). This file only re-exports what `bot_conversation` calls.

mod legacy_import;
mod mutations;
mod paging;
mod schema;

pub(super) use mutations::{append, insert_next_to, write};
pub(super) use paging::{
    discard_unpublished_requests, latest_visible, page, page_after, page_around, published_history,
    read, updated_at,
};
#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use crate::bots::bot_access::{AccessRequest, AccessState};
    use crate::bots::bot_folder::BotError;
    use crate::bots::bot_image::ChatImage;
    use crate::bots::confidential_ledger::{self, Ledger};

    use super::super::{
        Author, ChatMessage, LEGACY_CONVERSATION_FILE, insert_after, insert_before,
    };
    use super::schema::{DATABASE_FILE, SCHEMA_VERSION, connect, create_private, version};
    use super::{
        append, discard_unpublished_requests, latest_visible, page, page_after, page_around, read,
        updated_at, write,
    };

    fn chat(id: usize) -> ChatMessage {
        ChatMessage::with_id(&format!("message-{id}"), Author::User, &id.to_string())
    }

    #[test]
    fn only_settled_replies_publish_anchored_pending_requests() {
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
        assert_eq!(
            page.messages.as_slice(),
            std::slice::from_ref(&interrupted[1])
        );
        assert_eq!(
            page.pending_requests,
            [
                confirmed_card.clone(),
                old_unanchored_card.clone(),
                interrupted[0].clone()
            ]
        );
        // A settled reply publishes its card, stopped or failed included.
        assert_eq!(
            latest_visible(dir.path()).expect("preview"),
            Some(interrupted[1].clone())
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
                failed,
                interrupted[0].clone(),
                interrupted[1].clone()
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
            SCHEMA_VERSION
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

    #[test]
    fn a_private_mark_is_never_the_preview() {
        let dir = TempDir::new().expect("dir");
        let said = ChatMessage::new(Author::Bot, "Uma resposta.");
        let mut mark = ChatMessage::new(Author::Bot, "");
        mark.private = Some(crate::bots::bot_conversation::PrivateMark {
            peer: "scout".to_owned(),
            sent: true,
        });
        append(dir.path(), &[said.clone(), mark]).expect("saved");
        assert_eq!(latest_visible(dir.path()).expect("preview"), Some(said));
    }

    #[test]
    fn a_repeated_id_in_the_legacy_json_is_skipped_not_fatal() {
        let dir = TempDir::new().expect("dir");
        let first = chat(1);
        let last = chat(2);
        let original = [first.clone(), first.clone(), last.clone()];
        fs::write(
            dir.path().join(LEGACY_CONVERSATION_FILE),
            serde_json::to_vec(&original).expect("json"),
        )
        .expect("legacy");

        assert_eq!(read(dir.path()).expect("import"), [first, last]);
    }

    #[test]
    fn a_v1_database_is_migrated_in_place_and_keeps_its_messages() {
        let dir = TempDir::new().expect("dir");
        let first = chat(1);
        let card = chat(2).requesting(AccessRequest {
            after_reply: Some(first.id.clone()),
            ..AccessRequest::default()
        });
        append(dir.path(), &[first.clone(), card.clone()]).expect("saved");
        // Backdate the file to v1 shape: drop the v2 columns' values by recreating v1 tables.
        let file = dir.path().join(DATABASE_FILE);
        let db = connect(&file).expect("database");
        db.pragma_update(None, "user_version", 1).expect("v1");
        drop(db);
        // Rebuild a v1-shaped file from the stored JSON bodies.
        let bodies: Vec<String> = {
            let db = connect(&file).expect("database");
            let mut query = db
                .prepare("SELECT body FROM messages ORDER BY slot, placement")
                .expect("query");
            query
                .query_map([], |row| row.get::<_, String>(0))
                .expect("rows")
                .collect::<Result<Vec<_>, _>>()
                .expect("bodies")
        };
        fs::remove_file(&file).expect("remove v2 file");
        create_private(&file).expect("private DB");
        let db = connect(&file).expect("database");
        db.execute_batch(
            "CREATE TABLE messages (
                 slot INTEGER NOT NULL, placement INTEGER NOT NULL,
                 id TEXT NOT NULL UNIQUE, body TEXT NOT NULL,
                 pending INTEGER NOT NULL, visible INTEGER NOT NULL,
                 PRIMARY KEY (slot, placement)
             ) WITHOUT ROWID;
             CREATE TABLE conversation_metadata (
                 id INTEGER PRIMARY KEY CHECK (id = 1), updated_at INTEGER NOT NULL
             );",
        )
        .expect("v1 schema");
        for (slot, body) in (1_i64..).zip(&bodies) {
            let message: ChatMessage = serde_json::from_str(body).expect("body");
            let pending = message.request.is_some();
            db.execute(
                "INSERT INTO messages(slot, placement, id, body, pending, visible) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![slot, 0, message.id, body, pending, message.author != Author::Error],
            )
            .expect("v1 row");
        }
        db.execute(
            "INSERT INTO conversation_metadata(id, updated_at) VALUES (1, 10)",
            [],
        )
        .expect("metadata");
        db.pragma_update(None, "user_version", 1).expect("v1");
        drop(db);

        assert_eq!(read(dir.path()).expect("migrated read"), [first, card]);
        assert_eq!(
            version(&connect(&file).expect("connect")).expect("version"),
            SCHEMA_VERSION
        );
        let db = connect(&file).expect("database");
        let count: u32 = db
            .query_row(
                "SELECT count(*) FROM messages WHERE has_request = 1 AND after_reply IS NOT NULL",
                [],
                |row| row.get(0),
            )
            .expect("promoted columns");
        assert_eq!(count, 1);
    }
}

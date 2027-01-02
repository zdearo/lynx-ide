//! What waits to be said to each conversation. The backend owns it, so a reload or a restart loses nothing.

use std::collections::HashSet;
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::chat::{ChatEvent, PromptImage};
use serde::{Deserialize, Serialize};
use specta::Type;

use super::chat_sessions::{ChatAgent, ChatChoice};
use crate::storage::{Database, DatabaseError};

/// Everything a message needs to be sent later.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Outgoing {
    pub worktree: String,
    pub agent: ChatAgent,
    pub choice: ChatChoice,
    pub text: String,
    pub images: Vec<PromptImage>,
    /// The member of a channel a report is for; none for what the person wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// The session a private message between bots came from, where its answer goes back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
}

/// A waiting message as the screen shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct QueuedMessage {
    pub id: u32,
    pub text: String,
    pub images: Vec<PromptImage>,
    /// Waits on this computer for its machine to answer, not for the turn to end.
    #[serde(default)]
    pub held: bool,
}

#[derive(Default)]
struct Turns {
    busy: HashSet<String>,
    /// The last turn failed: a second failure in a row holds the rest.
    failing: HashSet<String>,
}

/// Which conversations are answering; the messages themselves are in the database.
#[derive(Default)]
pub struct ChatQueue {
    turns: Mutex<Turns>,
}

impl ChatQueue {
    /// Queues `message` and hands out the next one to send, if the conversation is free.
    pub fn put(
        &self,
        database: &Database,
        session: &str,
        message: &Outgoing,
    ) -> Result<Option<Outgoing>, DatabaseError> {
        let mut turns = self.turns();
        database.queue_chat_message(session, message)?;
        take(&mut turns, database, session)
    }

    /// What to send next, now that the agent said `event`. A closed process sends nothing by itself.
    pub fn settle(
        &self,
        database: &Database,
        session: &str,
        event: &ChatEvent,
    ) -> Result<Option<Outgoing>, DatabaseError> {
        let mut turns = self.turns();
        match event {
            // A turn of the agent's own, as when its background task ends: messages wait for it too.
            ChatEvent::TurnStarted => {
                turns.busy.insert(session.to_owned());
                return Ok(None);
            }
            ChatEvent::TurnEnded { .. } => {
                turns.failing.remove(session);
            }
            ChatEvent::Failed { .. } => {
                turns.busy.remove(session);
                if !turns.failing.insert(session.to_owned()) {
                    return Ok(None);
                }
            }
            ChatEvent::Closed => {
                turns.busy.remove(session);
                return Ok(None);
            }
            _ => return Ok(None),
        }
        turns.busy.remove(session);
        take(&mut turns, database, session)
    }

    /// Whether a conversation whose id begins with `prefix` is in a turn.
    pub fn answering(&self, prefix: &str) -> bool {
        self.turns().busy.iter().any(|id| id.starts_with(prefix))
    }

    pub fn forget(&self, session: &str) {
        let mut turns = self.turns();
        turns.busy.remove(session);
        turns.failing.remove(session);
    }

    fn turns(&self) -> MutexGuard<'_, Turns> {
        self.turns.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn take(
    turns: &mut Turns,
    database: &Database,
    session: &str,
) -> Result<Option<Outgoing>, DatabaseError> {
    if turns.busy.contains(session) {
        return Ok(None);
    }
    let next = database.take_chat_message(session)?;
    if next.is_some() {
        turns.busy.insert(session.to_owned());
    }
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(text: &str) -> Outgoing {
        Outgoing {
            worktree: "/w".to_owned(),
            agent: ChatAgent::Claude,
            choice: ChatChoice::default(),
            text: text.to_owned(),
            images: Vec::new(),
            to: None,
            origin: None,
        }
    }

    fn database(folder: &tempfile::TempDir) -> Database {
        Database::open(&folder.path().join("app.db")).expect("database")
    }

    fn text(next: Result<Option<Outgoing>, DatabaseError>) -> Option<String> {
        next.expect("queue").map(|message| message.text)
    }

    fn ended() -> ChatEvent {
        ChatEvent::TurnEnded {
            stop_reason: "end_turn".to_owned(),
        }
    }

    fn failed() -> ChatEvent {
        ChatEvent::Failed {
            message: "boom".to_owned(),
        }
    }

    #[test]
    fn messages_wait_for_the_turn_and_leave_in_order() {
        let folder = tempfile::tempdir().expect("folder");
        let (queue, database) = (ChatQueue::default(), database(&folder));
        let put = |said| text(queue.put(&database, "c", &message(said)));
        assert_eq!(put("one").as_deref(), Some("one"));
        assert_eq!(put("two"), None);
        assert_eq!(put("three"), None);
        let next = || text(queue.settle(&database, "c", &ended()));
        assert_eq!(next().as_deref(), Some("two"));
        assert_eq!(next().as_deref(), Some("three"));
        assert_eq!(next(), None);
    }

    #[test]
    fn a_turn_the_agent_began_by_itself_makes_messages_wait() {
        let folder = tempfile::tempdir().expect("folder");
        let (queue, database) = (ChatQueue::default(), database(&folder));
        let begun = queue.settle(&database, "c", &ChatEvent::TurnStarted);
        assert_eq!(text(begun), None);
        assert_eq!(text(queue.put(&database, "c", &message("one"))), None);
        assert!(queue.answering("c"));
        let next = text(queue.settle(&database, "c", &ended()));
        assert_eq!(next.as_deref(), Some("one"));
    }

    #[test]
    fn a_failure_moves_on_once_and_two_in_a_row_hold_the_rest() {
        let folder = tempfile::tempdir().expect("folder");
        let (queue, database) = (ChatQueue::default(), database(&folder));
        for said in ["one", "two", "three"] {
            queue.put(&database, "c", &message(said)).expect("put");
        }
        let on = |event| text(queue.settle(&database, "c", &event));
        assert_eq!(on(failed()).as_deref(), Some("two"));
        assert_eq!(on(failed()), None);
        assert_eq!(on(ChatEvent::Closed), None);
        // The next thing the person sends goes behind what was held.
        let sent = text(queue.put(&database, "c", &message("four")));
        assert_eq!(sent.as_deref(), Some("three"));
    }

    #[test]
    fn what_waited_survives_a_restart_and_is_not_repeated() {
        let folder = tempfile::tempdir().expect("folder");
        let queue = ChatQueue::default();
        let first = database(&folder);
        queue.put(&first, "c", &message("running")).expect("put");
        queue.put(&first, "c", &message("waiting")).expect("put");
        drop(first);
        let (queue, database) = (ChatQueue::default(), database(&folder));
        let waiting = database.queued_chat_messages().expect("list");
        assert_eq!(waiting["c"].len(), 1);
        assert_eq!(waiting["c"][0].text, "waiting");
        let sent = text(queue.put(&database, "c", &message("new")));
        assert_eq!(sent.as_deref(), Some("waiting"));
    }

    #[test]
    fn a_removed_message_and_a_deleted_conversation_send_nothing() {
        let folder = tempfile::tempdir().expect("folder");
        let (queue, database) = (ChatQueue::default(), database(&folder));
        for said in ["one", "two"] {
            queue.put(&database, "c", &message(said)).expect("put");
        }
        let id = database.queued_chat_messages().expect("list")["c"][0].id;
        database.unqueue_chat_message("c", id).expect("unqueue");
        assert_eq!(text(queue.settle(&database, "c", &ended())), None);
        queue.put(&database, "c", &message("three")).expect("put");
        queue.put(&database, "c", &message("four")).expect("put");
        database.delete_chat("c").expect("delete");
        assert!(database.queued_chat_messages().expect("list").is_empty());
    }
}

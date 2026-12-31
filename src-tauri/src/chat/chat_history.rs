//! Writes each conversation as it happens, so nothing depends on the screen being there.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use lynx_core::chat::{ChatEvent, ChatMode};

use crate::persistence::{AppDatabase, ChatPart, ChatRecord, DatabaseError, NewChatMessage};

pub struct ChatHistory {
    database: AppDatabase,
    /// The text each conversation is streaming, written once the block is whole.
    writing: Mutex<HashMap<String, ChatPart>>,
}

impl ChatHistory {
    pub fn new(database: AppDatabase) -> Self {
        Self {
            database,
            writing: Mutex::default(),
        }
    }

    pub fn list(&self) -> Result<Vec<ChatRecord>, DatabaseError> {
        self.database.list_chats()
    }

    pub fn sent(&self, message: &NewChatMessage) -> Result<(), DatabaseError> {
        self.flush(message.chat)?;
        self.database.add_chat_message(message)
    }

    pub fn record(&self, chat: &str, event: &ChatEvent) -> Result<(), DatabaseError> {
        match event {
            ChatEvent::Message { text } => self.stream(chat, text, false),
            ChatEvent::Thought { text } => self.stream(chat, text, true),
            ChatEvent::Tool(tool) => {
                self.flush(chat)?;
                self.database
                    .add_chat_part(chat, ChatPart::Tool { tool: tool.clone() })
            }
            ChatEvent::Permission { .. } | ChatEvent::Question { .. } => self.flush(chat),
            // Its parts join the last answer; what runs in the background dies with the app.
            ChatEvent::TurnStarted | ChatEvent::Background { .. } => Ok(()),
            ChatEvent::TurnEnded { .. } => self.end(chat, None),
            ChatEvent::Failed { message } => self.end(
                chat,
                Some(ChatPart::Error {
                    text: message.clone(),
                }),
            ),
            ChatEvent::Closed => self.end(
                chat,
                Some(ChatPart::Notice {
                    text: "closed".to_owned(),
                }),
            ),
        }
    }

    /// What was still streaming when the app closes.
    pub fn flush_all(&self) -> Result<(), DatabaseError> {
        let writing: Vec<_> = lock(&self.writing).drain().collect();
        for (chat, part) in writing {
            self.database.add_chat_part(&chat, part)?;
        }
        Ok(())
    }

    /// Ties a worker's conversation to its chat, and marks where it began in the answer.
    pub fn worker_started(
        &self,
        parent: &str,
        worker: &str,
        member: &str,
        role: &str,
    ) -> Result<(), DatabaseError> {
        self.database
            .set_chat_worker(worker, parent, member, role)?;
        self.flush(parent)?;
        self.database.add_chat_part(
            parent,
            ChatPart::Worker {
                session: worker.to_owned(),
            },
        )
    }

    pub fn worker_of(
        &self,
        parent: &str,
        member: &str,
    ) -> Result<Option<(String, Option<String>)>, DatabaseError> {
        self.database.chat_worker(parent, member)
    }

    pub fn workers(&self, parent: &str) -> Result<Vec<String>, DatabaseError> {
        self.database.chat_workers(parent)
    }

    pub fn mode(&self, chat: &str) -> Result<Option<ChatMode>, DatabaseError> {
        self.database.chat_mode(chat)
    }

    /// Whether `id` names a conversation of the chat.
    pub fn contains(&self, id: &str) -> bool {
        self.database
            .list_chats()
            .is_ok_and(|chats| chats.iter().any(|chat| chat.id == id))
    }

    pub fn agent_session(&self, chat: &str) -> Result<Option<String>, DatabaseError> {
        self.database.chat_agent_session(chat)
    }

    pub fn keep_agent_session(&self, chat: &str, session: &str) -> Result<(), DatabaseError> {
        self.database.set_chat_agent_session(chat, session)
    }

    pub fn position(&self, chat: &str) -> Result<Option<(String, u64)>, DatabaseError> {
        self.database.chat_position(chat)
    }

    pub fn parent(&self, chat: &str) -> Result<Option<String>, DatabaseError> {
        self.database.chat_parent(chat)
    }

    pub fn set_position(&self, chat: &str, seq: u64, busy: bool) -> Result<(), DatabaseError> {
        self.database.set_chat_position(chat, seq, busy)
    }

    pub fn busy_remote(&self) -> Result<Vec<(String, String, u64)>, DatabaseError> {
        self.database.busy_remote_chats()
    }

    pub fn delete(&self, chat: &str) -> Result<(), DatabaseError> {
        lock(&self.writing).remove(chat);
        self.database.delete_chat(chat)
    }

    fn stream(&self, chat: &str, more: &str, thought: bool) -> Result<(), DatabaseError> {
        let mut writing = lock(&self.writing);
        match writing.get_mut(chat) {
            Some(ChatPart::Assistant { text }) if !thought => text.push_str(more),
            Some(ChatPart::Thought { text }) if thought => text.push_str(more),
            _ => {
                let text = more.to_owned();
                let next = if thought {
                    ChatPart::Thought { text }
                } else {
                    ChatPart::Assistant { text }
                };
                if let Some(whole) = writing.insert(chat.to_owned(), next) {
                    self.database.add_chat_part(chat, whole)?;
                }
            }
        }
        Ok(())
    }

    fn flush(&self, chat: &str) -> Result<(), DatabaseError> {
        match lock(&self.writing).remove(chat) {
            Some(part) => self.database.add_chat_part(chat, part),
            None => Ok(()),
        }
    }

    fn end(&self, chat: &str, last: Option<ChatPart>) -> Result<(), DatabaseError> {
        self.flush(chat)?;
        if let Some(part) = last {
            self.database.add_chat_part(chat, part)?;
        }
        self.database.end_chat_turn(chat, now())
    }
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or_default()
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use lynx_core::chat::ToolActivity;
    use serde_json::{Value, json};

    use super::*;

    #[test]
    fn an_answer_is_kept_part_by_part_and_goes_with_its_conversation() {
        let folder = tempfile::tempdir().unwrap();
        let history = ChatHistory::new(AppDatabase::open(&folder.path().join("app.db")).unwrap());
        history
            .sent(&NewChatMessage {
                chat: "c",
                worktree: "/w",
                agent: "claude",
                model: None,
                effort: None,
                mode: None,
                text: "Fix it\nplease",
                images: &[],
                at: 5_000,
            })
            .unwrap();
        let tool = |status: &str, title: Option<&str>| {
            ChatEvent::Tool(ToolActivity {
                id: "1".to_owned(),
                title: title.map(str::to_owned),
                status: Some(status.to_owned()),
                ..ToolActivity::default()
            })
        };
        let say = |text: &str| ChatEvent::Message {
            text: text.to_owned(),
        };
        for event in [
            say("On "),
            say("it."),
            tool("pending", Some("a.txt")),
            tool("completed", None),
            say("Done."),
            ChatEvent::TurnEnded {
                stop_reason: "end_turn".to_owned(),
            },
        ] {
            history.record("c", &event).unwrap();
        }
        history.keep_agent_session("c", "agent-1").unwrap();

        let chat = history.list().unwrap().remove(0);
        assert_eq!((chat.title.as_str(), chat.started_at), ("Fix it", 5));
        let items: Vec<Value> = serde_json::from_str(&chat.items).unwrap();
        let kinds: Vec<_> = items.iter().map(|item| item["kind"].clone()).collect();
        assert_eq!(
            json!(kinds),
            json!(["user", "turn", "assistant", "tool", "assistant"])
        );
        assert_eq!(items[2]["text"], "On it.");
        assert_eq!(items[3]["tool"]["title"], "a.txt");
        assert_eq!(items[3]["tool"]["status"], "completed");
        assert!(items[1]["endedAt"].is_number());
        assert_eq!(
            history.agent_session("c").unwrap().as_deref(),
            Some("agent-1")
        );

        history.delete("c").unwrap();
        assert!(history.list().unwrap().is_empty());
        // A late event of a deleted conversation writes nothing.
        history.record("c", &say("late")).unwrap();
        history.flush_all().unwrap();
    }
}

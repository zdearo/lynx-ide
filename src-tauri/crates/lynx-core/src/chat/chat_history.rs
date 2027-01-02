//! Writes each conversation as it happens, so nothing depends on the screen being there.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::chat::{ChatEvent, ChatMode};

use crate::chat::conversation_key::SessionKey;
use crate::storage::{ChatPage, ChatPart, ChatRecord, Database, DatabaseError, NewChatMessage};

pub struct ChatHistory {
    database: Database,
    /// The text each conversation is streaming, written once the block is whole.
    writing: Mutex<HashMap<String, ChatPart>>,
}

impl ChatHistory {
    pub fn new(database: Database) -> Self {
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
            ChatEvent::Speaker { bot } => {
                self.flush(chat)?;
                self.database
                    .add_chat_part(chat, ChatPart::Speaker { bot: bot.clone() })
            }
            ChatEvent::Private { bot, peer, sent } => {
                self.flush(chat)?;
                self.database.add_chat_part(
                    chat,
                    ChatPart::Private {
                        bot: bot.clone(),
                        peer: peer.clone(),
                        sent: *sent,
                    },
                )
            }
            ChatEvent::Error { text } => {
                self.flush(chat)?;
                self.database
                    .add_chat_part(chat, ChatPart::Error { text: text.clone() })
            }
            // Its parts join the last answer; what runs in the background dies with the app.
            ChatEvent::TurnStarted | ChatEvent::Background { .. } => Ok(()),
            ChatEvent::TurnEnded { .. } => self.end(chat, None),
            ChatEvent::Usage(usage) => self.database.set_chat_usage(chat, usage),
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

    /// Records a private message's mark, also in a conversation with nothing said in it.
    pub fn mark(&self, chat: &str, worktree: &str, mark: ChatPart) -> Result<(), DatabaseError> {
        self.flush(chat)?;
        self.database.add_chat_mark(chat, worktree, mark, now())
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
        // A member of a channel starts it from its own session; the block shows in the channel.
        let shown = shown_in(parent);
        self.flush(&shown)?;
        self.database.add_chat_part(
            &shown,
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

    /// The newest messages of a conversation, or the ones before `before`.
    pub fn page(&self, chat: &str, before: Option<u32>) -> Result<ChatPage, DatabaseError> {
        self.database.chat_page(chat, before)
    }

    /// Whether `id` names a conversation of the chat.
    pub fn contains(&self, id: &str) -> bool {
        self.database.chat_exists(id).unwrap_or(false)
    }

    pub fn agent_session(&self, chat: &str) -> Result<Option<String>, DatabaseError> {
        self.database.chat_agent_session(chat)
    }

    pub fn keep_agent_session(&self, chat: &str, session: &str) -> Result<(), DatabaseError> {
        self.database.set_chat_agent_session(chat, session)
    }

    /// Puts a conversation away, or brings it back. Putting it away closes the turn it was in.
    pub fn archive(&self, chat: &str, archived: bool) -> Result<(), DatabaseError> {
        if archived {
            self.end(chat, None)?;
        }
        self.database.set_chat_archived(chat, archived)
    }

    pub fn position(&self, chat: &str) -> Result<Option<(String, u64)>, DatabaseError> {
        self.database.chat_position(chat)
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

    pub fn database(&self) -> &Database {
        &self.database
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

    /// Writes what is still streaming, so a read right after sees it.
    pub fn flush(&self, chat: &str) -> Result<(), DatabaseError> {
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

/// The conversation the screen shows what happens in `session`: its own, or its channel's.
pub fn shown_in(session: &str) -> String {
    match session.parse::<SessionKey>() {
        Ok(key @ SessionKey::Channel { .. }) => key.conversation().to_string(),
        _ => session.to_owned(),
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

/// The longest recap handed to a conversation that starts over, in characters.
const RECAP_CHARS: usize = 12_000;

/// A reply as others read it again: each `lynx-widget` block is its title, not its HTML.
pub fn without_widgets(text: &str) -> Cow<'_, str> {
    if !text.contains("lynx-widget") {
        return Cow::Borrowed(text);
    }
    let mut kept = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let trimmed = line.trim_start();
        let mark = trimmed.chars().next().filter(|c| matches!(c, '`' | '~'));
        let length = mark.map_or(0, |mark| trimmed.chars().take_while(|c| *c == mark).count());
        if length < 3 || trimmed[length..].trim() != "lynx-widget" {
            kept.push(line.to_owned());
            continue;
        }
        let mut title = None;
        for inside in lines.by_ref() {
            let closing = inside.trim();
            if closing.len() >= length && closing.chars().all(|c| Some(c) == mark) {
                break;
            }
            title = title.or_else(|| {
                let (_, rest) = inside.split_once("<title>")?;
                Some(rest.split_once("</title>")?.0.trim().to_owned())
            });
        }
        kept.push(match title {
            Some(title) => format!("[card: {title}]"),
            None => "[card]".to_owned(),
        });
    }
    Cow::Owned(kept.join("\n"))
}

/// What was said before the newest message, for an agent that lost the conversation.
pub fn recap(items: &str) -> Option<String> {
    let items: Vec<serde_json::Value> = serde_json::from_str(items).ok()?;
    let newest = items.iter().rposition(|item| item["kind"] == "user")?;
    let mut said = Vec::new();
    let mut room = RECAP_CHARS;
    // Marked as private before it was imported: it never goes to the provider again.
    for item in items[..newest]
        .iter()
        .rev()
        .filter(|item| item["private"] != true)
    {
        let author = match item["kind"].as_str() {
            Some("user") => "Person",
            Some("assistant") => "You",
            _ => continue,
        };
        let text = without_widgets(item["text"].as_str().unwrap_or_default());
        let Some(left) = room.checked_sub(text.chars().count()) else {
            break;
        };
        room = left;
        said.push(format!("{author}: {text}"));
    }
    if said.is_empty() {
        return None;
    }
    said.reverse();
    Some(format!(
        "This conversation could not be resumed. What was said before, as context:\n\n{}\n\nThe new message:",
        said.join("\n\n")
    ))
}

#[cfg(test)]
mod tests {
    use crate::chat::ToolActivity;
    use serde_json::{Value, json};

    use super::*;

    #[test]
    fn a_widget_is_read_again_as_its_title() {
        let reply = "Hot.\n\n```lynx-widget\n<title>Weather</title><b>30</b>\n```\nDone.";
        assert_eq!(without_widgets(reply), "Hot.\n\n[card: Weather]\nDone.");
        assert_eq!(without_widgets("~~~lynx-widget\n<b>cut"), "[card]");
        assert_eq!(
            without_widgets("a lynx-widget is HTML"),
            "a lynx-widget is HTML"
        );
    }

    #[test]
    fn the_recap_is_what_was_said_before_the_newest_message() {
        let items = json!([
            { "kind": "user", "text": "fix it" },
            { "kind": "turn", "startedAt": 1 },
            { "kind": "assistant", "text": "fixed" },
            { "kind": "user", "text": "and the test" },
        ]);
        let said = recap(&items.to_string()).unwrap();
        assert!(said.contains("Person: fix it\n\nYou: fixed"));
        assert!(!said.contains("and the test"));
        assert_eq!(recap(r#"[{"kind":"user","text":"first"}]"#), None);
    }

    #[test]
    fn a_long_conversation_comes_a_page_at_a_time_from_the_end() {
        let folder = tempfile::tempdir().unwrap();
        let database = Database::open(&folder.path().join("app.db")).unwrap();
        let history = ChatHistory::new(database);
        // Twenty-five turns are fifty messages: the person's and the answer.
        for turn in 0..25 {
            let text = turn.to_string();
            history
                .sent(&NewChatMessage {
                    chat: "c",
                    worktree: "/w",
                    agent: "claude",
                    model: None,
                    effort: None,
                    mode: None,
                    text: &text,
                    images: &[],
                    at: turn,
                })
                .unwrap();
        }
        let said = |page: &ChatPage| -> Vec<String> {
            let items: Vec<Value> = serde_json::from_str(&page.items).unwrap();
            items
                .iter()
                .filter(|item| item["kind"] == "user")
                .map(|item| item["text"].as_str().unwrap().to_owned())
                .collect()
        };
        let newest = history.page("c", None).unwrap();
        assert_eq!(said(&newest).first().map(String::as_str), Some("5"));
        assert_eq!(said(&newest).len(), 20);
        let oldest = history.page("c", newest.before).unwrap();
        assert_eq!(said(&oldest), ["0", "1", "2", "3", "4"]);
        assert_eq!(oldest.before, None);
    }

    #[test]
    fn an_answer_is_kept_part_by_part_and_goes_with_its_conversation() {
        let folder = tempfile::tempdir().unwrap();
        let history = ChatHistory::new(Database::open(&folder.path().join("app.db")).unwrap());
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
        assert!(history.contains("c") && !history.contains("other"));
        let page = history.page("c", None).unwrap();
        assert_eq!(page.before, None);
        let items: Vec<Value> = serde_json::from_str(&page.items).unwrap();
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

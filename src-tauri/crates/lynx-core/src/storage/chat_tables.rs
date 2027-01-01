//! Chat conversations: a row per conversation, per message and per part of an answer.

use crate::chat::chat_history::without_widgets;
use crate::chat::{ChatMode, ContextUsage, PromptImage};
use std::collections::HashMap;

use crate::chat::ToolActivity;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use super::database::{Database, DatabaseError};
use crate::chat::chat_queue::{Outgoing, QueuedMessage};

/// A conversation brought from elsewhere, written whole or not at all.
pub struct ImportedChat {
    pub id: String,
    pub worktree: String,
    pub title: String,
    /// Seconds.
    pub started_at: u32,
    pub messages: Vec<ImportedMessage>,
    /// What still waited to be sent.
    pub queued: Vec<Outgoing>,
}

pub struct ImportedMessage {
    /// Its id where it came from, which other records point to.
    pub key: String,
    /// Milliseconds.
    pub at: i64,
    /// What the person said; none for an answer, which is made of `parts`.
    pub user: Option<Value>,
    pub parts: Vec<ChatPart>,
    /// Kept for the person to read, never told to the provider again.
    pub private: bool,
}

/// How many messages a page holds: the screen draws twenty turns at a time.
const PAGE_MESSAGES: u32 = 40;

/// A stretch of a transcript, in the shape the screen draws.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatPage {
    pub items: String,
    /// What to ask with for the page above; none at the start of the conversation.
    pub before: Option<u32>,
}

/// A saved conversation, without its transcript.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatRecord {
    pub id: String,
    pub worktree: String,
    pub agent: String,
    pub title: String,
    pub started_at: u32,
    /// Seconds, when something was last said.
    pub updated_at: u32,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: Option<ChatMode>,
    /// Messages still to be sent, oldest first.
    pub queue: Vec<QueuedMessage>,
    /// The chat that started it, when it is a worker.
    pub parent: Option<String>,
    pub member: Option<String>,
    pub role: Option<String>,
    /// How full its context last was.
    pub usage: Option<ContextUsage>,
    pub archived: bool,
}

/// A conversation as its rows are, to be carried to another machine. The agent's own session and
/// what it was told stay behind, so its next turn begins with a recap.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PackedChat {
    pub id: String,
    pub agent: String,
    pub title: String,
    pub started_at: u32,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: Option<String>,
    pub messages: Vec<PackedMessage>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PackedMessage {
    pub role: String,
    pub created_at: i64,
    pub ended_at: Option<i64>,
    pub key: Option<String>,
    /// Kind and data of each part, in order.
    pub parts: Vec<(String, String)>,
}

/// What the sidebar shows of a conversation.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatActivity {
    pub id: String,
    pub title: String,
    /// Milliseconds.
    pub at: i64,
    /// The last thing said: the kind of its part (`user`, `assistant`, `error`) and its words.
    pub last: Option<(String, String)>,
}

/// What the person sent, and the conversation it belongs to (created by the first one).
pub struct NewChatMessage<'a> {
    pub chat: &'a str,
    pub worktree: &'a str,
    pub agent: &'a str,
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    pub mode: Option<ChatMode>,
    pub text: &'a str,
    /// shortcut: kept inline and loaded with every conversation; files would be the next step.
    pub images: &'a [PromptImage],
    /// Milliseconds.
    pub at: i64,
}

/// A piece of an answer, stored as the screen's item of the same name.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ChatPart {
    Assistant {
        text: String,
    },
    Thought {
        text: String,
    },
    Tool {
        tool: ToolActivity,
    },
    Error {
        text: String,
    },
    Notice {
        text: String,
    },
    /// A worker the answer started; its own conversation holds what it did.
    Worker {
        session: String,
    },
    /// The bot whose words follow, in a channel.
    Speaker {
        bot: String,
    },
    /// A private message between two bots, without its words.
    Private {
        bot: String,
        peer: String,
        sent: bool,
    },
}

impl ChatPart {
    fn kind(&self) -> &'static str {
        match self {
            Self::Assistant { .. } => "assistant",
            Self::Thought { .. } => "thought",
            Self::Tool { .. } => "tool",
            Self::Error { .. } => "error",
            Self::Notice { .. } => "notice",
            Self::Worker { .. } => "worker",
            Self::Speaker { .. } => "speaker",
            Self::Private { .. } => "private",
        }
    }
}

/// Starts the note that hands a bot what another one wrote to it, so no screen shows its words.
pub const PRIVATE_NOTE: &str = "Mensagem privada de outro bot";

fn delete_exact(connection: &Connection, id: &str) -> rusqlite::Result<()> {
    connection.execute("DELETE FROM chat_queue WHERE chat_id = ?1", [id])?;
    connection.execute("DELETE FROM chats WHERE id = ?1", [id])?;
    Ok(())
}

impl Database {
    /// The message and the still empty answer to it.
    pub fn add_chat_message(&self, message: &NewChatMessage) -> Result<(), DatabaseError> {
        let mut connection = self.lock();
        let transaction = connection.transaction()?;
        let mode = message
            .mode
            .and_then(|mode| serde_json::to_value(mode).ok())
            .and_then(|value| value.as_str().map(str::to_owned));
        let mut said = json!({ "kind": "user", "text": message.text });
        if !message.images.is_empty() {
            said["images"] = serde_json::to_value(message.images).unwrap_or_default();
        }
        transaction.execute(
            "INSERT INTO chats (id, worktree, agent, title, started_at, model, effort, mode)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET agent = excluded.agent, model = excluded.model,
                 title = CASE chats.title WHEN '' THEN excluded.title ELSE chats.title END,
                 effort = excluded.effort, mode = excluded.mode, archived = 0",
            params![
                message.chat,
                message.worktree,
                message.agent,
                message.text.lines().next().unwrap_or_default(),
                message.at / 1000,
                message.model,
                message.effort,
                mode
            ],
        )?;
        let add = "INSERT INTO chat_messages (chat_id, role, created_at) VALUES (?1, ?2, ?3)";
        transaction.execute(add, params![message.chat, "user", message.at])?;
        transaction.execute(
            "INSERT INTO chat_parts (message_id, ordinal, kind, data) VALUES (?1, 0, 'user', ?2)",
            params![transaction.last_insert_rowid(), said.to_string()],
        )?;
        transaction.execute(add, params![message.chat, "assistant", message.at])?;
        transaction.commit()?;
        Ok(())
    }

    /// Adds to the latest answer. A tool already there is updated: absent fields keep their value.
    /// Does nothing for a conversation that was deleted.
    pub fn add_chat_part(&self, chat: &str, part: ChatPart) -> Result<(), DatabaseError> {
        let connection = self.lock();
        let Some(message) = latest_answer(&connection, chat)? else {
            return Ok(());
        };
        let call = match &part {
            ChatPart::Tool { tool } => Some(tool.id.clone()),
            _ => None,
        };
        if let (Some(call), ChatPart::Tool { tool }) = (&call, &part) {
            let found: Option<(i64, String)> = connection
                .query_row(
                    "SELECT ordinal, data FROM chat_parts WHERE message_id = ?1 AND call_id = ?2",
                    params![message, call],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            if let Some((ordinal, data)) = found {
                let merged = match serde_json::from_str(&data) {
                    Ok(ChatPart::Tool { tool: last }) => ChatPart::Tool {
                        tool: merged(last, tool.clone()),
                    },
                    _ => part.clone(),
                };
                connection.execute(
                    "UPDATE chat_parts SET data = ?3 WHERE message_id = ?1 AND ordinal = ?2",
                    params![message, ordinal, encoded(&merged)?],
                )?;
                return Ok(());
            }
        }
        connection.execute(
            "INSERT INTO chat_parts (message_id, ordinal, kind, call_id, data)
             SELECT ?1, COALESCE(MAX(ordinal) + 1, 0), ?2, ?3, ?4
             FROM chat_parts WHERE message_id = ?1",
            params![message, part.kind(), call, encoded(&part)?],
        )?;
        Ok(())
    }

    /// Puts a mark in a conversation that may have nothing said in it yet.
    pub fn add_chat_mark(
        &self,
        chat: &str,
        worktree: &str,
        mark: ChatPart,
        at: i64,
    ) -> Result<(), DatabaseError> {
        self.ensure_chat(chat, worktree)?;
        {
            let connection = self.lock();
            if latest_answer(&connection, chat)?.is_none() {
                connection.execute(
                    "INSERT INTO chat_messages (chat_id, role, created_at, ended_at)
                     VALUES (?1, 'assistant', ?2, ?2)",
                    params![chat, at],
                )?;
            }
        }
        self.add_chat_part(chat, mark)
    }

    /// The conversations whose last turn never ended: the process that ran it is gone.
    pub fn open_chat_turns(&self) -> Result<Vec<String>, DatabaseError> {
        let connection = self.lock();
        let mut statement = connection.prepare(
            "SELECT DISTINCT chat_id FROM chat_messages WHERE role = 'assistant' AND ended_at IS NULL",
        )?;
        let found = statement.query_map([], |row| row.get(0))?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    pub fn end_chat_turn(&self, chat: &str, at: i64) -> Result<(), DatabaseError> {
        self.lock().execute(
            "UPDATE chat_messages SET ended_at = ?2
             WHERE chat_id = ?1 AND role = 'assistant' AND ended_at IS NULL",
            params![chat, at],
        )?;
        Ok(())
    }

    pub fn chat_page(&self, chat: &str, before: Option<u32>) -> Result<ChatPage, DatabaseError> {
        let connection = self.lock();
        // One more than a page, to know whether anything is left above it.
        let mut ids = connection
            .prepare(
                "SELECT id FROM chat_messages WHERE chat_id = ?1 AND (?2 IS NULL OR id < ?2)
                 ORDER BY id DESC LIMIT ?3",
            )?
            .query_map(params![chat, before, PAGE_MESSAGES + 1], |row| row.get(0))?
            .collect::<Result<Vec<u32>, _>>()?;
        let more = ids.len() > PAGE_MESSAGES as usize;
        ids.truncate(PAGE_MESSAGES as usize);
        let Some(&first) = ids.last() else {
            return Ok(ChatPage {
                items: "[]".to_owned(),
                before: None,
            });
        };
        let mut items = Vec::new();
        // An answer with no part yet still shows its "worked for" line, hence the LEFT JOIN.
        let mut statement = connection.prepare(
            "SELECT m.id, m.role, m.created_at, m.ended_at, p.data
             FROM chat_messages m LEFT JOIN chat_parts p ON p.message_id = m.id
             WHERE m.chat_id = ?1 AND m.id >= ?2 AND (?3 IS NULL OR m.id < ?3)
             ORDER BY m.id, p.ordinal",
        )?;
        let mut rows = statement.query(params![chat, first, before])?;
        let mut answer = None;
        while let Some(row) = rows.next()? {
            let message: u32 = row.get(0)?;
            if row.get::<_, String>(1)? == "assistant" && answer != Some(message) {
                answer = Some(message);
                let mut turn = json!({ "kind": "turn", "startedAt": row.get::<_, i64>(2)? });
                if let Some(ended) = row.get::<_, Option<i64>>(3)? {
                    turn["endedAt"] = ended.into();
                }
                items.push(turn);
            }
            if let Some(data) = row.get::<_, Option<String>>(4)? {
                // An unreadable part is left out rather than hiding the conversation.
                items.extend(serde_json::from_str::<Value>(&data).ok());
            }
        }
        Ok(ChatPage {
            items: Value::from(items).to_string(),
            before: more.then_some(first),
        })
    }

    pub fn import_chat(&self, chat: &ImportedChat) -> Result<(), DatabaseError> {
        let mut connection = self.lock();
        let transaction = connection.transaction()?;
        transaction.execute(
            "INSERT INTO chats (id, worktree, agent, title, started_at) VALUES (?1, ?2, 'claude', ?3, ?4)",
            params![chat.id, chat.worktree, chat.title, chat.started_at],
        )?;
        for message in &chat.messages {
            let role = if message.user.is_some() {
                "user"
            } else {
                "assistant"
            };
            transaction.execute(
                "INSERT INTO chat_messages (chat_id, role, created_at, ended_at, key)
                 VALUES (?1, ?2, ?3, ?3, ?4)",
                params![chat.id, role, message.at, message.key],
            )?;
            let row = transaction.last_insert_rowid();
            let said = message
                .user
                .iter()
                .map(|said| Ok(("user", said.to_string())));
            let answered = message
                .parts
                .iter()
                .map(|part| serde_json::to_string(part).map(|data| (part.kind(), data)));
            for (ordinal, entry) in said.chain(answered).enumerate() {
                let (kind, mut data) = entry.map_err(|error: serde_json::Error| {
                    DatabaseError::InvalidData(error.to_string())
                })?;
                if message.private {
                    let mut marked: Value = serde_json::from_str(&data)
                        .map_err(|error| DatabaseError::InvalidData(error.to_string()))?;
                    marked["private"] = true.into();
                    data = marked.to_string();
                }
                transaction.execute(
                    "INSERT INTO chat_parts (message_id, ordinal, kind, data) VALUES (?1, ?2, ?3, ?4)",
                    params![row, ordinal as i64, kind, data],
                )?;
            }
        }
        for waiting in &chat.queued {
            transaction.execute(
                "INSERT INTO chat_queue (chat_id, message) VALUES (?1, ?2)",
                params![
                    chat.id,
                    serde_json::to_string(waiting)
                        .map_err(|error| DatabaseError::InvalidData(error.to_string()))?
                ],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// What was said in `chat`, oldest first, as the person and the agent may hear it again: the kind
    /// (`user` or `assistant`) and the text. Private messages are left out.
    pub fn chat_said(&self, chat: &str) -> Result<Vec<(String, String)>, DatabaseError> {
        let connection = self.lock();
        let mut statement = connection.prepare(
            "SELECT p.kind, p.data FROM chat_parts p JOIN chat_messages m ON m.id = p.message_id
             WHERE m.chat_id = ?1 AND p.kind IN ('user', 'assistant')
             ORDER BY m.id, p.ordinal",
        )?;
        let rows = statement.query_map([chat], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut said = Vec::new();
        for row in rows {
            let (kind, data) = row?;
            let Ok(part) = serde_json::from_str::<Value>(&data) else {
                continue;
            };
            if part["private"] == true {
                continue;
            }
            if let Some(text) = part["text"].as_str()
                && !(kind == "user" && text.starts_with(PRIVATE_NOTE))
            {
                said.push((kind, without_widgets(text).into_owned()));
            }
        }
        Ok(said)
    }

    /// What was said in a channel, oldest first: who (None for the person) and the words. Private
    /// messages and the reports that woke a member are left out.
    pub fn channel_said(&self, chat: &str) -> Result<Vec<(Option<String>, String)>, DatabaseError> {
        let connection = self.lock();
        let mut statement = connection.prepare(
            "SELECT m.id, p.kind, p.data FROM chat_parts p JOIN chat_messages m ON m.id = p.message_id
             WHERE m.chat_id = ?1 AND p.kind IN ('user', 'assistant', 'speaker')
             ORDER BY m.id, p.ordinal",
        )?;
        let mut rows = statement.query([chat])?;
        let mut said: Vec<(Option<String>, String)> = Vec::new();
        let mut speaker = None;
        // Whether the last entry is the current speaker's, whose later pieces join it.
        let mut open = false;
        while let Some(row) = rows.next()? {
            let kind: String = row.get(1)?;
            let Ok(part) = serde_json::from_str::<Value>(&row.get::<_, String>(2)?) else {
                continue;
            };
            if kind == "speaker" {
                speaker = part["bot"].as_str().map(str::to_owned);
                open = false;
                continue;
            }
            if part["private"] == true || !part["to"].is_null() {
                open = false;
                continue;
            }
            let Some(text) = part["text"].as_str() else {
                continue;
            };
            if kind == "user" {
                said.push((None, text.to_owned()));
                open = false;
            } else if let Some(last) = said.last_mut().filter(|_| open) {
                last.1.push_str("\n\n");
                last.1.push_str(text);
            } else {
                said.push((speaker.clone(), text.to_owned()));
                open = true;
            }
        }
        Ok(said)
    }

    /// Marks the newest message of `chat` as written for one member, not by the person.
    pub fn address_last_message(&self, chat: &str, to: &str) -> Result<(), DatabaseError> {
        self.lock().execute(
            "UPDATE chat_parts SET data = json_set(data, '$.to', ?2)
             WHERE kind = 'user' AND message_id =
                 (SELECT MAX(id) FROM chat_messages WHERE chat_id = ?1 AND role = 'user')",
            [chat, to],
        )?;
        Ok(())
    }

    /// The row of a conversation that has no messages of its own, as a channel member's session.
    pub fn ensure_chat(&self, chat: &str, worktree: &str) -> Result<(), DatabaseError> {
        self.lock().execute(
            "INSERT OR IGNORE INTO chats (id, worktree, agent, title, started_at)
             VALUES (?1, ?2, 'claude', '', 0)",
            [chat, worktree],
        )?;
        Ok(())
    }

    /// A conversation the person opened and has not written in yet.
    pub fn start_chat(&self, chat: &str, worktree: &str, at: i64) -> Result<(), DatabaseError> {
        self.lock().execute(
            "INSERT OR IGNORE INTO chats (id, worktree, agent, title, started_at)
             VALUES (?1, ?2, 'claude', '', ?3)",
            params![chat, worktree, at],
        )?;
        Ok(())
    }

    pub fn set_chat_usage(&self, chat: &str, usage: &ContextUsage) -> Result<(), DatabaseError> {
        let data = serde_json::to_string(usage)
            .map_err(|error| DatabaseError::InvalidData(error.to_string()))?;
        self.lock().execute(
            "UPDATE chats SET usage = ?2 WHERE id = ?1",
            params![chat, data],
        )?;
        Ok(())
    }

    pub fn set_chat_title(&self, chat: &str, title: &str) -> Result<(), DatabaseError> {
        self.lock()
            .execute("UPDATE chats SET title = ?2 WHERE id = ?1", [chat, title])?;
        Ok(())
    }

    /// Stores the context of `chat` and says whether it replaced another one.
    pub fn change_chat_context(&self, chat: &str, context: &str) -> Result<bool, DatabaseError> {
        let connection = self.lock();
        let earlier: Option<String> = connection
            .query_row("SELECT context FROM chats WHERE id = ?1", [chat], |row| {
                row.get(0)
            })
            .optional()?
            .flatten();
        let changed = earlier.is_some_and(|earlier| earlier != context);
        // The old agent session never takes the new context, even if the send that follows fails.
        connection.execute(
            "UPDATE chats SET context = ?2, agent_session = IIF(?3, NULL, agent_session) WHERE id = ?1",
            params![chat, context, changed],
        )?;
        Ok(changed)
    }

    pub fn chat_memory(&self, chat: &str) -> Result<Option<String>, DatabaseError> {
        let found = self
            .lock()
            .query_row("SELECT memory FROM chats WHERE id = ?1", [chat], |row| {
                row.get(0)
            })
            .optional()?;
        Ok(found.flatten())
    }

    pub fn set_chat_memory(&self, chat: &str, memory: &str) -> Result<(), DatabaseError> {
        self.lock()
            .execute("UPDATE chats SET memory = ?2 WHERE id = ?1", [chat, memory])?;
        Ok(())
    }

    /// The conversations whose id begins with `prefix`, including one that only has queued messages.
    pub fn export_chat(&self, chat: &str) -> Result<Option<PackedChat>, DatabaseError> {
        let connection = self.lock();
        let head = connection
            .query_row(
                "SELECT agent, title, started_at, model, effort, mode FROM chats WHERE id = ?1",
                [chat],
                |row| {
                    Ok(PackedChat {
                        id: chat.to_owned(),
                        agent: row.get(0)?,
                        title: row.get(1)?,
                        started_at: row.get(2)?,
                        model: row.get(3)?,
                        effort: row.get(4)?,
                        mode: row.get(5)?,
                        messages: Vec::new(),
                    })
                },
            )
            .optional()?;
        let Some(mut head) = head else {
            return Ok(None);
        };
        let mut statement = connection.prepare(
            "SELECT m.id, m.role, m.created_at, m.ended_at, m.key, p.kind, p.data
             FROM chat_messages m LEFT JOIN chat_parts p ON p.message_id = m.id
             WHERE m.chat_id = ?1 ORDER BY m.id, p.ordinal",
        )?;
        let mut rows = statement.query([chat])?;
        let mut current = None;
        while let Some(row) = rows.next()? {
            let id: i64 = row.get(0)?;
            if current != Some(id) {
                current = Some(id);
                head.messages.push(PackedMessage {
                    role: row.get(1)?,
                    created_at: row.get(2)?,
                    ended_at: row.get(3)?,
                    key: row.get(4)?,
                    parts: Vec::new(),
                });
            }
            if let (Some(kind), Some(data), Some(message)) = (
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<String>>(6)?,
                head.messages.last_mut(),
            ) {
                message.parts.push((kind, data));
            }
        }
        Ok(Some(head))
    }

    /// Writes `chats`, replacing any of the same id, whole or not at all. `worktree` is the folder
    /// they run in here.
    pub fn replace_chats(&self, worktree: &str, chats: &[PackedChat]) -> Result<(), DatabaseError> {
        let mut connection = self.lock();
        let transaction = connection.transaction()?;
        for chat in chats {
            delete_exact(&transaction, &chat.id)?;
            transaction.execute(
                "INSERT INTO chats (id, worktree, agent, title, started_at, model, effort, mode)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    chat.id,
                    worktree,
                    chat.agent,
                    chat.title,
                    chat.started_at,
                    chat.model,
                    chat.effort,
                    chat.mode
                ],
            )?;
            for message in &chat.messages {
                transaction.execute(
                    "INSERT INTO chat_messages (chat_id, role, created_at, ended_at, key)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![
                        chat.id,
                        message.role,
                        message.created_at,
                        message.ended_at,
                        message.key
                    ],
                )?;
                let row = transaction.last_insert_rowid();
                for (ordinal, (kind, data)) in message.parts.iter().enumerate() {
                    transaction.execute(
                        "INSERT INTO chat_parts (message_id, ordinal, kind, data)
                         VALUES (?1, ?2, ?3, ?4)",
                        params![row, ordinal as i64, kind, data],
                    )?;
                }
            }
        }
        transaction.commit()?;
        Ok(())
    }

    /// Deletes these conversations and no other: their workers' stay.
    pub fn delete_chats(&self, ids: &[String]) -> Result<(), DatabaseError> {
        let connection = self.lock();
        for id in ids {
            delete_exact(&connection, id)?;
        }
        Ok(())
    }

    pub fn chats_starting_with(&self, prefix: &str) -> Result<Vec<String>, DatabaseError> {
        let connection = self.lock();
        let mut statement = connection.prepare(
            "SELECT id FROM chats WHERE substr(id, 1, length(?1)) = ?1
             UNION SELECT chat_id FROM chat_queue WHERE substr(chat_id, 1, length(?1)) = ?1",
        )?;
        let found = statement.query_map([prefix], |row| row.get(0))?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    /// The conversations whose id begins with `prefix`, with when and what was last said in each.
    pub fn chat_activity(&self, prefix: &str) -> Result<Vec<ChatActivity>, DatabaseError> {
        let connection = self.lock();
        let mut statement = connection.prepare(
            "SELECT c.id, c.title,
                 COALESCE((SELECT MAX(COALESCE(ended_at, created_at)) FROM chat_messages
                           WHERE chat_id = c.id), c.started_at * 1000),
                 (SELECT p.data FROM chat_parts p JOIN chat_messages m ON m.id = p.message_id
                  WHERE m.chat_id = c.id AND p.kind IN ('user', 'assistant', 'error')
                      AND instr(p.data, ?2) = 0
                  ORDER BY m.id DESC, p.ordinal DESC LIMIT 1)
             FROM chats c WHERE substr(c.id, 1, length(?1)) = ?1",
        )?;
        let found = statement.query_map([prefix, PRIVATE_NOTE], |row| {
            let part = row
                .get::<_, Option<String>>(3)?
                .and_then(|data| serde_json::from_str::<Value>(&data).ok());
            let last = part.and_then(|part| {
                Some((
                    part.get("kind")?.as_str()?.to_owned(),
                    part.get("text")?.as_str()?.to_owned(),
                ))
            });
            Ok(ChatActivity {
                id: row.get(0)?,
                title: row.get(1)?,
                at: row.get::<_, Option<i64>>(2)?.unwrap_or_default(),
                last,
            })
        })?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    pub fn chat_exists(&self, chat: &str) -> Result<bool, DatabaseError> {
        Ok(self.lock().query_row(
            "SELECT EXISTS (SELECT 1 FROM chats WHERE id = ?1)",
            [chat],
            |row| row.get(0),
        )?)
    }

    pub fn list_chats(&self) -> Result<Vec<ChatRecord>, DatabaseError> {
        let connection = self.lock();
        let mut statement = connection.prepare(
            "SELECT id, worktree, agent, title, started_at, model, effort, mode, parent, member, role,
                 archived,
                 COALESCE((SELECT MAX(COALESCE(ended_at, created_at)) / 1000 FROM chat_messages
                           WHERE chat_id = chats.id), started_at),
                 usage
             FROM chats WHERE id NOT LIKE 'bot:%' AND id NOT LIKE 'channel:%' ORDER BY started_at, rowid",
        )?;
        let mut queued = queued(&connection)?;
        let chats = statement.query_map([], |row| {
            Ok(ChatRecord {
                id: row.get(0)?,
                worktree: row.get(1)?,
                agent: row.get(2)?,
                title: row.get(3)?,
                started_at: row.get(4)?,
                model: row.get(5)?,
                effort: row.get(6)?,
                mode: row
                    .get::<_, Option<String>>(7)?
                    .and_then(|name| serde_json::from_value(Value::from(name)).ok()),
                queue: queued.remove(&row.get::<_, String>(0)?).unwrap_or_default(),
                parent: row.get(8)?,
                member: row.get(9)?,
                role: row.get(10)?,
                archived: row.get(11)?,
                updated_at: row.get(12)?,
                usage: row
                    .get::<_, Option<String>>(13)?
                    .and_then(|data| serde_json::from_str(&data).ok()),
            })
        })?;
        Ok(chats.collect::<Result<_, _>>()?)
    }

    /// Where a conversation runs and with what: worktree, agent, model and effort.
    #[allow(clippy::type_complexity)]
    pub fn chat_launch(
        &self,
        chat: &str,
    ) -> Result<Option<(String, String, Option<String>, Option<String>)>, DatabaseError> {
        Ok(self
            .lock()
            .query_row(
                "SELECT worktree, agent, model, effort FROM chats WHERE id = ?1",
                [chat],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?)
    }

    /// The conversation that started a worker, and its role.
    pub fn chat_parent(&self, chat: &str) -> Result<Option<(String, String)>, DatabaseError> {
        Ok(self
            .lock()
            .query_row(
                "SELECT parent, COALESCE(role, '') FROM chats WHERE id = ?1 AND parent IS NOT NULL",
                [chat],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?)
    }

    /// Folder, agent and model of every conversation, the newest first.
    pub fn chat_picks(&self) -> Result<Vec<(String, String, Option<String>)>, DatabaseError> {
        let connection = self.lock();
        let mut statement = connection.prepare(
            "SELECT worktree, agent, model FROM chats ORDER BY started_at DESC, rowid DESC",
        )?;
        let found = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    pub fn queue_chat_message(&self, chat: &str, message: &Outgoing) -> Result<(), DatabaseError> {
        self.lock().execute(
            "INSERT INTO chat_queue (chat_id, message) VALUES (?1, ?2)",
            params![
                chat,
                serde_json::to_string(message)
                    .map_err(|error| DatabaseError::InvalidData(error.to_string()))?
            ],
        )?;
        Ok(())
    }

    /// Removes and returns the oldest waiting message. One that cannot be read is dropped.
    pub fn take_chat_message(&self, chat: &str) -> Result<Option<Outgoing>, DatabaseError> {
        let connection = self.lock();
        loop {
            let found: Option<String> = connection
                .query_row(
                    "DELETE FROM chat_queue WHERE id =
                         (SELECT MIN(id) FROM chat_queue WHERE chat_id = ?1)
                     RETURNING message",
                    [chat],
                    |row| row.get(0),
                )
                .optional()?;
            match found.map(|message| serde_json::from_str(&message)) {
                None => return Ok(None),
                Some(Ok(message)) => return Ok(Some(message)),
                Some(Err(error)) => log::error!("a queued message cannot be read: {error}"),
            }
        }
    }

    pub fn queued_chat_messages(
        &self,
    ) -> Result<HashMap<String, Vec<QueuedMessage>>, DatabaseError> {
        queued(&self.lock())
    }

    pub fn unqueue_chat_message(&self, chat: &str, id: u32) -> Result<(), DatabaseError> {
        self.lock().execute(
            "DELETE FROM chat_queue WHERE chat_id = ?1 AND id = ?2",
            params![chat, id],
        )?;
        Ok(())
    }

    pub fn chat_agent_session(&self, chat: &str) -> Result<Option<String>, DatabaseError> {
        let found = self
            .lock()
            .query_row(
                "SELECT agent_session FROM chats WHERE id = ?1",
                [chat],
                |row| row.get(0),
            )
            .optional()?;
        Ok(found.flatten())
    }

    pub fn set_chat_agent_session(&self, chat: &str, session: &str) -> Result<(), DatabaseError> {
        self.lock().execute(
            "UPDATE chats SET agent_session = ?2 WHERE id = ?1",
            [chat, session],
        )?;
        Ok(())
    }

    pub fn set_chat_archived(&self, chat: &str, archived: bool) -> Result<(), DatabaseError> {
        self.lock().execute(
            "UPDATE chats SET archived = ?2 WHERE id = ?1",
            params![chat, archived],
        )?;
        Ok(())
    }

    /// Deletes a conversation and those of its workers.
    pub fn delete_chat(&self, chat: &str) -> Result<(), DatabaseError> {
        let connection = self.lock();
        connection.execute("DELETE FROM chat_queue WHERE chat_id = ?1", [chat])?;
        connection.execute("DELETE FROM chats WHERE id = ?1 OR parent = ?1", [chat])?;
        Ok(())
    }

    pub fn set_chat_worker(
        &self,
        chat: &str,
        parent: &str,
        member: &str,
        role: &str,
    ) -> Result<(), DatabaseError> {
        self.lock().execute(
            "UPDATE chats SET parent = ?2, member = ?3, role = ?4 WHERE id = ?1",
            params![chat, parent, member, role],
        )?;
        Ok(())
    }

    /// The member's latest worker in `parent`, with the id its agent resumes it by.
    pub fn chat_worker(
        &self,
        parent: &str,
        member: &str,
    ) -> Result<Option<(String, Option<String>)>, DatabaseError> {
        Ok(self
            .lock()
            .query_row(
                "SELECT id, agent_session FROM chats WHERE parent = ?1 AND member = ?2
                 ORDER BY started_at DESC, rowid DESC LIMIT 1",
                params![parent, member],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?)
    }

    /// Every worker conversation a member had, in any conversation.
    pub fn member_chats(&self, member: &str) -> Result<Vec<String>, DatabaseError> {
        let connection = self.lock();
        let mut statement =
            connection.prepare("SELECT id FROM chats WHERE member = ?1 AND parent IS NOT NULL")?;
        let found = statement.query_map([member], |row| row.get(0))?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    /// The agent and model of the latest worker conversation a member had.
    pub fn chat_member_launch(
        &self,
        member: &str,
    ) -> Result<Option<(String, Option<String>)>, DatabaseError> {
        Ok(self
            .lock()
            .query_row(
                "SELECT agent, model FROM chats WHERE member = ?1 AND parent IS NOT NULL
                 ORDER BY started_at DESC, rowid DESC LIMIT 1",
                [member],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?)
    }

    pub fn chat_workers(&self, parent: &str) -> Result<Vec<String>, DatabaseError> {
        let connection = self.lock();
        let mut statement = connection.prepare("SELECT id FROM chats WHERE parent = ?1")?;
        let found = statement.query_map([parent], |row| row.get(0))?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    /// The worktree of a saved conversation and the last record taken from its host.
    pub fn chat_position(&self, chat: &str) -> Result<Option<(String, u64)>, DatabaseError> {
        Ok(self
            .lock()
            .query_row(
                "SELECT worktree, remote_seq FROM chats WHERE id = ?1",
                [chat],
                |row| Ok((row.get(0)?, row.get::<_, i64>(1)?.unsigned_abs())),
            )
            .optional()?)
    }

    pub fn set_chat_position(&self, chat: &str, seq: u64, busy: bool) -> Result<(), DatabaseError> {
        self.lock().execute(
            "UPDATE chats SET remote_seq = ?2, remote_busy = ?3 WHERE id = ?1",
            params![chat, i64::try_from(seq).unwrap_or(i64::MAX), busy],
        )?;
        Ok(())
    }

    pub fn keep_outgoing(
        &self,
        id: &str,
        chat: &str,
        worktree: &str,
        command: &str,
    ) -> Result<(), DatabaseError> {
        self.lock().execute(
            "INSERT OR IGNORE INTO chat_outbox (id, chat_id, worktree, command) VALUES (?1, ?2, ?3, ?4)",
            params![id, chat, worktree, command],
        )?;
        Ok(())
    }

    pub fn drop_outgoing(&self, id: &str) -> Result<(), DatabaseError> {
        self.lock()
            .execute("DELETE FROM chat_outbox WHERE id = ?1", [id])?;
        Ok(())
    }

    /// What no host has confirmed yet, oldest first, as `(chat, worktree, command)`.
    pub fn outgoing(&self) -> Result<Vec<(String, String, String)>, DatabaseError> {
        let connection = self.lock();
        let mut statement = connection
            .prepare("SELECT chat_id, worktree, command FROM chat_outbox ORDER BY rowid")?;
        let found = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    /// Conversations whose turn was running on a host, as `(id, worktree, last record)`.
    pub fn busy_remote_chats(&self) -> Result<Vec<(String, String, u64)>, DatabaseError> {
        let connection = self.lock();
        let mut statement = connection
            .prepare("SELECT id, worktree, remote_seq FROM chats WHERE remote_busy = 1")?;
        let found = statement.query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get::<_, i64>(2)?.unsigned_abs(),
            ))
        })?;
        Ok(found.collect::<Result<_, _>>()?)
    }

    pub fn chat_mode(&self, chat: &str) -> Result<Option<ChatMode>, DatabaseError> {
        let name = self
            .lock()
            .query_row("SELECT mode FROM chats WHERE id = ?1", [chat], |row| {
                row.get::<_, Option<String>>(0)
            })
            .optional()?
            .flatten();
        Ok(name.and_then(|name| serde_json::from_value(Value::from(name)).ok()))
    }
}

fn queued(connection: &Connection) -> Result<HashMap<String, Vec<QueuedMessage>>, DatabaseError> {
    let mut statement =
        connection.prepare("SELECT chat_id, id, message FROM chat_queue ORDER BY id")?;
    let mut rows = statement.query([])?;
    let mut found: HashMap<String, Vec<QueuedMessage>> = HashMap::new();
    while let Some(row) = rows.next()? {
        if let Ok(message) = serde_json::from_str::<Outgoing>(&row.get::<_, String>(2)?) {
            found.entry(row.get(0)?).or_default().push(QueuedMessage {
                held: false,
                id: row.get(1)?,
                text: message.text,
                images: message.images,
            });
        }
    }
    Ok(found)
}

fn latest_answer(connection: &Connection, chat: &str) -> Result<Option<i64>, DatabaseError> {
    Ok(connection
        .query_row(
            "SELECT id FROM chat_messages WHERE chat_id = ?1 AND role = 'assistant'
             ORDER BY id DESC LIMIT 1",
            [chat],
            |row| row.get(0),
        )
        .optional()?)
}

fn encoded(part: &ChatPart) -> Result<String, DatabaseError> {
    serde_json::to_string(part).map_err(|error| DatabaseError::InvalidData(error.to_string()))
}

fn merged(last: ToolActivity, next: ToolActivity) -> ToolActivity {
    ToolActivity {
        id: last.id,
        title: next.title.or(last.title),
        kind: next.kind.or(last.kind),
        status: next.status.or(last.status),
        diffs: if next.diffs.is_empty() {
            last.diffs
        } else {
            next.diffs
        },
        images: if next.images.is_empty() {
            last.images
        } else {
            next.images
        },
    }
}

#[cfg(test)]
mod tests {
    use crate::storage::{Database, NewChatMessage};

    #[test]
    fn what_was_not_delivered_is_kept_in_order_past_its_conversation() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("app.db");
        let database = Database::open(&path).unwrap();
        database.keep_outgoing("b", "chat", "host", "send").unwrap();
        database
            .keep_outgoing("a", "chat", "host", "close")
            .unwrap();
        database.delete_chat("chat").unwrap();
        drop(database);
        let database = Database::open(&path).unwrap();
        let kept = |database: &Database| {
            let rows = database.outgoing().unwrap();
            rows.into_iter().map(|row| row.2).collect::<Vec<_>>()
        };
        assert_eq!(kept(&database), ["send", "close"]);
        database.drop_outgoing("b").unwrap();
        assert_eq!(kept(&database), ["close"]);
    }

    #[test]
    fn an_archived_conversation_is_kept_until_something_is_said_in_it() {
        let folder = tempfile::tempdir().expect("folder");
        let database = Database::open(&folder.path().join("app.db")).expect("database");
        let say = || {
            database
                .add_chat_message(&NewChatMessage {
                    chat: "c",
                    worktree: "/w",
                    agent: "claude",
                    model: None,
                    effort: None,
                    mode: None,
                    text: "hi",
                    images: &[],
                    at: 1000,
                })
                .expect("message")
        };
        let archived = || database.list_chats().expect("list")[0].archived;
        say();
        let listed = database.list_chats().expect("list");
        assert_eq!((listed[0].started_at, listed[0].updated_at), (1, 1));
        database.set_chat_archived("c", true).expect("archive");
        assert!(archived());
        assert_eq!(database.chat_said("c").expect("said").len(), 1);
        say();
        assert!(!archived());
    }

    #[test]
    fn a_new_context_forgets_the_old_agent_session() {
        let folder = tempfile::tempdir().expect("folder");
        let database = Database::open(&folder.path().join("app.db")).expect("database");
        database.ensure_chat("bot:ada:t", "/w").expect("chat");
        let context = |text| {
            database
                .change_chat_context("bot:ada:t", text)
                .expect("context")
        };
        let resumes = || database.chat_agent_session("bot:ada:t").expect("read");
        assert!(!context("one"));
        database
            .set_chat_agent_session("bot:ada:t", "old")
            .expect("session");
        assert!(!context("one"));
        assert_eq!(resumes().as_deref(), Some("old"));
        assert!(context("two"));
        assert_eq!(resumes(), None);
    }
}

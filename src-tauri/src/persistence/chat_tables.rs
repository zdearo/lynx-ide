//! Chat conversations: a row per conversation, per message and per part of an answer.

use lynx_core::chat::{ChatMode, PromptImage};
use std::collections::HashMap;

use lynx_core::chat::ToolActivity;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use super::app_database::AppDatabase;
use lynx_core::database::DatabaseError;

/// A saved conversation; `items` is its transcript in the shape the screen draws.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatRecord {
    pub id: String,
    pub worktree: String,
    pub agent: String,
    pub title: String,
    pub started_at: u32,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: Option<ChatMode>,
    pub items: String,
    /// The chat that started it, when it is a worker.
    pub parent: Option<String>,
    pub member: Option<String>,
    pub role: Option<String>,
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
        }
    }
}

impl AppDatabase {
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
                 effort = excluded.effort, mode = excluded.mode",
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

    pub fn end_chat_turn(&self, chat: &str, at: i64) -> Result<(), DatabaseError> {
        self.lock().execute(
            "UPDATE chat_messages SET ended_at = ?2
             WHERE chat_id = ?1 AND role = 'assistant' AND ended_at IS NULL",
            params![chat, at],
        )?;
        Ok(())
    }

    pub fn list_chats(&self) -> Result<Vec<ChatRecord>, DatabaseError> {
        let connection = self.lock();
        let mut items: HashMap<String, Vec<Value>> = HashMap::new();
        // An answer with no part yet still shows its "worked for" line, hence the LEFT JOIN.
        let mut statement = connection.prepare(
            "SELECT m.chat_id, m.id, m.role, m.created_at, m.ended_at, p.data
             FROM chat_messages m LEFT JOIN chat_parts p ON p.message_id = m.id
             ORDER BY m.chat_id, m.id, p.ordinal",
        )?;
        let mut rows = statement.query([])?;
        let mut answer = None;
        while let Some(row) = rows.next()? {
            let list = items.entry(row.get(0)?).or_default();
            let message: i64 = row.get(1)?;
            if row.get::<_, String>(2)? == "assistant" && answer != Some(message) {
                answer = Some(message);
                let mut turn = json!({ "kind": "turn", "startedAt": row.get::<_, i64>(3)? });
                if let Some(ended) = row.get::<_, Option<i64>>(4)? {
                    turn["endedAt"] = ended.into();
                }
                list.push(turn);
            }
            if let Some(data) = row.get::<_, Option<String>>(5)? {
                // An unreadable part is left out rather than hiding the conversation.
                list.extend(serde_json::from_str::<Value>(&data).ok());
            }
        }
        let mut statement = connection.prepare(
            "SELECT id, worktree, agent, title, started_at, model, effort, mode, parent, member, role
             FROM chats ORDER BY started_at, rowid",
        )?;
        let chats = statement.query_map([], |row| {
            let id: String = row.get(0)?;
            let items = Value::from(items.remove(&id).unwrap_or_default()).to_string();
            Ok(ChatRecord {
                id,
                worktree: row.get(1)?,
                agent: row.get(2)?,
                title: row.get(3)?,
                started_at: row.get(4)?,
                model: row.get(5)?,
                effort: row.get(6)?,
                mode: row
                    .get::<_, Option<String>>(7)?
                    .and_then(|name| serde_json::from_value(Value::from(name)).ok()),
                items,
                parent: row.get(8)?,
                member: row.get(9)?,
                role: row.get(10)?,
            })
        })?;
        Ok(chats.collect::<Result<_, _>>()?)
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

    /// Deletes a conversation and those of its workers.
    pub fn delete_chat(&self, chat: &str) -> Result<(), DatabaseError> {
        self.lock()
            .execute("DELETE FROM chats WHERE id = ?1 OR parent = ?1", [chat])?;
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

    /// The conversation that started a worker's.
    pub fn chat_parent(&self, chat: &str) -> Result<Option<String>, DatabaseError> {
        Ok(self
            .lock()
            .query_row("SELECT parent FROM chats WHERE id = ?1", [chat], |row| {
                row.get(0)
            })
            .optional()?
            .flatten())
    }

    pub fn set_chat_position(&self, chat: &str, seq: u64, busy: bool) -> Result<(), DatabaseError> {
        self.lock().execute(
            "UPDATE chats SET remote_seq = ?2, remote_busy = ?3 WHERE id = ?1",
            params![chat, i64::try_from(seq).unwrap_or(i64::MAX), busy],
        )?;
        Ok(())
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

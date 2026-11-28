//! The turns of a thread that are not written to the end: a message the person sent whose answer is
//! still to come, or was cut short. They live in the thread's folder as `turns.json`, next to its
//! conversation, so a turn the app stopped writing can be found when it starts again.

use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use serde::{Deserialize, Serialize};
use specta::Type;

use super::bot_conversation::ChatMessage;
use super::bot_folder::BotError;
use crate::private_file;

const TURNS_FILE: &str = "turns.json";

/// Where a turn stands. A turn leaves the file once its answer is in the conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum TurnState {
    /// Sent by the person and waiting for its turn in the thread's queue. Nothing has been asked of the engine.
    Queued,
    /// The engine is writing the answer, in this process.
    Running,
    /// The answer was not written. Only the person's retry runs the turn again.
    Interrupted,
}

/// A turn that is not finished: the message the person sent, whose id is the turn's id, and where it stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TurnRecord {
    pub question: ChatMessage,
    pub state: TurnState,
}

/// The unfinished turns of a thread, oldest first. A folder with none has none.
pub fn read(dir: &Path) -> Result<Vec<TurnRecord>, BotError> {
    match fs::read_to_string(dir.join(TURNS_FILE)) {
        Ok(text) => Ok(serde_json::from_str(&text)?),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error.into()),
    }
}

/// Writes the unfinished turns again. Callers read them first, so a file that does not parse is never overwritten.
pub fn write(dir: &Path, turns: &[TurnRecord]) -> Result<(), BotError> {
    let text = serde_json::to_string_pretty(turns)?;
    private_file::write(&dir.join(TURNS_FILE), text.as_bytes())?;
    Ok(())
}

/// The id of the answer to a turn. It follows from the turn's id, so writing the answer again keeps one.
pub fn reply_id(turn: &str) -> String {
    format!("{turn}-reply")
}

/// Settles the turns a thread left running: one whose answer is already in the conversation is done and
/// leaves the list; any other is interrupted, and its message is put back when a crash lost it. Nothing is
/// sent to the engine here. The caller holds the thread's lock.
pub fn settle(history: &mut Vec<ChatMessage>, turns: &mut Vec<TurnRecord>) {
    turns.retain_mut(|turn| {
        if turn.state != TurnState::Running {
            return true;
        }
        if history
            .iter()
            .any(|message| message.id == reply_id(&turn.question.id))
        {
            return false;
        }
        if !history.iter().any(|message| message.id == turn.question.id) {
            history.push(turn.question.clone());
        }
        turn.state = TurnState::Interrupted;
        true
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bots::bot_conversation::Author;
    use tempfile::TempDir;

    fn record(question: &ChatMessage, state: TurnState) -> TurnRecord {
        TurnRecord {
            question: question.clone(),
            state,
        }
    }

    #[test]
    fn a_folder_with_no_turns_has_none_and_a_broken_file_is_left_alone() {
        let dir = TempDir::new().expect("a temporary folder");
        assert!(read(dir.path()).expect("reads").is_empty());
        let path = dir.path().join(TURNS_FILE);
        fs::write(&path, "não é json").expect("the file is written");
        assert!(read(dir.path()).is_err());
        assert_eq!(fs::read_to_string(&path).expect("reads"), "não é json");
    }

    #[test]
    fn turns_are_read_back_as_they_were_written() {
        let dir = TempDir::new().expect("a temporary folder");
        let question = ChatMessage::with_id("turno-1", Author::User, "oi");
        let turns = vec![record(&question, TurnState::Interrupted)];
        write(dir.path(), &turns).expect("written");
        assert_eq!(read(dir.path()).expect("reads"), turns);
    }

    #[test]
    fn a_turn_whose_answer_is_in_the_conversation_is_done() {
        let question = ChatMessage::with_id("turno-1", Author::User, "oi");
        let answer = ChatMessage::with_id(&reply_id("turno-1"), Author::Bot, "olá");
        let mut history = vec![question.clone(), answer];
        let mut turns = vec![record(&question, TurnState::Running)];
        settle(&mut history, &mut turns);
        assert!(turns.is_empty());
        assert_eq!(history.len(), 2);
    }

    #[test]
    fn a_turn_cut_short_is_interrupted_and_its_message_comes_back_once() {
        let question = ChatMessage::with_id("turno-1", Author::User, "oi");
        let mut history = Vec::new();
        let mut turns = vec![record(&question, TurnState::Running)];
        settle(&mut history, &mut turns);
        assert_eq!(turns, vec![record(&question, TurnState::Interrupted)]);
        assert_eq!(history, vec![question.clone()]);

        settle(&mut history, &mut turns);
        assert_eq!(history, vec![question]);
        assert_eq!(turns.len(), 1, "an interrupted turn waits for the person");
    }

    #[test]
    fn a_queued_turn_is_not_touched_by_settling_because_nothing_was_asked_of_the_engine() {
        let question = ChatMessage::with_id("turno-2", Author::User, "Segunda");
        let mut history = Vec::new();
        let mut turns = vec![record(&question, TurnState::Queued)];
        settle(&mut history, &mut turns);
        assert_eq!(turns, vec![record(&question, TurnState::Queued)]);
        assert!(
            history.is_empty(),
            "a queued message is not in the conversation yet"
        );
    }

    #[test]
    fn a_turn_record_says_its_state_in_lowercase_for_the_screen() {
        let question = ChatMessage::with_id("turno-2", Author::User, "Segunda");
        let json = serde_json::to_value(record(&question, TurnState::Queued)).expect("serialized");
        assert_eq!(json["state"], "queued");
        assert_eq!(json["question"]["id"], "turno-2");
    }
}

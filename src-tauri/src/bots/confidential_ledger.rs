//! The private marks of a conversation: which of its messages carry protected content, and the plan each
//! unfinished turn was given. They sit beside the conversation, not in its messages, so the messages keep the
//! types the app exports. A conversation written before marks existed has none, so every message in it is open.
//! Nothing here is shown to a bot or sent to the engine.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::bot_folder::BotError;
use crate::private_file;

const LEDGER_FILE: &str = "confidential.json";

/// The privacy bit of a pending turn saved by older versions. Former source grants are not
/// deserialized: the flag can prevent a dispatch but never authorize any tool.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnPlan {
    pub confidential: bool,
}

impl TurnPlan {
    pub fn open() -> Self {
        Self::default()
    }

    pub fn sealed() -> Self {
        Self { confidential: true }
    }
}

/// A queued private turn may not become public after being restored.
pub fn narrow(given: &TurnPlan, current: &TurnPlan) -> TurnPlan {
    TurnPlan {
        confidential: given.confidential || current.confidential,
    }
}

/// The marks of one conversation. Missing fields read as empty, so a file written by an older version still reads.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ledger {
    /// Messages whose content is protected, by message id.
    marked: BTreeSet<String>,
    /// The plan each unfinished turn runs with, by turn id. Dropped once the turn's answer is in.
    plans: BTreeMap<String, TurnPlan>,
}

/// Reads a conversation's marks. A folder with none has none. A file that does not parse is an error, and it is
/// left as it is: a mark that cannot be read must never be taken for "not protected".
pub fn read(dir: &Path) -> Result<Ledger, BotError> {
    match fs::read_to_string(dir.join(LEDGER_FILE)) {
        Ok(text) => serde_json::from_str(&text).map_err(|_| unreadable()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Ledger::default()),
        Err(error) => Err(error.into()),
    }
}

/// Writes the marks again. Callers read them first, so a file that does not parse is never overwritten.
pub fn write(dir: &Path, ledger: &Ledger) -> Result<(), BotError> {
    let text = serde_json::to_string_pretty(ledger).map_err(io::Error::other)?;
    private_file::write(&dir.join(LEDGER_FILE), text.as_bytes())?;
    Ok(())
}

fn unreadable() -> BotError {
    BotError::Io(io::Error::new(
        ErrorKind::InvalidData,
        "the confidential marks of this conversation cannot be read, so it was left as it is",
    ))
}

impl Ledger {
    pub fn is_marked(&self, id: &str) -> bool {
        self.marked.contains(id)
    }

    pub fn mark(&mut self, id: &str) {
        self.marked.insert(id.to_owned());
    }

    pub fn unmark(&mut self, id: &str) {
        self.marked.remove(id);
    }

    pub fn plan_of(&self, turn: &str) -> Option<&TurnPlan> {
        self.plans.get(turn)
    }

    pub fn set_plan(&mut self, turn: &str, plan: TurnPlan) {
        self.plans.insert(turn.to_owned(), plan);
    }

    pub fn drop_plan(&mut self, turn: &str) {
        self.plans.remove(turn);
    }

    /// Whether anything in the conversation is protected, marked or planned to run protected. What a branch
    /// or an export of it would carry.
    pub fn is_confidential(&self) -> bool {
        !self.marked.is_empty() || self.plans.values().any(|plan| plan.confidential)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn a_conversation_with_no_marks_file_has_none() {
        let dir = TempDir::new().expect("a temporary folder");

        let ledger = read(dir.path()).expect("reads");

        assert!(!ledger.is_confidential());
        assert!(!ledger.is_marked("any"));
    }

    #[test]
    fn marks_and_plans_are_kept_until_they_are_dropped() {
        let dir = TempDir::new().expect("a temporary folder");
        let mut ledger = Ledger::default();
        ledger.mark("q1");
        ledger.set_plan("t1", TurnPlan::sealed());
        write(dir.path(), &ledger).expect("written");

        let back = read(dir.path()).expect("reads");

        assert!(back.is_marked("q1"));
        assert_eq!(back.plan_of("t1"), Some(&TurnPlan::sealed()));
        let mut back = back;
        back.drop_plan("t1");
        assert!(
            back.is_confidential(),
            "a mark stays after its plan is dropped"
        );
        back.unmark("q1");
        assert!(!back.is_confidential());
    }

    #[test]
    fn an_older_file_with_fields_missing_reads_as_no_marks() {
        let dir = TempDir::new().expect("a temporary folder");
        fs::write(dir.path().join(LEDGER_FILE), "{}").expect("the file");

        assert!(!read(dir.path()).expect("reads").is_confidential());
    }

    #[test]
    fn old_source_data_in_a_pending_turn_is_not_loaded_or_rewritten_as_a_grant() {
        let dir = TempDir::new().expect("a temporary folder");
        let file = dir.path().join(LEDGER_FILE);
        fs::write(
            &file,
            r#"{"marked":["reply-1"],"plans":{"turn-2":{
            "confidential":true,"grants":{"crm":{"identity":"old-id","tools":["read_private"]}}
        }}}"#,
        )
        .expect("a legacy ledger");

        let ledger = read(dir.path()).expect("reads");
        assert!(ledger.is_marked("reply-1"));
        assert_eq!(ledger.plan_of("turn-2"), Some(&TurnPlan::sealed()));
        assert!(ledger.is_confidential());
        write(dir.path(), &ledger).expect("written");
        let written = fs::read_to_string(file).expect("written ledger");
        assert!(!written.contains("grants"));
        assert!(!written.contains("read_private"));
    }

    #[test]
    fn a_file_that_does_not_parse_is_an_error_and_is_left_as_it_is() {
        let dir = TempDir::new().expect("a temporary folder");
        fs::write(dir.path().join(LEDGER_FILE), "not json").expect("the file");

        assert!(
            read(dir.path()).is_err(),
            "unknown marks are never taken for open ones"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join(LEDGER_FILE)).expect("the file"),
            "not json"
        );
    }

    #[test]
    fn a_planned_open_turn_is_not_confidential_and_a_planned_protected_one_is() {
        let mut ledger = Ledger::default();
        ledger.set_plan("t1", TurnPlan::open());
        assert!(!ledger.is_confidential());

        ledger.set_plan("t2", TurnPlan::sealed());
        assert!(ledger.is_confidential());
    }
}

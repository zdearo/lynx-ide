//! The browser actions a bot's thread has sent, by the id of the call that sent them, kept in the thread's
//! folder as `browser-effects.json`. A call's id is written before the action goes out, so an action whose
//! id is already here is never sent again: if it is still pending when the next call comes, the app stopped
//! before its result came back, and it is `unknown` from then on. An unknown action is never repeated by
//! Lynx; the person says whether it happened, and only then can the bot try again. Nothing kept here is the
//! typed text, the page, or the address's path.

// The ledger is used through the tab routes, which are not registered with IPC yet.
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the ledger is used through the tab routes, which are not registered with IPC yet"
    )
)]

use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use serde::{Deserialize, Serialize};
use specta::Type;

use super::bot_browser_pause::{Origin, PauseError};
use super::bot_browser_pause_store::thread_dir;
use crate::private_file;

const EFFECTS_FILE: &str = "browser-effects.json";
/// The most actions one thread keeps; past it the oldest finished ones are forgotten.
const MAX_EFFECTS: usize = 200;

/// Where an action stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum EffectState {
    /// Written before it went out; no result yet.
    Pending,
    /// Happened, as the page said.
    Done,
    /// Did not happen: refused before the page acted. Its id may be sent again.
    Refused,
    /// May or may not have happened: the result never came back. Only the person says which.
    Unknown,
}

/// What a call's id may do now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Begin {
    /// Written now; the action goes out.
    Send,
    /// It already happened; nothing is sent.
    Done,
    /// Its result is unknown; nothing is sent until the person says what happened.
    Unknown,
}

/// The result of a call that did go out, as the page reported it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Done,
    Refused,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Effect {
    pub id: String,
    /// The tool the call ran, such as `browser_click`.
    pub tool: String,
    pub state: EffectState,
}

/// The actions of one thread, oldest first.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Effects {
    pub entries: Vec<Effect>,
}

impl Effects {
    /// Settles what a thread left pending: nothing runs while the page's lock is held, so a pending action
    /// is one whose call stopped before its result came back.
    pub fn settle(&mut self) {
        for entry in &mut self.entries {
            if entry.state == EffectState::Pending {
                entry.state = EffectState::Unknown;
            }
        }
    }

    /// Asks whether a call may send its action. A call id that is already here is never sent again.
    pub fn begin(&mut self, id: &str, tool: &str) -> Result<Begin, PauseError> {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) {
            return Ok(match entry.state {
                EffectState::Done => Begin::Done,
                EffectState::Pending | EffectState::Unknown => Begin::Unknown,
                EffectState::Refused => {
                    entry.state = EffectState::Pending;
                    Begin::Send
                }
            });
        }
        if self.entries.len() >= MAX_EFFECTS {
            let oldest_finished = self
                .entries
                .iter()
                .position(|entry| matches!(entry.state, EffectState::Done | EffectState::Refused));
            match oldest_finished {
                Some(index) => {
                    self.entries.remove(index);
                }
                None => return Err(PauseError::Full),
            }
        }
        self.entries.push(Effect {
            id: id.to_owned(),
            tool: tool.to_owned(),
            state: EffectState::Pending,
        });
        Ok(Begin::Send)
    }

    /// Records the page's result for a call that went out. Returns false when no such call is here.
    pub fn finish(&mut self, id: &str, outcome: Outcome) -> bool {
        let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) else {
            return false;
        };
        entry.state = match outcome {
            Outcome::Done => EffectState::Done,
            Outcome::Refused => EffectState::Refused,
            Outcome::Unknown => EffectState::Unknown,
        };
        true
    }

    /// The ids of actions whose result is unknown or still pending: what a resumed bot must not send again.
    pub fn unfinished(&self) -> Vec<String> {
        self.entries
            .iter()
            .filter(|entry| matches!(entry.state, EffectState::Pending | EffectState::Unknown))
            .map(|entry| entry.id.clone())
            .collect()
    }

    /// The person says what happened to an unknown action. Only an unknown action takes an answer.
    pub fn settle_by_person(&mut self, id: &str, happened: bool) -> bool {
        let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| entry.id == id && entry.state == EffectState::Unknown)
        else {
            return false;
        };
        entry.state = if happened {
            EffectState::Done
        } else {
            EffectState::Refused
        };
        true
    }
}

/// The thread's actions as they are on disk. A thread with none has an empty ledger.
pub fn read(bots_dir: &Path, origin: &Origin) -> Result<Effects, PauseError> {
    let path = thread_dir(bots_dir, origin)?.join(EFFECTS_FILE);
    match fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text).map_err(|_| PauseError::Corrupt),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Effects::default()),
        Err(_) => Err(PauseError::Io),
    }
}

/// Writes the thread's ledger. Callers read it first, so a file that does not read is never replaced.
pub fn write(bots_dir: &Path, origin: &Origin, effects: &Effects) -> Result<(), PauseError> {
    let path = thread_dir(bots_dir, origin)?.join(EFFECTS_FILE);
    let text = serde_json::to_string_pretty(effects).map_err(|_| PauseError::Io)?;
    private_file::write(&path, text.as_bytes()).map_err(|_| PauseError::Io)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_action_is_sent_once_per_call_id() {
        let mut effects = Effects::default();
        assert_eq!(effects.begin("call-1", "browser_click"), Ok(Begin::Send));
        assert_eq!(
            effects.begin("call-1", "browser_click"),
            Ok(Begin::Unknown),
            "still pending, so unknown"
        );
        assert!(effects.finish("call-1", Outcome::Done));
        assert_eq!(
            effects.begin("call-1", "browser_click"),
            Ok(Begin::Done),
            "done is never sent again"
        );
    }

    #[test]
    fn a_refused_action_may_be_sent_again_because_it_did_not_happen() {
        let mut effects = Effects::default();
        effects.begin("call-1", "browser_type").unwrap();
        effects.finish("call-1", Outcome::Refused);
        assert_eq!(effects.begin("call-1", "browser_type"), Ok(Begin::Send));
    }

    #[test]
    fn a_pending_action_left_by_a_stopped_call_becomes_unknown_and_is_not_repeated() {
        let mut effects = Effects::default();
        effects.begin("call-1", "browser_click").unwrap();
        effects.settle();
        assert_eq!(effects.entries[0].state, EffectState::Unknown);
        assert_eq!(effects.begin("call-1", "browser_click"), Ok(Begin::Unknown));
        assert_eq!(effects.unfinished(), vec!["call-1".to_owned()]);
    }

    #[test]
    fn only_the_person_settles_an_unknown_action() {
        let mut effects = Effects::default();
        effects.begin("call-1", "browser_click").unwrap();
        effects.finish("call-1", Outcome::Unknown);
        assert!(effects.settle_by_person("call-1", true));
        assert_eq!(effects.begin("call-1", "browser_click"), Ok(Begin::Done));

        effects.begin("call-2", "browser_click").unwrap();
        assert!(
            !effects.settle_by_person("call-2", false),
            "a pending action is not the person's to settle"
        );
    }

    #[test]
    fn a_full_ledger_forgets_finished_actions_but_never_an_unknown_one() {
        let mut effects = Effects::default();
        for n in 0..MAX_EFFECTS {
            effects
                .begin(&format!("call-{n}"), "browser_click")
                .unwrap();
            effects.finish(&format!("call-{n}"), Outcome::Done);
        }
        assert_eq!(effects.begin("call-new", "browser_click"), Ok(Begin::Send));
        assert_eq!(
            effects.entries.len(),
            MAX_EFFECTS,
            "the oldest finished one went"
        );

        let mut stuck = Effects::default();
        for n in 0..MAX_EFFECTS {
            stuck.begin(&format!("call-{n}"), "browser_click").unwrap();
            stuck.finish(&format!("call-{n}"), Outcome::Unknown);
        }
        assert_eq!(
            stuck.begin("call-new", "browser_click"),
            Err(PauseError::Full)
        );
    }
}

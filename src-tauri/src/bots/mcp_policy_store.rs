//! The approval rules of every bot, in one file Lynx keeps beside its data and outside every bot's folder.
//! The app's commands are its only writers, and no tool a bot can call reads or writes it. A file that
//! cannot be read protects every tool of every server, and the rules cannot be changed until it is fixed
//! or removed, so a write never replaces rules it did not understand.

#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the commands that change the rules are wired in the next window"
    )
)]

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use serde_json::{Map, Value};

use super::mcp_policy::{Policy, Protection, rules_from_json, rules_to_json};
use crate::private_file;

/// The file's name, beside the bots folder in Lynx's data.
pub const FILE_NAME: &str = "mcp-approvals.json";

#[derive(Debug, thiserror::Error)]
pub enum PolicyStoreError {
    #[error(
        "the approval rules file cannot be read, so the rules cannot be changed until it is fixed or removed"
    )]
    Unreadable,
    #[error("could not save the approval rules: {0}")]
    Write(#[from] io::Error),
}

/// Every bot's rules: bot id, then server name, then the rule.
type Rules = BTreeMap<String, BTreeMap<String, Protection>>;

pub struct McpPolicyStore {
    file: PathBuf,
    /// Serialises the read-then-write of a change, so two changes never drop each other's rule.
    writing: Mutex<()>,
}

impl McpPolicyStore {
    pub fn new(file: PathBuf) -> Self {
        Self {
            file,
            writing: Mutex::new(()),
        }
    }

    /// One bot's policy for the turns it runs. An unreadable file protects every tool of every server.
    pub fn policy_of(&self, bot: &str) -> Policy {
        match self.read() {
            Ok(all) => Policy::Rules(all.get(bot).cloned().unwrap_or_default()),
            Err(_) => Policy::Unreadable,
        }
    }

    /// One bot's rules for the screen. Fails when the file cannot be read, so the screen never shows a bot
    /// as unprotected when that is not known.
    pub fn rules_of(&self, bot: &str) -> Result<BTreeMap<String, Protection>, PolicyStoreError> {
        Ok(self.read()?.remove(bot).unwrap_or_default())
    }

    /// Sets one server's rule for one bot. Trusted removes it. The bot and the server must be checked by the
    /// caller; this only keeps the file whole.
    pub fn set_protection(
        &self,
        bot: &str,
        server: &str,
        protection: Protection,
    ) -> Result<(), PolicyStoreError> {
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let mut all = self.read()?;
        let rules = all.entry(bot.to_owned()).or_default();
        match protection {
            Protection::Trusted => {
                rules.remove(server);
            }
            other => {
                rules.insert(server.to_owned(), other);
            }
        }
        if all.get(bot).is_some_and(BTreeMap::is_empty) {
            all.remove(bot);
        }
        private_file::write(&self.file, to_json(&all).to_string().as_bytes())?;
        Ok(())
    }

    fn read(&self) -> Result<Rules, PolicyStoreError> {
        let text = match fs::read_to_string(&self.file) {
            Ok(text) => text,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Rules::new()),
            Err(_) => return Err(PolicyStoreError::Unreadable),
        };
        parse(&text).ok_or(PolicyStoreError::Unreadable)
    }
}

/// `{"<bot>": {"<server>": "all" | ["<tool>"]}}`. Anything else is not a rules file.
fn parse(text: &str) -> Option<Rules> {
    let value: Value = serde_json::from_str(text).ok()?;
    let mut rules = Rules::new();
    for (bot, bot_rules) in value.as_object()? {
        rules.insert(bot.clone(), rules_from_json(bot_rules.as_object()?)?);
    }
    Some(rules)
}

fn to_json(rules: &Rules) -> Value {
    let mut all = Map::new();
    for (bot, bot_rules) in rules {
        all.insert(bot.clone(), rules_to_json(bot_rules));
    }
    Value::Object(all)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn store() -> (McpPolicyStore, tempfile::TempDir) {
        let root = tempfile::tempdir().expect("a temporary folder");
        (McpPolicyStore::new(root.path().join(FILE_NAME)), root)
    }

    #[test]
    fn with_no_file_every_bot_is_trusted_as_before() {
        let (store, _root) = store();

        assert_eq!(store.policy_of("ada"), Policy::Rules(BTreeMap::new()));
        assert!(store.rules_of("ada").expect("readable").is_empty());
    }

    #[test]
    fn a_rule_is_kept_for_its_bot_only() {
        let (store, _root) = store();
        store
            .set_protection("ada", "crm", Protection::All)
            .expect("saved");
        store
            .set_protection(
                "bia",
                "mail",
                Protection::tools(&["send_email"]).expect("a rule"),
            )
            .expect("saved");

        assert_eq!(store.policy_of("ada").protection("crm"), Protection::All);
        assert_eq!(
            store.policy_of("ada").protection("mail"),
            Protection::Trusted
        );
        assert_eq!(
            store.policy_of("bia").protection("crm"),
            Protection::Trusted
        );
        assert!(
            store
                .policy_of("bia")
                .protection("mail")
                .covers("send_email")
        );
    }

    #[test]
    fn setting_a_server_back_to_trusted_removes_its_rule_and_an_empty_bot() {
        let (store, root) = store();
        store
            .set_protection("ada", "crm", Protection::All)
            .expect("saved");

        store
            .set_protection("ada", "crm", Protection::Trusted)
            .expect("saved");

        let text = fs::read_to_string(root.path().join(FILE_NAME)).expect("the file");
        assert_eq!(
            serde_json::from_str::<Value>(&text).expect("json"),
            json!({})
        );
    }

    #[test]
    fn a_file_that_cannot_be_read_protects_everything_and_is_never_overwritten() {
        let (store, root) = store();
        let file = root.path().join(FILE_NAME);
        fs::write(&file, "not json").expect("the file");

        assert_eq!(store.policy_of("ada"), Policy::Unreadable);
        assert!(store.rules_of("ada").is_err());
        assert!(matches!(
            store.set_protection("ada", "crm", Protection::All),
            Err(PolicyStoreError::Unreadable)
        ));
        assert_eq!(fs::read_to_string(&file).expect("the file"), "not json");
    }

    #[test]
    fn a_rule_with_a_bad_tool_name_in_the_file_makes_the_whole_file_unreadable() {
        let (store, root) = store();
        fs::write(
            root.path().join(FILE_NAME),
            r#"{"ada": {"crm": ["send email"]}}"#,
        )
        .expect("the file");

        assert_eq!(store.policy_of("ada"), Policy::Unreadable);
    }

    #[cfg(unix)]
    #[test]
    fn the_rules_file_is_private_to_its_owner() {
        use std::os::unix::fs::PermissionsExt;
        let (store, root) = store();

        store
            .set_protection("ada", "crm", Protection::All)
            .expect("saved");

        let mode = fs::metadata(root.path().join(FILE_NAME))
            .expect("the file")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

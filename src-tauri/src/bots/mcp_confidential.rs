//! Confidential MCP sources. A grant names, for one of a bot's servers, the tools that read data the person
//! treats as confidential, and the connection the grant was made for. A turn of a bot that has a grant runs in
//! protected mode: no shell, no coordination tools, no built-in tools, no network tools, no other servers, and
//! only the granted tools can run.
//!
//! A turn's plan is decided once, before the engine starts, and written down with the turn. The engine runs the
//! plan it was given and nothing else. A plan can only narrow while the turn waits: a grant removed or changed
//! after the plan was made is not used, and a protected plan never becomes an open one.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, ErrorKind};
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::mcp_gate::connection_identity;
use super::mcp_policy::{Policy, Protection, RuleError, checked_tool_names, is_gateable};
use crate::private_file;

/// The file's name, beside the bots folder in Lynx's data.
pub const FILE_NAME: &str = "mcp-confidential.json";

/// What one grant gives: the connection it was made for, and the tools it lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrantedServer {
    /// The whole connection the grant was made for. A change to it makes the grant stale until the person grants
    /// again.
    pub identity: String,
    pub tools: BTreeSet<String>,
}

/// The grants of one bot, by server name.
pub type Grants = BTreeMap<String, GrantedServer>;

/// How a turn runs: protected or not, and, when protected, the grants it may use.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnPlan {
    pub confidential: bool,
    pub grants: Grants,
}

impl TurnPlan {
    /// The turn runs as every turn did before grants existed.
    pub fn open() -> Self {
        Self::default()
    }

    /// Protected with no server at all: what a turn gets when its grants cannot be read.
    pub fn sealed() -> Self {
        Self {
            confidential: true,
            grants: Grants::new(),
        }
    }
}

/// The plan a bot's turn gets from its grants and its connections as they are now. A grant whose connection
/// changed is dropped, and the turn is still protected: a stale grant is no reason to run open.
#[cfg_attr(not(test), allow(dead_code))]
pub fn plan_turn(grants: &Grants, servers: &Map<String, Value>) -> TurnPlan {
    let grants_kept = grants
        .iter()
        .filter(|(name, granted)| {
            servers
                .get(*name)
                .map(|entry| connection_identity(name, entry))
                .is_some_and(|identity| identity == granted.identity)
        })
        .map(|(name, granted)| (name.clone(), granted.clone()))
        .collect();
    TurnPlan {
        confidential: !grants.is_empty(),
        grants: grants_kept,
    }
}

/// The plan a waiting turn runs with, given the plan it was made with and the bot's grants now. It is never
/// wider than the plan it was made with, and it is protected once that plan was. The grants that survive are the
/// ones both plans keep, for the same connection.
pub fn narrow(given: &TurnPlan, now: &TurnPlan) -> TurnPlan {
    let grants = given
        .grants
        .iter()
        .filter_map(|(name, granted)| {
            let current = now.grants.get(name)?;
            if current.identity != granted.identity {
                return None;
            }
            let tools: BTreeSet<String> = granted
                .tools
                .intersection(&current.tools)
                .cloned()
                .collect();
            (!tools.is_empty()).then(|| {
                (
                    name.clone(),
                    GrantedServer {
                        identity: granted.identity.clone(),
                        tools,
                    },
                )
            })
        })
        .collect();
    TurnPlan {
        confidential: given.confidential || now.confidential,
        grants,
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConfidentialError {
    #[error(
        "the confidential sources file cannot be read, so the grants cannot be changed until it is fixed or removed"
    )]
    Unreadable,
    #[error(transparent)]
    Tools(#[from] RuleError),
    #[error("could not save the confidential sources: {0}")]
    Write(#[from] io::Error),
}

/// Every bot's grants: bot id, then server name.
type Rules = BTreeMap<String, Grants>;

pub struct ConfidentialSources {
    file: PathBuf,
    /// Serialises the read-then-write of a change, so two changes never drop each other's grant.
    writing: Mutex<()>,
}

impl ConfidentialSources {
    pub fn new(file: PathBuf) -> Self {
        Self {
            file,
            writing: Mutex::new(()),
        }
    }

    /// One bot's grants, read when a turn is planned. None of them is an empty map. Fails when the file cannot be
    /// read: the caller then plans the turn sealed.
    pub fn grants_of(&self, bot: &str) -> Result<Grants, ConfidentialError> {
        Ok(self.read()?.remove(bot).unwrap_or_default())
    }

    /// Grants the named tools of one server to one bot, for the connection `identity` as it is now. Every name is
    /// checked here, the one place a grant is made. The bot, the server and the identity are checked by the caller.
    pub fn grant(
        &self,
        bot: &str,
        server: &str,
        tools: &[String],
        identity: &str,
    ) -> Result<(), ConfidentialError> {
        let names = checked_tool_names(tools)?;
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let mut all = self.read()?;
        all.entry(bot.to_owned()).or_default().insert(
            server.to_owned(),
            GrantedServer {
                identity: identity.to_owned(),
                tools: names,
            },
        );
        self.write(&all)
    }

    /// Removes one server's grant. A bot with no grant left runs in the open mode again.
    pub fn revoke(&self, bot: &str, server: &str) -> Result<(), ConfidentialError> {
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let mut all = self.read()?;
        if let Some(grants) = all.get_mut(bot) {
            grants.remove(server);
            if grants.is_empty() {
                all.remove(bot);
            }
        }
        self.write(&all)
    }

    fn read(&self) -> Result<Rules, ConfidentialError> {
        let text = match fs::read_to_string(&self.file) {
            Ok(text) => text,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Rules::new()),
            Err(_) => return Err(ConfidentialError::Unreadable),
        };
        parse(&text).ok_or(ConfidentialError::Unreadable)
    }

    fn write(&self, all: &Rules) -> Result<(), ConfidentialError> {
        private_file::write(&self.file, to_json(all).to_string().as_bytes())?;
        Ok(())
    }
}

/// `{"<bot>": {"<server>": {"identity": "<hash>", "tools": ["<tool>", ...]}}}`. A server with no tools is no
/// grant. Anything else, or a tool name the rules refuse, makes the whole file unreadable.
fn parse(text: &str) -> Option<Rules> {
    let value: Value = serde_json::from_str(text).ok()?;
    let mut rules = Rules::new();
    for (bot, servers) in value.as_object()? {
        let mut grants = Grants::new();
        for (server, grant) in servers.as_object()? {
            let identity = grant.get("identity")?.as_str()?;
            let names: Vec<&str> = grant
                .get("tools")?
                .as_array()?
                .iter()
                .map(Value::as_str)
                .collect::<Option<_>>()?;
            if names.is_empty() {
                continue;
            }
            grants.insert(
                server.clone(),
                GrantedServer {
                    identity: identity.to_owned(),
                    tools: checked_tool_names(&names).ok()?,
                },
            );
        }
        if !grants.is_empty() {
            rules.insert(bot.clone(), grants);
        }
    }
    Some(rules)
}

fn to_json(all: &Rules) -> Value {
    let mut bots = Map::new();
    for (bot, grants) in all {
        let mut servers = Map::new();
        for (server, granted) in grants {
            let tools: Vec<Value> = granted.tools.iter().cloned().map(Value::String).collect();
            servers.insert(
                server.clone(),
                json!({ "identity": granted.identity, "tools": tools }),
            );
        }
        bots.insert(bot.clone(), Value::Object(servers));
    }
    Value::Object(bots)
}

/// The servers a protected turn may start: each granted server the bot has, with the approval rule the person
/// set for it. A granted server that cannot be gated starts nowhere.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ProtectedPlan {
    pub gated: Vec<(String, Protection, GrantedServer)>,
    /// Granted servers that do not start, because nothing can answer for their calls, or their name cannot be
    /// gated.
    pub refused: Vec<String>,
}

/// Plans the servers of a protected turn. A server the plan does not grant never starts.
pub fn plan_protected(
    plan: &TurnPlan,
    servers: &Map<String, Value>,
    approvals: &Policy,
    mediated: bool,
) -> ProtectedPlan {
    let mut out = ProtectedPlan::default();
    for (name, granted) in &plan.grants {
        if !servers.contains_key(name) {
            continue;
        }
        if mediated && is_gateable(name) {
            out.gated
                .push((name.clone(), approvals.protection(name), granted.clone()));
        } else {
            out.refused.push(name.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (ConfidentialSources, tempfile::TempDir) {
        let root = tempfile::tempdir().expect("a temporary folder");
        (ConfidentialSources::new(root.path().join(FILE_NAME)), root)
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| (*name).to_owned()).collect()
    }

    fn servers() -> Map<String, Value> {
        json!({ "crm": { "command": "crm" }, "notes": { "command": "notes" } })
            .as_object()
            .cloned()
            .expect("an object")
    }

    fn crm_identity() -> String {
        connection_identity("crm", &json!({ "command": "crm" }))
    }

    fn granted(tools: &[&str]) -> GrantedServer {
        GrantedServer {
            identity: crm_identity(),
            tools: tools.iter().map(|tool| (*tool).to_owned()).collect(),
        }
    }

    #[test]
    fn a_bot_with_no_grant_plans_open_and_a_granted_one_plans_protected() {
        let (sources, _root) = store();
        assert!(
            plan_turn(&sources.grants_of("ada").expect("readable"), &servers()) == TurnPlan::open()
        );

        sources
            .grant("ada", "crm", &names(&["get_contact"]), &crm_identity())
            .expect("granted");

        let plan = plan_turn(&sources.grants_of("ada").expect("readable"), &servers());
        assert!(plan.confidential);
        assert_eq!(plan.grants["crm"], granted(&["get_contact"]));
        assert!(
            plan_turn(&sources.grants_of("bia").expect("readable"), &servers()) == TurnPlan::open()
        );
    }

    #[test]
    fn a_grant_needs_named_tools_with_valid_names() {
        let (sources, _root) = store();

        assert!(matches!(
            sources.grant("ada", "crm", &[], &crm_identity()),
            Err(ConfidentialError::Tools(RuleError::NoTools))
        ));
        assert!(matches!(
            sources.grant("ada", "crm", &names(&["get contact"]), &crm_identity()),
            Err(ConfidentialError::Tools(RuleError::BadName(_)))
        ));
        assert!(sources.grants_of("ada").expect("readable").is_empty());
    }

    #[test]
    fn a_grant_is_for_the_connection_it_was_made_for() {
        let (sources, _root) = store();
        sources
            .grant("ada", "crm", &names(&["get_contact"]), &crm_identity())
            .expect("granted");
        let mut changed_servers = servers();
        changed_servers.insert(
            "crm".to_owned(),
            json!({ "command": "crm", "headers": { "x": "1" } }),
        );
        assert_ne!(
            connection_identity("crm", &changed_servers["crm"]),
            crm_identity()
        );

        let plan = plan_turn(
            &sources.grants_of("ada").expect("readable"),
            &changed_servers,
        );

        assert!(plan.confidential, "a stale grant is no reason to run open");
        assert!(
            plan.grants.is_empty(),
            "the stale grant names nothing until it is made again"
        );
    }

    #[test]
    fn revoking_the_last_grant_returns_the_bot_to_the_open_mode() {
        let (sources, root) = store();
        sources
            .grant("ada", "crm", &names(&["get_contact"]), &crm_identity())
            .expect("granted");

        sources.revoke("ada", "crm").expect("revoked");

        assert!(
            plan_turn(&sources.grants_of("ada").expect("readable"), &servers()) == TurnPlan::open()
        );
        let text = fs::read_to_string(root.path().join(FILE_NAME)).expect("the file");
        assert_eq!(
            serde_json::from_str::<Value>(&text).expect("json"),
            json!({})
        );
    }

    #[test]
    fn a_grants_file_that_cannot_be_read_is_an_error_and_is_never_overwritten() {
        let (sources, root) = store();
        let file = root.path().join(FILE_NAME);
        fs::write(&file, r#"{"ada": {"crm": "all"}}"#).expect("the file");

        assert!(matches!(
            sources.grants_of("ada"),
            Err(ConfidentialError::Unreadable)
        ));
        assert!(matches!(
            sources.grant("ada", "x", &names(&["t"]), &crm_identity()),
            Err(ConfidentialError::Unreadable)
        ));
        assert_eq!(
            fs::read_to_string(&file).expect("the file"),
            r#"{"ada": {"crm": "all"}}"#
        );
    }

    #[test]
    fn a_grant_file_with_a_bad_tool_name_is_unreadable() {
        let (sources, root) = store();
        fs::write(
            root.path().join(FILE_NAME),
            r#"{"ada": {"crm": {"identity": "x", "tools": ["bad name"]}}}"#,
        )
        .expect("the file");

        assert!(matches!(
            sources.grants_of("ada"),
            Err(ConfidentialError::Unreadable)
        ));
    }

    #[test]
    fn a_narrowed_plan_never_widens_and_stays_protected_once_protected() {
        let made = TurnPlan {
            confidential: true,
            grants: Grants::from([("crm".to_owned(), granted(&["get_contact", "send_email"]))]),
        };
        let revoked_one = TurnPlan {
            confidential: true,
            grants: Grants::from([("crm".to_owned(), granted(&["get_contact"]))]),
        };
        let removed = TurnPlan::open();
        let added_tool = TurnPlan {
            confidential: true,
            grants: Grants::from([("crm".to_owned(), granted(&["get_contact", "dump_all"]))]),
        };

        assert_eq!(
            narrow(&made, &revoked_one).grants["crm"],
            granted(&["get_contact"])
        );
        assert!(
            narrow(&made, &removed).confidential,
            "removing every grant never makes a protected turn open"
        );
        assert!(narrow(&made, &removed).grants.is_empty());
        assert!(
            !narrow(&made, &added_tool).grants["crm"]
                .tools
                .contains("dump_all"),
            "a tool added later is not used"
        );
        assert!(
            narrow(&TurnPlan::open(), &made).confidential,
            "a turn made open becomes protected if grants came"
        );
        assert!(
            narrow(&TurnPlan::open(), &made).grants.is_empty(),
            "and it gets no grant it was not made with"
        );
    }

    #[test]
    fn a_protected_turn_starts_only_the_granted_servers_and_only_when_they_can_be_gated() {
        let plan = TurnPlan {
            confidential: true,
            grants: Grants::from([
                ("crm".to_owned(), granted(&["get_contact"])),
                ("ghost".to_owned(), granted(&["x"])),
            ]),
        };

        let answered = plan_protected(&plan, &servers(), &Policy::Rules(Default::default()), true);
        assert_eq!(answered.gated.len(), 1);
        assert_eq!(answered.gated[0].0, "crm");
        assert_eq!(answered.gated[0].1, Protection::Trusted);
        assert_eq!(answered.gated[0].2, granted(&["get_contact"]));
        assert!(
            answered.refused.is_empty(),
            "a grant for a server the bot lacks names nothing"
        );

        let unanswered =
            plan_protected(&plan, &servers(), &Policy::Rules(Default::default()), false);
        assert!(unanswered.gated.is_empty());
        assert_eq!(unanswered.refused, ["crm"]);
    }

    #[test]
    fn the_approval_rule_of_a_granted_server_still_applies_to_its_granted_tools() {
        let plan = TurnPlan {
            confidential: true,
            grants: Grants::from([("crm".to_owned(), granted(&["send_email"]))]),
        };
        let approvals = Policy::Rules(BTreeMap::from([(
            "crm".to_owned(),
            Protection::tools(&["send_email"]).expect("a rule"),
        )]));

        let out = plan_protected(&plan, &servers(), &approvals, true);

        assert_eq!(
            out.gated[0].1,
            Protection::tools(&["send_email"]).expect("a rule")
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_grants_file_is_private_to_its_owner() {
        use std::os::unix::fs::PermissionsExt;
        let (sources, root) = store();

        sources
            .grant("ada", "crm", &names(&["get_contact"]), &crm_identity())
            .expect("granted");

        let mode = fs::metadata(root.path().join(FILE_NAME))
            .expect("the file")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

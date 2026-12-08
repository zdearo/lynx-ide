//! The commands behind the approval screens: a bot's rules for its MCP servers, the requests a conversation's
//! bot is waiting on, and the person's answer to one of them. Plain functions over the app's stores. The IPC
//! layer wraps them when the screens are wired; no tool a bot can call reaches them.
//!
//! The arguments of a waiting request go out only through `PendingView`, to the screen of the person who is
//! answering. They are never logged, never written to a conversation, and never returned to a bot.

use std::path::Path;
use std::time::Instant;

use serde::{Deserialize, Serialize};
use specta::Type;

use super::bot_folder;
use super::bot_mcp;
use super::bot_thread;
use super::conversation_key::{ConversationKey, SessionKey};
use super::mcp_confidential::{ConfidentialError, ConfidentialSources};
use super::mcp_gate::{DecideError, Decision, McpGate, connection_identity, fingerprint};
use super::mcp_policy::{Protection, RuleError};
use super::mcp_policy_store::{McpPolicyStore, PolicyStoreError};

/// The conversation a person answers in: one thread of a bot, or a channel the bot is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Conversation<'a> {
    Thread(&'a str),
    Channel(&'a str),
}

impl Conversation<'_> {
    /// The session of the bot's turns in this conversation.
    fn session(self, bot: &str) -> SessionKey {
        match self {
            Self::Thread(thread) => SessionKey::thread(bot, thread),
            Self::Channel(id) => SessionKey::Channel {
                bot: bot.to_owned(),
                id: id.to_owned(),
            },
        }
    }
}

/// How a server's tools are protected, as the screen chooses it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum RuleMode {
    None,
    All,
    Tools,
}

/// One of a bot's servers with its rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ServerRule {
    pub server: String,
    pub mode: RuleMode,
    pub tools: Vec<String>,
}

/// A request the person can answer. Built only for the screen that answers it.
#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PendingView {
    pub id: String,
    pub server: String,
    pub tool: String,
    /// Where the server is reached: its command, or its address. Never its secrets.
    pub target: String,
    /// The short form of the connection's identity, to compare with what the person expects.
    pub fingerprint: String,
    /// The exact arguments the approval would run, as JSON text.
    pub arguments_text: String,
}

#[derive(Debug, thiserror::Error)]
pub enum CommandError {
    #[error("the bot does not exist")]
    UnknownBot,
    #[error("the bot has no MCP server named {0}")]
    UnknownServer(String),
    #[error("the bot's MCP servers could not be read")]
    Servers,
    #[error("there is no thread with that id")]
    UnknownThread,
    #[error(transparent)]
    Grant(#[from] ConfidentialError),
    #[error(transparent)]
    Rule(#[from] RuleError),
    #[error(transparent)]
    Store(#[from] PolicyStoreError),
    #[error(transparent)]
    Answer(#[from] DecideError),
}

/// The servers of a bot, each with its rule, by name.
pub fn server_rules(
    store: &McpPolicyStore,
    bots_dir: &Path,
    bot: &str,
) -> Result<Vec<ServerRule>, CommandError> {
    let folder = bot_folder::folder_of(bots_dir, bot).map_err(|_| CommandError::UnknownBot)?;
    let servers = bot_mcp::list(&folder).map_err(|_| CommandError::Servers)?;
    let rules = store.rules_of(bot)?;
    Ok(servers
        .into_iter()
        .map(|server| {
            let (mode, tools) = match rules.get(&server.name) {
                Some(Protection::All) => (RuleMode::All, Vec::new()),
                Some(Protection::Tools(tools)) => {
                    (RuleMode::Tools, tools.iter().cloned().collect())
                }
                Some(Protection::Trusted) | None => (RuleMode::None, Vec::new()),
            };
            ServerRule {
                server: server.name,
                mode,
                tools,
            }
        })
        .collect())
}

/// Sets one server's rule. The bot and the server must exist, and tool names are checked where the rule is
/// made. Calls already running keep the rules they started with; the next turn reads the change.
pub fn set_server_rule(
    store: &McpPolicyStore,
    bots_dir: &Path,
    bot: &str,
    server: &str,
    mode: RuleMode,
    tools: &[String],
) -> Result<Vec<ServerRule>, CommandError> {
    let folder = bot_folder::folder_of(bots_dir, bot).map_err(|_| CommandError::UnknownBot)?;
    let known = bot_mcp::list(&folder).map_err(|_| CommandError::Servers)?;
    if !known.iter().any(|candidate| candidate.name == server) {
        return Err(CommandError::UnknownServer(server.to_owned()));
    }
    let protection = match mode {
        RuleMode::None => Protection::Trusted,
        RuleMode::All => Protection::All,
        RuleMode::Tools => Protection::tools(tools)?,
    };
    store.set_protection(bot, server, protection)?;
    server_rules(store, bots_dir, bot)
}

/// The requests a conversation's bot is waiting on, oldest first. The arguments are exact.
pub fn pending_approvals(
    gate: &McpGate,
    bots_dir: &Path,
    bot: &str,
    conversation: Conversation<'_>,
    now: Instant,
) -> Result<Vec<PendingView>, CommandError> {
    check_conversation(bots_dir, bot, conversation)?;
    let session = conversation.session(bot).to_string();
    Ok(gate
        .pending_for(&session, now)
        .into_iter()
        .map(|request| PendingView {
            id: request.id,
            server: request.server,
            tool: request.tool,
            target: request.target,
            fingerprint: fingerprint(&request.identity),
            arguments_text: serde_json::to_string_pretty(&request.arguments)
                .unwrap_or_else(|_| request.arguments.to_string()),
        })
        .collect())
}

/// The person's answer to one request. It applies only to a request the bot is waiting on in that
/// conversation; any other id is the same refusal.
pub fn answer_approval(
    gate: &McpGate,
    bots_dir: &Path,
    bot: &str,
    conversation: Conversation<'_>,
    id: &str,
    decision: Decision,
    now: Instant,
) -> Result<(), CommandError> {
    check_conversation(bots_dir, bot, conversation)?;
    gate.answer(&conversation.session(bot).to_string(), id, decision, now)?;
    Ok(())
}

/// The bot must exist, and a thread must be one of its threads.
fn check_conversation(
    bots_dir: &Path,
    bot: &str,
    conversation: Conversation<'_>,
) -> Result<(), CommandError> {
    let folder = bot_folder::folder_of(bots_dir, bot).map_err(|_| CommandError::UnknownBot)?;
    if let Conversation::Thread(thread) = conversation {
        bot_thread::dir(&folder, thread).map_err(|_| CommandError::UnknownThread)?;
    }
    Ok(())
}

/// A conversation a person answers in, as the screens name it: a thread of the bot, or a channel it is in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ConversationRef {
    pub kind: ConversationKind,
    pub id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum ConversationKind {
    Thread,
    Channel,
}

impl ConversationRef {
    pub fn as_conversation(&self) -> Conversation<'_> {
        match self.kind {
            ConversationKind::Thread => Conversation::Thread(&self.id),
            ConversationKind::Channel => Conversation::Channel(&self.id),
        }
    }

    /// The session of the bot's turns in this conversation, as the gate and the chat keep it.
    pub fn session(&self, bot: &str) -> SessionKey {
        self.as_conversation().session(bot)
    }
}

/// The person's answer to one request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum ApprovalDecision {
    Approve,
    Reject,
}

impl From<ApprovalDecision> for Decision {
    fn from(decision: ApprovalDecision) -> Self {
        match decision {
            ApprovalDecision::Approve => Decision::Approve,
            ApprovalDecision::Reject => Decision::Reject,
        }
    }
}

/// The bot and the conversation a hub session belongs to, or None when the session is not a bot's.
pub fn conversation_of_session(session: &str) -> Option<(String, ConversationRef)> {
    let session: SessionKey = session.parse().ok()?;
    let conversation = match session.conversation() {
        ConversationKey::Channel { id } => ConversationRef {
            kind: ConversationKind::Channel,
            id,
        },
        ConversationKey::Thread { thread, .. } => ConversationRef {
            kind: ConversationKind::Thread,
            id: thread,
        },
    };
    Some((session.bot().to_owned(), conversation))
}

/// The requests the screen of a conversation shows. A channel shows none for a bot that holds a confidential
/// source: such a bot does not take part in channels.
pub fn approvals_on_screen(
    gate: &McpGate,
    _grants: &ConfidentialSources,
    bots_dir: &Path,
    bot: &str,
    conversation: Conversation<'_>,
    now: Instant,
) -> Result<Vec<PendingView>, CommandError> {
    pending_approvals(gate, bots_dir, bot, conversation, now)
}

/// One confidential grant of a bot's server, as the grant screen shows it. `current` says whether the connection
/// is still the one the grant was made for; a stale grant does nothing until the person grants again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GrantView {
    pub server: String,
    pub tools: Vec<String>,
    pub fingerprint: String,
    pub current: bool,
}

/// The grants of a bot, by server.
pub fn grants_view(
    grants: &ConfidentialSources,
    bots_dir: &Path,
    bot: &str,
) -> Result<Vec<GrantView>, CommandError> {
    let folder = bot_folder::folder_of(bots_dir, bot).map_err(|_| CommandError::UnknownBot)?;
    let servers = bot_mcp::servers(&folder).map_err(|_| CommandError::Servers)?;
    Ok(grants
        .grants_of(bot)?
        .into_iter()
        .map(|(server, granted)| GrantView {
            current: servers
                .get(&server)
                .is_some_and(|entry| connection_identity(&server, entry) == granted.identity),
            fingerprint: fingerprint(&granted.identity),
            tools: granted.tools.into_iter().collect(),
            server,
        })
        .collect())
}

/// Grants the named tools of one of a bot's servers, on the connection the server has now. The identity is read
/// here, not sent by the screen, so a grant is always for the connection the person saw.
pub fn grant_tools(
    grants: &ConfidentialSources,
    bots_dir: &Path,
    bot: &str,
    server: &str,
    tools: &[String],
) -> Result<Vec<GrantView>, CommandError> {
    let folder = bot_folder::folder_of(bots_dir, bot).map_err(|_| CommandError::UnknownBot)?;
    let servers = bot_mcp::servers(&folder).map_err(|_| CommandError::Servers)?;
    let entry = servers
        .get(server)
        .ok_or_else(|| CommandError::UnknownServer(server.to_owned()))?;
    grants.grant(bot, server, tools, &connection_identity(server, entry))?;
    grants_view(grants, bots_dir, bot)
}

/// Removes one server's grant. The bot's turns are then run as they were before it.
pub fn revoke_grant(
    grants: &ConfidentialSources,
    bots_dir: &Path,
    bot: &str,
    server: &str,
) -> Result<Vec<GrantView>, CommandError> {
    bot_folder::folder_of(bots_dir, bot).map_err(|_| CommandError::UnknownBot)?;
    grants.revoke(bot, server)?;
    grants_view(grants, bots_dir, bot)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Arc;

    use serde_json::json;

    use crate::agents::hook_hub::{GateHandler, GateVerdict};
    use crate::bots::bot_folder::BotFolder;
    use crate::bots::mcp_gate::{GatedServer, connection_identity};

    use super::*;

    struct Fixture {
        _root: tempfile::TempDir,
        bots: std::path::PathBuf,
        store: McpPolicyStore,
        gate: Arc<McpGate>,
        /// Two threads of `ada`, made for real: a conversation names a thread that exists.
        t1: String,
        t2: String,
    }

    /// A bot `ada` with two servers, a rules store beside its folder, and a gate with `ada`'s thread `t1`
    /// running and its `crm` server gated.
    fn fixture() -> Fixture {
        let root = tempfile::tempdir().expect("a temporary folder");
        let bots = root.path().join("bots");
        let bot = BotFolder::open(&bots, "ada").expect("the bot");
        let servers = json!({ "mcpServers": {
            "crm": { "command": "crm-server" },
            "notes": { "command": "notes-server" },
        } })
        .to_string();
        bot_mcp::add(bot.dir(), &servers).expect("servers");
        let t1 = crate::bots::bot_thread::create(bot.dir())
            .expect("a thread")
            .id;
        let t2 = crate::bots::bot_thread::create(bot.dir())
            .expect("a thread")
            .id;
        let store = McpPolicyStore::new(root.path().join("mcp-approvals.json"));
        let gate = Arc::new(McpGate::default());
        Fixture {
            _root: root,
            bots,
            store,
            gate,
            t1,
            t2,
        }
    }

    fn entry() -> serde_json::Value {
        json!({ "command": "crm-server" })
    }

    /// Runs a turn of `ada` in `session` with its `crm` server gated, so the gate holds its `send_email`.
    fn open_turn(fixture: &Fixture, session: &str) -> crate::bots::mcp_gate::TurnGuard {
        fixture.gate.open_turn(
            session,
            HashMap::from([(
                "crm".to_owned(),
                GatedServer {
                    identity: connection_identity("crm", &entry()),
                    target: "crm-server".to_owned(),
                    protection: Protection::tools(&["send_email"]).expect("a rule"),
                    authorized: None,
                },
            )]),
            false,
        )
    }

    /// The gate's answer to one `send_email` call of `session`, as the hook would ask it.
    fn hold_send(fixture: &Fixture, session: &str, input: serde_json::Value) -> GateVerdict {
        fixture.gate.decide(
            session,
            &json!({ "tool_name": "mcp__crm__send_email", "tool_input": input }),
        )
    }

    #[test]
    fn a_rule_is_set_for_a_known_server_only_and_the_others_stay_trusted() {
        let fixture = fixture();

        let rules = set_server_rule(
            &fixture.store,
            &fixture.bots,
            "ada",
            "crm",
            RuleMode::Tools,
            &["send_email".to_owned()],
        )
        .expect("the rule is set");

        assert_eq!(
            rules,
            vec![
                ServerRule {
                    server: "crm".to_owned(),
                    mode: RuleMode::Tools,
                    tools: vec!["send_email".to_owned()]
                },
                ServerRule {
                    server: "notes".to_owned(),
                    mode: RuleMode::None,
                    tools: Vec::new()
                },
            ]
        );
        assert!(matches!(
            set_server_rule(&fixture.store, &fixture.bots, "ada", "ghost", RuleMode::All, &[]),
            Err(CommandError::UnknownServer(name)) if name == "ghost"
        ));
        assert!(matches!(
            set_server_rule(
                &fixture.store,
                &fixture.bots,
                "nobody",
                "crm",
                RuleMode::All,
                &[]
            ),
            Err(CommandError::UnknownBot)
        ));
    }

    #[test]
    fn a_tool_rule_with_a_bad_or_no_name_is_refused_and_nothing_is_saved() {
        let fixture = fixture();

        for tools in [vec![], vec!["send email".to_owned()], vec!["".to_owned()]] {
            assert!(
                matches!(
                    set_server_rule(
                        &fixture.store,
                        &fixture.bots,
                        "ada",
                        "crm",
                        RuleMode::Tools,
                        &tools
                    ),
                    Err(CommandError::Rule(_))
                ),
                "{tools:?}"
            );
        }
        assert!(fixture.store.rules_of("ada").expect("readable").is_empty());
    }

    #[test]
    fn the_rules_are_refused_for_a_file_that_cannot_be_read_and_the_file_is_left_alone() {
        let fixture = fixture();
        let file = fixture._root.path().join("mcp-approvals.json");
        std::fs::write(&file, "not json").expect("the file");

        assert!(matches!(
            set_server_rule(
                &fixture.store,
                &fixture.bots,
                "ada",
                "crm",
                RuleMode::All,
                &[]
            ),
            Err(CommandError::Store(PolicyStoreError::Unreadable))
        ));
        assert_eq!(
            std::fs::read_to_string(&file).expect("the file"),
            "not json"
        );
    }

    #[test]
    fn the_person_sees_the_exact_request_and_answers_it_in_its_own_conversation() {
        let fixture = fixture();
        let now = Instant::now();
        let _turn = open_turn(&fixture, &SessionKey::of("ada", &fixture.t1).to_string());
        hold_send(
            &fixture,
            &SessionKey::of("ada", &fixture.t1).to_string(),
            json!({ "to": "ana@example.com", "body": "oi" }),
        );

        let shown = pending_approvals(
            &fixture.gate,
            &fixture.bots,
            "ada",
            Conversation::Thread(&fixture.t1),
            now,
        )
        .expect("listed");
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].tool, "send_email");
        assert_eq!(shown[0].server, "crm");
        assert_eq!(shown[0].target, "crm-server");
        assert_eq!(shown[0].fingerprint.len(), 12);
        assert!(shown[0].arguments_text.contains("ana@example.com"));
        assert!(
            shown[0].arguments_text.contains("\"body\": \"oi\""),
            "{}",
            shown[0].arguments_text
        );

        let id = shown[0].id.clone();
        assert!(matches!(
            answer_approval(
                &fixture.gate,
                &fixture.bots,
                "ada",
                Conversation::Thread(&fixture.t2),
                &id,
                Decision::Approve,
                now
            ),
            Err(CommandError::Answer(DecideError::NotPending))
        ));
        assert!(matches!(
            answer_approval(
                &fixture.gate,
                &fixture.bots,
                "bia",
                Conversation::Thread(&fixture.t1),
                &id,
                Decision::Approve,
                now
            ),
            Err(CommandError::UnknownBot)
        ));
        assert!(
            answer_approval(
                &fixture.gate,
                &fixture.bots,
                "ada",
                Conversation::Thread(&fixture.t1),
                &id,
                Decision::Approve,
                now
            )
            .is_ok()
        );
        assert!(
            pending_approvals(
                &fixture.gate,
                &fixture.bots,
                "ada",
                Conversation::Thread(&fixture.t1),
                now
            )
            .expect("listed")
            .is_empty()
        );
    }

    #[test]
    fn a_channel_has_its_own_scope_apart_from_the_threads_of_the_same_bot() {
        let fixture = fixture();
        let now = Instant::now();
        let _turn = open_turn(&fixture, &SessionKey::of("ada", "ch-dev").to_string());
        hold_send(
            &fixture,
            &SessionKey::of("ada", "ch-dev").to_string(),
            json!({ "to": "ana" }),
        );

        assert!(
            pending_approvals(
                &fixture.gate,
                &fixture.bots,
                "ada",
                Conversation::Thread(&fixture.t1),
                now
            )
            .expect("listed")
            .is_empty()
        );
        let shown = pending_approvals(
            &fixture.gate,
            &fixture.bots,
            "ada",
            Conversation::Channel("dev"),
            now,
        )
        .expect("listed");
        assert_eq!(shown.len(), 1);
        assert!(matches!(
            answer_approval(
                &fixture.gate,
                &fixture.bots,
                "ada",
                Conversation::Thread(&fixture.t1),
                &shown[0].id,
                Decision::Approve,
                now
            ),
            Err(CommandError::Answer(DecideError::NotPending))
        ));
        assert!(
            answer_approval(
                &fixture.gate,
                &fixture.bots,
                "ada",
                Conversation::Channel("dev"),
                &shown[0].id,
                Decision::Reject,
                now
            )
            .is_ok()
        );
    }

    #[test]
    fn an_approved_request_runs_once_and_a_rejected_one_stays_denied() {
        let fixture = fixture();
        let now = Instant::now();
        let session = SessionKey::of("ada", &fixture.t1).to_string();
        let _turn = open_turn(&fixture, &session);
        hold_send(&fixture, &session, json!({ "to": "ana" }));
        let id = pending_approvals(
            &fixture.gate,
            &fixture.bots,
            "ada",
            Conversation::Thread(&fixture.t1),
            now,
        )
        .expect("listed")[0]
            .id
            .clone();

        answer_approval(
            &fixture.gate,
            &fixture.bots,
            "ada",
            Conversation::Thread(&fixture.t1),
            &id,
            Decision::Approve,
            now,
        )
        .expect("approved");
        assert!(
            hold_send(&fixture, &session, json!({ "to": "ana" })).allow,
            "the retry runs"
        );
        assert!(
            !hold_send(&fixture, &session, json!({ "to": "ana" })).allow,
            "and only once"
        );

        let next = pending_approvals(
            &fixture.gate,
            &fixture.bots,
            "ada",
            Conversation::Thread(&fixture.t1),
            now,
        )
        .expect("listed")[0]
            .id
            .clone();
        answer_approval(
            &fixture.gate,
            &fixture.bots,
            "ada",
            Conversation::Thread(&fixture.t1),
            &next,
            Decision::Reject,
            now,
        )
        .expect("rejected");
        assert!(!hold_send(&fixture, &session, json!({ "to": "ana" })).allow);
        assert_eq!(
            pending_approvals(
                &fixture.gate,
                &fixture.bots,
                "ada",
                Conversation::Thread(&fixture.t1),
                now
            )
            .expect("listed")
            .len(),
            1,
            "a rejected request is asked again, once"
        );
    }
}

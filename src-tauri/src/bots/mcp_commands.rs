//! The IPC commands of the MCP screens: a bot's rule for each of its servers, its confidential grants, and the
//! requests a conversation waits on, with the person's answer to one. Each command checks its arguments and calls
//! the domain functions in `mcp_approval_commands`. None returns a secret: the arguments of a request go only to the
//! screen that answers it.

use std::sync::Arc;
use std::time::Instant;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};
use tauri_specta::Event;

use crate::error::{AppError, IpcError};
use crate::process::blocking_task::run_blocking;

use super::bot_folder::{BotError, BotsRoot};
use super::mcp_approval_commands::{
    ApprovalDecision, CommandError, ConversationRef, GrantView, PendingView, RuleMode, ServerRule,
    answer_approval, approvals_on_screen, conversation_of_session, grant_tools, grants_view,
    revoke_grant, server_rules, set_server_rule,
};
use super::mcp_confidential::ConfidentialSources;
use super::mcp_gate::McpGate;
use super::mcp_policy_store::McpPolicyStore;

/// A conversation's requests changed: one was held for an answer, or was answered. The screen reads them again.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, Event)]
#[serde(rename_all = "camelCase")]
pub struct McpApprovalsChanged {
    pub bot: String,
    pub conversation: ConversationRef,
}

/// Tells the screens when a bot's requests change. Attached once, when the app is set up.
pub fn connect(app: &AppHandle, gate: &McpGate) {
    let app = app.clone();
    gate.attach_changes(Arc::new(move |session: &str| {
        if let Some((bot, conversation)) = conversation_of_session(session) {
            let _ = McpApprovalsChanged { bot, conversation }.emit(&app);
        }
    }));
}

/// What a screen is told when a command is refused: the bot's own error for it, so the message names the rule.
fn refusal(error: CommandError) -> AppError {
    AppError::Bot(match error {
        CommandError::UnknownBot => BotError::UnknownBot,
        CommandError::UnknownThread => BotError::UnknownThread,
        CommandError::UnknownServer(_) => BotError::UnknownMcp,
        CommandError::Servers => {
            BotError::InvalidMcp("the MCP servers could not be read".to_owned())
        }
        CommandError::Rule(error) => BotError::InvalidApprovalRule(error.to_string()),
        CommandError::Store(error) => BotError::InvalidApprovalRule(error.to_string()),
        CommandError::Grant(error) => BotError::ConfidentialSource(error.to_string()),
        CommandError::Answer(_) => BotError::UnknownApproval,
    })
}

#[tauri::command]
#[specta::specta]
pub async fn bots_mcp_rules(
    policy: State<'_, Arc<McpPolicyStore>>,
    root: State<'_, Arc<BotsRoot>>,
    bot: String,
) -> Result<Vec<ServerRule>, IpcError> {
    let policy = Arc::clone(policy.inner());
    let root = Arc::clone(root.inner());
    run_blocking(move || server_rules(&policy, &root.0, &bot).map_err(refusal)).await
}

/// Sets one server's rule. `none` leaves its calls to the bot's own permissions, `all` holds every call, and
/// `tools` holds only the named ones.
#[tauri::command]
#[specta::specta]
pub async fn bots_mcp_set_rule(
    policy: State<'_, Arc<McpPolicyStore>>,
    root: State<'_, Arc<BotsRoot>>,
    bot: String,
    server: String,
    mode: RuleMode,
    tools: Vec<String>,
) -> Result<Vec<ServerRule>, IpcError> {
    let policy = Arc::clone(policy.inner());
    let root = Arc::clone(root.inner());
    run_blocking(move || {
        set_server_rule(&policy, &root.0, &bot, &server, mode, &tools).map_err(refusal)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn bots_mcp_grants(
    grants: State<'_, Arc<ConfidentialSources>>,
    root: State<'_, Arc<BotsRoot>>,
    bot: String,
) -> Result<Vec<GrantView>, IpcError> {
    let grants = Arc::clone(grants.inner());
    let root = Arc::clone(root.inner());
    run_blocking(move || grants_view(&grants, &root.0, &bot).map_err(refusal)).await
}

/// Grants the named tools of one of a bot's servers, for the connection the server has now.
#[tauri::command]
#[specta::specta]
pub async fn bots_mcp_grant(
    grants: State<'_, Arc<ConfidentialSources>>,
    root: State<'_, Arc<BotsRoot>>,
    bot: String,
    server: String,
    tools: Vec<String>,
) -> Result<Vec<GrantView>, IpcError> {
    let grants = Arc::clone(grants.inner());
    let root = Arc::clone(root.inner());
    run_blocking(move || grant_tools(&grants, &root.0, &bot, &server, &tools).map_err(refusal))
        .await
}

#[tauri::command]
#[specta::specta]
pub async fn bots_mcp_revoke_grant(
    grants: State<'_, Arc<ConfidentialSources>>,
    root: State<'_, Arc<BotsRoot>>,
    bot: String,
    server: String,
) -> Result<Vec<GrantView>, IpcError> {
    let grants = Arc::clone(grants.inner());
    let root = Arc::clone(root.inner());
    run_blocking(move || revoke_grant(&grants, &root.0, &bot, &server).map_err(refusal)).await
}

/// The requests a conversation's bot waits on. A channel shows none for a bot with a confidential source.
#[tauri::command]
#[specta::specta]
pub async fn bots_mcp_pending(
    gate: State<'_, Arc<McpGate>>,
    grants: State<'_, Arc<ConfidentialSources>>,
    root: State<'_, Arc<BotsRoot>>,
    bot: String,
    conversation: ConversationRef,
) -> Result<Vec<PendingView>, IpcError> {
    let gate = Arc::clone(gate.inner());
    let grants = Arc::clone(grants.inner());
    let root = Arc::clone(root.inner());
    run_blocking(move || {
        approvals_on_screen(
            &gate,
            &grants,
            &root.0,
            &bot,
            conversation.as_conversation(),
            Instant::now(),
        )
        .map_err(refusal)
    })
    .await
}

/// The person's answer to one request the bot waits on in that conversation. Anything else is refused.
#[tauri::command]
#[specta::specta]
pub async fn bots_mcp_answer(
    gate: State<'_, Arc<McpGate>>,
    root: State<'_, Arc<BotsRoot>>,
    bot: String,
    conversation: ConversationRef,
    id: String,
    decision: ApprovalDecision,
) -> Result<(), IpcError> {
    let gate = Arc::clone(gate.inner());
    let root = Arc::clone(root.inner());
    run_blocking(move || {
        answer_approval(
            &gate,
            &root.0,
            &bot,
            conversation.as_conversation(),
            &id,
            decision.into(),
            Instant::now(),
        )
        .map_err(refusal)
    })
    .await
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::Mutex;
    use std::time::Instant;

    use serde_json::json;
    use tempfile::TempDir;

    use crate::agents::hook_hub::GateHandler;
    use crate::bots::bot_folder::BotFolder;
    use crate::bots::bot_mcp;
    use crate::bots::conversation_key::SessionKey;
    use crate::bots::mcp_approval_commands::{
        Conversation, ConversationKind, approvals_on_screen, conversation_of_session, grant_tools,
        grants_view, pending_approvals, revoke_grant,
    };
    use crate::bots::mcp_confidential::{ConfidentialSources, FILE_NAME};
    use crate::bots::mcp_gate::{Decision, GatedServer, McpGate, connection_identity, fingerprint};
    use crate::bots::mcp_policy::Protection;

    use super::*;

    /// A bot `ada` with a `crm` server, confidential sources beside its folder, and a gate.
    fn fixture() -> (TempDir, PathBuf, ConfidentialSources, Arc<McpGate>) {
        let root = TempDir::new().expect("a temporary folder");
        let bots = root.path().join("bots");
        let folder = BotFolder::open(&bots, "ada").expect("the bot");
        bot_mcp::add(
            folder.dir(),
            &json!({ "mcpServers": { "crm": { "command": "crm-server" } } }).to_string(),
        )
        .expect("the server is added");
        let sources = ConfidentialSources::new(root.path().join(FILE_NAME));
        (root, bots, sources, Arc::new(McpGate::default()))
    }

    fn crm() -> serde_json::Value {
        json!({ "command": "crm-server" })
    }

    fn tools(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn a_grant_is_for_the_connection_the_server_had_and_a_change_makes_it_stale() {
        let (_root, bots, sources, _gate) = fixture();

        let made =
            grant_tools(&sources, &bots, "ada", "crm", &tools(&["get_contact"])).expect("granted");
        assert_eq!(made.len(), 1);
        assert!(made[0].current, "the connection is the one granted");
        assert_eq!(
            made[0].fingerprint,
            fingerprint(&connection_identity("crm", &crm()))
        );

        // The person changes the server's connection: the grant no longer applies until it is granted again.
        let folder = bots.join("ada");
        bot_mcp::add(
            &folder,
            &json!({ "mcpServers": { "crm": { "command": "crm-server", "env": { "REGION": "eu" } } } })
                .to_string(),
        )
        .expect("the connection changes");
        let stale = grants_view(&sources, &bots, "ada").expect("the grants");
        assert!(
            !stale[0].current,
            "a changed connection makes the grant stale"
        );

        let again = grant_tools(&sources, &bots, "ada", "crm", &tools(&["get_contact"]))
            .expect("granted again");
        assert!(
            again[0].current,
            "granting again binds it to the connection now"
        );
    }

    #[test]
    fn a_grant_names_a_server_the_bot_has_and_at_least_one_tool() {
        let (_root, bots, sources, _gate) = fixture();

        assert!(matches!(
            grant_tools(&sources, &bots, "ada", "ghost", &tools(&["x"])),
            Err(CommandError::UnknownServer(_))
        ));
        assert!(matches!(
            grant_tools(&sources, &bots, "ada", "crm", &[]),
            Err(CommandError::Grant(_))
        ));
        assert!(
            grants_view(&sources, &bots, "ada")
                .expect("the grants")
                .is_empty()
        );
    }

    #[test]
    fn revoking_the_last_grant_leaves_no_grant_and_no_protected_plan() {
        let (_root, bots, sources, _gate) = fixture();
        grant_tools(&sources, &bots, "ada", "crm", &tools(&["get_contact"])).expect("granted");

        let left = revoke_grant(&sources, &bots, "ada", "crm").expect("revoked");

        assert!(left.is_empty());
    }

    #[test]
    fn a_channel_shows_no_request_for_a_bot_with_a_confidential_source() {
        let (_root, bots, sources, gate) = fixture();
        let session = SessionKey::of("ada", "ch-dev").to_string();
        let _turn = gate.open_turn(
            &session,
            HashMap::from([(
                "crm".to_owned(),
                GatedServer {
                    identity: connection_identity("crm", &crm()),
                    target: "crm-server".to_owned(),
                    protection: Protection::tools(&["send_email"]).expect("a rule"),
                    authorized: None,
                },
            )]),
            false,
        );
        gate.decide(
            &session,
            &json!({ "tool_name": "mcp__crm__send_email", "tool_input": { "to": "x" } }),
        );
        let channel = Conversation::Channel("dev");

        let open = approvals_on_screen(&gate, &sources, &bots, "ada", channel, Instant::now())
            .expect("shown");
        assert_eq!(
            open.len(),
            1,
            "an open bot's request is shown in its channel"
        );

        grant_tools(&sources, &bots, "ada", "crm", &tools(&["get_contact"])).expect("granted");
        let guarded = approvals_on_screen(&gate, &sources, &bots, "ada", channel, Instant::now())
            .expect("shown");
        assert!(
            guarded.is_empty(),
            "a channel shows nothing for a bot with a confidential source"
        );
    }

    #[test]
    fn a_session_names_its_bot_and_its_thread_or_channel() {
        let (bot, conversation) =
            conversation_of_session(&SessionKey::of("ada", "t1").to_string()).expect("a bot's");
        assert_eq!(bot, "ada");
        assert_eq!(conversation.kind, ConversationKind::Thread);
        assert_eq!(conversation.id, "t1");

        let (_, channel) = conversation_of_session(&SessionKey::of("ada", "ch-dev").to_string())
            .expect("a channel's");
        assert_eq!(channel.kind, ConversationKind::Channel);
        assert_eq!(channel.id, "dev");

        assert!(conversation_of_session("agent-1").is_none());
    }

    #[test]
    fn a_thread_that_is_not_the_bots_is_refused_before_anything_is_read() {
        let (_root, bots, _sources, gate) = fixture();

        assert!(matches!(
            pending_approvals(
                &gate,
                &bots,
                "ada",
                Conversation::Thread("../../etc"),
                Instant::now()
            ),
            Err(CommandError::UnknownThread)
        ));
    }

    #[test]
    fn the_gate_tells_the_screens_when_a_request_is_held_and_when_it_is_answered() {
        let (_root, bots, _sources, gate) = fixture();
        let heard: std::sync::Arc<Mutex<Vec<String>>> = std::sync::Arc::default();
        let sink = std::sync::Arc::clone(&heard);
        gate.attach_changes(std::sync::Arc::new(move |session: &str| {
            sink.lock().expect("heard").push(session.to_owned());
        }));
        let thread = crate::bots::bot_thread::create(&bots.join("ada"))
            .expect("a thread")
            .id;
        let session = SessionKey::of("ada", &thread).to_string();
        let _turn = gate.open_turn(
            &session,
            HashMap::from([(
                "crm".to_owned(),
                GatedServer {
                    identity: connection_identity("crm", &crm()),
                    target: "crm-server".to_owned(),
                    protection: Protection::tools(&["send_email"]).expect("a rule"),
                    authorized: None,
                },
            )]),
            false,
        );

        gate.decide(
            &session,
            &json!({ "tool_name": "mcp__crm__send_email", "tool_input": { "to": "x" } }),
        );
        let waiting = pending_approvals(
            &gate,
            &bots,
            "ada",
            Conversation::Thread(&thread),
            Instant::now(),
        )
        .expect("shown");
        let id = waiting[0].id.clone();
        answer_approval(
            &gate,
            &bots,
            "ada",
            Conversation::Thread(&thread),
            &id,
            Decision::Reject,
            Instant::now(),
        )
        .expect("answered");

        assert_eq!(*heard.lock().expect("heard"), [session.clone(), session]);
    }

    #[test]
    fn a_refused_command_names_the_bots_own_error() {
        assert!(matches!(
            refusal(CommandError::UnknownThread),
            AppError::Bot(BotError::UnknownThread)
        ));
        assert!(matches!(
            refusal(CommandError::Answer(
                crate::bots::mcp_gate::DecideError::NotPending
            )),
            AppError::Bot(BotError::UnknownApproval)
        ));
    }
}

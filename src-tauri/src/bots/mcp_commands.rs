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

use super::bot_chat::BotChat;
use super::bot_folder::{BotError, BotsRoot};
use super::bot_tools::BotTools;
use super::mcp_approval_commands::{
    ApprovalDecision, CommandError, ConversationKind, ConversationRef, GrantView, PendingView,
    RuleMode, ServerRule, answer_approval, approvals_on_screen, conversation_of_session,
    grant_tools, grants_view, pending_approvals, revoke_grant, server_rules, set_server_rule,
};
use super::mcp_confidential::ConfidentialSources;
use super::mcp_gate::{Decision, McpGate};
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

/// One person's answer to one held request: which bot and conversation, which request, and the decision.
#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct McpAnswer {
    pub bot: String,
    pub conversation: ConversationRef,
    pub id: String,
    pub decision: ApprovalDecision,
}

/// Answers a request in its own conversation. A literal configuration proposal is dispatched
/// directly; other approvals let the bot retry the exact call once.
#[tauri::command]
#[specta::specta]
pub async fn bots_mcp_answer(
    chat: State<'_, Arc<BotChat>>,
    tools: State<'_, Arc<BotTools>>,
    gate: State<'_, Arc<McpGate>>,
    root: State<'_, Arc<BotsRoot>>,
    answer: McpAnswer,
) -> Result<(), IpcError> {
    let McpAnswer {
        bot,
        conversation,
        id,
        decision,
    } = answer;
    let chat = Arc::clone(chat.inner());
    let tools = Arc::clone(tools.inner());
    let gate = Arc::clone(gate.inner());
    let root = Arc::clone(root.inner());
    run_blocking(move || {
        if matches!(decision, ApprovalDecision::Approve)
            && conversation.kind == ConversationKind::Thread
        {
            let session = conversation.session(&bot);
            let now = Instant::now();
            let pending = gate
                .pending_for(&session.to_string(), now)
                .into_iter()
                .find(|request| request.id == id);
            if let Some(arguments) = pending.as_ref().and_then(configuration_arguments) {
                answer_approval(
                    &gate,
                    &root.0,
                    &bot,
                    conversation.as_conversation(),
                    &id,
                    Decision::ApproveForDispatch,
                    now,
                )
                .map_err(refusal)?;
                let arguments = arguments.map_err(|_| {
                    AppError::Bot(BotError::InvalidConfiguration(
                        super::bot_configuration::INVALID_CHANGE.to_owned(),
                    ))
                })?;
                tools
                    .configure(&session, &arguments)
                    .map_err(|reason| AppError::Bot(BotError::InvalidConfiguration(reason)))?;
                return Ok(());
            }
        }
        answer_request(&chat, &gate, &root.0, &bot, &conversation, &id, decision)
            .map_err(refusal)
            .map(|_| ())
    })
    .await
}

/// A typed API call already supplies the proposal JSON. For the Claude CLI's equivalent
/// literal command, decode the JSON without executing the captured Bash.
fn configuration_arguments(
    request: &super::mcp_gate::PendingApproval,
) -> Option<serde_json::Result<serde_json::Value>> {
    if request.server != "lynx-actions" {
        return None;
    }
    if request.tool == "bot_configure" && request.arguments.is_object() {
        return Some(Ok(request.arguments.clone()));
    }
    if request.tool != "Bash" {
        return None;
    }
    let executable = crate::app_image_environment::launch_executable(std::env::current_exe().ok())?;
    let command = request.arguments.get("command")?.as_str()?;
    literal_configuration_arguments(executable.to_str()?, command)
}

fn literal_configuration_arguments(
    executable: &str,
    command: &str,
) -> Option<serde_json::Result<serde_json::Value>> {
    let (program, arguments) = command.trim().split_once(" --cli bot_configure ")?;
    if program != executable && program != format!("\"{executable}\"") {
        return None;
    }
    let literal = arguments.trim().strip_prefix('\'')?.strip_suffix('\'')?;
    // A single-quoted shell word has no expansions. Support the usual escaped
    // apostrophe between quoted fragments, and leave other shell forms to the gate.
    let parts: Vec<_> = literal.split("'\\''").collect();
    if parts.iter().any(|part| part.contains('\'')) {
        return None;
    }
    Some(serde_json::from_str(&parts.join("'")))
}

/// Records the person's answer, and for an approval in a thread wakes the bot to try that exact call again.
/// Returns whether a wake was queued. The gate keeps the arguments, so the retry must match them exactly to
/// run; a channel keeps its own flow and is not woken from here.
fn answer_request(
    chat: &Arc<BotChat>,
    gate: &McpGate,
    bots_dir: &std::path::Path,
    bot: &str,
    conversation: &ConversationRef,
    id: &str,
    decision: ApprovalDecision,
) -> Result<bool, CommandError> {
    let now = Instant::now();
    // Read the call before the answer takes it off the gate, to name it in the wake. Its arguments stay
    // in the gate: they never reach the conversation, a log, or the bot.
    let approved = if matches!(decision, ApprovalDecision::Approve) {
        pending_approvals(gate, bots_dir, bot, conversation.as_conversation(), now)?
            .into_iter()
            .find(|request| request.id == id)
    } else {
        None
    };
    answer_approval(
        gate,
        bots_dir,
        bot,
        conversation.as_conversation(),
        id,
        decision.into(),
        now,
    )?;
    let Some(request) = approved else {
        return Ok(false);
    };
    let Some(session) =
        (conversation.kind == ConversationKind::Thread).then(|| conversation.session(bot))
    else {
        return Ok(false);
    };
    // A wake that finds the thread answering waits in the queue; the turn that ends it runs the queue again.
    chat.wake(&session, &approval_note(&request));
    BotChat::kick(Arc::clone(chat), session);
    Ok(true)
}

/// What the bot is told after the person approves a held call. It names the call but not its arguments, so
/// nothing the gate keeps is repeated back to the bot; the gate still matches the exact arguments when it runs.
fn approval_note(request: &PendingView) -> String {
    format!(
        "A pessoa aprovou a chamada {}/{} que você deixou pendente neste chat. Refaça exatamente a mesma \
         chamada, com os mesmos argumentos e sem alterar nada: a aprovação vale uma vez. Se a chamada abrir \
         uma proposta de configuração, ela ainda pede a aprovação da pessoa no próprio cartão.",
        request.server, request.tool
    )
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::Mutex;
    use std::time::Instant;

    #[test]
    fn captures_the_configuration_payload_without_interpreting_shell_syntax() {
        let exe = "/opt/lynx";
        let call = r#""/opt/lynx" --cli bot_configure '{"reason":"it'\''s needed","change":{"operation":"addMcpUrl","name":"demo","url":"http://localhost:1234/mcp"}}'"#;
        let input = super::literal_configuration_arguments(exe, call)
            .expect("literal call")
            .expect("valid JSON");
        assert_eq!(input["reason"], "it's needed");
        assert_eq!(input["change"]["operation"], "addMcpUrl");
        assert!(
            super::literal_configuration_arguments(exe, &format!("{call}; echo 'extra'")).is_none()
        );
        assert!(
            super::literal_configuration_arguments(exe, &call.replace(exe, "/other")).is_none()
        );
    }

    use serde_json::json;
    use tempfile::TempDir;

    use crate::agents::hook_hub::GateHandler;
    use crate::bots::bot_folder::BotFolder;
    use crate::bots::bot_mcp;
    use crate::bots::claude_cli::ClaudeAnswer;
    use crate::bots::conversation_key::SessionKey;
    use crate::bots::mcp_approval_commands::{
        Conversation, ConversationKind, approvals_on_screen, conversation_of_session, grant_tools,
        grants_view, pending_approvals, revoke_grant,
    };
    use crate::bots::mcp_confidential::{ConfidentialSources, FILE_NAME, TurnPlan};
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
    fn a_channel_shows_its_bot_request_like_a_thread() {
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
        assert_eq!(
            guarded.len(),
            1,
            "the request is still shown after a confidential grant"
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

    /// An engine that records the prompt of each turn and answers at once.
    struct RecordingEngine {
        started: Mutex<Option<std::sync::mpsc::Sender<String>>>,
    }

    impl crate::bots::bot_chat::Engine for RecordingEngine {
        fn ask_streaming(
            &self,
            _session: &SessionKey,
            message: &str,
            on_text: &mut dyn FnMut(&str),
        ) -> ClaudeAnswer {
            if let Some(started) = self.started.lock().expect("started").take() {
                let _ = started.send(message.to_owned());
            }
            on_text("feito");
            ClaudeAnswer {
                ok: true,
                text: "feito".to_owned(),
                stopped: false,
            }
        }

        fn ask_in(
            &self,
            _dir: &std::path::Path,
            _instructions: &str,
            _message: &str,
        ) -> ClaudeAnswer {
            ClaudeAnswer {
                ok: false,
                text: String::new(),
                stopped: false,
            }
        }

        fn stop(&self, _session: &SessionKey) -> bool {
            false
        }

        fn plan_of(&self, _bot: &str) -> TurnPlan {
            TurnPlan::open()
        }
    }

    /// A bot `ada`, its thread, a running turn with `send_email` gated, and a `BotChat` with a recording engine.
    /// The guard keeps the turn registered for the test; the channel receives the wake's prompt.
    fn held_call(
        bots: &std::path::Path,
        gate: &Arc<McpGate>,
    ) -> (
        crate::bots::mcp_gate::TurnGuard,
        String,
        String,
        serde_json::Value,
        Arc<BotChat>,
        std::sync::mpsc::Receiver<String>,
        ConversationRef,
    ) {
        let folder = BotFolder::existing(bots, "ada").expect("the bot");
        let thread = crate::bots::bot_thread::create(folder.dir())
            .expect("a thread")
            .id;
        let session = SessionKey::of("ada", &thread).to_string();
        let guard = gate.open_turn(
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
        let call = json!({
            "tool_name": "mcp__crm__send_email",
            "tool_input": { "to": "ana@example.com" }
        });
        assert!(
            !gate.decide(&session, &call).allow,
            "the first call is held"
        );
        let (sender, receiver) = std::sync::mpsc::channel();
        let chat = Arc::new(BotChat::new(
            bots.to_path_buf(),
            Arc::new(RecordingEngine {
                started: Mutex::new(Some(sender)),
            }),
        ));
        let conversation = ConversationRef {
            kind: ConversationKind::Thread,
            id: thread.clone(),
        };
        (guard, thread, session, call, chat, receiver, conversation)
    }

    /// Waits for the wake's reply to be saved, so the test ends after the turn wrote to its temporary folder.
    fn wait_for_reply(chat: &BotChat, thread: &str) {
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        while Instant::now() < deadline {
            if chat
                .history("ada", thread)
                .is_ok_and(|messages| !messages.is_empty())
            {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the wake did not save its reply");
    }

    #[test]
    fn approving_a_held_call_wakes_the_bot_and_the_exact_call_runs_once() {
        let (_root, bots, _sources, gate) = fixture();
        let (_turn, thread, session, call, chat, receiver, conversation) = held_call(&bots, &gate);
        let id = pending_approvals(
            &gate,
            &bots,
            "ada",
            Conversation::Thread(&thread),
            Instant::now(),
        )
        .expect("listed")[0]
            .id
            .clone();

        let woke = answer_request(
            &chat,
            &gate,
            &bots,
            "ada",
            &conversation,
            &id,
            ApprovalDecision::Approve,
        )
        .expect("answered");
        assert!(woke, "an approval wakes the bot");

        let note = receiver
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("the wake runs a turn");
        assert!(note.contains("crm/send_email"), "{note}");
        assert!(
            !note.contains("ana@example.com"),
            "the held arguments are never repeated to the bot: {note}"
        );
        wait_for_reply(&chat, &thread);

        assert!(
            gate.decide(&session, &call).allow,
            "the exact call runs after the wake"
        );
        assert!(
            !gate.decide(&session, &call).allow,
            "the approval is spent by one run"
        );
        let other = json!({
            "tool_name": "mcp__crm__send_email",
            "tool_input": { "to": "bia@example.com" }
        });
        assert!(
            !gate.decide(&session, &other).allow,
            "another call needs its own answer"
        );
    }

    #[test]
    fn refusing_a_held_call_wakes_nobody_and_the_call_stays_denied() {
        let (_root, bots, _sources, gate) = fixture();
        let (_turn, thread, session, call, chat, receiver, conversation) = held_call(&bots, &gate);
        let id = pending_approvals(
            &gate,
            &bots,
            "ada",
            Conversation::Thread(&thread),
            Instant::now(),
        )
        .expect("listed")[0]
            .id
            .clone();

        let woke = answer_request(
            &chat,
            &gate,
            &bots,
            "ada",
            &conversation,
            &id,
            ApprovalDecision::Reject,
        )
        .expect("answered");

        assert!(!woke, "a refusal wakes nobody");
        assert!(
            receiver
                .recv_timeout(std::time::Duration::from_millis(200))
                .is_err(),
            "no turn ran"
        );
        assert!(
            !gate.decide(&session, &call).allow,
            "the refused call stays denied"
        );
    }
}

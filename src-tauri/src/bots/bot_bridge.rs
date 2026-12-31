//! What lets a bot's Claude reach Lynx: the app's MCP server, registered on the hub for the length of
//! one turn, and the folders of the repositories the bot was granted. A bot is never a terminal, so
//! its session exists only while it answers.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};

use crate::agents::agent_monitor::AgentInput;
use serde_json::{Value, json};

use crate::agents::hook_hub::{GateHandler, HookHub};

use super::bot_access::RegisteredRepos;
use super::bot_profile::BotTools;
use super::bot_tools;
use super::claude_cli::bot_instructions;
use super::conversation_key::SessionKey;
use super::mcp_gate::{GatedServer, McpGate, TurnGuard};
use crate::agents::skill_file;
use crate::chat::chat_sessions::Opener;

#[derive(Clone)]
pub struct BotBridge {
    hub: HookHub,
    /// The app's own executable, started in MCP mode for the bot.
    executable: PathBuf,
    repos: Arc<dyn RegisteredRepos>,
    /// Decides the MCP calls of the bots' protected servers; the hub answers its gate requests.
    gate: Arc<McpGate>,
}

impl BotBridge {
    pub fn new(
        hub: HookHub,
        executable: PathBuf,
        repos: Arc<dyn RegisteredRepos>,
        gate: Arc<McpGate>,
    ) -> Self {
        Self {
            hub,
            executable,
            repos,
            gate,
        }
    }

    /// Registers a turn's gated servers with the gate until the guard drops, so the gate answers for its
    /// calls only while the turn runs.
    pub fn open_turn(&self, session: &str, servers: HashMap<String, GatedServer>) -> TurnGuard {
        self.gate.open_turn(session, servers)
    }

    pub fn repos(&self) -> &dyn RegisteredRepos {
        self.repos.as_ref()
    }

    /// Opens a session of a bot on the hub. The hub answers the bot's tool calls only while the
    /// returned guard lives, so the session ends with the turn. Each turn has its own session, so two
    /// threads of a bot can answer at once and each call is told from the other.
    pub fn open_session(&self, session: &str) -> SessionGuard {
        let (sender, _receiver) = mpsc::channel::<AgentInput>();
        crate::agents::agent_monitor::register_hooks(&self.hub, session, sender);
        SessionGuard {
            hub: self.hub.clone(),
            session: session.to_owned(),
        }
    }

    /// The app's executable, which a bot's shell runs with `--cli` to reach Lynx's tools.
    pub fn executable(&self) -> &Path {
        &self.executable
    }

    /// The environment the hub gives a turn's session: what the CLI reads to reach the app as that session.
    pub fn session_env(&self, session: &str) -> Vec<(String, String)> {
        self.hub.session_env(session)
    }

    /// Applies the same exact-call decision used by Claude's tool hook before an app-side MCP call.
    pub(super) fn check_mcp_function(
        &self,
        session: &str,
        server: &str,
        tool: &str,
        arguments: &Value,
    ) -> Result<(), String> {
        let verdict = self.gate.decide(
            session,
            &json!({"tool_name": format!("mcp__{server}__{tool}"), "tool_input": arguments}),
        );
        if verdict.allow {
            Ok(())
        } else {
            Err(verdict.reason)
        }
    }

    /// Responses API functions use the same registered turn and approval gate as the CLI.
    /// Do not route a model-provided name outside the bot's own tool catalog.
    pub(super) fn call_bot_function(
        &self,
        session: &str,
        tool: &str,
        arguments: &Value,
        ask: bool,
    ) -> Result<String, String> {
        let key = session.parse::<SessionKey>().ok();
        let definitions = if key.as_ref().is_some_and(SessionKey::is_trigger_thread) {
            super::bot_trigger_runtime::definitions()
        } else {
            bot_tools::definitions_for(key.as_ref())
        };
        if !arguments.is_object()
            || !definitions
                .iter()
                .any(|definition| definition["name"].as_str() == Some(tool))
        {
            return Err("This function is not available to this bot.".to_owned());
        }
        if ask {
            let verdict = self.gate.decide(
                session,
                &json!({
                    "tool_name": format!("mcp__lynx-actions__{tool}"),
                    "tool_input": arguments
                }),
            );
            if !verdict.allow {
                return Err(verdict.reason);
            }
        }
        let result = self
            .hub
            .call_registered_tool(session, tool, arguments.clone())
            .map_err(|_| "This bot's tool session is not available.".to_owned())?;
        let text = result["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|item| item["type"] == "text")
            .filter_map(|item| item["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n");
        if result["isError"].as_bool() == Some(true) {
            return Err(text);
        }
        Ok(text)
    }
}

/// Ends a bot's hub session when it goes out of scope.
pub struct SessionGuard {
    hub: HookHub,
    session: String,
}

impl Drop for SessionGuard {
    fn drop(&mut self) {
        self.hub.unregister(&self.session);
    }
}

pub use lynx_core::chat::conversation_key::bot_of_session;

impl BotTools for BotBridge {
    fn executable(&self) -> &Path {
        BotBridge::executable(self)
    }

    fn session_env(&self, session: &str) -> Vec<(String, String)> {
        BotBridge::session_env(self, session)
    }

    fn opener(&self, session: &str) -> Opener {
        let (bridge, session) = (self.clone(), session.to_owned());
        Box::new(move || Box::new(bridge.open_session(&session)))
    }

    fn skill(&self, session: &SessionKey) -> String {
        skill_file::render(
            &self.executable,
            skill_file::BOT_PURPOSE,
            &bot_tools::definitions_for(Some(session)),
            &bot_instructions(false),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::hook_hub::{SESSION_ENV, ToolHandler};
    use crate::bots::bot_access::RepoRef;
    use crate::bots::mcp_gate::{Decision, connection_identity};
    use crate::bots::mcp_policy::Protection;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Instant;

    /// No repositories: only the MCP config is under test.
    struct Nothing;

    impl RegisteredRepos for Nothing {
        fn repos(&self) -> Vec<RepoRef> {
            Vec::new()
        }

        fn folders_of(&self, _repo_id: &str) -> Vec<PathBuf> {
            Vec::new()
        }
    }

    #[test]
    fn a_turns_environment_names_its_session_so_the_cli_acts_as_it() {
        let home = tempfile::tempdir().expect("temp dir");
        let bridge = BotBridge::new(
            HookHub::start(home.path()),
            PathBuf::from("/opt/lynx/lynx"),
            Arc::new(Nothing),
            Arc::new(McpGate::default()),
        );

        let env: std::collections::HashMap<String, String> = bridge
            .session_env(&SessionKey::of("ada", "t1").to_string())
            .into_iter()
            .collect();

        assert_eq!(env.get(SESSION_ENV).map(String::as_str), Some("bot:ada:t1"));
        assert_eq!(bridge.executable(), Path::new("/opt/lynx/lynx"));
    }

    #[test]
    fn a_session_names_its_bot_and_nothing_else_parses() {
        let session = SessionKey::of("ada", "ch-dev").to_string();
        assert_eq!(bot_of_session(&session).as_deref(), Some("ada"));
        for other in ["bot:ada", "bot::t1", "bot:ada:", "ada:t1", "agent-1"] {
            assert_eq!(bot_of_session(other), None, "{other}");
        }
    }

    struct Counter(AtomicUsize);

    impl ToolHandler for Counter {
        fn call(&self, session: &str, _agent: &str, tool: &str, _: Value) -> Value {
            assert_eq!(session, "bot:ada:t1");
            assert_eq!(tool, "bot_list_workspaces");
            self.0.fetch_add(1, Ordering::SeqCst);
            json!({"content":[{"type":"text","text":"workspaces"}]})
        }
    }

    #[test]
    fn custom_api_mcp_tools_cannot_run_outside_their_turn_or_reuse_an_approval() {
        let home = tempfile::tempdir().unwrap();
        let hub = HookHub::start(home.path());
        let gate = Arc::new(McpGate::default());
        let bridge = BotBridge::new(hub, PathBuf::from("lynx"), Arc::new(Nothing), gate.clone());
        let session = "bot:ada:t1";
        let arguments = json!({"note": "demo"});
        assert!(
            bridge
                .check_mcp_function(session, "crm", "add_note", &arguments)
                .is_err()
        );
        let server = GatedServer {
            identity: connection_identity("crm", &json!({"command": "test-server"})),
            target: "demo".to_owned(),
            protection: Protection::All,
        };
        let live = bridge.open_turn(session, HashMap::from([("crm".to_owned(), server)]));
        assert!(
            bridge
                .check_mcp_function(session, "crm", "add_note", &arguments)
                .is_err()
        );
        let held = gate.pending_for(session, Instant::now());
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].server, "crm");
        assert_eq!(held[0].arguments, arguments);
        gate.answer(session, &held[0].id, Decision::Approve, Instant::now())
            .unwrap();
        assert!(
            bridge
                .check_mcp_function(session, "crm", "add_note", &json!({"note": "changed"}))
                .is_err()
        );
        assert!(
            bridge
                .check_mcp_function(session, "crm", "add_note", &arguments)
                .is_ok()
        );
        assert!(
            bridge
                .check_mcp_function(session, "crm", "add_note", &arguments)
                .is_err()
        );
        drop(live);
        assert!(
            bridge
                .check_mcp_function(session, "crm", "add_note", &arguments)
                .is_err()
        );
    }

    #[test]
    fn chatgpt_functions_use_the_live_bot_session_and_spend_one_exact_approval() {
        let home = tempfile::tempdir().expect("temp dir");
        let hub = HookHub::start(home.path());
        let handler = Arc::new(Counter(AtomicUsize::new(0)));
        hub.set_tool_handler(handler.clone());
        let gate = Arc::new(McpGate::default());
        let server = GatedServer {
            identity: connection_identity("lynx-actions", &json!({"bot":"ada"})),
            target: "Lynx actions".to_owned(),
            protection: Protection::All,
        };
        let bridge = BotBridge::new(hub, PathBuf::from("lynx"), Arc::new(Nothing), gate.clone());
        let session = "bot:ada:t1";
        let registered = bridge.open_session(session);
        let _turn = bridge.open_turn(
            session,
            HashMap::from([("lynx-actions".to_owned(), server)]),
        );
        assert!(
            bridge
                .call_bot_function(session, "browser_snapshot", &json!({}), false)
                .is_err()
        );
        assert!(
            bridge
                .call_bot_function(session, "bot_list_workspaces", &json!({}), true)
                .is_err()
        );
        assert_eq!(handler.0.load(Ordering::SeqCst), 0);
        let pending = gate.pending_for(session, Instant::now());
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].tool, "bot_list_workspaces");
        gate.answer(session, &pending[0].id, Decision::Approve, Instant::now())
            .expect("approve the exact function");
        assert_eq!(
            bridge
                .call_bot_function(session, "bot_list_workspaces", &json!({}), true)
                .unwrap(),
            "workspaces"
        );
        assert!(
            bridge
                .call_bot_function(session, "bot_list_workspaces", &json!({}), true)
                .is_err()
        );
        drop(registered);
        assert!(
            bridge
                .call_bot_function(session, "bot_list_workspaces", &json!({}), false)
                .is_err()
        );
        assert_eq!(handler.0.load(Ordering::SeqCst), 1);
    }
}

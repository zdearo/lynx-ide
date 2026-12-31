//! Sends each tool call to the handler that runs it: `bot_*` tools to the bots, `lynx_*` tools to the
//! orchestration, `emulator_*` tools to the Android emulator bridge, every other tool to the browser.

use std::sync::Arc;

use serde_json::Value;

use crate::agents::hook_hub::ToolHandler;
use crate::bots::bot_tools;
use lynx_core::agents::emulator_tools;

use super::service::Orchestration;
use super::tools::{self, PREFIX};

type Joins = Box<dyn Fn(&str) + Send + Sync>;

pub struct ToolRouter {
    browser: Arc<dyn ToolHandler>,
    orchestration: Arc<Orchestration>,
    emulator: Option<Arc<dyn ToolHandler>>,
    /// Handles the `bot_*` tools. Absent until the bots are connected, and their calls then fall
    /// through to the browser, which answers them as unknown.
    bots: Option<Arc<dyn ToolHandler>>,
    triggers: Option<Arc<dyn ToolHandler>>,
    /// Runs before an orchestration call, so a caller that is not in a team yet can join.
    joins: Option<Joins>,
}

impl ToolRouter {
    pub fn new(browser: Arc<dyn ToolHandler>, orchestration: Arc<Orchestration>) -> Self {
        Self {
            browser,
            orchestration,
            emulator: None,
            bots: None,
            triggers: None,
            joins: None,
        }
    }

    pub fn with_emulator(mut self, emulator: Arc<dyn ToolHandler>) -> Self {
        self.emulator = Some(emulator);
        self
    }
    pub fn with_bots(mut self, bots: Arc<dyn ToolHandler>) -> Self {
        self.bots = Some(bots);
        self
    }
    pub fn with_joins(mut self, joins: impl Fn(&str) + Send + Sync + 'static) -> Self {
        self.joins = Some(Box::new(joins));
        self
    }
    pub fn with_triggers(mut self, triggers: Arc<dyn ToolHandler>) -> Self {
        self.triggers = Some(triggers);
        self
    }
}

impl ToolHandler for ToolRouter {
    fn call(&self, session_id: &str, agent: &str, tool: &str, arguments: Value) -> Value {
        if session_id
            .parse::<crate::bots::conversation_key::SessionKey>()
            .is_ok_and(|key| key.is_trigger_thread())
        {
            return match &self.triggers {
                Some(handler) => handler.call(session_id, agent, tool, arguments),
                None => {
                    serde_json::json!({"isError":true,"content":[{"type":"text","text":"The trigger runtime is unavailable."}]})
                }
            };
        }
        if let Some(bots) = self
            .bots
            .as_ref()
            .filter(|_| tool.starts_with(bot_tools::PREFIX))
        {
            bots.call(session_id, agent, tool, arguments)
        } else if tool.starts_with(PREFIX) {
            if let Some(join) = &self.joins {
                join(session_id);
            }
            tools::call(&self.orchestration, session_id, tool, &arguments)
        } else if tool.starts_with(emulator_tools::PREFIX) {
            match &self.emulator {
                Some(emulator) => emulator.call(session_id, agent, tool, arguments),
                None => serde_json::json!({
                    "isError": true,
                    "content": [{ "type": "text", "text": "The Android emulator is unavailable in this build." }]
                }),
            }
        } else {
            self.browser.call(session_id, agent, tool, arguments)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::{Value, json};

    use crate::agents::activity::AgentStatus;
    use crate::agents::harness::HarnessId;
    use crate::agents::hook_hub::ToolHandler;
    use crate::config::app_config::{AgentEffort, OrchestrationConfig};
    use crate::orchestration::service::{Orchestration, WorkerHost};
    use crate::persistence::AppDatabase;
    use crate::team::team_service::TeamService;

    use super::ToolRouter;

    /// Orchestration on, no project, no terminals: every call is refused for lack of a project.
    struct Nothing;

    impl WorkerHost for Nothing {
        fn settings(&self) -> OrchestrationConfig {
            OrchestrationConfig { enabled: true }
        }
        fn new_worktree(&self, _from: &str, _name: &str) -> Result<String, String> {
            Err("no worktrees".to_owned())
        }
        fn prompt_file(&self, _text: &str) -> Result<String, String> {
            Err("no files".to_owned())
        }
        fn launch_line(
            &self,
            _worktree: &str,
            _harness: HarnessId,
            _unattended: bool,
            _effort: Option<AgentEffort>,
        ) -> String {
            String::new()
        }
        fn start(
            &self,
            _member_id: &str,
            _worktree: &str,
            _command: &str,
        ) -> Result<String, String> {
            Err("no terminals".to_owned())
        }
        fn running(&self, _session: &str) -> bool {
            false
        }
        fn status(&self, _session: &str) -> Option<AgentStatus> {
            None
        }
        fn output(&self, _session: &str) -> Result<String, String> {
            Err("no terminals".to_owned())
        }
        fn stop(&self, _session: &str) {}
    }

    /// Answers every browser tool with a marker, so a test can see where a call went.
    struct Browser;

    impl ToolHandler for Browser {
        fn call(&self, _session: &str, _agent: &str, tool: &str, _arguments: Value) -> Value {
            json!({ "handledBy": "browser", "tool": tool })
        }
    }

    #[test]
    fn lynx_tools_go_to_the_orchestration_and_the_rest_to_the_browser() {
        let dir = tempfile::tempdir().expect("temp dir");
        let database = Arc::new(AppDatabase::open(&dir.path().join("app.db")).expect("database"));
        let team = Arc::new(TeamService::new(database.shared(), Box::new(|_| true)));
        let orchestration = Arc::new(Orchestration::new(team, Arc::new(Nothing)));
        let router = ToolRouter::new(Arc::new(Browser), orchestration);

        // An automated run reaches only its own tools: nothing that starts an unrestricted worker.
        let triggered = "bot:ada:auto-102030405060708090a0b0c0d0e0f001";
        for tool in ["lynx_worker_start", "bot_start_command", "browser_snapshot"] {
            let refused = router.call(triggered, "claude", tool, json!({}));
            assert_eq!(refused["isError"], true, "{tool}");
            assert_eq!(
                refused["content"][0]["text"],
                "The trigger runtime is unavailable."
            );
        }

        let browser = router.call("s", "claude", "browser_snapshot", json!({}));
        assert_eq!(browser["handledBy"], "browser");

        // The session is in no team, so the orchestration answers, and says why.
        let lynx = router.call("s", "claude", "lynx_team_read", json!({}));
        assert_eq!(lynx["isError"], true);
        assert!(
            lynx["content"][0]["text"]
                .as_str()
                .expect("text")
                .contains("team")
        );
    }
}

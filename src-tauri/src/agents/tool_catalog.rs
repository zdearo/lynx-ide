//! Every tool an agent can call through the MCP server: the browser's and the orchestration's. A bot
//! is offered its own tools instead.

use serde_json::Value;

use crate::bots::bot_tools;
use crate::bots::conversation_key::SessionKey;
#[cfg(test)]
use lynx_core::agents::tool_catalog::instructions;
pub use lynx_core::agents::tool_catalog::list;

/// The tools a session is offered. A bot's session (`bot:<id>:<label>`) gets the bot tools, and an agent gets
/// `list`.
pub fn list_for(caller: Option<&str>) -> Vec<Value> {
    match caller.and_then(|s| s.parse::<SessionKey>().ok()) {
        Some(session) if session.is_trigger_thread() => {
            crate::bots::bot_trigger_runtime::definitions()
        }
        Some(session) => bot_tools::definitions_for(Some(&session)),
        None => list(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automated_sessions_only_advertise_their_scoped_tools() {
        let thread = "bot:ada:auto-00000000000000000000000000000001";
        let offered = list_for(Some(thread));
        assert!(
            offered
                .iter()
                .any(|tool| tool["name"] == "bot_trigger_event")
        );
        assert!(offered.iter().all(|tool| {
            let name = tool["name"].as_str().unwrap_or_default();
            name.starts_with("bot_trigger_") || name.starts_with("bot_connector_")
        }));
        assert!(
            !list_for(Some("bot:ada:thread"))
                .iter()
                .any(|tool| tool["name"] == "bot_trigger_event")
        );
    }

    #[test]
    fn a_bot_lists_its_own_tools_and_orchestration_without_browser_tools() {
        let names: Vec<_> = list_for(Some("bot:ada:t1"))
            .iter()
            .filter_map(|tool| tool["name"].as_str().map(str::to_owned))
            .collect();
        assert!(names.iter().any(|name| name == "bot_request"));
        assert!(names.iter().any(|name| name == "lynx_worker_start"));
        assert!(names.iter().all(|name| !name.starts_with("browser_")));
    }

    #[test]
    fn an_agent_is_offered_the_browser_tools_and_the_orchestration_tools() {
        let names: Vec<String> = list()
            .iter()
            .map(|tool| tool["name"].as_str().unwrap_or_default().to_owned())
            .collect();
        assert!(names.iter().any(|name| name == "browser_snapshot"));
        assert!(names.iter().any(|name| name == "lynx_member_add"));
        assert!(instructions().contains("lynx_worker_read"));
        assert!(instructions().contains("browser_snapshot"));
    }
}

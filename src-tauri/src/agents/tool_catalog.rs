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
    match caller {
        Some(session) if session.parse::<SessionKey>().is_ok() => bot_tools::definitions(),
        _ => list(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

use serde_json::Value;

use super::{agent_tool_definitions, orchestration_tools};

pub fn list() -> Vec<Value> {
    let mut tools = agent_tool_definitions::list();
    tools.extend(orchestration_tools::definitions());
    tools
}

pub fn instructions() -> String {
    format!(
        "{} {}",
        agent_tool_definitions::INSTRUCTIONS,
        orchestration_tools::INSTRUCTIONS
    )
}

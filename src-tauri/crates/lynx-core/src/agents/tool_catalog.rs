use serde_json::Value;

use super::{agent_tool_definitions, emulator_tools, orchestration_tools};

pub fn list() -> Vec<Value> {
    let mut tools = agent_tool_definitions::list();
    tools.extend(emulator_tools::definitions());
    tools.extend(orchestration_tools::definitions());
    tools
}

pub fn instructions() -> String {
    format!(
        "{} {} {}",
        agent_tool_definitions::INSTRUCTIONS,
        emulator_tools::INSTRUCTIONS,
        orchestration_tools::INSTRUCTIONS
    )
}

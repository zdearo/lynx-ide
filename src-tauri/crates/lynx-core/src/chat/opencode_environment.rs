//! The per-process OpenCode configuration of a chat session. Nothing of the user's is written.

use std::path::Path;

use super::ChatMode;
use serde_json::{Map, Value, json};

pub const VARIABLE: &str = "OPENCODE_CONFIG_CONTENT";

/// What the context file tells the agent.
pub const LYNX_CONTEXT: &str = "You are running inside Lynx.\n\
When you delegate work to a subagent or worker, always use Lynx workers: load the `lynx` skill \
and start them with its tools. Never delegate any other way.\n\
Answer in the language the person writes in.\n";

#[derive(Debug, thiserror::Error)]
#[error("{VARIABLE} is set in your environment but is not a JSON object")]
pub struct InvalidConfig;

/// Adds Lynx's settings to what the user already has in the variable.
pub fn config_content(
    existing: Option<&str>,
    context: &Path,
    mode: Option<ChatMode>,
) -> Result<String, InvalidConfig> {
    let mut config = match existing.map(str::trim).filter(|text| !text.is_empty()) {
        Some(text) => {
            serde_json::from_str::<Map<String, Value>>(text).map_err(|_| InvalidConfig)?
        }
        None => Map::new(),
    };

    // A bare string means "this for every tool", which has to survive next to the new rule.
    let mut permission = match config.remove("permission") {
        Some(Value::Object(rules)) => rules,
        Some(all) => Map::from_iter([("*".to_owned(), all)]),
        None => Map::new(),
    };
    // Over what the user set: the mode of the conversation is their latest word.
    let rules: &[(&str, &str)] = match mode {
        Some(ChatMode::All) => &[
            ("*", "allow"),
            ("edit", "allow"),
            ("bash", "allow"),
            ("webfetch", "allow"),
            ("external_directory", "allow"),
        ],
        Some(ChatMode::Ask) => &[("edit", "ask"), ("bash", "ask"), ("webfetch", "ask")],
        Some(ChatMode::Plan) => &[("edit", "deny"), ("bash", "ask")],
        None => &[],
    };
    for (tool, rule) in rules {
        permission.insert((*tool).to_owned(), json!(rule));
    }
    // Native subagents hang the turn over ACP, and delegation belongs to Lynx workers.
    permission.insert("task".to_owned(), json!("deny"));
    config.insert("permission".to_owned(), Value::Object(permission));

    let mut instructions = match config.remove("instructions") {
        Some(Value::Array(files)) => files,
        _ => Vec::new(),
    };
    instructions.push(json!(context.to_string_lossy()));
    config.insert("instructions".to_owned(), Value::Array(instructions));

    Ok(Value::Object(config).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(existing: Option<&str>) -> Value {
        serde_json::from_str(&config_content(existing, Path::new("lynx.md"), None).unwrap())
            .unwrap()
    }

    #[test]
    fn starts_from_nothing() {
        assert_eq!(
            parsed(None),
            json!({"permission": {"task": "deny"}, "instructions": ["lynx.md"]})
        );
    }

    #[test]
    fn keeps_what_the_user_set() {
        let existing = r#"{"model":"a/b","permission":"ask","instructions":["mine.md"]}"#;
        assert_eq!(
            parsed(Some(existing)),
            json!({
                "model": "a/b",
                "permission": {"*": "ask", "task": "deny"},
                "instructions": ["mine.md", "lynx.md"]
            })
        );
    }

    #[test]
    fn refuses_to_overwrite_what_it_cannot_read() {
        assert!(config_content(Some("{ // jsonc"), Path::new("lynx.md"), None).is_err());
    }
}

//! Which tools of a bot's MCP servers need the person's approval. The rules are kept by Lynx, outside any
//! bot's folder (see `mcp_policy_store`), and only the person changes them. A server with no rule keeps the
//! trust it has always had. Rules that cannot be read protect every tool of every server, so an unreadable
//! policy never widens trust.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

const ALL: &str = "all";
/// The most tools one rule names. A rule that long is a mistake, not a policy.
pub const MAX_TOOLS: usize = 64;
const MAX_TOOL_NAME: usize = 128;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum RuleError {
    #[error("a tool rule names at least one tool")]
    NoTools,
    #[error("a tool rule names at most 64 tools")]
    TooMany,
    #[error(
        "\"{0}\" is not a tool name: use letters, digits, dashes, underscores and dots, up to 128 characters"
    )]
    BadName(String),
}

/// What a server needs approved: nothing, every tool, or the named tools.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Protection {
    Trusted,
    All,
    Tools(BTreeSet<String>),
}

impl Protection {
    /// Whether a call of `tool` on a server with this protection needs the person's approval.
    pub fn covers(&self, tool: &str) -> bool {
        match self {
            Self::Trusted => false,
            Self::All => true,
            Self::Tools(tools) => tools.contains(tool),
        }
    }

    /// The rule that protects the named tools. This is the one place a tool rule is made, so every name is
    /// checked here, whether it came from the person's screen or from the rules file.
    pub fn tools<S: AsRef<str>>(names: &[S]) -> Result<Self, RuleError> {
        checked_tool_names(names).map(Self::Tools)
    }
}

/// The tool names a rule or a grant names, each checked. Shared by every place a tool list is accepted, so
/// a name is judged in one place only.
pub fn checked_tool_names<S: AsRef<str>>(names: &[S]) -> Result<BTreeSet<String>, RuleError> {
    if names.is_empty() {
        return Err(RuleError::NoTools);
    }
    let mut tools = BTreeSet::new();
    for name in names {
        let name = name.as_ref();
        if !tool_name_ok(name) {
            return Err(RuleError::BadName(name.to_owned()));
        }
        tools.insert(name.to_owned());
    }
    if tools.len() > MAX_TOOLS {
        return Err(RuleError::TooMany);
    }
    Ok(tools)
}

/// A tool name as MCP servers give them: letters, digits, dashes, underscores and dots.
pub fn tool_name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_TOOL_NAME
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// A bot's policy. An unreadable one protects every tool of every server.
#[derive(Debug, PartialEq, Eq)]
pub enum Policy {
    Rules(BTreeMap<String, Protection>),
    Unreadable,
}

impl Policy {
    pub fn protection(&self, server: &str) -> Protection {
        match self {
            Self::Rules(rules) => rules.get(server).cloned().unwrap_or(Protection::Trusted),
            Self::Unreadable => Protection::All,
        }
    }
}

/// One bot's rules as the rules file holds them: `{"<server>": "all"}` or `{"<server>": ["<tool>"]}`.
/// A list that names no tool is no rule. Anything else is not a rule set, so the whole file is unreadable.
pub fn rules_from_json(bot: &Map<String, Value>) -> Option<BTreeMap<String, Protection>> {
    let mut rules = BTreeMap::new();
    for (server, rule) in bot {
        let protection = match rule {
            Value::String(word) if word == ALL => Protection::All,
            Value::Array(names) if names.is_empty() => Protection::Trusted,
            Value::Array(names) => {
                let names: Vec<&str> = names.iter().map(Value::as_str).collect::<Option<_>>()?;
                Protection::tools(&names).ok()?
            }
            _ => return None,
        };
        if protection != Protection::Trusted {
            rules.insert(server.clone(), protection);
        }
    }
    Some(rules)
}

/// The file form of one bot's rules. A server with no rule is left out, as it is trusted.
pub fn rules_to_json(rules: &BTreeMap<String, Protection>) -> Value {
    let mut bot = Map::new();
    for (server, protection) in rules {
        let rule = match protection {
            Protection::Trusted => continue,
            Protection::All => Value::String(ALL.to_owned()),
            Protection::Tools(tools) => {
                Value::Array(tools.iter().cloned().map(Value::String).collect())
            }
        };
        bot.insert(server.clone(), rule);
    }
    Value::Object(bot)
}

/// What one run does with the servers of its bot.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct McpPlan {
    /// The servers the run starts: the trusted ones, and the gated ones when the gate can answer.
    pub start: Map<String, Value>,
    /// The servers the run calls by name, with no gate in front of them, as before.
    pub trusted: Vec<String>,
    /// The servers whose calls the gate decides one by one, with what each needs approved.
    pub gated: Vec<(String, Protection)>,
    /// Protected servers that do not start, because nothing can answer for their calls.
    pub refused: Vec<String>,
}

/// Splits a bot's servers by its policy. A protected server starts only where the gate can answer for
/// it, so its calls never reach the server without a decision.
pub fn plan(servers: &Map<String, Value>, policy: &Policy, gate_answers: bool) -> McpPlan {
    let mut plan = McpPlan::default();
    for (name, entry) in servers {
        let protection = policy.protection(name);
        if protection == Protection::Trusted {
            plan.trusted.push(name.clone());
            plan.start.insert(name.clone(), entry.clone());
        } else if gate_answers && is_gateable(name) {
            plan.gated.push((name.clone(), protection));
            plan.start.insert(name.clone(), entry.clone());
        } else {
            plan.refused.push(name.clone());
        }
    }
    plan
}

/// A name the gate's matcher can hold exactly: lowercase letters, digits and dashes, as servers are named.
pub fn is_gateable(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn servers() -> Map<String, Value> {
        json!({ "crm": { "command": "crm" }, "notes": { "command": "notes" } })
            .as_object()
            .cloned()
            .expect("an object")
    }

    fn bot_rules(value: Value) -> Option<BTreeMap<String, Protection>> {
        rules_from_json(value.as_object().expect("an object"))
    }

    #[test]
    fn a_tool_rule_names_only_checked_tools() {
        assert!(Protection::tools(&["send_email", "delete.contact-2"]).is_ok());
        assert_eq!(Protection::tools::<&str>(&[]), Err(RuleError::NoTools));
        assert_eq!(
            Protection::tools(&["send email"]),
            Err(RuleError::BadName("send email".to_owned()))
        );
        assert!(Protection::tools(&[""]).is_err());
        assert!(Protection::tools(&["a".repeat(129)]).is_err());
        let many: Vec<String> = (0..=MAX_TOOLS).map(|index| format!("t{index}")).collect();
        assert_eq!(Protection::tools(&many), Err(RuleError::TooMany));
    }

    #[test]
    fn a_tool_rule_covers_its_tools_and_leaves_the_rest_trusted() {
        let protection = Protection::tools(&["send_email"]).expect("a rule");

        assert!(protection.covers("send_email"));
        assert!(!protection.covers("get_contact"));
        assert!(Protection::All.covers("anything"));
        assert!(!Protection::Trusted.covers("send_email"));
    }

    #[test]
    fn a_bots_rules_read_back_as_they_were_written() {
        let rules = bot_rules(json!({
            "crm": "all",
            "mail": ["send_email", "delete_thread"],
            "notes": [],
        }))
        .expect("valid rules");

        assert_eq!(rules.get("crm"), Some(&Protection::All));
        assert_eq!(rules.get("notes"), None, "an empty list is no rule");
        assert_eq!(bot_rules(rules_to_json(&rules)), Some(rules));
    }

    #[test]
    fn a_rules_object_that_is_not_a_rule_set_is_refused_whole() {
        for rule in [
            json!({"crm": 3}),
            json!({"crm": "some"}),
            json!({"crm": [""]}),
            json!({"crm": [3]}),
            json!({"crm": ["bad name"]}),
        ] {
            assert_eq!(bot_rules(rule.clone()), None, "{rule}");
        }
    }

    #[test]
    fn without_a_policy_every_server_is_trusted_as_before() {
        let plan = plan(&servers(), &Policy::Rules(BTreeMap::new()), true);

        assert_eq!(plan.trusted, ["crm", "notes"]);
        assert!(plan.gated.is_empty() && plan.refused.is_empty());
        assert_eq!(plan.start, servers());
    }

    #[test]
    fn a_protected_server_is_gated_where_the_gate_answers_and_refused_where_it_does_not() {
        let policy = Policy::Rules(BTreeMap::from([("crm".to_owned(), Protection::All)]));

        let answered = plan(&servers(), &policy, true);
        assert_eq!(answered.trusted, ["notes"]);
        assert_eq!(answered.gated, [("crm".to_owned(), Protection::All)]);
        assert!(answered.start.contains_key("crm"));

        let unanswered = plan(&servers(), &policy, false);
        assert_eq!(unanswered.refused, ["crm"]);
        assert!(
            !unanswered.start.contains_key("crm"),
            "a protected server never starts unanswered"
        );
    }

    #[test]
    fn a_policy_that_cannot_be_read_protects_every_tool_of_every_server() {
        let policy = Policy::Unreadable;

        assert_eq!(policy.protection("notes"), Protection::All);
        assert!(plan(&servers(), &policy, true).trusted.is_empty());
    }

    #[test]
    fn only_plain_names_can_be_gated() {
        assert!(is_gateable("crm"));
        assert!(is_gateable("mail-2"));
        for name in ["", "Crm", "a_b", "a.b", "a b", "crm|x"] {
            assert!(!is_gateable(name), "{name:?}");
        }
    }
}

//! The models each chat agent offers, and the effort levels of each.

use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::chat_sessions::ChatAgent;
use crate::bots::claude_models;
use crate::bots::model_catalog::ModelOption;
use crate::process::app_image_environment::clean_command;
use crate::process::bounded_command::run_bounded;
use crate::remote::host_script;
use crate::usage::codex_usage;
use crate::usage::provider_protocol::{lines_of, send, stop, take_input, wait_for};

const TIMEOUT: Duration = Duration::from_secs(30);
/// Weakest first; the CLI's own names.
const EFFORTS: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];

pub fn list(agent: ChatAgent) -> Result<Vec<ModelOption>, String> {
    match agent {
        ChatAgent::Claude => claude_models::list().map_err(|error| error.to_string()),
        ChatAgent::Codex => codex_list(
            codex_usage::installed()
                .spawn()
                .map_err(|error| error.to_string())?,
        ),
        ChatAgent::Opencode => {
            let mut command = Command::new("opencode");
            clean_command(&mut command);
            command.args(["models", "--verbose"]);
            let listed = stdout_of(&mut command, b"").or_else(|_| {
                // OpenCode 2 dropped `--verbose`.
                let mut command = Command::new("opencode");
                clean_command(&mut command);
                command.arg("models");
                stdout_of(&mut command, b"")
            })?;
            Ok(opencode_models(&listed))
        }
    }
}

/// The same lists, asked of the CLIs on an SSH host, with the accounts its sessions use.
pub fn list_on(agent: ChatAgent, alias: &str) -> Result<Vec<ModelOption>, String> {
    match agent {
        ChatAgent::Claude => {
            let mut command = host_script::command(alias, CLAUDE_CATALOG)?;
            let output = stdout_of(&mut command, CLAUDE_INITIALIZE)?;
            claude_catalog(&output)
        }
        ChatAgent::Codex => {
            let mut command = host_script::command(alias, "exec codex app-server")?;
            let child = command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|error| error.to_string())?;
            codex_list(child)
        }
        ChatAgent::Opencode => {
            let mut command = host_script::command(
                alias,
                "opencode models --verbose 2>/dev/null || exec opencode models",
            )?;
            Ok(opencode_models(&stdout_of(&mut command, b"")?))
        }
    }
}

/// Signed out, the CLI still lists its built-in defaults, so that is checked first.
const CLAUDE_CATALOG: &str = r#"claude --setting-sources "" auth status </dev/null | grep -q '"loggedIn": *true' || exit 1
exec claude -p --input-format stream-json --output-format stream-json --verbose --tools "" --setting-sources "" --settings '{"disableAllHooks":true,"disableBundledSkills":true}' --strict-mcp-config --mcp-config '{"mcpServers":{}}' --disable-slash-commands --no-session-persistence --no-chrome"#;

// shortcut: repeats the catalog reader of `bots::claude_models`, which this change may not touch;
// share it once that module is free.
const CLAUDE_INITIALIZE: &[u8] = br#"{"type":"control_request","request_id":"lynx-models","request":{"subtype":"initialize","hooks":null}}
"#;

fn claude_catalog(output: &str) -> Result<Vec<ModelOption>, String> {
    let frame = output
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|frame| frame["response"]["request_id"] == "lynx-models")
        .ok_or("Claude Code did not provide a model catalog.")?;
    let text = |value: &Value| {
        value
            .as_str()
            .filter(|text| !text.is_empty() && !text.chars().any(char::is_control))
            .map(str::to_owned)
    };
    Ok(frame["response"]["response"]["models"]
        .as_array()
        .ok_or("Claude Code did not provide a model catalog.")?
        .iter()
        .filter_map(|model| {
            let id = text(&model["value"])
                .filter(|id| id != "default" && !id.starts_with('-') && !id.contains(' '))?;
            Some(ModelOption {
                name: text(&model["displayName"]).unwrap_or_else(|| id.clone()),
                description: text(&model["description"]),
                efforts: model["supportedEffortLevels"]
                    .as_array()
                    .map(|levels| levels.iter().filter_map(text).collect())
                    .unwrap_or_default(),
                id,
            })
        })
        .collect())
}

fn stdout_of(command: &mut Command, input: &[u8]) -> Result<String, String> {
    let output = run_bounded(command, input, TIMEOUT).map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(host_script::script_failure(
            &String::from_utf8_lossy(&output.stderr),
            &output.status.to_string(),
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Codex answers over the same protocol the conversation uses.
fn codex_list(mut child: Child) -> Result<Vec<ModelOption>, String> {
    let answer = ask_models(&mut child);
    stop(&mut child);
    Ok(codex_models(&answer?))
}

fn ask_models(child: &mut Child) -> Result<Value, String> {
    let deadline = Instant::now() + TIMEOUT;
    let mut stdin = take_input(child)?;
    let lines = lines_of(child)?;
    let mut ask = |id: u64, method: &str, params: Value| {
        send(
            &mut stdin,
            &json!({ "id": id, "method": method, "params": params }),
        )?;
        wait_for(&lines, deadline, |message| message["id"] == id)
            .map_err(|silence| silence.describe("Codex"))
    };
    let client = json!({ "name": "lynx", "version": env!("CARGO_PKG_VERSION") });
    ask(1, "initialize", json!({ "clientInfo": client }))?;
    let mut answer = ask(2, "model/list", json!({ "limit": 100 }))?;
    Ok(answer["result"]["data"].take())
}

/// Codex's default first, so an unpicked conversation starts with it.
fn codex_models(data: &Value) -> Vec<ModelOption> {
    let mut listed: Vec<&Value> = data
        .as_array()
        .into_iter()
        .flatten()
        .filter(|model| model["hidden"] != true)
        .collect();
    listed.sort_by_key(|model| model["isDefault"] != true);
    listed
        .into_iter()
        .filter_map(|model| {
            let id = model["model"].as_str()?;
            Some(ModelOption {
                id: id.to_owned(),
                name: model["displayName"].as_str().unwrap_or(id).to_owned(),
                description: model["description"].as_str().map(str::to_owned),
                efforts: model["supportedReasoningEfforts"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|effort| effort["reasoningEffort"].as_str().map(str::to_owned))
                    .collect(),
            })
        })
        .collect()
}

/// `opencode models --verbose` prints each `provider/model` id followed by its JSON; without
/// `--verbose`, and on OpenCode 2, only the ids.
fn opencode_models(output: &str) -> Vec<ModelOption> {
    let mut models = Vec::new();
    let (mut id, mut json) = ("", String::new());
    for line in output.lines() {
        if json.is_empty() && line != "{" {
            plain_model(&mut models, id);
            id = line.trim();
            continue;
        }
        json.push_str(line);
        json.push('\n');
        if line != "}" {
            continue;
        }
        if let Ok(model) = serde_json::from_str::<Value>(&json) {
            let mut efforts: Vec<String> = model["variants"]
                .as_object()
                .into_iter()
                .flat_map(|variants| variants.keys().cloned())
                .collect();
            efforts.sort_by_key(|effort| EFFORTS.iter().position(|known| known == effort));
            models.push(ModelOption {
                id: id.to_owned(),
                name: model["name"].as_str().unwrap_or(id).to_owned(),
                description: None,
                efforts,
            });
        }
        json.clear();
        id = "";
    }
    plain_model(&mut models, id);
    models
}

/// An id no JSON followed: all that is known of it.
fn plain_model(models: &mut Vec<ModelOption>, id: &str) {
    if id.contains('/') && !id.contains(char::is_whitespace) {
        models.push(ModelOption {
            id: id.to_owned(),
            name: id.to_owned(),
            description: None,
            efforts: Vec::new(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_codex_models_with_the_default_first() {
        let models = codex_models(&json!([
            { "model": "a", "displayName": "A", "supportedReasoningEfforts": [] },
            { "model": "old", "hidden": true },
            { "model": "b", "isDefault": true,
              "supportedReasoningEfforts": [{ "reasoningEffort": "low" }] },
        ]));
        let ids: Vec<_> = models.iter().map(|model| model.id.as_str()).collect();
        assert_eq!(ids, ["b", "a"]);
        assert_eq!(models[0].efforts, ["low"]);
    }

    #[test]
    fn reads_each_opencode_model_and_orders_its_efforts() {
        let models = opencode_models(
            "a/one\n{\n  \"name\": \"One\",\n  \"variants\": {\n    \"high\": {},\n    \"low\": {}\n  }\n}\nb/two\n{\n  \"variants\": {}\n}\n",
        );
        assert_eq!(models.len(), 2);
        assert_eq!(
            (models[0].id.as_str(), models[0].name.as_str()),
            ("a/one", "One")
        );
        assert_eq!(models[0].efforts, ["low", "high"]);
        assert_eq!(models[1].name, "b/two");
        assert!(models[1].efforts.is_empty());
    }

    #[test]
    fn opencode_ids_without_json_are_models_too() {
        let ids: Vec<String> = opencode_models("opencode/big-pickle\nopencode/free\n")
            .into_iter()
            .map(|model| model.id)
            .collect();
        assert_eq!(ids, ["opencode/big-pickle", "opencode/free"]);
    }
}

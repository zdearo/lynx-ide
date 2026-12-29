//! The models each chat agent offers, and the effort levels of each.

use std::process::Command;
use std::time::Duration;

use serde_json::Value;

use super::chat_sessions::ChatAgent;
use crate::bots::claude_models;
use crate::bots::model_catalog::ModelOption;
use crate::process::app_image_environment::clean_command;
use crate::process::bounded_command::run_bounded;

const TIMEOUT: Duration = Duration::from_secs(30);
/// Weakest first; the CLI's own names.
const EFFORTS: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];

pub fn list(agent: ChatAgent) -> Result<Vec<ModelOption>, String> {
    match agent {
        ChatAgent::Claude => claude_models::list().map_err(|error| error.to_string()),
        ChatAgent::Opencode => {
            let mut command = Command::new("opencode");
            clean_command(&mut command);
            command.args(["models", "--verbose"]);
            let output =
                run_bounded(&mut command, b"", TIMEOUT).map_err(|error| error.to_string())?;
            if !output.status.success() {
                return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
            }
            Ok(opencode_models(&String::from_utf8_lossy(&output.stdout)))
        }
    }
}

/// `opencode models --verbose` prints each `provider/model` id followed by its JSON.
fn opencode_models(output: &str) -> Vec<ModelOption> {
    let mut models = Vec::new();
    let (mut id, mut json) = ("", String::new());
    for line in output.lines() {
        if json.is_empty() && line != "{" {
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
    }
    models
}

#[cfg(test)]
mod tests {
    use super::*;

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
}

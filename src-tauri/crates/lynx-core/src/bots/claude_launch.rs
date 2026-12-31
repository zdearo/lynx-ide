//! What goes into the files and the prompt a bot's Claude process starts with.

use std::path::Path;

use serde_json::{Map, Value, json};

use super::base_instructions::GENERATED_UI_GUIDE;
use super::bot_folder::BotError;
use super::{bot_mcp, bot_memory, bot_topics};
use crate::agents::hook_install::gate_command;
use crate::chat::conversation_key::SessionKey;

/// Where Lynx keeps the files it hands the CLI, inside the bot's folder.
pub const RUN_DIR: &str = ".run";

/// The name of a turn's folder: letters, digits and dashes, so a label can never leave `.run/`.
pub fn folder_name(label: &str) -> String {
    let name: String = label
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if name.is_empty() {
        "turn".to_owned()
    } else {
        name
    }
}

/// A hand-edited settings file must not replace an internal server or its authorization identity.
pub fn external_servers(dir: &Path) -> Result<Map<String, Value>, BotError> {
    let mut servers = bot_mcp::servers(dir)?;
    servers
        .retain(|name, _| !matches!(name.as_str(), "lynx-actions" | super::bot_mcp::SERVER_NAME));
    Ok(servers)
}

/// The interface guide a turn gets: only a direct chat's, and nothing when the guide is blank.
pub fn guide_for(session: &SessionKey, guide: &'static str) -> Option<&'static str> {
    let guide = guide.trim();
    match session {
        SessionKey::Thread { .. } if !guide.is_empty() => Some(guide),
        _ => None,
    }
}

/// `prompt` with the interface guide, where the session gets one.
pub fn with_guide(session: &SessionKey, prompt: String) -> String {
    match guide_for(session, GENERATED_UI_GUIDE) {
        Some(guide) if !session.is_trigger_thread() => format!("{prompt}\n\n{guide}"),
        _ => prompt,
    }
}

/// What the bot remembers, as it goes in a prompt; empty when it remembers nothing.
pub fn memory_sections(bot_dir: &Path) -> String {
    [
        bot_memory::prompt_section(bot_dir),
        bot_topics::index_section(bot_dir),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join("\n\n")
}

/// The settings a run is given: the memory files it must not read, and none of the CLI's bundled
/// skills. A bot gets only the skills in its folder. `plugin-authoring` stays listed under
/// `disableBundledSkills` on CLI 2.1.310, so it is also switched off by name. With a gate, the gated
/// servers' calls ask it first: the matcher names only those servers, and the timeout is longer than the
/// relay's own waits, so a slow app is a deny from the relay, not a kill.
pub fn cli_settings_json(excludes: Vec<String>, gate: Option<(&Path, &str)>) -> Value {
    let mut settings = json!({
        "claudeMdExcludes": excludes,
        "disableBundledSkills": true,
        "skillOverrides": { "plugin-authoring": "off" },
    });
    if let Some((cli, matcher)) = gate {
        settings["hooks"] = json!({
            "PreToolUse": [{
                "matcher": matcher,
                "hooks": [{ "type": "command", "command": gate_command(cli, "claude"), "timeout": 20 }],
            }],
        });
    }
    settings
}

/// The CLI's memory files that would otherwise reach the bot: the user's, and the `CLAUDE.md` of the
/// bot's folder and of every folder above it. Excluded by path, since `--setting-sources` does not
/// cover them.
pub fn claude_md_excludes(workdir: &Path, home: &Path) -> Vec<String> {
    let mut paths = vec![home.join(".claude").join("CLAUDE.md")];
    for dir in workdir.ancestors() {
        paths.push(dir.join("CLAUDE.md"));
        paths.push(dir.join(".claude").join("CLAUDE.md"));
    }
    paths
        .into_iter()
        .map(|path| path.display().to_string())
        .collect()
}

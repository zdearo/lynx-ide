//! The MCP servers a person gives one bot. They live in the bot's folder as `mcp.json`, in the format
//! Claude Code reads (`{"mcpServers": {...}}`), and every run hands them to the CLI. They may hold
//! secrets in their environment or headers, so the file is private, and the screen lists only each
//! server's name and where it runs.

use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use specta::Type;

use super::bot_folder::BotError;
use crate::private_file;

/// The name of the bot's MCP server. Its tools are named `mcp__lynx-bot__<tool>`, apart from the
/// agents' `lynx` server, so the bot's permissions and the logs say which one a call came from.
pub const SERVER_NAME: &str = "lynx-bot";

static MUTATION: Mutex<()> = Mutex::new(());

const FILE: &str = "mcp.json";
const MAX_SERVERS: usize = 16;
const MAX_TEXT: usize = 16 * 1024;
const MAX_NAME: usize = 40;

/// How a server is reached: a command it starts, or an address it is called at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum McpKind {
    Command,
    Url,
}

/// A server as the details tab lists it. Its environment and headers stay out of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BotMcpServer {
    pub name: String,
    pub kind: McpKind,
    /// The command the server starts, or the address it is called at.
    pub target: String,
}

/// The bot's servers as the CLI reads them, keyed by name, with their secrets.
pub fn servers(bot_dir: &Path) -> Result<Map<String, Value>, BotError> {
    read(bot_dir)
}

/// The bot's servers by name, for the details tab.
pub fn list(bot_dir: &Path) -> Result<Vec<BotMcpServer>, BotError> {
    Ok(list_entries(&read(bot_dir)?))
}

fn list_entries(entries: &Map<String, Value>) -> Vec<BotMcpServer> {
    let mut listed: Vec<BotMcpServer> = entries
        .iter()
        .map(|(name, entry)| {
            let (kind, target) = entry
                .as_object()
                .and_then(transport)
                .unwrap_or((McpKind::Command, String::new()));
            BotMcpServer {
                name: name.clone(),
                kind,
                target: public_target(kind, &target),
            }
        })
        .collect();
    listed.sort_by(|a, b| a.name.cmp(&b.name));
    listed
}

/// Adds the servers in `text`, a `{"mcpServers": {...}}` config. A server with a name the bot has
/// already is replaced. Returns the bot's servers after the change. No IPC command calls this
/// since installs go through the digest review; test fixtures still seed bots with it.
#[allow(dead_code)]
pub fn add(bot_dir: &Path, text: &str) -> Result<Vec<BotMcpServer>, BotError> {
    let incoming = parse(text)?;
    let _guard = MUTATION.lock().unwrap_or_else(PoisonError::into_inner);
    write_reviewed(bot_dir, &incoming, None)
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BotMcpReview {
    pub servers: Vec<BotMcpServer>,
    pub replacing: Vec<String>,
    pub digest: String,
}

/// Review an import without ever exposing its arguments, headers or credentials.
pub fn review(bot_dir: &Path, text: &str) -> Result<BotMcpReview, BotError> {
    let incoming = parse(text)?;
    let current = read(bot_dir)?;
    review_entries(&current, &incoming)
}

pub fn add_reviewed(
    bot_dir: &Path,
    text: &str,
    expected: &str,
) -> Result<Vec<BotMcpServer>, BotError> {
    let incoming = parse(text)?;
    let _guard = MUTATION.lock().unwrap_or_else(PoisonError::into_inner);
    write_reviewed(bot_dir, &incoming, Some(expected))
}

fn write_reviewed(
    bot_dir: &Path,
    incoming: &Map<String, Value>,
    expected: Option<&str>,
) -> Result<Vec<BotMcpServer>, BotError> {
    let mut current = read(bot_dir)?;
    let reviewed = review_entries(&current, incoming)?;
    if expected.is_some_and(|expected| reviewed.digest != expected) {
        return Err(BotError::InvalidMcp(
            "this config changed after review; review it again before saving".into(),
        ));
    }
    current.extend(incoming.clone());
    write(bot_dir, &current)?;
    Ok(list_entries(&current))
}

fn review_entries(
    current: &Map<String, Value>,
    incoming: &Map<String, Value>,
) -> Result<BotMcpReview, BotError> {
    use sha2::{Digest, Sha256};

    let added = incoming
        .keys()
        .filter(|name| !current.contains_key(*name))
        .count();
    if current.len() + added > MAX_SERVERS {
        return Err(BotError::InvalidMcp(format!(
            "a bot can have up to {MAX_SERVERS} servers"
        )));
    }
    let originals: Map<String, Value> = incoming
        .keys()
        .filter_map(|name| current.get(name).map(|value| (name.clone(), value.clone())))
        .collect();
    let fingerprint = serde_json::to_vec(&(incoming, &originals)).map_err(std::io::Error::other)?;
    let replacing = originals
        .iter()
        .filter(|(name, entry)| incoming.get(*name) != Some(*entry))
        .map(|(name, _)| name.clone())
        .collect();
    Ok(BotMcpReview {
        servers: list_entries(incoming),
        replacing,
        digest: format!("{:x}", Sha256::digest(fingerprint)),
    })
}

fn parse(text: &str) -> Result<Map<String, Value>, BotError> {
    if text.len() > MAX_TEXT {
        return Err(BotError::InvalidMcp(
            "the config is longer than 16 KB".to_owned(),
        ));
    }
    let config: Value = serde_json::from_str(text)
        .map_err(|_| BotError::InvalidMcp("it is not valid JSON".to_owned()))?;
    let incoming = config
        .get("mcpServers")
        .and_then(Value::as_object)
        .ok_or_else(|| BotError::InvalidMcp("it needs an \"mcpServers\" object".to_owned()))?;
    if incoming.is_empty() {
        return Err(BotError::InvalidMcp("it has no server in it".to_owned()));
    }
    for (name, entry) in incoming {
        check(name, entry)?;
    }
    Ok(incoming.clone())
}

fn public_target(kind: McpKind, target: &str) -> String {
    if kind != McpKind::Url {
        return target.to_owned();
    }
    let Ok(mut address) = url::Url::parse(target) else {
        return String::new();
    };
    // Credentials may be embedded in a URL's user info, query, path or fragment. Show the
    // endpoint's origin, and retain the real address only in the private MCP configuration.
    let _ = address.set_username("");
    let _ = address.set_password(None);
    address.set_path("");
    address.set_query(None);
    address.set_fragment(None);
    address.as_str().trim_end_matches('/').to_owned()
}

/// Checks an addition that cannot silently replace a connection the person set up.
pub fn check_addition(bot_dir: &Path, name: &str, entry: &Value) -> Result<(), BotError> {
    check(name, entry)?;
    let all = read(bot_dir)?;
    if let Some(known) = all.get(name) {
        if known != entry {
            return Err(BotError::InvalidMcp(format!(
                "{name}: that name is already in use"
            )));
        }
    } else if all.len() >= MAX_SERVERS {
        return Err(BotError::InvalidMcp(format!(
            "a bot can have up to {MAX_SERVERS} servers"
        )));
    }
    Ok(())
}

pub fn add_proposed(bot_dir: &Path, name: &str, entry: &Value) -> Result<(), BotError> {
    let _guard = MUTATION.lock().unwrap_or_else(PoisonError::into_inner);
    check_addition(bot_dir, name, entry)?;
    let mut all = read(bot_dir)?;
    all.insert(name.into(), entry.clone());
    write(bot_dir, &all)
}

/// Removes a server from the bot. Returns the bot's servers after the removal.
pub fn remove(bot_dir: &Path, name: &str) -> Result<Vec<BotMcpServer>, BotError> {
    let _guard = MUTATION.lock().unwrap_or_else(PoisonError::into_inner);
    let mut all = read(bot_dir)?;
    if all.remove(name).is_none() {
        return Err(BotError::UnknownMcp);
    }
    write(bot_dir, &all)?;
    list(bot_dir)
}

/// The servers in the file. A missing file has none; one that is not a config is refused, so a run
/// does not start without the servers the person meant it to have.
fn read(bot_dir: &Path) -> Result<Map<String, Value>, BotError> {
    let text = match fs::read_to_string(bot_dir.join(FILE)) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Map::new()),
        Err(error) => return Err(error.into()),
    };
    let config: Value = serde_json::from_str(&text)
        .map_err(|_| BotError::InvalidMcp("the bot's mcp.json is not valid JSON".to_owned()))?;
    Ok(config
        .get("mcpServers")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default())
}

fn write(bot_dir: &Path, servers: &Map<String, Value>) -> Result<(), BotError> {
    let text = serde_json::to_string_pretty(&json!({ "mcpServers": servers }))
        .map_err(std::io::Error::other)?;
    private_file::write(&bot_dir.join(FILE), text.as_bytes())?;
    Ok(())
}

/// Where a server is reached, for a screen: the command it starts, or its address. Its arguments,
/// headers and environment stay out, so a connection can be shown without its secrets.
pub fn target_of(entry: &Value) -> Option<String> {
    transport(entry.as_object()?).map(|(kind, target)| public_target(kind, &target))
}

/// A server's kind and where it is reached, from the fields it has. `type` defaults to `http` when
/// there is a `url`, and to `stdio` otherwise, as Claude Code reads it.
fn transport(entry: &Map<String, Value>) -> Option<(McpKind, String)> {
    let default = if entry.contains_key("url") {
        "http"
    } else {
        "stdio"
    };
    match entry.get("type").and_then(Value::as_str).unwrap_or(default) {
        "stdio" => Some((McpKind::Command, entry.get("command")?.as_str()?.to_owned())),
        "http" | "sse" => Some((McpKind::Url, entry.get("url")?.as_str()?.to_owned())),
        _ => None,
    }
}

/// Refuses a server Lynx cannot run: one that takes the name of Lynx's own server, a name that is
/// not lowercase letters, digits and dashes, or a shape Claude Code would not read.
fn check(name: &str, entry: &Value) -> Result<(), BotError> {
    let refused = |why: &str| BotError::InvalidMcp(format!("{name}: {why}"));
    if name == SERVER_NAME || name == "lynx-actions" {
        return Err(refused("that name is Lynx's own server"));
    }
    if !valid_name(name) {
        return Err(refused(
            "the name needs lowercase letters, digits and dashes",
        ));
    }
    let object = entry
        .as_object()
        .ok_or_else(|| refused("it must be an object"))?;
    let declared = object.get("type").and_then(Value::as_str);
    if !matches!(declared, None | Some("stdio" | "http" | "sse")) {
        return Err(refused("its type is stdio, http or sse"));
    }
    match transport(object) {
        Some((McpKind::Command, command)) if command.trim().is_empty() => {
            return Err(refused("its command is empty"));
        }
        Some((McpKind::Url, url))
            if !(url.starts_with("https://") || url.starts_with("http://")) =>
        {
            return Err(refused("its url must start with http:// or https://"));
        }
        Some(_) => {}
        None => return Err(refused("it needs a command, or a url for http or sse")),
    }
    for key in ["args", "env", "headers"] {
        if !is_text(object.get(key)) {
            return Err(refused(&format!("{key} must hold text only")));
        }
    }
    Ok(())
}

/// Absent, or a list or an object of text only.
fn is_text(value: Option<&Value>) -> bool {
    match value {
        None => true,
        Some(Value::Array(items)) => items.iter().all(Value::is_string),
        Some(Value::Object(map)) => map.values().all(Value::is_string),
        Some(_) => false,
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= MAX_NAME
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bot_folder() -> tempfile::TempDir {
        tempfile::tempdir().expect("temp dir")
    }

    const CONFIG: &str = r#"{"mcpServers": {
        "github": {"command": "npx", "args": ["-y", "@mcp/github"], "env": {"GITHUB_TOKEN": "segredo"}},
        "docs": {"type": "http", "url": "https://docs.example.com/mcp", "headers": {"Authorization": "Bearer segredo"}}
    }}"#;

    #[test]
    fn the_servers_are_listed_without_their_secrets_and_kept_for_the_run() {
        let dir = bot_folder();

        let listed = add(dir.path(), CONFIG).expect("added");

        assert_eq!(
            listed,
            vec![
                BotMcpServer {
                    name: "docs".to_owned(),
                    kind: McpKind::Url,
                    target: "https://docs.example.com".to_owned(),
                },
                BotMcpServer {
                    name: "github".to_owned(),
                    kind: McpKind::Command,
                    target: "npx".to_owned(),
                },
            ]
        );
        assert!(
            !serde_json::to_string(&listed)
                .expect("json")
                .contains("segredo")
        );
        let run = servers(dir.path()).expect("read");
        assert_eq!(run["github"]["env"]["GITHUB_TOKEN"], "segredo");
    }

    #[test]
    fn review_never_writes_or_displays_secret_url_parts_and_the_digest_pins_the_install() {
        let dir = bot_folder();
        let config = r#"{"mcpServers":{"api":{"url":"https://u:pw@example.net/secret-path?k=secret-key#hidden","headers":{"x-key":"secret-header"}}}}"#;
        let reviewed = review(dir.path(), config).expect("review");
        assert_eq!(reviewed.servers[0].target, "https://example.net");
        assert!(!dir.path().join(FILE).exists());
        let serialized = serde_json::to_string(&reviewed).expect("json");
        for sensitive in [
            "secret-path",
            "secret-key",
            "secret-header",
            "u:pw",
            "#hidden",
        ] {
            assert!(!serialized.contains(sensitive));
        }
        let changed = config.replace("secret-key", "new-key");
        assert!(add_reviewed(dir.path(), &changed, &reviewed.digest).is_err());
        assert!(!dir.path().join(FILE).exists());
        add_reviewed(dir.path(), config, &reviewed.digest).expect("install");
        assert_eq!(
            target_of(&servers(dir.path()).expect("servers")["api"]).as_deref(),
            Some("https://example.net")
        );
    }

    #[test]
    fn an_overlapping_edit_invalidates_a_review_that_would_replace_it() {
        let dir = bot_folder();
        let first = r#"{"mcpServers":{"api":{"command":"first"}}}"#;
        let second = r#"{"mcpServers":{"api":{"command":"second"}}}"#;
        let requested = r#"{"mcpServers":{"api":{"command":"requested"}}}"#;
        add(dir.path(), first).expect("initial");
        let reviewed = review(dir.path(), requested).expect("review");
        assert_eq!(reviewed.replacing, ["api"]);
        add(dir.path(), second).expect("other update");
        assert!(add_reviewed(dir.path(), requested, &reviewed.digest).is_err());
        assert_eq!(list(dir.path()).expect("list")[0].target, "second");
    }

    #[cfg(unix)]
    #[test]
    fn the_file_is_readable_only_by_its_owner() {
        use std::os::unix::fs::PermissionsExt;

        let dir = bot_folder();
        add(dir.path(), CONFIG).expect("added");

        let mode = fs::metadata(dir.path().join(FILE))
            .expect("file")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn a_name_that_is_lynxs_own_or_not_a_plain_name_is_refused() {
        let dir = bot_folder();
        for name in ["lynx-bot", "lynx-actions", "GitHub", "dois nomes", ""] {
            let config = format!(r#"{{"mcpServers": {{"{name}": {{"command": "x"}}}}}}"#);
            assert!(
                matches!(add(dir.path(), &config), Err(BotError::InvalidMcp(_))),
                "{name:?} is refused"
            );
        }
        assert!(list(dir.path()).expect("list").is_empty());
    }

    #[test]
    fn a_server_needs_a_command_or_an_http_address_and_text_arguments() {
        let dir = bot_folder();
        for entry in [
            r#"{}"#,
            r#"{"command": ""}"#,
            r#"{"type": "http", "url": "ftp://x"}"#,
            r#"{"type": "ws", "url": "https://x"}"#,
            r#"{"command": "npx", "args": "tudo numa string"}"#,
            r#"{"command": "npx", "env": {"N": 1}}"#,
        ] {
            let config = format!(r#"{{"mcpServers": {{"srv": {entry}}}}}"#);
            assert!(
                matches!(add(dir.path(), &config), Err(BotError::InvalidMcp(_))),
                "{entry} is refused"
            );
        }
    }

    #[test]
    fn text_that_is_not_a_config_is_refused_and_the_file_is_left_alone() {
        let dir = bot_folder();
        add(dir.path(), CONFIG).expect("added");

        for text in ["não é json", r#"{"outro": {}}"#, r#"{"mcpServers": {}}"#] {
            assert!(matches!(
                add(dir.path(), text),
                Err(BotError::InvalidMcp(_))
            ));
        }
        assert_eq!(list(dir.path()).expect("list").len(), 2);
    }

    #[test]
    fn a_server_with_the_same_name_is_replaced_and_too_many_are_refused() {
        let dir = bot_folder();
        add(dir.path(), CONFIG).expect("added");
        let replaced = add(
            dir.path(),
            r#"{"mcpServers": {"github": {"command": "outro"}}}"#,
        )
        .expect("replaced");
        assert_eq!(replaced.len(), 2);
        assert_eq!(replaced[1].target, "outro");

        let many: Vec<String> = (0..MAX_SERVERS)
            .map(|index| format!(r#""s{index}": {{"command": "x"}}"#))
            .collect();
        let config = format!(r#"{{"mcpServers": {{{}}}}}"#, many.join(","));
        assert!(matches!(
            add(dir.path(), &config),
            Err(BotError::InvalidMcp(_))
        ));
    }

    #[test]
    fn a_server_is_removed_by_name_and_an_unknown_one_is_refused() {
        let dir = bot_folder();
        add(dir.path(), CONFIG).expect("added");

        assert!(matches!(
            remove(dir.path(), "nao-existe"),
            Err(BotError::UnknownMcp)
        ));
        let left = remove(dir.path(), "docs").expect("removed");
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].name, "github");
    }
}

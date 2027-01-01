//! What a bot on Codex or OpenCode is started with: a configuration of its own inside its folder, so
//! the person's instructions, skills and MCP servers stay out.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs, io};

use serde_json::{Map, Value, json};
use toml_edit::{Array, DocumentMut, InlineTable, Item, Table, value};

use super::mcp_policy::{Policy, Protection};
use crate::chat::chat_sessions::program;
use crate::chat::opencode_environment;
use crate::private_file;

/// Codex's home of a bot: its settings, and the threads it resumes.
pub const CODEX_HOME: &str = ".codex-home";
/// OpenCode's configuration folder of a bot. Its `AGENTS.md` takes the place of the person's.
pub const OPENCODE_DIR: &str = ".opencode-config";
/// Where Codex looks for the skills of the folder it runs in.
pub const AGENTS_DIR: &str = ".agents";
const AGENT: &str = "bot";

pub struct Engine<'a> {
    pub bot_dir: &'a Path,
    /// The person's home.
    pub home: &'a Path,
    /// Holds the whole system prompt.
    pub prompt_file: &'a Path,
    pub model: Option<&'a str>,
    /// The bot's MCP servers, as Claude reads them.
    pub servers: &'a Map<String, Value>,
    pub policy: Option<&'a Policy>,
    /// Commands that ask first, as `Bash(<words>*)`.
    pub irreversible: &'a [&'a str],
    /// Files whose reading asks first, as `Read(<glob>)`.
    pub secret_reads: &'a [&'a str],
}

/// `codex app-server` and what identifies its configuration.
pub fn codex(engine: &Engine) -> io::Result<(Command, String)> {
    let codex_home = engine.bot_dir.join(CODEX_HOME);
    fs::create_dir_all(codex_home.join("rules"))?;
    link_login(&person_codex_home(engine.home), &codex_home)?;
    link_skills(engine.bot_dir)?;
    let config = codex_config(
        engine,
        &skills_in(&engine.home.join(".agents").join("skills")),
    );
    // The servers' secrets are in it: only the owner can read it.
    private_file::write(&codex_home.join("config.toml"), config.as_bytes())?;
    let rules: String = engine
        .irreversible
        .iter()
        .map(|rule| {
            format!(
                "prefix_rule(pattern={}, decision=\"prompt\")\n",
                words(rule)
            )
        })
        .collect();
    fs::write(codex_home.join("rules").join("lynx.rules"), &rules)?;
    // shortcut: an npm-installed `codex.cmd` is not found on Windows.
    let mut command = program("codex");
    command.arg("app-server").env("CODEX_HOME", &codex_home);
    Ok((command, format!("{config}{rules}")))
}

/// `opencode acp` and what identifies its configuration.
pub fn opencode(engine: &Engine) -> io::Result<(Command, String)> {
    let dir = engine.bot_dir.join(OPENCODE_DIR);
    fs::create_dir_all(&dir)?;
    // Not empty, or OpenCode falls back to the person's memory file.
    fs::write(dir.join("AGENTS.md"), "# Lynx bot\n")?;
    let skills = skills_in(&engine.bot_dir.join(".claude").join("skills"));
    let config = opencode_config(engine, &skills, &person_mcp_names(engine.home)).to_string();
    // shortcut: the person's OpenCode plugins and custom tools still load.
    let mut command = program("opencode");
    command
        .arg("acp")
        .env(opencode_environment::VARIABLE, &config)
        .env("OPENCODE_CONFIG_DIR", &dir)
        .env("OPENCODE_DISABLE_PROJECT_CONFIG", "1");
    Ok((command, config))
}

fn codex_config(engine: &Engine, person_skills: &[PathBuf]) -> String {
    let mut document = DocumentMut::new();
    document["project_doc_max_bytes"] = value(0);
    // With `never`, Codex refuses what a rule would ask about instead of asking.
    document["approval_policy"] = value("on-request");
    document["sandbox_mode"] = value("danger-full-access");
    let off = |keys: &[&str]| {
        let mut table = Table::new();
        for key in keys {
            table[*key] = value(false);
        }
        Item::Table(table)
    };
    // Delegating is Lynx's job.
    document["features"] = off(&["multi_agent", "multi_agent_v2"]);
    document["agents"] = off(&["enabled"]);
    let mut shell = Table::new();
    // The bot's keys and Lynx's own variables have to reach its shell.
    shell["inherit"] = value("all");
    shell["ignore_default_excludes"] = value(true);
    document["shell_environment_policy"] = Item::Table(shell);

    let mut skills = Table::new();
    skills.set_implicit(true);
    skills["bundled"] = off(&["enabled"]);
    let mut disabled = toml_edit::ArrayOfTables::new();
    for skill in person_skills {
        let mut entry = Table::new();
        entry["path"] = value(skill.join("SKILL.md").to_string_lossy().into_owned());
        entry["enabled"] = value(false);
        disabled.push(entry);
    }
    skills["config"] = Item::ArrayOfTables(disabled);
    document["skills"] = Item::Table(skills);

    let mut servers = Table::new();
    servers.set_implicit(true);
    for (name, entry) in engine.servers {
        let mut server = Table::new();
        for (from, to) in [("command", "command"), ("url", "url")] {
            if let Some(text) = entry[from].as_str() {
                server[to] = value(text);
            }
        }
        if let Some(args) = entry["args"].as_array() {
            server["args"] = value(args.iter().filter_map(Value::as_str).collect::<Array>());
        }
        for (from, to) in [("env", "env"), ("headers", "http_headers")] {
            if let Some(pairs) = entry[from].as_object() {
                let pairs: InlineTable = pairs
                    .iter()
                    .filter_map(|(key, text)| Some((key.as_str(), text.as_str()?)))
                    .collect();
                server[to] = value(pairs);
            }
        }
        match engine.policy.map(|policy| policy.protection(name)) {
            Some(Protection::All) => server["default_tools_approval_mode"] = value("prompt"),
            Some(Protection::Tools(tools)) => {
                server["default_tools_approval_mode"] = value("approve");
                let mut asks = Table::new();
                asks.set_implicit(true);
                for tool in tools {
                    let mut ask = Table::new();
                    ask["approval_mode"] = value("prompt");
                    asks[tool.as_str()] = Item::Table(ask);
                }
                server["tools"] = Item::Table(asks);
            }
            Some(Protection::Trusted) | None => {
                server["default_tools_approval_mode"] = value("approve");
            }
        }
        servers[name.as_str()] = Item::Table(server);
    }
    document["mcp_servers"] = Item::Table(servers);
    document.to_string()
}

fn opencode_config(engine: &Engine, skills: &[PathBuf], person_mcp: &[String]) -> Value {
    let mut agent = json!({
        "mode": "primary",
        "prompt": format!("{{file:{}}}", engine.prompt_file.display()),
    });
    if let Some(model) = engine.model {
        agent["model"] = model.into();
    }
    let mut mcp: Map<String, Value> = person_mcp
        .iter()
        .map(|name| (name.clone(), json!({ "enabled": false })))
        .collect();
    for (name, entry) in engine.servers {
        let server = if let Some(url) = entry["url"].as_str() {
            json!({ "type": "remote", "url": url, "headers": entry.get("headers").cloned().unwrap_or_else(|| json!({})), "enabled": true })
        } else {
            let line: Vec<&Value> = std::iter::once(&entry["command"])
                .chain(entry["args"].as_array().into_iter().flatten())
                .collect();
            json!({ "type": "local", "command": line, "environment": entry.get("env").cloned().unwrap_or_else(|| json!({})), "enabled": true })
        };
        mcp.insert(name.clone(), server);
    }
    // The last rule that matches wins, so the general one comes first.
    let asking = |patterns: Vec<String>| {
        let mut rules = Map::from_iter([("*".to_owned(), json!("allow"))]);
        rules.extend(patterns.into_iter().map(|pattern| (pattern, json!("ask"))));
        Value::Object(rules)
    };
    let commands = engine.irreversible.iter().map(|rule| {
        rule.trim_start_matches("Bash(")
            .trim_end_matches(')')
            .to_owned()
    });
    let reads = engine.secret_reads.iter().map(|rule| {
        let glob = rule.trim_start_matches("Read(").trim_end_matches(')');
        format!("*{}", glob.trim_start_matches("**/"))
    });
    let mut skill = Map::from_iter([("*".to_owned(), json!("deny"))]);
    skill.extend(skills.iter().filter_map(|folder| {
        let name = folder.file_name()?.to_str()?;
        Some((name.to_owned(), json!("allow")))
    }));
    let mut permission = Map::from_iter([
        ("edit".to_owned(), json!("allow")),
        ("webfetch".to_owned(), json!("allow")),
        ("external_directory".to_owned(), json!("allow")),
        ("bash".to_owned(), asking(commands.collect())),
        ("read".to_owned(), asking(reads.collect())),
        ("skill".to_owned(), Value::Object(skill)),
        // Delegating is Lynx's job, and a question over ACP would hang the turn.
        ("task".to_owned(), json!("deny")),
        ("question".to_owned(), json!("deny")),
    ]);
    for name in engine.servers.keys() {
        match engine.policy.map(|policy| policy.protection(name)) {
            Some(Protection::All) => {
                permission.insert(format!("{name}_*"), json!("ask"));
            }
            Some(Protection::Tools(tools)) => {
                for tool in tools {
                    permission.insert(format!("{name}_{tool}"), json!("ask"));
                }
            }
            Some(Protection::Trusted) | None => {}
        }
    }
    json!({
        "default_agent": AGENT,
        "agent": { AGENT: agent },
        "mcp": mcp,
        "permission": permission,
    })
}

/// `Bash(git push*)` as the words Codex matches a command's start with: `["git","push"]`.
fn words(rule: &str) -> String {
    let command = rule
        .trim_start_matches("Bash(")
        .trim_end_matches(')')
        .trim_end_matches('*');
    json!(command.split_whitespace().collect::<Vec<_>>()).to_string()
}

/// The folders of `skills` that hold one.
fn skills_in(skills: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(skills)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|folder| folder.join("SKILL.md").is_file())
        .collect();
    found.sort();
    found
}

fn person_codex_home(home: &Path) -> PathBuf {
    env::var_os("CODEX_HOME")
        .filter(|folder| !folder.is_empty())
        .map_or_else(|| home.join(".codex"), PathBuf::from)
}

/// The names of the MCP servers of the person's OpenCode settings, to switch them off.
/// shortcut: comments are only dropped on lines of their own; a file that does not parse is skipped.
fn person_mcp_names(home: &Path) -> Vec<String> {
    let folder = env::var_os("XDG_CONFIG_HOME")
        .filter(|folder| !folder.is_empty())
        .map_or_else(|| home.join(".config"), PathBuf::from)
        .join("opencode");
    ["config.json", "opencode.json", "opencode.jsonc"]
        .iter()
        .filter_map(|file| fs::read_to_string(folder.join(file)).ok())
        .filter_map(|text| {
            let code: Vec<&str> = text
                .lines()
                .filter(|line| !line.trim_start().starts_with("//"))
                .collect();
            serde_json::from_str::<Value>(&code.join("\n"))
                .inspect_err(|error| log::warn!("could not read OpenCode's settings: {error}"))
                .ok()
        })
        .filter_map(|config| {
            let servers = config["mcp"].as_object()?;
            Some(servers.keys().cloned().collect::<Vec<_>>())
        })
        .flatten()
        .collect()
}

/// The bot signs in with the person's Codex login, by a link: Lynx never reads the file.
fn link_login(person: &Path, codex_home: &Path) -> io::Result<()> {
    let (from, to) = (person.join("auth.json"), codex_home.join("auth.json"));
    if !from.exists() || fs::read_link(&to).is_ok_and(|target| target == from) {
        return Ok(());
    }
    match fs::remove_file(&to) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    #[cfg(unix)]
    return std::os::unix::fs::symlink(&from, &to);
    // shortcut: a hard link, remade on every launch; not tried on Windows.
    #[cfg(not(unix))]
    fs::hard_link(&from, &to)
}

/// `.agents/skills` shows Codex the skills the bot keeps in `.claude/skills`.
#[cfg(unix)]
fn link_skills(bot_dir: &Path) -> io::Result<()> {
    let folder = bot_dir.join(AGENTS_DIR);
    let link = folder.join("skills");
    if link.symlink_metadata().is_ok() {
        return Ok(());
    }
    fs::create_dir_all(&folder)?;
    std::os::unix::fs::symlink(Path::new("..").join(".claude").join("skills"), link)
}

/// shortcut: Windows needs a privilege to link a folder, so each launch copies the skills.
#[cfg(not(unix))]
fn link_skills(bot_dir: &Path) -> io::Result<()> {
    fn copy(from: &Path, to: &Path) -> io::Result<()> {
        fs::create_dir_all(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                copy(&entry.path(), &to.join(entry.file_name()))?;
            } else if kind.is_file() {
                fs::copy(entry.path(), to.join(entry.file_name()))?;
            }
        }
        Ok(())
    }
    let (from, to) = (
        bot_dir.join(".claude").join("skills"),
        bot_dir.join(AGENTS_DIR).join("skills"),
    );
    match fs::remove_dir_all(&to) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    if from.is_dir() {
        copy(&from, &to)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: [&str; 2] = ["Bash(rm *)", "Bash(git push*)"];
    const READS: [&str; 1] = ["Read(**/.env)"];

    fn engine<'a>(
        dir: &'a Path,
        servers: &'a Map<String, Value>,
        policy: &'a Policy,
    ) -> Engine<'a> {
        Engine {
            bot_dir: dir,
            home: dir,
            prompt_file: Path::new("/bot/prompt.txt"),
            model: Some("opencode/free"),
            servers,
            policy: Some(policy),
            irreversible: &RULES,
            secret_reads: &READS,
        }
    }

    fn fixture() -> (Map<String, Value>, Policy) {
        let servers = json!({
            "mail": { "command": "mailer", "args": ["-q"], "env": { "KEY": "a\"b" } },
            "web": { "url": "https://example.test", "headers": { "A": "1" } },
        });
        let policy = Policy::Rules(
            [
                (
                    "mail".to_owned(),
                    Protection::tools(&["send"]).expect("rule"),
                ),
                ("web".to_owned(), Protection::All),
            ]
            .into(),
        );
        (servers.as_object().cloned().expect("object"), policy)
    }

    #[test]
    fn codex_asks_before_protected_tools_and_ignores_the_persons_skills() {
        let (servers, policy) = fixture();
        let text = codex_config(
            &engine(Path::new("/bot"), &servers, &policy),
            &[PathBuf::from("/home/me/.agents/skills/x")],
        );
        let config: DocumentMut = text.parse().expect("toml");
        assert_eq!(config["approval_policy"].as_str(), Some("on-request"));
        assert_eq!(
            config["skills"]["bundled"]["enabled"].as_bool(),
            Some(false)
        );
        let off = config["skills"]["config"]
            .as_array_of_tables()
            .expect("off");
        assert_eq!(off.len(), 1);
        let mail = &config["mcp_servers"]["mail"];
        assert_eq!(mail["env"]["KEY"].as_str(), Some("a\"b"));
        assert_eq!(
            mail["tools"]["send"]["approval_mode"].as_str(),
            Some("prompt")
        );
        assert_eq!(
            config["mcp_servers"]["web"]["default_tools_approval_mode"].as_str(),
            Some("prompt")
        );
        assert_eq!(words("Bash(git push*)"), r#"["git","push"]"#);
    }

    #[test]
    fn opencode_allows_only_the_bots_skills_and_switches_the_persons_servers_off() {
        let (servers, policy) = fixture();
        let config = opencode_config(
            &engine(Path::new("/bot"), &servers, &policy),
            &[PathBuf::from("/bot/.claude/skills/pirate")],
            &["theirs".to_owned()],
        );
        assert_eq!(config["agent"]["bot"]["prompt"], "{file:/bot/prompt.txt}");
        assert_eq!(config["mcp"]["theirs"], json!({ "enabled": false }));
        assert_eq!(config["mcp"]["mail"]["command"], json!(["mailer", "-q"]));
        assert_eq!(
            config["permission"]["skill"],
            json!({ "*": "deny", "pirate": "allow" })
        );
        assert_eq!(config["permission"]["bash"]["git push*"], "ask");
        assert_eq!(config["permission"]["read"]["*.env"], "ask");
        assert_eq!(config["permission"]["mail_send"], "ask");
        assert_eq!(config["permission"]["web_*"], "ask");
    }
}

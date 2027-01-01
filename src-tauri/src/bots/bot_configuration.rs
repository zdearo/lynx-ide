//! Configuration proposals made by a bot and applied only through the native approval command.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use specta::Type;

use super::bot_folder::{self, BotError, BotFace, BotProfile, BotSetup, NewBot};
use super::{bot_mcp, bot_skills, command_permissions};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(tag = "operation", rename_all = "camelCase", deny_unknown_fields)]
pub enum ConfigurationChange {
    UpdateInstructions {
        instructions: String,
    },
    AddSkill {
        path: String,
        #[serde(default)]
        name: String,
        #[serde(default)]
        digest: String,
    },
    AddMcpUrl {
        name: String,
        url: String,
    },
    AddMcpCommand {
        name: String,
        command: String,
        #[serde(default)]
        args: Vec<String>,
    },
    CreateBot {
        name: String,
        instructions: String,
    },
    /// Another bot's change, which only the bot that comes with Lynx proposes.
    ForBot {
        bot: String,
        change: Box<ConfigurationChange>,
    },
    UpdateProfile {
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        model: Option<String>,
        #[serde(default)]
        face: Option<Box<BotFace>>,
    },
    UpdateSkill {
        name: String,
        description: String,
        body: String,
    },
    RemoveSkill {
        name: String,
    },
    /// Applied by the app, which has the conversations and processes to remove with it.
    DeleteBot {},
    /// Applied by the app, which holds the settings.
    SetSetting {
        key: String,
        value: String,
    },
}

/// The preferences a bot may propose. Nothing about permissions, accounts or what a bot may do.
const SETTINGS: [&str; 12] = [
    "terminal.fontSize",
    "terminal.fontFamily",
    "terminal.scrollback",
    "terminal.colorScheme",
    "terminal.copyOnSelect",
    "notifications.onDone",
    "notifications.onNeedsYou",
    "notifications.onUpdate",
    "usage.visible",
    "usage.display",
    "usage.layout",
    "git.commitMessageStyle",
];

/// Writes a skill from its parts, under the same checks as one the person picks.
pub(super) fn write_skill(
    bot_dir: &Path,
    name: &str,
    description: &str,
    body: &str,
    replace: bool,
) -> Result<(), BotError> {
    if !bot_skills::valid_name(name) {
        return Err(invalid(
            "a skill name has lowercase letters, digits and hyphens",
        ));
    }
    let description = description.split_whitespace().collect::<Vec<_>>().join(" ");
    let staging = tempfile::tempdir()?;
    let source = staging.path().join(name);
    fs::create_dir(&source)?;
    fs::write(
        source.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: {description}\n---\n\n{body}\n"),
    )?;
    // Checked whole before the one it replaces goes.
    bot_skills::proposal(&source)?;
    if replace {
        bot_skills::remove(bot_dir, name)?;
    }
    bot_skills::add(bot_dir, &source)?;
    Ok(())
}

impl ConfigurationChange {
    /// Checks the request and returns what the card shows. Nothing is written: a skill is only staged.
    pub(super) fn prepare(&mut self, bots_dir: &Path, id: &str) -> Result<Vec<String>, BotError> {
        if let Self::ForBot { bot, change } = self {
            only_lynx(id)?;
            let mut shown = change.prepare(bots_dir, bot)?;
            let name = bot_folder::detail(bots_dir, bot)?.name;
            shown.insert(0, format!("Bot: {name}"));
            return Ok(shown);
        }
        let bot_dir = bot_folder::folder_of(bots_dir, id)?;
        self.validate(bots_dir, &bot_dir)?;
        if let Self::AddSkill { path, name, digest } = self {
            let proposal = bot_skills::proposal(Path::new(path))?;
            *name = proposal.name;
            *digest = proposal.digest;
            let mut shown = self.preview();
            shown.push(files_line(&proposal.files));
            return Ok(shown);
        }
        Ok(self.preview())
    }

    pub(super) fn apply(
        &self,
        bots_dir: &Path,
        id: &str,
        request: &str,
    ) -> Result<String, BotError> {
        if let Self::ForBot { bot, change } = self {
            only_lynx(id)?;
            return change.apply(bots_dir, bot, request);
        }
        let bot_dir = bot_folder::folder_of(bots_dir, id)?;
        self.validate(bots_dir, &bot_dir)?;
        let note = match self {
            Self::UpdateInstructions { instructions } => {
                bot_folder::update_instructions(bots_dir, id, instructions)?;
                "Suas novas instruções foram salvas.".to_owned()
            }
            Self::AddSkill { path, name, digest } => {
                bot_skills::install_proposal(&bot_dir, Path::new(path), name, digest)?;
                format!("A skill {name} foi instalada neste bot.")
            }
            Self::AddMcpUrl { name, .. } | Self::AddMcpCommand { name, .. } => {
                let (_, entry) = self.mcp_entry().ok_or(BotError::UnknownRequest)?;
                bot_mcp::add_proposed(&bot_dir, name, &entry)?;
                format!("O servidor MCP {name} foi adicionado a este bot.")
            }
            Self::UpdateProfile {
                name,
                title,
                model,
                face,
            } => {
                let detail = bot_folder::detail(bots_dir, id)?;
                let mut face = face.as_deref().cloned();
                if let Some(face) = &mut face {
                    let home = bots_dir.parent().unwrap_or(bots_dir);
                    lynx_core::bots::avatar_library::carry(home, face);
                }
                bot_folder::update_profile(
                    bots_dir,
                    id,
                    BotProfile {
                        name: name.clone().unwrap_or(detail.name),
                        title: title.clone().or(detail.title),
                        face,
                    },
                )?;
                if let Some(model) = model {
                    let setup = BotSetup {
                        provider: detail.provider,
                        model: Some(model.clone()),
                        team: detail.team,
                    };
                    bot_folder::update_setup(bots_dir, id, setup)?;
                }
                "O perfil do bot foi atualizado.".to_owned()
            }
            Self::UpdateSkill {
                name,
                description,
                body,
            } => {
                write_skill(&bot_dir, name, description, body, true)?;
                format!("A skill {name} foi atualizada.")
            }
            Self::RemoveSkill { name } => {
                bot_skills::remove(&bot_dir, name)?;
                format!("A skill {name} foi removida.")
            }
            Self::ForBot { .. } | Self::DeleteBot {} | Self::SetSetting { .. } => {
                return Err(invalid("this change is applied by the app"));
            }
            Self::CreateBot { name, instructions } => {
                let bot =
                    bot_folder::create_for_request(bots_dir, request, new_bot(name, instructions))?;
                format!(
                    "O bot {} foi criado e está na lista de bots (id: {}).",
                    bot.name, bot.id
                )
            }
        };
        Ok(format!(
            "A pessoa aprovou a configuração. {note} Informe o resultado à pessoa."
        ))
    }

    fn validate(&self, bots_dir: &Path, bot_dir: &Path) -> Result<(), BotError> {
        match self {
            Self::ForBot { .. } => return Err(invalid("a change cannot nest another bot's")),
            Self::UpdateProfile { .. } | Self::UpdateSkill { .. } | Self::DeleteBot {} => {}
            Self::RemoveSkill { name } if !bot_skills::valid_name(name) => {
                return Err(BotError::UnknownSkill);
            }
            Self::RemoveSkill { .. } => {}
            Self::SetSetting { key, .. } if !SETTINGS.contains(&key.as_str()) => {
                return Err(invalid("that setting is changed on the Settings screen"));
            }
            Self::SetSetting { .. } => only_lynx(
                bot_dir
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(""),
            )?,
            Self::UpdateInstructions { instructions } => {
                bot_folder::check_instructions(instructions)?
            }
            Self::CreateBot { name, instructions } => {
                bot_folder::validate_new(&new_bot(name, instructions))?
            }
            Self::AddSkill { path, .. } if path.len() > 4096 || !Path::new(path).is_absolute() => {
                return Err(invalid("use the absolute path of an existing skill folder"));
            }
            Self::AddSkill { path, .. } => {
                check_skill_source(Path::new(path), bots_dir.parent().unwrap_or(bots_dir))?
            }
            Self::AddMcpUrl { url, .. } => {
                let parsed =
                    url::Url::parse(url).map_err(|_| invalid("use a valid HTTP(S) MCP URL"))?;
                if url.len() > 2048
                    || !matches!(parsed.scheme(), "http" | "https")
                    || !parsed.username().is_empty()
                    || parsed.password().is_some()
                    || parsed.query().is_some()
                    || parsed.fragment().is_some()
                    || url.chars().any(char::is_control)
                    || url.contains("${")
                    || looks_like_secret(url)
                {
                    return Err(invalid(
                        "use an HTTP(S) URL without credentials, query or fragment",
                    ));
                }
            }
            Self::AddMcpCommand { command, args, .. } => {
                if command_permissions::runs_anything(command) {
                    return Err(invalid(
                        "a server cannot be a shell or a launcher, since it would run anything",
                    ));
                }
                if command.len() > 1024
                    || args.len() > 20
                    || std::iter::once(command).chain(args).any(|field| {
                        field.len() > 1024
                            || field.chars().any(char::is_control)
                            || field.contains("${")
                            || looks_like_secret(field)
                    })
                    || args.iter().map(String::len).sum::<usize>() > 4096
                {
                    return Err(invalid(
                        "use a command and literal arguments under 4 KB, without variables or credentials",
                    ));
                }
            }
        }
        if let Some((name, entry)) = self.mcp_entry() {
            bot_mcp::check_addition(bot_dir, name, &entry)?;
        }
        Ok(())
    }

    fn preview(&self) -> Vec<String> {
        match self {
            Self::UpdateInstructions { instructions } => vec![instructions.trim().into()],
            Self::AddSkill { path, name, .. } => vec![name.clone(), path.clone()],
            Self::AddMcpUrl { name, url } => vec![name.clone(), url.clone()],
            Self::AddMcpCommand {
                name,
                command,
                args,
            } => {
                vec![
                    name.clone(),
                    json!([command].into_iter().chain(args).collect::<Vec<_>>()).to_string(),
                ]
            }
            Self::CreateBot { name, instructions } => {
                vec![name.trim().into(), instructions.trim().into()]
            }
            Self::ForBot { change, .. } => change.preview(),
            Self::UpdateProfile {
                name,
                title,
                model,
                face,
            } => [
                ("name", name.clone()),
                ("title", title.clone()),
                ("model", model.clone()),
                (
                    "face",
                    face.as_ref().map(|face| {
                        [&face.shape, &face.color, &face.mood, &face.eyes]
                            .into_iter()
                            .flatten()
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(", ")
                    }),
                ),
            ]
            .into_iter()
            .filter_map(|(field, value)| Some(format!("{field}: {}", value?)))
            .collect(),
            Self::UpdateSkill {
                name,
                description,
                body,
            } => vec![name.clone(), description.clone(), body.clone()],
            Self::RemoveSkill { name } => vec![format!("Remove skill {name}")],
            Self::DeleteBot {} => vec!["Delete this bot and its conversations".to_owned()],
            Self::SetSetting { key, value } => vec![format!("{key}: {value}")],
        }
    }

    fn mcp_entry(&self) -> Option<(&str, Value)> {
        match self {
            Self::AddMcpUrl { name, url } => Some((name, json!({ "type": "http", "url": url }))),
            Self::AddMcpCommand {
                name,
                command,
                args,
            } => Some((
                name,
                json!({ "type": "stdio", "command": command, "args": args }),
            )),
            _ => None,
        }
    }
}

fn only_lynx(id: &str) -> Result<(), BotError> {
    if lynx_core::bots::lynx_bot::is_lynx(id) {
        return Ok(());
    }
    Err(invalid("only the Lynx bot changes other bots or settings"))
}

/// A skill comes from a folder outside Lynx's own data: the bots' folders, their credentials and the
/// hub's files are never copied into a bot. `home` is Lynx's data folder.
fn check_skill_source(source: &Path, home: &Path) -> Result<(), BotError> {
    let source = fs::canonicalize(source)
        .map_err(|_| invalid("use the absolute path of an existing skill folder"))?;
    let home = fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
    if source.starts_with(&home) || home.starts_with(&source) {
        return Err(invalid("a skill cannot come from Lynx's own data folder"));
    }
    Ok(())
}

/// Catches the usual shapes of a credential in a command or URL: a flag or `key=value` named after a
/// secret, a bearer word, and a token with a known prefix. A heuristic; the card still shows the text.
fn looks_like_secret(text: &str) -> bool {
    const KEYS: [&str; 6] = ["token", "secret", "password", "passwd", "apikey", "api-key"];
    const PREFIXES: [&str; 8] = [
        "sk-",
        "ghp_",
        "gho_",
        "github_pat_",
        "xox",
        "AKIA",
        "AIza",
        "eyJ",
    ];
    if text.to_ascii_lowercase().contains("bearer ") {
        return true;
    }
    text.split(|c: char| c.is_whitespace() || matches!(c, '=' | '?' | '&' | '/' | ':'))
        .any(|part| {
            let named = (part.starts_with('-') || text.contains('='))
                && KEYS
                    .iter()
                    .any(|key| part.to_ascii_lowercase().contains(key));
            let prefixed =
                part.len() >= 20 && PREFIXES.iter().any(|prefix| part.starts_with(prefix));
            named || prefixed
        })
}

fn files_line(files: &[String]) -> String {
    const SHOWN: usize = 20;
    let mut line = format!(
        "{} files: {}",
        files.len(),
        files
            .iter()
            .take(SHOWN)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ")
    );
    if files.len() > SHOWN {
        line.push_str(&format!(" and {} more", files.len() - SHOWN));
    }
    line
}

/// What the bot is told when the person refuses its proposal, so it does not claim the change was made.
pub(super) const REFUSED: &str = "A pessoa recusou a proposta de configuração. Nada foi alterado. Não aplique essa mudança nem a repita sem um pedido novo da pessoa; diga isso a ela.";

fn new_bot(name: &str, instructions: &str) -> NewBot {
    NewBot {
        name: name.trim().into(),
        instructions: instructions.trim().into(),
        color: "sky".into(),
        face: None,
        provider: "claude".into(),
        model: None,
        team: None,
    }
}

fn invalid(reason: &str) -> BotError {
    BotError::InvalidConfiguration(reason.into())
}

pub(super) const INVALID_CHANGE: &str = "Configuração inválida. Informe change.operation e os campos da operação. Para um MCP HTTP, use {\"reason\":\"motivo\",\"change\":{\"operation\":\"addMcpUrl\",\"name\":\"exemplo\",\"url\":\"http://127.0.0.1:1234/mcp\"}}. Não inclua credenciais ou campos extras.";

pub(super) fn definition() -> Value {
    let input = |operation: &str, fields: Value, required: &[&str]| {
        let mut properties = fields.as_object().cloned().unwrap_or_default();
        properties.insert("operation".into(), json!({ "const": operation }));
        let required: Vec<_> = std::iter::once("operation")
            .chain(required.iter().copied())
            .collect();
        json!({
            "type": "object", "properties": properties, "required": required, "additionalProperties": false
        })
    };
    let string = json!({ "type": "string" });
    json!({
        "name": super::bot_tools::CONFIGURE,
        "description": "No chat direto, proponha uma mudança que a pessoa revisará no cartão do Lynx antes da aplicação. Use um único comando CLI com o JSON entre aspas simples. Exemplo para MCP HTTP: {\"reason\":\"Conectar o MCP pedido\",\"change\":{\"operation\":\"addMcpUrl\",\"name\":\"exemplo\",\"url\":\"http://127.0.0.1:1234/mcp\"}}. Campos de change por operação: updateInstructions usa instructions; addSkill usa path absoluto; addMcpCommand usa name, command e args opcional; createBot usa name e instructions. Nunca passe tokens, senhas, chaves, valores de env ou headers. Conexões com credenciais devem ser configuradas pela pessoa na aba de detalhes.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "reason": { "type": "string", "description": "Explique por que a pessoa deveria aprovar." },
                "change": { "oneOf": [
                    input("updateInstructions", json!({ "instructions": string }), &["instructions"]),
                    input("addSkill", json!({ "path": string }), &["path"]),
                    input("addMcpUrl", json!({ "name": string, "url": string }), &["name", "url"]),
                    input("addMcpCommand", json!({ "name": string, "command": string, "args": { "type": "array", "items": string } }), &["name", "command"]),
                    input("createBot", json!({ "name": string, "instructions": string }), &["name", "instructions"])
                ] }
            },
            "required": ["reason", "change"],
            "additionalProperties": false
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_credential_in_a_command_or_url_is_recognised_and_a_plain_name_is_not() {
        for secret in [
            "--token=abc",
            "--api-key",
            "TOKEN_FILE=/x",
            "Bearer abc",
            "https://x.example.com/v1/ghp_abcdefghijklmnopqrstuvwxyz",
            "AKIAABCDEFGHIJKLMNOP",
        ] {
            assert!(looks_like_secret(secret), "{secret}");
        }
        for plain in [
            "notes-mcp",
            "--read-only",
            "https://docs.example.com/mcp",
            "my-token-tool",
        ] {
            assert!(!looks_like_secret(plain), "{plain}");
        }
    }

    #[test]
    fn an_operation_the_tool_does_not_know_is_refused_before_anything_is_asked() {
        let known = json!({ "operation": "updateInstructions", "instructions": "Oi." });
        assert!(serde_json::from_value::<ConfigurationChange>(known).is_ok());
        for unknown in [
            json!({ "operation": "deleteBot", "id": "ada" }),
            json!({ "operation": "updateInstructions", "instructions": "Oi.", "extra": 1 }),
        ] {
            assert!(serde_json::from_value::<ConfigurationChange>(unknown).is_err());
        }
    }
}

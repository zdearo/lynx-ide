//! The tools only the bot that comes with Lynx has: it makes bots, skills and channels on its own,
//! and proposes any change to what already exists on a card.

use std::fs;
use std::path::Path;
use std::path::PathBuf;

use lynx_core::bots::lynx_bot;
use serde_json::{Value, json};

use super::{BotTools, reason_of};
use crate::bots::bot_access::{AccessRequest, RequestKind};
use crate::bots::bot_configuration::{self, ConfigurationChange};
use crate::bots::bot_folder::{self, BotFace, NewBot};
use crate::bots::channel::{self, NewChannel};
use crate::bots::conversation_key::SessionKey;
use crate::bots::{bot_mcp, bot_skills};

const CREATE: &str = "bot_create";
const INSPECT: &str = "bot_inspect";
const ADD_SKILL: &str = "bot_add_skill";
const CREATE_CHANNEL: &str = "bot_create_channel";
const CHANGE: &str = "bot_change";
const SETTING: &str = "bot_setting";

pub(super) const NAMES: [&str; 6] = [CREATE, INSPECT, ADD_SKILL, CREATE_CHANNEL, CHANGE, SETTING];

/// Only the person's direct chat with the Lynx bot: a channel or another bot carries others' words.
pub(super) fn allowed(session: &SessionKey) -> bool {
    matches!(session, SessionKey::Thread { .. }) && lynx_bot::is_lynx(session.bot())
}

fn text_of<'a>(arguments: &'a Value, field: &str) -> Result<&'a str, String> {
    arguments
        .get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("Informe {field}."))
}

fn face_of(arguments: &Value) -> Result<Option<BotFace>, String> {
    arguments
        .get("face")
        .map(|face| serde_json::from_value(face.clone()))
        .transpose()
        .map_err(|_| "face aceita shape, color, mood e eyes.".to_owned())
}

impl BotTools {
    pub(super) fn build(
        &self,
        session: &SessionKey,
        tool: &str,
        arguments: &Value,
    ) -> Result<String, String> {
        if !allowed(session) {
            return Err("Só o bot do Lynx, no chat direto, pode usar esta ferramenta.".to_owned());
        }
        let answer = match tool {
            CREATE => self.create_bot(arguments),
            INSPECT => return self.inspect(text_of(arguments, "bot")?),
            ADD_SKILL => self.add_skill(arguments),
            CREATE_CHANNEL => self.create_channel(arguments),
            CHANGE => return self.propose_change(session, arguments),
            SETTING => return self.propose_setting(session, arguments),
            _ => Err("Ferramenta desconhecida.".to_owned()),
        };
        if answer.is_ok() {
            (self.changed)();
        }
        answer
    }

    fn create_bot(&self, arguments: &Value) -> Result<String, String> {
        let mut face = face_of(arguments)?;
        if let Some(face) = &mut face {
            let home = self.bots_dir.parent().unwrap_or(&self.bots_dir);
            lynx_core::bots::avatar_library::carry(home, face);
        }
        let bot = NewBot {
            name: text_of(arguments, "name")?.to_owned(),
            instructions: text_of(arguments, "instructions")?.to_owned(),
            color: "sky".to_owned(),
            face,
            provider: "claude".to_owned(),
            model: arguments
                .get("model")
                .and_then(Value::as_str)
                .map(str::to_owned),
            team: None,
        };
        let made = bot_folder::create(&self.bots_dir, bot).map_err(|error| error.to_string())?;
        Ok(format!("Bot {} criado. Id: {}.", made.name, made.id))
    }

    fn inspect(&self, bot: &str) -> Result<String, String> {
        let detail = bot_folder::detail(&self.bots_dir, bot).map_err(|error| error.to_string())?;
        let dir = PathBuf::from(&detail.folder);
        Ok(json!({
            "id": detail.id,
            "name": detail.name,
            "title": detail.title,
            "provider": detail.provider,
            "model": detail.model,
            "face": detail.face.map(|face| json!({
                "shape": face.shape, "color": face.color, "mood": face.mood, "eyes": face.eyes
            })),
            "instructions": detail.instructions,
            "skills": bot_skills::inventory(&dir),
            // Names only: their commands and addresses may carry secrets.
            "mcpServers": bot_mcp::list(&dir)
                .unwrap_or_default()
                .into_iter()
                .map(|server| server.name)
                .collect::<Vec<_>>(),
        })
        .to_string())
    }

    fn copy_skills(&self, bot: &str, source: &Path) -> Result<String, String> {
        if !source.is_absolute() {
            return Err("path precisa ser absoluto.".to_owned());
        }
        let dir = bot_folder::folder_of(&self.bots_dir, bot).map_err(|error| error.to_string())?;
        let folders = if source.join("SKILL.md").is_file() {
            vec![source.to_owned()]
        } else {
            let mut found: Vec<_> = std::fs::read_dir(source)
                .map_err(|error| error.to_string())?
                .filter_map(|entry| entry.ok().map(|entry| entry.path()))
                .filter(|path| path.join("SKILL.md").is_file())
                .collect();
            found.sort();
            found
        };
        if folders.is_empty() {
            return Err("Nenhuma pasta com SKILL.md nesse caminho.".to_owned());
        }
        let mut refused = Vec::new();
        for folder in &folders {
            if let Err(error) = bot_skills::add(&dir, folder) {
                let name = folder.file_name().unwrap_or_default().to_string_lossy();
                refused.push(format!("{name}: {error}"));
            }
        }
        let added = folders.len() - refused.len();
        if added == 0 {
            return Err(refused.join("\n"));
        }
        Ok(format!("{added} skills copiadas.\n{}", refused.join("\n"))
            .trim_end()
            .to_owned())
    }

    fn add_skill(&self, arguments: &Value) -> Result<String, String> {
        if let Some(path) = arguments.get("path").and_then(Value::as_str) {
            return self.copy_skills(text_of(arguments, "bot")?, Path::new(path));
        }
        let bot = text_of(arguments, "bot")?;
        let dir = bot_folder::folder_of(&self.bots_dir, bot).map_err(|error| error.to_string())?;
        let name = text_of(arguments, "name")?;
        bot_configuration::write_skill(
            &dir,
            name,
            text_of(arguments, "description")?,
            text_of(arguments, "body")?,
            false,
        )
        .map_err(|error| error.to_string())?;
        Ok(format!("Skill {name} criada no bot {bot}."))
    }

    fn create_channel(&self, arguments: &Value) -> Result<String, String> {
        let members = arguments
            .get("members")
            .and_then(|members| serde_json::from_value::<Vec<String>>(members.clone()).ok())
            .ok_or("Informe members com os ids dos bots.")?;
        let channel = NewChannel {
            name: text_of(arguments, "name")?.to_owned(),
            members,
        };
        let channels_dir = self
            .bots_dir
            .parent()
            .unwrap_or(&self.bots_dir)
            .join("channels");
        fs::create_dir_all(&channels_dir).map_err(|error| error.to_string())?;
        let made = channel::create(
            &channels_dir,
            &|bot| super::bot_folder::BotFolder::existing(&self.bots_dir, bot).is_ok(),
            channel,
        )
        .map_err(|error| error.to_string())?;
        Ok(format!("Canal {} criado.", made.name))
    }

    fn propose_change(&self, session: &SessionKey, arguments: &Value) -> Result<String, String> {
        let bot = text_of(arguments, "bot")?.to_owned();
        let input = arguments
            .get("change")
            .ok_or("Informe a mudança em change.")?;
        let change =
            serde_json::from_value(input.clone()).map_err(|_| bot_configuration::INVALID_CHANGE)?;
        self.propose(
            session,
            arguments,
            ConfigurationChange::ForBot {
                bot,
                change: Box::new(change),
            },
        )
    }

    fn propose_setting(&self, session: &SessionKey, arguments: &Value) -> Result<String, String> {
        let change = ConfigurationChange::SetSetting {
            key: text_of(arguments, "key")?.to_owned(),
            value: match arguments.get("value") {
                Some(Value::String(value)) => value.clone(),
                Some(value) if !value.is_null() => value.to_string(),
                _ => return Err("Informe value.".to_owned()),
            },
        };
        self.propose(session, arguments, change)
    }

    fn propose(
        &self,
        session: &SessionKey,
        arguments: &Value,
        mut change: ConfigurationChange,
    ) -> Result<String, String> {
        let reason = reason_of(arguments)?;
        let items = self
            .chat
            .prepare_configuration(session.bot(), &mut change)
            .map_err(|error| error.to_string())?;
        let request = AccessRequest {
            kind: RequestKind::Configuration,
            items,
            configuration: Some(change),
            ..AccessRequest::default()
        };
        self.ask(session, request, &reason, "alteração proposta")
    }
}

fn tool(name: &str, description: &str, required: &[&str], properties: Value) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": {
            "type": "object",
            "required": required,
            "additionalProperties": false,
            "properties": properties,
        },
    })
}

pub(super) fn definitions() -> Vec<Value> {
    let string = json!({ "type": "string" });
    let face = json!({
        "type": "object",
        "properties": { "shape": string, "color": string, "mood": string, "eyes": string }
    });
    vec![
        tool(
            CREATE,
            "Create a bot right away. Instructions are Markdown, up to 24000 characters.",
            &["name", "instructions"],
            json!({ "name": string, "instructions": string, "model": string, "face": face }),
        ),
        tool(
            INSPECT,
            "Read another bot: profile, model, face, instructions, skills and MCP server names.",
            &["bot"],
            json!({ "bot": string }),
        ),
        tool(
            ADD_SKILL,
            "Add skills to a bot. Either write one (name, description, body) or copy from disk with path: an absolute folder that has a SKILL.md, or a folder of such folders; scripts and references come along. Prefer path when the skill already exists as files. Changing an existing skill goes through bot_change.",
            &["bot"],
            json!({ "bot": string, "name": string, "description": string, "body": string, "path": string }),
        ),
        tool(
            CREATE_CHANNEL,
            "Create a channel where the person and these bots talk together.",
            &["name", "members"],
            json!({ "name": string, "members": { "type": "array", "items": string } }),
        ),
        tool(
            CHANGE,
            "Propose a change to an existing bot; the person approves it on a card. change.operation: updateInstructions{instructions}, updateProfile{name?,title?,model?,face?}, updateSkill{name,description,body}, removeSkill{name}, addSkill{path}, addMcpUrl{name,url}, addMcpCommand{name,command,args}, deleteBot.",
            &["bot", "reason", "change"],
            json!({ "bot": string, "reason": string, "change": { "type": "object" } }),
        ),
        tool(
            SETTING,
            "Propose a change to one Lynx preference; the person approves it on a card.",
            &["key", "value", "reason"],
            json!({ "key": string, "value": {}, "reason": string }),
        ),
    ]
}

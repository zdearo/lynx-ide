//! What a bot may read and change about itself, and the catalog of its reply cards. The same tools
//! on this computer and on a host.

use std::path::Path;

use serde::Deserialize;
use serde_json::{Value, json};

use super::bot_folder::{self, BotFolder, BotSelfProfile};
use super::{bot_mcp, bot_skills, command_permissions};
use crate::chat::conversation_key::SessionKey;

pub const UI_CATALOG: &str = "bot_ui_catalog";
pub const READ_SELF: &str = "bot_read_self";
pub const ADJUST_SELF: &str = "bot_adjust_self";

pub fn handles(tool: &str) -> bool {
    [READ_SELF, ADJUST_SELF, UI_CATALOG].contains(&tool)
}

/// A call of one of these tools by the bot in `session`.
pub fn call(
    bots_dir: &Path,
    session: &SessionKey,
    tool: &str,
    arguments: &Value,
) -> Result<String, String> {
    match tool {
        READ_SELF => read(bots_dir, session),
        ADJUST_SELF => adjust(bots_dir, session, arguments),
        _ => ui_catalog(session, arguments),
    }
}

/// `bot_read_self`, `bot_adjust_self` and `bot_ui_catalog`, in this order.
pub fn definitions() -> [Value; 3] {
    [
        json!({
            "name": READ_SELF,
            "description": "Lê suas configurações no chat direto: perfil, instruções, modo de aprovação, projetos, comandos, skills e nomes/transportes MCP. Não revela caminhos locais, URLs, comandos de inicialização, variáveis de ambiente, headers ou credenciais.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": { "readOnlyHint": true, "openWorldHint": false },
        }),
        adjustment_definition(),
        json!({
            "name": UI_CATALOG,
            "description": "Descobre componentes de UI disponíveis na conversa direta. Sem query lista os componentes renderizáveis; com query retorna os esquemas e módulos do UI SDK correspondentes.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "maxLength": 100 },
                },
            },
            "annotations": { "readOnlyHint": true, "openWorldHint": false },
        }),
    ]
}

#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "camelCase", deny_unknown_fields)]
enum SelfAdjustment {
    UpdateInstructions {
        instructions: String,
    },
    UpdateProfile {
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        color: Option<String>,
        #[serde(default)]
        model: Option<String>,
        #[serde(default)]
        team: Option<String>,
    },
    RemoveSkill {
        name: String,
    },
    RemoveMcpServer {
        name: String,
    },
    RemoveCommand {
        pattern: String,
    },
}

pub fn read(bots_dir: &Path, session: &SessionKey) -> Result<String, String> {
    let SessionKey::Thread { .. } = session else {
        return Err("Configurações pessoais só podem ser lidas no chat direto.".into());
    };
    let bot = session.bot();
    let folder = BotFolder::existing(bots_dir, bot).map_err(|error| error.to_string())?;
    let settings = folder.settings().map_err(|error| error.to_string())?;
    let instructions = folder.instructions().map_err(|error| error.to_string())?;
    let skills = bot_skills::list(folder.dir());
    let mcp_servers: Vec<Value> = bot_mcp::list(folder.dir())
        .map_err(|error| error.to_string())?
        .into_iter()
        .map(|server| json!({ "name": server.name, "transport": server.kind }))
        .collect();
    let commands =
        command_permissions::allowed(bots_dir, bot).map_err(|error| error.to_string())?;
    Ok(json!({
        "profile": {
            "name": settings.name,
            "title": settings.title,
            "color": settings.color,
            "provider": settings.provider,
            "model": settings.model,
            "teamLabel": settings.team,
        },
        "instructions": instructions,
        "approvalMode": settings.approval_mode,
        "projects": settings.projects,
        "defaultProjectId": settings.default_project_id,
        "commands": commands,
        "skills": skills,
        "mcpServers": mcp_servers,
    })
    .to_string())
}

pub fn adjust(bots_dir: &Path, session: &SessionKey, arguments: &Value) -> Result<String, String> {
    let SessionKey::Thread { .. } = session else {
        return Err("Ajustes pessoais só podem ser feitos no chat direto.".into());
    };
    let change: SelfAdjustment = serde_json::from_value(arguments.clone())
        .map_err(|_| "Ajuste inválido. Confira operation e os campos aceitos.".to_owned())?;
    let bot = session.bot();
    let folder = BotFolder::existing(bots_dir, bot).map_err(|error| error.to_string())?;
    match change {
        SelfAdjustment::UpdateInstructions { instructions } => {
            bot_folder::update_instructions(bots_dir, bot, &instructions)
                .map_err(|error| error.to_string())?;
            Ok("Atualizei suas instruções. A mudança vale na próxima resposta.".into())
        }
        SelfAdjustment::UpdateProfile {
            name,
            title,
            color,
            model,
            team,
        } => {
            if name.is_none()
                && title.is_none()
                && color.is_none()
                && model.is_none()
                && team.is_none()
            {
                return Err("Informe pelo menos um campo de perfil para atualizar.".into());
            }
            bot_folder::update_self_profile(
                bots_dir,
                bot,
                BotSelfProfile {
                    name,
                    title,
                    color,
                    model,
                    team,
                },
            )
            .map_err(|error| error.to_string())?;
            Ok("Atualizei seu perfil. A mudança vale na próxima resposta.".into())
        }
        SelfAdjustment::RemoveSkill { name } => {
            bot_skills::remove(folder.dir(), &name).map_err(|error| error.to_string())?;
            Ok(format!("Removi a skill {name}."))
        }
        SelfAdjustment::RemoveMcpServer { name } => {
            bot_mcp::remove(folder.dir(), &name).map_err(|error| error.to_string())?;
            Ok(format!("Removi o servidor MCP {name}."))
        }
        SelfAdjustment::RemoveCommand { pattern } => {
            command_permissions::remove(bots_dir, bot, &pattern)
                .map_err(|error| error.to_string())?;
            Ok(format!("Removi o padrão de comando {pattern}."))
        }
    }
}

/// The manifest comes from the same schemas the React renderer uses. Discovery never loads SDK code.
pub fn ui_catalog(session: &SessionKey, arguments: &Value) -> Result<String, String> {
    let SessionKey::Thread { .. } = session else {
        return Err("O catálogo de UI pertence ao chat direto.".into());
    };
    let manifest: Value = serde_json::from_str(include_str!(
        "../../../../../src/bots/generated-ui/catalog-manifest.json"
    ))
    .map_err(|_| "O catálogo de UI está indisponível.")?;
    let components = manifest["components"]
        .as_array()
        .ok_or("O catálogo de UI está indisponível.")?;
    let sdk = manifest["sdk"]
        .as_array()
        .ok_or("O catálogo de UI está indisponível.")?;
    let query = arguments
        .get("query")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    if query.len() > 100 {
        return Err("A busca do catálogo aceita até 100 caracteres.".into());
    }
    let all = query.is_empty();
    let matches = |name: &Value| {
        name.as_str()
            .is_some_and(|name| name.to_ascii_lowercase().contains(&query))
    };
    let mut components: Vec<_> = components
        .iter()
        .filter(|item| {
            all || matches(&item["name"])
                || matches(&item["source"])
                || matches(&item["description"])
        })
        .collect();
    // A component named by the query comes before one that only mentions it.
    components.sort_by_key(|item| !matches(&item["name"]));
    let components: Vec<_> = components
        .into_iter()
        .map(|item| {
            if all {
                json!({ "name": item["name"], "description": item["description"] })
            } else {
                item.clone()
            }
        })
        .collect();
    let sdk: Vec<_> = sdk
        .iter()
        .filter(|item| !all && matches(&item["module"]))
        .collect();
    Ok(json!({
        "format": "lynx-ui",
        "components": components,
        "sdkModules": sdk,
        "sdkSearch": "Use query @ui-sdk/react para listar os módulos exportados. Um módulo com component null precisa de adaptador antes de ser usado no chat.",
    }).to_string())
}

fn adjustment_definition() -> Value {
    let input = |operation: &str, fields: Value, required: &[&str]| {
        let mut properties = fields.as_object().cloned().unwrap_or_default();
        properties.insert("operation".into(), json!({ "const": operation }));
        let required: Vec<_> = std::iter::once("operation")
            .chain(required.iter().copied())
            .collect();
        json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        })
    };
    let string = json!({ "type": "string" });
    json!({
        "name": ADJUST_SELF,
        "description": "Ajusta apenas seu perfil, suas instruções ou reduz capacidades removendo skills, MCPs e padrões de comando. Não pode conceder acesso a projetos, adicionar comandos/skills/MCPs, mudar o modo de aprovação nem ampliar permissões. No modo Ask, esta chamada passa pela aprovação geral.",
        "inputSchema": {
            "type": "object",
            "oneOf": [
                input("updateInstructions", json!({ "instructions": { "type": "string", "maxLength": 24_000 } }), &["instructions"]),
                input("updateProfile", json!({
                    "name": { "type": "string", "minLength": 1, "maxLength": 40 },
                    "title": { "type": "string", "maxLength": 120, "description": "Use string vazia para remover a descrição curta." },
                    "color": { "type": "string", "enum": bot_folder::COLORS },
                    "model": { "type": "string", "maxLength": 80, "description": "Use string vazia para voltar ao modelo padrão." },
                    "team": { "type": "string", "maxLength": 24, "description": "Use string vazia para remover o rótulo." },
                }), &[]),
                input("removeSkill", json!({ "name": string }), &["name"]),
                input("removeMcpServer", json!({ "name": string }), &["name"]),
                input("removeCommand", json!({ "pattern": string }), &["pattern"]),
            ]
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog(query: &str) -> Result<String, String> {
        ui_catalog(
            &SessionKey::thread("bot", "main"),
            &json!({ "query": query }),
        )
    }

    #[test]
    fn discovers_live_lynx_and_sdk_components_without_claiming_unmapped_modules() {
        let report: Value =
            serde_json::from_str(&catalog("checkbox").expect("catalog")).expect("json");
        assert_eq!(report["components"][0]["name"], "Checkbox");
        assert_eq!(
            report["components"][0]["props"]["properties"]["bind"]["type"],
            "string"
        );
        assert_eq!(report["sdkModules"][0]["component"], "Checkbox");

        let report: Value =
            serde_json::from_str(&catalog("image-cropper").expect("catalog")).expect("json");
        assert_eq!(report["components"].as_array().unwrap().len(), 0);
        assert!(report["sdkModules"][0]["component"].is_null());
    }
}

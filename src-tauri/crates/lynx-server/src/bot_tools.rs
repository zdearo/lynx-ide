//! The tools of a bot on a host that its shell reaches beside the daemon's hub: the browser on the
//! desktop, access requests and images. `lynx-server --cli` routes them by name.

use lynx_browser_protocol::remote::HostTool;
use lynx_core::agents::agent_tool_definitions;
use lynx_core::agents::tool_cli;
use lynx_core::agents::tool_transport::{LoopbackTransport, ToolTransport};
use lynx_core::bots::bot_private::{self, LIST_BOTS, MESSAGE};
use lynx_core::bots::{
    bot_command_tools, bot_configuration, bot_github_review, bot_self, connector_tools,
};
use lynx_core::chat::conversation_key::SessionKey;
use serde_json::{Value, json};

use crate::bot_rpc::{BotRequest, ManageRequest};
use crate::{bot_daemon, browser_tools};

pub(crate) const REQUEST: &str = "bot_request";
pub(crate) const ATTACH_IMAGE: &str = "bot_attach_image";
pub(crate) const DESKTOP_TASK: &str = "bot_desktop_task";
pub(crate) const DESKTOP_WORKER: &str = "bot_desktop_worker";
const BROWSER: &str = "browser_";

pub(crate) const INSTRUCTIONS: &str = "Você também tem as ferramentas browser_* (o navegador aparece no computador da pessoa, que precisa estar conectado), bot_request, bot_attach_image, bot_connector_list, bot_connector_read e bot_github_read_pull_request e bot_github_prepare_review (contas que a pessoa liberou para você; também exigem o computador dela conectado; o review só é publicado quando ela clica no cartão), bot_list_bots, bot_message, bot_start_command, bot_commands_status e bot_stop_command (aqui o bot_start_command roda qualquer comando, sem padrão liberado). bot_read_self mostra suas configurações; bot_adjust_self muda suas instruções e perfil ou remove uma skill ou um MCP, sem ampliar acessos; bot_configure propõe adicionar skills e MCPs ou criar outro bot neste host, com aprovação no chat direto; bot_ui_catalog lista os componentes de UI das respostas. Antes de delegar ou anexar arquivos de um projeto, ele precisa estar liberado para você: peça com bot_request e a pessoa aprova no chat. Projetos do computador da pessoa aparecem em bot_list_workspaces com computer \"desktop\": peça acesso com bot_request, delegue com bot_desktop_task (não use lynx_* neles; para ler, perguntar ou parar esse worker use bot_desktop_worker) e passe o projectId em bot_attach_image e nos comandos em segundo plano. Cada resposta chega depois nesta conversa.";

pub(crate) fn definitions() -> Vec<Value> {
    let mut all = vec![
        json!({
            "name": REQUEST,
            "description": "Pede à pessoa acesso a um projeto deste host, para ler o contexto, coordenar workers e anexar imagens. Ela aprova no chat e você retoma sozinho.",
            "inputSchema": { "type": "object", "properties": {
                "kind": { "type": "string", "enum": ["project"] },
                "items": { "type": "array", "items": { "type": "string" }, "description": "Um id ou nome de bot_list_workspaces." },
                "reason": { "type": "string" },
            }, "required": ["kind", "items", "reason"] },
        }),
        json!({
            "name": ATTACH_IMAGE,
            "description": "Anexa neste chat um PNG de até 4 MiB que já existe num projeto liberado.",
            "inputSchema": { "type": "object", "properties": {
                "projectId": { "type": "string" },
                "path": { "type": "string", "description": "Caminho relativo no worktree, com barras normais." },
                "worktree": { "type": "string", "description": "Nome da pasta do worktree, se o caminho existir em mais de um." },
            }, "required": ["projectId", "path"] },
        }),
    ];
    all.extend(bot_self::definitions());
    all.push(bot_configuration::definition());
    all.push(json!({
        "name": DESKTOP_TASK,
        "description": "Delega uma tarefa a um worker num projeto do computador da pessoa (liberado com bot_request). O relatório chega nesta conversa.",
        "inputSchema": { "type": "object", "properties": {
            "projectId": { "type": "string", "description": "Id ou nome de um projeto com computer \"desktop\"." },
            "task": { "type": "string", "description": "O que fazer e como saber que ficou pronto." },
            "agent": { "type": "string", "enum": ["claude", "codex", "opencode"] },
            "worktree": { "type": "string", "enum": ["current", "new"], "description": "new abre um worktree separado." },
        }, "required": ["projectId", "task"] },
    }));
    all.push(json!({
        "name": DESKTOP_WORKER,
        "description": "Lê, manda mensagem ou para um worker que bot_desktop_task começou, como lynx_worker_read, lynx_ask e lynx_worker_stop. A resposta chega nesta conversa.",
        "inputSchema": { "type": "object", "properties": {
            "projectId": { "type": "string", "description": "O projeto em que o worker foi começado." },
            "memberId": { "type": "string", "description": "O id que veio quando o worker começou." },
            "action": { "type": "string", "enum": ["read", "ask", "stop"] },
            "text": { "type": "string", "description": "A mensagem de ask." },
        }, "required": ["projectId", "memberId", "action"] },
    }));
    all.extend(bot_private::definitions());
    all.extend(bot_command_tools::definitions().into_iter().map(|mut tool| {
        let schema = &mut tool["inputSchema"]["properties"];
        schema["projectId"] = json!({ "type": "string", "description": "Projeto do computador da pessoa onde o comando roda ou rodou; sem isso, neste host." });
        if tool["name"] == bot_command_tools::START_COMMAND {
            tool["inputSchema"]["properties"]["worktree"] = json!({ "type": "string", "description": "Nome da pasta do worktree do projeto no computador." });
        }
        tool
    }));
    all.extend(connector_tools::definitions());
    all.push(bot_github_review::definition());
    all.extend(agent_tool_definitions::list());
    all
}

/// `--cli` on a host: a bot's `browser_*` and `bot_*` calls are answered here, the rest by the hub.
struct HostCli(LoopbackTransport);

impl ToolTransport for HostCli {
    fn caller(&self) -> Option<&str> {
        self.0.caller()
    }

    fn call(&self, tool: &str, arguments: &Value) -> Result<Value, String> {
        let Some(session) = self.caller() else {
            return self.0.call(tool, arguments);
        };
        let Ok(key) = session.parse::<SessionKey>() else {
            return self.0.call(tool, arguments);
        };
        if key.is_trigger_thread() {
            return self.0.call(tool, arguments);
        }
        let review = tool == bot_github_review::TOOL;
        if tool.starts_with(BROWSER) || connector_tools::handles(tool) || review {
            let answer = browser_tools::call(HostTool {
                worktree: bot_daemon::dir()
                    .join("bots")
                    .join(key.bot())
                    .display()
                    .to_string(),
                session: session.to_owned(),
                agent: "claude".to_owned(),
                name: tool.to_owned(),
                arguments: arguments.clone(),
            });
            if !review || answer["isError"] == true {
                return Ok(answer);
            }
            // The desktop prepared the draft; the card for it waits in this conversation.
            let prepared = answer["content"][0]["text"]
                .as_str()
                .and_then(|text| serde_json::from_str(text).ok())
                .ok_or("The desktop did not return the review.")?;
            return ask(BotRequest::Tool {
                session: session.to_owned(),
                tool: tool.to_owned(),
                arguments: prepared,
            });
        }
        if [
            REQUEST,
            ATTACH_IMAGE,
            DESKTOP_TASK,
            DESKTOP_WORKER,
            LIST_BOTS,
            MESSAGE,
        ]
        .contains(&tool)
            || tool == bot_configuration::TOOL
            || bot_self::handles(tool)
            || bot_command_tools::handles(tool)
        {
            return ask(BotRequest::Tool {
                session: session.to_owned(),
                tool: tool.to_owned(),
                arguments: arguments.clone(),
            });
        }
        // A project a bot was not given is not reached by delegating into it either.
        if let Some(project) = arguments
            .pointer("/target/projectId")
            .and_then(Value::as_str)
        {
            let grants = ask(BotRequest::Manage {
                id: key.bot().to_owned(),
                request: ManageRequest::Grants,
            })?;
            let granted = grants
                .as_array()
                .is_some_and(|grants| grants.iter().any(|grant| grant["id"] == project));
            if !granted {
                return Err(format!(
                    "Você não tem acesso ao projeto {project}. Peça com {REQUEST}. Se ele é do computador da pessoa, delegue com {DESKTOP_TASK}."
                ));
            }
        }
        self.0.call(tool, arguments)
    }
}

fn ask(request: BotRequest) -> Result<Value, String> {
    bot_daemon::call(request).map_err(|failure| failure.message)
}

pub fn run_if_requested(arguments: &[String]) -> Option<i32> {
    let transport = HostCli(LoopbackTransport::from_env(None));
    tool_cli::run_over(arguments, &transport, |_| {
        lynx_core::agents::tool_catalog::list()
    })
}

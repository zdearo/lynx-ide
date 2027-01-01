//! The `bot_*` tools for commands a bot leaves running, the same for a bot of the app and of a host.

use std::path::Path;

use serde_json::{Value, json};

use super::bot_execution_policy::{self, ExecutionMode};
use super::bot_processes::BotProcesses;
use crate::chat::conversation_key::SessionKey;

pub const START_COMMAND: &str = "bot_start_command";
pub const COMMANDS_STATUS: &str = "bot_commands_status";
pub const STOP_COMMAND: &str = "bot_stop_command";

pub fn handles(tool: &str) -> bool {
    [START_COMMAND, COMMANDS_STATUS, STOP_COMMAND].contains(&tool)
}

pub fn call(
    processes: &BotProcesses,
    bots_dir: &Path,
    session: &SessionKey,
    tool: &str,
    arguments: &Value,
) -> Result<String, String> {
    match tool {
        START_COMMAND => start(processes, bots_dir, session, arguments),
        COMMANDS_STATUS => Ok(status(processes, session.bot())),
        STOP_COMMAND => stop(processes, session.bot(), arguments),
        other => Err(format!("A ferramenta {other} não existe para bots.")),
    }
}

fn start(
    processes: &BotProcesses,
    bots_dir: &Path,
    session: &SessionKey,
    arguments: &Value,
) -> Result<String, String> {
    // The execution mode is for turns with permissions; an autonomous one has none.
    if !processes.unrestricted(session)
        && bot_execution_policy::mode_for(bots_dir, session.bot())? != ExecutionMode::Legacy
    {
        return Err("Worktree only does not run legacy background commands. Use lynx_task_command for isolated commands in a current task.".into());
    }
    let command = arguments
        .get("command")
        .and_then(Value::as_str)
        .ok_or("Informe o comando com o campo command.")?;
    let session = processes.start(session, command)?;
    Ok(format!(
        "Iniciei \"{}\". Id: {session}. Ele continua rodando depois da sua resposta. Use {COMMANDS_STATUS} para ver a saída e {STOP_COMMAND} para parar.",
        command.trim()
    ))
}

/// What the bot hears about the commands it left running.
pub fn status(processes: &BotProcesses, bot: &str) -> String {
    let commands = processes.status(bot);
    if commands.is_empty() {
        return "Você não iniciou nenhum comando.".to_owned();
    }
    commands
        .iter()
        .map(|one| {
            let state = if one.running { "rodando" } else { "terminou" };
            format!(
                "- {} (id: {}, {state})\n{}",
                one.command,
                one.session,
                if one.output.is_empty() {
                    "(sem saída)"
                } else {
                    &one.output
                }
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn stop(processes: &BotProcesses, bot: &str, arguments: &Value) -> Result<String, String> {
    let session = arguments
        .get("id")
        .and_then(Value::as_str)
        .ok_or("Informe o id do comando com o campo id.")?;
    processes
        .stop(bot, session)
        .map_err(|error| error.to_string())?;
    Ok("Parei o comando.".to_owned())
}

pub fn definitions() -> Vec<Value> {
    vec![
        json!({
            "name": START_COMMAND,
            "description": "Inicia um comando que continua rodando depois da sua resposta, como um servidor de desenvolvimento. O comando precisa casar com um padrão que a pessoa liberou (peça com bot_request, kind \"commands\") e ser só o programa e os argumentos: sem ;, &&, |, $, crase, redirecionamento ou quebra de linha. Para comandos que terminam logo, use a ferramenta Bash.",
            "inputSchema": {
                "type": "object",
                "properties": { "command": { "type": "string", "description": "O programa e os argumentos." } },
                "required": ["command"],
            },
        }),
        json!({
            "name": COMMANDS_STATUS,
            "description": "Lista os comandos que você iniciou com bot_start_command: se ainda rodam e o fim do que imprimiram.",
            "inputSchema": { "type": "object", "properties": {} },
        }),
        json!({
            "name": STOP_COMMAND,
            "description": "Para um comando que você iniciou, pelo id que bot_start_command ou bot_commands_status deram.",
            "inputSchema": {
                "type": "object",
                "properties": { "id": { "type": "string", "description": "O id do comando." } },
                "required": ["id"],
            },
        }),
    ]
}

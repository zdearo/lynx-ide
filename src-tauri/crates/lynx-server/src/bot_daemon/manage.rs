//! What a bot of this host has on top of its profile: skills, MCP servers, the projects it may use,
//! what it asked the person for, and the tools that need the daemon's own state.

use std::path::{Path, PathBuf};
use std::sync::PoisonError;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use lynx_core::bots::bot_configuration::{self, ConfigurationChange};
use lynx_core::bots::bot_connections::{create_incarnation, read_incarnation};
use lynx_core::bots::bot_delete_impact::delete_impact;
use lynx_core::bots::bot_folder::{self, Grant};
use lynx_core::bots::bot_github_review;
use lynx_core::bots::bot_private::{LIST_BOTS, MESSAGE};
use lynx_core::bots::bot_team::ensure_bot_worktree_team;
use lynx_core::bots::channel::DESK;
use lynx_core::bots::{
    bot_command_tools, bot_home, bot_image_file, bot_mcp, bot_secrets, bot_self, bot_skills,
    mcp_client,
};
use lynx_core::chat::conversation_key::SessionKey;
use lynx_core::chat::{ChatEvent, PromptImage, ToolActivity};
use lynx_core::git::worktree_manager;
use lynx_core::private_file;
use serde_json::{Value, json};

use super::{Daemon, Response, failure};
use crate::bot_rpc::{HostAsk, HostProject, ManageRequest};
use crate::bot_tools::{ATTACH_IMAGE, DESKTOP_TASK, DESKTOP_WORKER, REQUEST};

const ASKS: &str = "asks.json";
const MAX_IMAGE_BYTES: usize = 4 * 1024 * 1024;

fn worktrees(project: &HostProject) -> Result<Vec<PathBuf>, String> {
    let found = worktree_manager::list_worktrees(Path::new(&project.path))
        .map_err(|error| error.to_string())?;
    Ok(found
        .into_iter()
        .filter(|tree| !tree.prunable)
        .map(|tree| tree.path)
        .collect())
}

impl Daemon {
    fn registered(&self) -> Vec<HostProject> {
        let setup = self.setup.lock().unwrap_or_else(PoisonError::into_inner);
        setup.projects.clone()
    }

    fn granted(&self, bot: &str, project: &str) -> Result<bool, String> {
        let grants = bot_folder::grants(&self.bots, bot).map_err(|error| error.to_string())?;
        Ok(grants.iter().any(|grant| grant.id == project))
    }

    fn asks(&self) -> Vec<HostAsk> {
        std::fs::read(self.dir.join(ASKS))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    /// Changes the waiting requests, one change at a time.
    fn edit_asks<T>(&self, edit: impl FnOnce(&mut Vec<HostAsk>) -> T) -> Result<T, String> {
        let _guard = self.asking.lock().unwrap_or_else(PoisonError::into_inner);
        let mut asks = self.asks();
        let done = edit(&mut asks);
        let bytes = serde_json::to_vec(&asks).map_err(|error| error.to_string())?;
        private_file::write(&self.dir.join(ASKS), &bytes).map_err(|error| error.to_string())?;
        Ok(done)
    }

    pub(super) fn asks_of(&self, bot: &str) -> Vec<HostAsk> {
        let prefix = format!("bot:{bot}:");
        let mut asks = self.asks();
        asks.retain(|ask| ask.session.starts_with(&prefix));
        asks
    }

    pub(super) fn forget_asks(&self, session_or_prefix: &str) -> Result<(), String> {
        self.edit_asks(|asks| asks.retain(|ask| !ask.session.starts_with(session_or_prefix)))
    }

    pub(super) fn manage(&self, id: &str, request: ManageRequest) -> Response {
        let folder = self.folder(id)?;
        let dir = folder.dir();
        let rules = || self.rules.server_rules(dir, id).map_err(failure);
        let value = match request {
            ManageRequest::Skills => serde_json::to_value(bot_skills::inventory(dir)),
            ManageRequest::SkillInspect { name } => {
                serde_json::to_value(bot_skills::inspect(dir, &name).map_err(failure)?)
            }
            ManageRequest::SkillInstall {
                package,
                name,
                digest,
            } => {
                bot_skills::install_packed(dir, &package, &name, &digest).map_err(failure)?;
                serde_json::to_value(bot_skills::inventory(dir))
            }
            ManageRequest::SkillSetEnabled { name, enabled } => {
                serde_json::to_value(bot_skills::set_enabled(dir, &name, enabled).map_err(failure)?)
            }
            ManageRequest::SkillRemove { name } => {
                serde_json::to_value(bot_skills::remove(dir, &name).map_err(failure)?)
            }
            ManageRequest::McpServers => serde_json::to_value(bot_mcp::list(dir).map_err(failure)?),
            ManageRequest::McpReview { config } => {
                serde_json::to_value(bot_mcp::review(dir, &config).map_err(failure)?)
            }
            ManageRequest::McpAdd { config, digest } => {
                serde_json::to_value(bot_mcp::add_reviewed(dir, &config, &digest).map_err(failure)?)
            }
            ManageRequest::McpRemove { name } => {
                serde_json::to_value(bot_mcp::remove(dir, &name).map_err(failure)?)
            }
            ManageRequest::McpRules => serde_json::to_value(rules()?),
            ManageRequest::McpSetRule {
                server,
                mode,
                tools,
            } => serde_json::to_value(
                self.rules
                    .set_server_rule(dir, id, &server, mode, &tools)
                    .map_err(failure)?,
            ),
            ManageRequest::HomeList => serde_json::to_value(bot_home::list(&self.bots, id)),
            ManageRequest::HomeRead { file } => {
                serde_json::to_value(bot_home::read(&self.bots, id, &file))
            }
            ManageRequest::HomeSave {
                file,
                expected,
                text,
            } => serde_json::to_value(bot_home::write(&self.bots, id, &file, &expected, text)),
            ManageRequest::McpProbe { name } => {
                serde_json::to_value(mcp_client::probe_saved(dir, &name).map_err(failure)?)
            }
            ManageRequest::Identity { create } => serde_json::to_value(
                if create {
                    create_incarnation(dir).map(Some)
                } else {
                    read_incarnation(dir)
                }
                .map_err(failure)?,
            ),
            ManageRequest::Prepare { mut change } => {
                serde_json::to_value(change.prepare(&self.bots, id).map_err(failure)?)
            }
            ManageRequest::Apply { change } => {
                let request = uuid::Uuid::new_v4().to_string();
                serde_json::to_value(change.apply(&self.bots, id, &request).map_err(failure)?)
            }
            ManageRequest::Impact => {
                let orchestration = self
                    .log
                    .orchestration
                    .get()
                    .ok_or_else(|| failure("The orchestration is not ready."))?;
                serde_json::to_value(delete_impact(&self.team, orchestration, id).map_err(failure)?)
            }
            ManageRequest::Grants => {
                serde_json::to_value(bot_folder::grants(&self.bots, id).map_err(failure)?)
            }
            ManageRequest::DefaultProject => serde_json::to_value(
                bot_folder::BotFolder::existing(&self.bots, id)
                    .map_err(failure)?
                    .settings()
                    .map_err(failure)?
                    .default_project_id,
            ),
            ManageRequest::SetDefaultProject { project } => {
                if let Some(project) = &project {
                    let grants = bot_folder::grants(&self.bots, id).map_err(failure)?;
                    if !grants.iter().any(|grant| &grant.id == project) {
                        return Err(failure("Give the bot access to that project first."));
                    }
                }
                bot_folder::edit_settings(&self.bots, id, |settings| {
                    settings.default_project_id = project;
                })
                .map_err(failure)?;
                Ok(Value::Null)
            }
            ManageRequest::Revoke { project } => {
                bot_folder::revoke(&self.bots, id, &project).map_err(failure)?;
                let known = self.registered().into_iter().find(|one| one.id == project);
                if let (Some(known), Some(orchestration)) = (known, self.log.orchestration.get()) {
                    for tree in worktrees(&known).map_err(failure)? {
                        orchestration
                            .remove_bot_members_from_worktree(id, &tree.display().to_string())
                            .map_err(failure)?;
                    }
                }
                serde_json::to_value(bot_folder::grants(&self.bots, id).map_err(failure)?)
            }
            ManageRequest::Asks => serde_json::to_value(self.asks_of(id)),
            ManageRequest::Secrets => serde_json::to_value(bot_secrets::names(dir)),
            ManageRequest::SecretSet { name, value } => serde_json::to_value(
                bot_secrets::set(dir, &name, value.as_deref()).map_err(failure)?,
            ),
            ManageRequest::Commands => serde_json::to_value(self.commands.status(id)),
            ManageRequest::CommandStop { session } => {
                serde_json::to_value(self.commands.stop(id, &session).map_err(failure)?)
            }
            ManageRequest::Decide { ask, approve, note } => {
                self.decide(id, &ask, approve, note).map_err(failure)?;
                Ok(Value::Null)
            }
        };
        value.map_err(failure)
    }

    fn decide(
        &self,
        bot: &str,
        id: &str,
        approve: bool,
        note: Option<String>,
    ) -> Result<(), String> {
        let ask = self
            .asks_of(bot)
            .into_iter()
            .find(|ask| ask.id == id)
            .ok_or("That request is not waiting any more.")?;
        if ask.github_review.is_some() {
            let note = note.ok_or("Review that request on the computer that prepared it.")?;
            self.edit_asks(|asks| asks.retain(|ask| ask.id != id))?;
            return self.hand_to(&ask.session, &note);
        }
        if let Some(change) = &ask.configuration {
            let note = if approve {
                change
                    .apply(&self.bots, bot, &ask.id)
                    .map_err(|error| error.to_string())?
            } else {
                bot_configuration::REFUSED.to_owned()
            };
            self.edit_asks(|asks| asks.retain(|ask| ask.id != id))?;
            return self.hand_to(&ask.session, &note);
        }
        if approve {
            let project = self
                .registered()
                .into_iter()
                .find(|project| project.id == ask.project_id)
                .ok_or("That project is no longer registered on this host.")?;
            bot_folder::grant_after_preparing(
                &self.bots,
                bot,
                Grant {
                    id: project.id,
                    name: project.name,
                },
                || ensure_bot_worktree_team(&self.bots, &self.team, bot, &project.path),
                |()| {},
            )
            .map_err(|error| error.to_string())?;
        }
        self.edit_asks(|asks| asks.retain(|ask| ask.id != id))?;
        if approve {
            let note = format!(
                "A pessoa aprovou seu acesso a {} para ler o contexto e coordenar workers. Retome a tarefa de onde parou.",
                ask.project_name
            );
            self.hand_to(&ask.session, &note)?;
        }
        Ok(())
    }

    /// A `bot_*` tool of the bot in `session`, as an MCP result.
    pub(super) fn tool(
        self: &std::sync::Arc<Self>,
        session: &str,
        tool: &str,
        arguments: &Value,
    ) -> Value {
        let answer = |text: String, error: bool| json!({ "isError": error, "content": [{ "type": "text", "text": text }] });
        let done = match session.parse::<SessionKey>() {
            // A run that read outside content reaches no tool.
            Ok(key) if !key.is_trigger_thread() => match tool {
                REQUEST => self.request(session, key.bot(), arguments),
                ATTACH_IMAGE => self.attach_image(session, key.bot(), arguments),
                DESKTOP_TASK => self.desktop_task(session, arguments),
                DESKTOP_WORKER => self.desktop_worker(session, arguments),
                LIST_BOTS | MESSAGE => self.private_tool(&key, tool, arguments),
                bot_configuration::TOOL => self.configure(&key, arguments),
                bot_github_review::TOOL => self.review_card(&key, arguments),
                tool if bot_self::handles(tool) => {
                    bot_self::call(&self.bots, &key, tool, arguments)
                }
                tool if bot_command_tools::handles(tool) => self
                    .desktop_command(session, tool, arguments)
                    .unwrap_or_else(|| self.command_tool(&key, tool, arguments)),
                _ => Err("This tool is not available to a bot on a host.".to_owned()),
            },
            _ => Err("This session has no tools.".to_owned()),
        };
        match done {
            Ok(text) => answer(text, false),
            Err(error) => answer(error, true),
        }
    }

    fn request(&self, session: &str, bot: &str, arguments: &Value) -> Result<String, String> {
        match arguments.get("kind").and_then(Value::as_str) {
            Some("project" | "workers") => {}
            Some("commands") => {
                return Ok(
                    "Neste host você já roda comandos pelo Bash: não há padrão para liberar."
                        .to_owned(),
                );
            }
            _ => return Err("Informe kind: \"project\".".to_owned()),
        }
        let wanted = arguments
            .get("items")
            .and_then(Value::as_array)
            .and_then(|items| match items.as_slice() {
                [one] => one.as_str().map(str::trim),
                _ => None,
            })
            .ok_or("Peça um projeto por vez em items.")?;
        let reason = arguments
            .get("reason")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|reason| !reason.is_empty())
            .ok_or("Explique o motivo em reason.")?;
        let projects = self.registered();
        let asked = json!({ "reason": reason });
        if let Some(sent) = self.ask_desktop(session, "access", wanted, asked) {
            return sent;
        }
        let project = projects
            .iter()
            .find(|one| one.id == wanted)
            .or_else(|| {
                projects
                    .iter()
                    .find(|one| one.name.eq_ignore_ascii_case(wanted))
            })
            .ok_or("Não há projeto registrado neste host com esse id ou nome. Use bot_list_workspaces.")?;
        if self.granted(bot, &project.id)? {
            return Ok(format!("Você já tem acesso a {}.", project.name));
        }
        let ask = HostAsk {
            id: uuid::Uuid::new_v4().simple().to_string(),
            session: session.to_owned(),
            project_id: project.id.clone(),
            project_name: project.name.clone(),
            desktop: false,
            reason: reason.chars().take(1000).collect(),
            items: Vec::new(),
            configuration: None,
            github_review: None,
        };
        self.edit_asks(|asks| {
            let waiting = asks
                .iter()
                .any(|one| one.session == ask.session && one.project_id == ask.project_id);
            if !waiting {
                asks.push(ask);
            }
        })?;
        Ok(format!(
            "Pedi à pessoa o acesso a {}. Ela aprova no chat, e você retoma a tarefa depois da aprovação.",
            project.name
        ))
    }

    /// `bot_configure`: the proposal waits on a card, and only the person's yes applies it.
    fn configure(&self, session: &SessionKey, arguments: &Value) -> Result<String, String> {
        if !matches!(session, SessionKey::Thread { .. }) {
            return Err("Propostas de configuração precisam ser feitas no chat direto.".into());
        }
        let reason = arguments
            .get("reason")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|reason| !reason.is_empty())
            .ok_or("Informe o motivo com o campo reason.")?;
        let mut change: ConfigurationChange = arguments
            .get("change")
            .cloned()
            .and_then(|change| serde_json::from_value(change).ok())
            .ok_or(bot_configuration::INVALID_CHANGE)?;
        let items = change
            .prepare(&self.bots, session.bot())
            .map_err(|error| error.to_string())?;
        let ask = HostAsk {
            id: uuid::Uuid::new_v4().to_string(),
            session: session.to_string(),
            project_id: String::new(),
            project_name: String::new(),
            desktop: false,
            reason: reason.chars().take(1000).collect(),
            items,
            configuration: Some(change),
            github_review: None,
        };
        self.edit_asks(|asks| {
            let waiting = asks
                .iter()
                .any(|one| one.session == ask.session && one.configuration == ask.configuration);
            if !waiting {
                asks.push(ask);
            }
        })?;
        Ok("Pedi à pessoa: alteração de configuração. Ela aprova no chat, e você retoma a tarefa depois da aprovação.".into())
    }

    fn review_card(&self, session: &SessionKey, arguments: &Value) -> Result<String, String> {
        let review = arguments
            .get("review")
            .and_then(|review| serde_json::from_value(review.clone()).ok());
        let (Some(id), Some(review)) = (arguments["askId"].as_str(), review) else {
            return Err("O computador da pessoa não preparou esse review.".into());
        };
        let ask = HostAsk {
            id: id.to_owned(),
            session: session.to_string(),
            project_id: String::new(),
            project_name: String::new(),
            desktop: false,
            reason: "Publish this comment-only review to GitHub?".into(),
            items: Vec::new(),
            configuration: None,
            github_review: Some(review),
        };
        self.edit_asks(|asks| asks.push(ask))?;
        Ok("Pedi à pessoa: GitHub review. Ela publica pelo cartão no chat.".into())
    }

    fn attach_image(&self, session: &str, bot: &str, arguments: &Value) -> Result<String, String> {
        let text = |field: &str| arguments.get(field).and_then(Value::as_str);
        let (Some(id), Some(path)) = (text("projectId"), text("path")) else {
            return Err("Informe projectId e path; worktree é opcional.".to_owned());
        };
        let asked = json!({ "path": path, "worktree": text("worktree") });
        if let Some(sent) = self.ask_desktop(session, "image", id, asked) {
            return sent;
        }
        let project = self
            .registered()
            .into_iter()
            .find(|project| project.id == id)
            .ok_or("Use o id exato de um projeto registrado neste host.")?;
        if !self.granted(bot, id)? {
            return Err("Este projeto não foi liberado para o bot.".to_owned());
        }
        let answering = match session.parse::<SessionKey>() {
            Ok(SessionKey::Channel { id, .. }) if !id.starts_with(DESK) => {
                self.speaking(&id, session)
            }
            _ => self.log.answering(session),
        };
        if !answering {
            return Err("Só dá para anexar durante uma resposta.".to_owned());
        }
        let (name, bytes) = bot_image_file::read(
            &worktrees(&project)?,
            path,
            text("worktree"),
            MAX_IMAGE_BYTES,
        )?;
        let data = STANDARD.encode(bytes);
        let image =
            PromptImage::accepted("image/png", &data).ok_or("Esse arquivo não é um PNG.")?;
        self.show_image(session, name, image);
        Ok("Anexei a imagem PNG a este chat.".to_owned())
    }

    pub(super) fn show_image(&self, session: &str, name: &str, image: PromptImage) {
        let event = ChatEvent::Tool(ToolActivity {
            id: uuid::Uuid::new_v4().to_string(),
            title: Some(name.to_owned()),
            kind: Some("image".to_owned()),
            status: Some("completed".to_owned()),
            images: vec![image],
            ..Default::default()
        });
        if !self.channel_event(session, &event) {
            let _relay = self.relay.lock().unwrap_or_else(PoisonError::into_inner);
            self.chat.relay(session, event);
        }
    }

    /// A `bot_*_command` call that names a desktop project runs there.
    fn desktop_command(
        &self,
        session: &str,
        tool: &str,
        arguments: &Value,
    ) -> Option<Result<String, String>> {
        let text = |field: &str| arguments.get(field).and_then(Value::as_str);
        let kind = match tool {
            bot_command_tools::START_COMMAND => "command",
            bot_command_tools::STOP_COMMAND => "stop",
            _ => "commands",
        };
        let payload = json!({
            "command": text("command"),
            "worktree": text("worktree"),
            "id": text("id"),
        });
        self.ask_desktop(session, kind, text("projectId")?, payload)
    }

    /// `bot_desktop_worker`: reads, asks or stops a worker that `bot_desktop_task` started.
    fn desktop_worker(&self, session: &str, arguments: &Value) -> Result<String, String> {
        let text = |field: &str| arguments.get(field).and_then(Value::as_str);
        let (Some(project), Some(member), Some(action)) =
            (text("projectId"), text("memberId"), text("action"))
        else {
            return Err("Informe projectId, memberId e action.".to_owned());
        };
        let payload = json!({ "memberId": member, "action": action, "text": text("text") });
        self.ask_desktop(session, "worker", project, payload)
            .unwrap_or_else(|| {
                Err(
                    "Esse não é um projeto do computador da pessoa. Use bot_list_workspaces."
                        .to_owned(),
                )
            })
    }

    /// `bot_desktop_task`: a task for a worker on the desktop.
    fn desktop_task(&self, session: &str, arguments: &Value) -> Result<String, String> {
        let text = |field: &str| arguments.get(field).and_then(Value::as_str);
        let (Some(project), Some(task)) = (text("projectId"), text("task")) else {
            return Err("Informe projectId e task.".to_owned());
        };
        let payload = json!({
            "task": task,
            "agent": text("agent"),
            "worktree": text("worktree"),
        });
        self.ask_desktop(session, "task", project, payload)
            .unwrap_or_else(|| {
                Err(
                    "Esse não é um projeto do computador da pessoa. Use bot_list_workspaces."
                        .to_owned(),
                )
            })
    }
}

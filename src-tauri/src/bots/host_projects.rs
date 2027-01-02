//! Bots of hosts working in projects of this computer. A grant lets one bot of one host into one
//! project; it is kept and checked only here, and it amounts to letting that host run commands on
//! this computer. The host is not trusted: it names a project and, inside it, a relative path or a
//! worktree folder, never a place on this disk.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use lynx_core::bots::bot_image_file;
use lynx_core::chat::conversation_key::SessionKey;
use lynx_core::private_file;
use lynx_server::bot_rpc::HostAsk;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

const MAX_IMAGE_BYTES: usize = 4 * 1024 * 1024;
const MAX_TASK: usize = 20_000;
const MAX_ASKS: usize = 50;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ProjectGrant {
    /// `<bot>@<host>`.
    bot: String,
    project: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct DesktopAsk {
    bot: String,
    ask: HostAsk,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    grants: Vec<ProjectGrant>,
    asks: Vec<DesktopAsk>,
}

pub struct HostGrants {
    file: PathBuf,
    state: Mutex<State>,
}

impl HostGrants {
    pub fn new(file: PathBuf) -> Self {
        let state = std::fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            file,
            state: Mutex::new(state),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn edit<T>(&self, edit: impl FnOnce(&mut State) -> T) -> Result<T, String> {
        let mut state = self.state();
        let done = edit(&mut state);
        let bytes = serde_json::to_vec(&*state).map_err(|error| error.to_string())?;
        private_file::write(&self.file, &bytes).map_err(|error| error.to_string())?;
        Ok(done)
    }

    pub fn granted(&self, bot: &str, project: &str) -> bool {
        let grants = &self.state().grants;
        grants
            .iter()
            .any(|one| one.bot == bot && one.project == project)
    }

    /// The projects `bot` was let into.
    pub fn projects_of(&self, bot: &str) -> Vec<String> {
        let grants = &self.state().grants;
        let of_bot = grants.iter().filter(|one| one.bot == bot);
        of_bot.map(|one| one.project.clone()).collect()
    }

    pub fn asks_of(&self, bot: &str) -> Vec<HostAsk> {
        let asks = &self.state().asks;
        let of_bot = asks.iter().filter(|one| one.bot == bot);
        of_bot.map(|one| one.ask.clone()).collect()
    }

    /// Every bot waiting for the person, with the session it asked from.
    pub fn waiting(&self) -> Vec<(String, String)> {
        let asks = &self.state().asks;
        asks.iter()
            .map(|one| (one.bot.clone(), one.ask.session.clone()))
            .collect()
    }

    /// Leaves a request for the person, one per conversation and project.
    fn ask(&self, bot: &str, ask: HostAsk) -> Result<(), String> {
        self.edit(|state| {
            let waiting = state.asks.iter().any(|one| {
                one.bot == bot
                    && one.ask.session == ask.session
                    && one.ask.project_id == ask.project_id
            });
            if !waiting && state.asks.len() < MAX_ASKS {
                state.asks.push(DesktopAsk {
                    bot: bot.to_owned(),
                    ask,
                });
            }
        })
    }

    /// Answers a request of this computer; none when `id` is not one of `bot`'s.
    pub fn decide(&self, bot: &str, id: &str, approve: bool) -> Result<Option<HostAsk>, String> {
        self.edit(|state| {
            let at = state
                .asks
                .iter()
                .position(|one| one.bot == bot && one.ask.id == id)?;
            let ask = state.asks.remove(at).ask;
            let grant = ProjectGrant {
                bot: bot.to_owned(),
                project: ask.project_id.clone(),
            };
            if approve && !state.grants.contains(&grant) {
                state.grants.push(grant);
            }
            Some(ask)
        })
    }

    pub fn revoke(&self, bot: &str, project: &str) -> Result<(), String> {
        self.edit(|state| {
            state
                .grants
                .retain(|one| one.bot != bot || one.project != project);
        })
    }

    /// Drops everything of a bot that is gone.
    pub fn forget(&self, bot: &str) -> Result<(), String> {
        self.edit(|state| {
            state.grants.retain(|one| one.bot != bot);
            state.asks.retain(|one| one.bot != bot);
        })
    }
}

/// A task a host's bot delegates.
pub struct Task {
    pub project: String,
    pub text: String,
    pub agent: Option<String>,
    pub new_worktree: bool,
}

/// What doing the requests needs from the app.
pub trait Desktop {
    /// The name of a project that lives on this computer.
    fn project_name(&self, id: &str) -> Option<String>;
    /// Its checkouts, the main one first.
    fn folders(&self, id: &str) -> Vec<PathBuf>;
    fn asked(&self, bot: &str);
    /// Starts a worker for `caller`, which hears its report, and gives the worker's member id.
    fn start_task(&self, caller: &SessionKey, task: Task) -> Result<String, String>;
    /// Reads, asks or stops a worker of `caller`. None when the answer comes later.
    fn worker(
        &self,
        caller: &SessionKey,
        action: &str,
        member: &str,
        text: &str,
    ) -> Result<Option<String>, String>;
    fn show_image(&self, caller: &SessionKey, name: &str, data: String);
    fn start_command(
        &self,
        caller: &SessionKey,
        cwd: &Path,
        command: &str,
    ) -> Result<String, String>;
    fn commands(&self, bot: &str) -> String;
    fn stop_command(&self, bot: &str, id: &str) -> Result<(), String>;
}

/// Does one request of `caller`, a bot of a host, and gives what to tell it, if anything yet.
pub fn perform(
    desk: &dyn Desktop,
    grants: &HostGrants,
    caller: &SessionKey,
    kind: &str,
    payload: &Value,
) -> Option<String> {
    let done = run(desk, grants, caller, kind, payload);
    done.unwrap_or_else(|error| Some(format!("O computador da pessoa recusou o pedido: {error}")))
}

fn run(
    desk: &dyn Desktop,
    grants: &HostGrants,
    caller: &SessionKey,
    kind: &str,
    payload: &Value,
) -> Result<Option<String>, String> {
    let field = |name: &str| payload.get(name).and_then(Value::as_str);
    let bot = caller.bot();
    let project = field("projectId").ok_or("Falta o projeto.")?;
    let name = desk
        .project_name(project)
        .ok_or("Esse projeto não está neste computador.")?;
    if kind == "access" {
        if grants.granted(bot, project) {
            return Ok(Some(format!("Você já tem acesso a {name}.")));
        }
        let reason = field("reason").unwrap_or_default();
        grants.ask(
            bot,
            HostAsk {
                id: Uuid::new_v4().simple().to_string(),
                // As the host names it, which is what the screen reads the conversation from.
                session: format!(
                    "bot:{}:{}",
                    bot.split('@').next().unwrap_or(bot),
                    caller.label()
                ),
                project_id: project.to_owned(),
                project_name: name,
                reason: reason.chars().take(1000).collect(),
                desktop: true,
                items: Vec::new(),
                configuration: None,
                github_review: None,
            },
        )?;
        desk.asked(bot);
        return Ok(None);
    }
    if !grants.granted(bot, project) {
        return Err(format!(
            "você não tem acesso a {name}. Peça com bot_request."
        ));
    }
    match kind {
        "task" => {
            let text = field("task").map(str::trim).unwrap_or_default();
            if text.is_empty() || text.chars().count() > MAX_TASK {
                return Err("a tarefa está vazia ou é longa demais.".to_owned());
            }
            let task = Task {
                project: project.to_owned(),
                text: text.to_owned(),
                agent: field("agent").map(str::to_owned),
                new_worktree: field("worktree") == Some("new"),
            };
            let member = desk.start_task(caller, task)?;
            Ok(Some(format!(
                "Um worker começou em {name}, memberId {member}. O relatório chega nesta conversa; para ler, perguntar ou parar use bot_desktop_worker."
            )))
        }
        "worker" => desk.worker(
            caller,
            field("action").ok_or("falta a ação.")?,
            field("memberId").ok_or("falta o memberId.")?,
            field("text").unwrap_or_default(),
        ),
        "image" => {
            let path = field("path").ok_or("falta o caminho.")?;
            let (file, bytes) = bot_image_file::read(
                &desk.folders(project),
                path,
                field("worktree"),
                MAX_IMAGE_BYTES,
            )?;
            desk.show_image(caller, file, STANDARD.encode(bytes));
            Ok(None)
        }
        "command" => {
            let command = field("command").ok_or("falta o comando.")?;
            let folders = desk.folders(project);
            let cwd = match field("worktree") {
                Some(wanted) => folders
                    .iter()
                    .find(|folder| folder.file_name().is_some_and(|name| name == wanted)),
                None => folders.first(),
            }
            .ok_or("esse worktree não existe no projeto.")?;
            let id = desk.start_command(caller, cwd, command)?;
            Ok(Some(format!(
                "Iniciei o comando em {name}. Id: {id}. Use bot_commands_status ou bot_stop_command com o projectId."
            )))
        }
        "commands" => Ok(Some(desk.commands(bot))),
        "stop" => {
            desk.stop_command(bot, field("id").ok_or("falta o id.")?)?;
            Ok(Some("Parei o comando.".to_owned()))
        }
        // A newer host may know it.
        _ => Err("este Lynx não conhece esse pedido.".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use serde_json::json;

    use super::*;

    struct Fake {
        root: PathBuf,
        done: RefCell<Vec<String>>,
    }

    impl Desktop for Fake {
        fn project_name(&self, id: &str) -> Option<String> {
            ["site", "other"].contains(&id).then(|| id.to_owned())
        }
        fn folders(&self, _id: &str) -> Vec<PathBuf> {
            vec![self.root.clone()]
        }
        fn asked(&self, bot: &str) {
            self.done.borrow_mut().push(format!("asked {bot}"));
        }
        fn start_task(&self, caller: &SessionKey, task: Task) -> Result<String, String> {
            self.done
                .borrow_mut()
                .push(format!("task {caller} {}", task.project));
            Ok("m1".to_owned())
        }
        fn worker(
            &self,
            caller: &SessionKey,
            action: &str,
            member: &str,
            _text: &str,
        ) -> Result<Option<String>, String> {
            self.done
                .borrow_mut()
                .push(format!("{action} {member} {caller}"));
            Ok(None)
        }
        fn show_image(&self, _caller: &SessionKey, name: &str, _data: String) {
            self.done.borrow_mut().push(format!("image {name}"));
        }
        fn start_command(
            &self,
            _caller: &SessionKey,
            cwd: &Path,
            command: &str,
        ) -> Result<String, String> {
            assert_eq!(cwd, self.root);
            self.done.borrow_mut().push(format!("run {command}"));
            Ok("c1".to_owned())
        }
        fn commands(&self, _bot: &str) -> String {
            String::new()
        }
        fn stop_command(&self, _bot: &str, _id: &str) -> Result<(), String> {
            Ok(())
        }
    }

    #[test]
    fn a_hosts_bot_reaches_only_what_the_person_granted_here() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path().join("site");
        std::fs::create_dir(&root).expect("project");
        std::fs::write(root.join("a.png"), b"\x89PNG\r\n\x1a\n").expect("png");
        std::fs::write(dir.path().join("secret.png"), b"\x89PNG\r\n\x1a\n").expect("png");
        let file = dir.path().join("host-grants.json");
        let grants = HostGrants::new(file.clone());
        let desk = Fake {
            root,
            done: RefCell::default(),
        };
        let caller = SessionKey::thread("ada@h", "main");
        let say = |kind: &str, payload: Value| perform(&desk, &grants, &caller, kind, &payload);
        let task = json!({ "projectId": "site", "task": "x" });

        assert!(
            say("task", task.clone())
                .expect("refused")
                .contains("recusou")
        );
        let command = json!({ "projectId": "site", "command": "ls" });
        assert!(
            say("command", command.clone())
                .expect("refused")
                .contains("recusou")
        );
        assert!(desk.done.borrow().is_empty());

        let access = json!({ "projectId": "site", "reason": "r" });
        assert!(say("access", access.clone()).is_none());
        assert!(say("access", access).is_none());
        let asks = grants.asks_of("ada@h");
        assert_eq!(asks.len(), 1);
        assert_eq!(asks[0].session, "bot:ada:main");
        // Another bot, or the same one of another host, answers nothing of it.
        assert!(
            grants
                .decide("ada@i", &asks[0].id, true)
                .expect("saved")
                .is_none()
        );
        assert!(
            grants
                .decide("ada@h", &asks[0].id, true)
                .expect("saved")
                .is_some()
        );

        let again = HostGrants::new(file);
        assert!(again.granted("ada@h", "site"));
        assert!(!again.granted("ada@i", "site") && !again.granted("ada@h", "other"));

        assert!(
            say("task", task.clone())
                .expect("started")
                .contains("worker")
        );
        let read = json!({ "projectId": "site", "memberId": "m1", "action": "read" });
        assert!(say("worker", read.clone()).is_none());
        assert!(say("command", command).expect("started").contains("c1"));
        assert!(say("image", json!({ "projectId": "site", "path": "a.png" })).is_none());
        for path in ["../secret.png", "/etc/passwd"] {
            let refused = say("image", json!({ "projectId": "site", "path": path }));
            assert!(refused.expect("refused").contains("recusou"), "{path}");
        }
        assert!(
            say("task", json!({ "projectId": "gone", "task": "x" }))
                .expect("refused")
                .contains("recusou")
        );
        assert_eq!(
            *desk.done.borrow(),
            [
                "asked ada@h",
                "asked ada@h",
                "task bot:ada@h:main site",
                "read m1 bot:ada@h:main",
                "run ls",
                "image a.png"
            ]
        );

        grants.revoke("ada@h", "site").expect("saved");
        assert!(say("task", task).expect("refused").contains("recusou"));
        assert!(say("worker", read).expect("refused").contains("recusou"));
    }
}

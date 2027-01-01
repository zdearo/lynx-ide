//! The triggers of this host's bots, run with the desktop away. The queue, the signed receiver (on
//! loopback only), who may start a run alone and what a run can do are the core's, as on the
//! desktop. A Claude Code bot gets the run's tools; the other engines only report.
//!
//! Connected accounts stay on the desktop: a run of a bot that has them asks it, and waits in the
//! queue while it is away. A code change is a restricted conversation of this host, which the
//! desktop is told of through the bridge.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::memory_capture;
use lynx_browser_protocol::remote::HostTool;
use lynx_core::bots::bot_connections::{self, BotConnections, ConnectionAction, ConnectionUpdate};
use lynx_core::bots::bot_skills::FolderSkills;
use lynx_core::bots::bot_triggers::{self, BotTriggers, TriggerJob, TriggerStatus};
use lynx_core::bots::connector_tools;
use lynx_core::bots::trigger_checks::CheckProfile;
use lynx_core::bots::trigger_refusal::Refused;
use lynx_core::bots::trigger_run::{
    self, GitHubReviewDraft, GitHubReviewPublishError, TriggerPorts, TriggerTools,
};
use lynx_core::bots::{
    bot_folder, bot_memory, bot_move, bot_trigger_admission as admission, claude_launch,
    claude_models,
};
use lynx_core::changes::commit_message_draft::ask_agent_without_tools;
use lynx_core::chat::ChatEvent;
use lynx_core::chat::chat_queue::Outgoing;
use lynx_core::chat::chat_sessions::{ChatAgent, ChatChoice};
use lynx_core::chat::conversation_key::SessionKey;
use lynx_core::chat::restricted;
use lynx_core::private_file;
use lynx_core::process::bounded_command::run_bounded;
use lynx_core::storage::NewChatMessage;
use serde_json::{Value, json};

use super::Daemon;
use crate::browser_daemon::{NO_DESKTOP, refusal};
use crate::browser_tools;

/// A run may wait for its one test run.
const TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// A page of a pull request's diff, as large as a tool answer should be.
const DIFF_PAGE: usize = 60 * 1024;

pub(super) struct Triggers {
    pub(super) rules: Arc<BotTriggers>,
    pub(super) connections: Arc<BotConnections>,
    pub(super) running: AtomicBool,
    tools: TriggerTools,
    /// The run whose tools are answering.
    active: Mutex<HashMap<String, Arc<TriggerJob>>>,
}

impl Triggers {
    pub(super) fn open(dir: &Path, bots: PathBuf) -> Self {
        let connections = Arc::new(BotConnections::without_grants(
            dir.join("bot-connections.json"),
        ));
        let rules = Arc::new(BotTriggers::new(bots, connections.clone()));
        rules.set_skills(Arc::new(FolderSkills));
        Self {
            tools: TriggerTools::new(rules.clone()),
            active: Mutex::default(),
            rules,
            connections,
            running: AtomicBool::new(false),
        }
    }

    /// Whether an event may still arrive or a run is going, which keeps the daemon up.
    pub(super) fn waiting(&self) -> bool {
        self.running.load(Ordering::Acquire)
            || self
                .rules
                .active()
                .map(|rules| !rules.is_empty())
                // Unreadable rules may still be on.
                .unwrap_or(true)
    }

    pub(super) fn connect(
        &self,
        bot: &str,
        request: ConnectionAction,
    ) -> Result<ConnectionUpdate, Refused> {
        let bots = self.rules.bots_dir().to_path_buf();
        bot_connections::manage(&self.connections, &self.rules, &bots, bot, request)
    }
}

/// Takes the queued runs one at a time, for as long as the daemon lives.
pub(super) fn serve(daemon: Arc<Daemon>) {
    let rules = daemon.triggers.rules.clone();
    // The daemon's lock makes this the only runner.
    if rules.recover().is_err() {
        eprintln!("bot trigger runs could not be recovered");
        return;
    }
    // Before the socket listens: a request for the receiver must find the runner there.
    rules.desktop_ready();
    std::thread::spawn(move || {
        loop {
            daemon.triggers.running.store(true, Ordering::Release);
            let claimed = daemon.claim();
            let worked = claimed.is_some();
            if let Some(job) = claimed {
                let job = Arc::new(job);
                let (status, detail) = daemon.run_trigger(&job);
                if let Err(error) = rules.finish(&job, status, detail) {
                    eprintln!("could not record a trigger run: {error}");
                }
            }
            daemon.triggers.running.store(false, Ordering::Release);
            if !worked {
                rules.wait_for_work(Duration::from_secs(3));
            }
        }
    });
}

/// What the desktop answers to a run, or that it is not there to answer.
fn ask_desktop(session: &str, tool: &str, arguments: Value) -> Result<String, Option<String>> {
    let answer = browser_tools::call(HostTool {
        worktree: String::new(),
        session: session.to_owned(),
        agent: "claude".to_owned(),
        name: tool.to_owned(),
        arguments,
    });
    if answer == refusal(NO_DESKTOP) {
        return Err(None);
    }
    let text = answer["content"][0]["text"].as_str().unwrap_or_default();
    if answer["isError"] == true {
        Err(Some(text.to_owned()))
    } else {
        Ok(text.to_owned())
    }
}

fn session_of(job: &TriggerJob) -> SessionKey {
    SessionKey::thread(&job.bot, &format!("auto-{}", job.id))
}

impl Daemon {
    fn has_accounts(&self, bot: &str) -> bool {
        let setup = self.setup.lock().unwrap_or_else(PoisonError::into_inner);
        setup.desktop_accounts.iter().any(|id| id == bot)
    }

    /// The next run that can go. One whose bot reads accounts of the desktop waits for it.
    fn claim(&self) -> Option<TriggerJob> {
        let rules = &self.triggers.rules;
        let queued = rules.queued_rules().ok()?;
        let waiting = queued.iter().find(|(_, bot)| self.has_accounts(bot));
        let away = waiting.is_some_and(|(_, bot)| {
            let probe = SessionKey::thread(bot, "auto-probe").to_string();
            ask_desktop(&probe, trigger_run::DESKTOP_PROBE, json!({})) == Err(None)
        });
        if !away {
            return rules.claim().ok().flatten();
        }
        let ready: Vec<&str> = queued
            .iter()
            .filter(|(_, bot)| !self.has_accounts(bot))
            .map(|(rule, _)| rule.as_str())
            .collect();
        rules.claim_for(&ready).ok().flatten()
    }

    /// A tool called from the shell of a run.
    pub(super) fn trigger_tool(
        self: &Arc<Self>,
        session: &str,
        tool: &str,
        arguments: serde_json::Value,
    ) -> Result<String, String> {
        let job = self
            .triggers
            .active
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(session)
            .cloned()
            .ok_or("This trigger execution is not active.")?;
        if matches!(
            tool,
            connector_tools::CATALOG_LIST | connector_tools::CATALOG_READ
        ) && self.has_accounts(&job.bot)
        {
            self.triggers.tools.still_valid(&job)?;
            return ask_desktop(session, tool, arguments)
                .map_err(|error| error.unwrap_or_else(|| NO_DESKTOP.to_owned()));
        }
        self.triggers
            .tools
            .call(&HostRun(self.clone()), &job, tool, arguments)
    }

    fn run_trigger(
        self: &Arc<Self>,
        job: &Arc<TriggerJob>,
    ) -> (TriggerStatus, Option<&'static str>) {
        let rules = &self.triggers.rules;
        if !rules.valid_job(job) {
            return (
                TriggerStatus::Skipped,
                Some("The trigger, bot or source is no longer active."),
            );
        }
        if let Err(reason) = admission::admit(&job.event, |repository, login| {
            admission::can_write(repository, login, self.path.as_deref())
        }) {
            return (TriggerStatus::Held, Some(reason));
        }
        let Ok(folder) = bot_folder::BotFolder::existing(&self.bots, &job.bot) else {
            return (
                TriggerStatus::Skipped,
                Some("The bot is no longer available."),
            );
        };
        if bot_move::moving(folder.dir()).is_some() {
            return (TriggerStatus::Skipped, Some("The bot is being moved."));
        }
        let Ok(settings) = folder.settings() else {
            return (
                TriggerStatus::Skipped,
                Some("The bot is no longer available."),
            );
        };
        let Ok(input) = bot_triggers::prompt(rules.skills(), &job.config, &job.event, folder.dir())
        else {
            return (
                TriggerStatus::Failed,
                Some("The configured trigger skill or instruction is unavailable."),
            );
        };
        let other = memory_capture::other_engine(&settings.provider);
        let run_rules = if other.is_some() {
            admission::REPORT_ONLY_RULES
        } else {
            admission::RULES
        };
        let input = format!("{input}\n\n{run_rules}");
        let session = session_of(job);
        let conversation = session.conversation().to_string();
        let history = &self.chat.history;
        let at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_millis() as i64);
        let worktree = folder.dir().display().to_string();
        let recorded = rules.conversation(job, &conversation).is_ok()
            && history
                .sent(&NewChatMessage {
                    chat: &conversation,
                    worktree: &worktree,
                    agent: match settings.provider.as_str() {
                        "chatgpt" => "codex",
                        "opencode" => "opencode",
                        _ => "claude",
                    },
                    model: settings.model.as_deref(),
                    effort: None,
                    mode: None,
                    text: &input,
                    images: &[],
                    at,
                })
                .is_ok();
        if !recorded {
            return (
                TriggerStatus::Failed,
                Some("The execution conversation could not be created."),
            );
        }
        let title: String = job.config.name.chars().take(54).collect();
        let _ = history.database().set_chat_title(&conversation, &title);
        let model = settings.model.as_deref();
        let reply = match other {
            Some(agent) => {
                let instructions = folder.instructions().unwrap_or_default();
                let prompt = format!(
                    "{}\n\n{input}",
                    trigger_run::system_prompt(&instructions, None, true)
                );
                ask_agent_without_tools(folder.dir(), agent, model, &prompt).ok()
            }
            None => self.ask_claude(&folder, job, &session.to_string(), model, &input),
        };
        let changed = self.triggers.tools.finish(&job.id);
        // A pause or removal while it ran drops what it said.
        if !rules.valid_job(job) {
            let _ = history.delete(&conversation);
            return (
                TriggerStatus::Skipped,
                Some("The trigger was changed while the bot ran."),
            );
        }
        match reply {
            Some(text) if !changed && admission::is_silent(&text) => {
                let _ = history.delete(&conversation);
                let _ = rules.forget_conversation(job);
                (TriggerStatus::Succeeded, None)
            }
            Some(text) => {
                self.record(&conversation, &ChatEvent::Message { text });
                self.record(
                    &conversation,
                    &ChatEvent::TurnEnded {
                        stop_reason: "end_turn".to_owned(),
                    },
                );
                (TriggerStatus::Succeeded, None)
            }
            None => {
                let failed = "The bot did not finish successfully.";
                self.record(
                    &conversation,
                    &ChatEvent::Failed {
                        message: failed.to_owned(),
                    },
                );
                (TriggerStatus::Failed, Some(failed))
            }
        }
    }

    fn record(&self, conversation: &str, event: &ChatEvent) {
        if let Err(error) = self.chat.history.record(conversation, event) {
            eprintln!("could not save a trigger's report: {error}");
        }
    }

    /// No MCP, settings, hooks or skills of the host's owner or of any folder; the shell runs only
    /// the CLI, which answers this run's tools.
    fn ask_claude(
        &self,
        folder: &bot_folder::BotFolder,
        job: &Arc<TriggerJob>,
        session: &str,
        model: Option<&str>,
        input: &str,
    ) -> Option<String> {
        let dir = folder.dir();
        let cli = std::env::current_exe().ok()?;
        let mut tools = trigger_run::definitions(true);
        if self.has_accounts(&job.bot) {
            tools.extend(connector_tools::definitions().into_iter().filter(|tool| {
                tool["name"] == connector_tools::CATALOG_LIST
                    || tool["name"] == connector_tools::CATALOG_READ
            }));
        }
        let mut prompt =
            trigger_run::system_prompt(&folder.instructions().ok()?, Some((&cli, &tools)), false);
        if let Some(memory) = bot_memory::prompt_section(dir) {
            prompt = format!("{prompt}\n\n{memory}");
        }
        let prompt_file = dir.join(".run").join("trigger-prompt.txt");
        private_file::write(&prompt_file, prompt.as_bytes()).ok()?;
        let mut settings = claude_launch::cli_settings_json(
            claude_launch::claude_md_excludes(dir, &self.home),
            None,
        );
        settings["disableClaudeAiConnectors"] = true.into();
        let mut command = Command::new(claude_models::executable().ok()?);
        command
            .args([
                "-p",
                "--tools",
                "Bash",
                "--permission-mode",
                "dontAsk",
                "--disallowedTools",
                "mcp__*",
                "--strict-mcp-config",
                "--disable-slash-commands",
                "--no-session-persistence",
                "--setting-sources",
                "",
                "--allowedTools",
            ])
            .arg(format!("Bash({} --cli *)", cli.display()))
            .arg("--settings")
            .arg(settings.to_string())
            .arg("--system-prompt-file")
            .arg(&prompt_file)
            .current_dir(dir)
            .env_remove("CLAUDECODE");
        if let Some(model) = model {
            command.args(["--model", model]);
        }
        if let Some(path) = &self.path {
            command.env("PATH", path);
        }
        command.envs(self.hub.session_env(session));
        // The hub runs a tool only for a registered session; this one reports no hooks.
        self.hub.register_sink(session, Arc::new(|_| true));
        self.triggers
            .active
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(session.to_owned(), job.clone());
        let output = run_bounded(&mut command, input.as_bytes(), TIMEOUT);
        self.triggers
            .active
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(session);
        self.hub.unregister(session);
        let output = output.ok()?;
        let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        (output.status.success() && !text.is_empty()).then_some(text)
    }

    fn gh(&self, endpoint: &str) -> Result<serde_json::Value, String> {
        let mut command = Command::new("gh");
        command
            .args(["api", endpoint])
            .env("GH_PROMPT_DISABLED", "1");
        if let Some(path) = &self.path {
            command.env("PATH", path);
        }
        let output = run_bounded(&mut command, &[], Duration::from_secs(30))
            .ok()
            .filter(|output| output.status.success())
            .ok_or("GitHub could not be read with this host's gh login.")?;
        serde_json::from_slice(&output.stdout).map_err(|_| "GitHub answered unreadably.".into())
    }
}

/// What a host brings to a run: its registered checkouts, its `gh` login and, through the
/// desktop, the bot's connected accounts. Without those, publishing goes by the runner's App key.
struct HostRun(Arc<Daemon>);

impl TriggerPorts for HostRun {
    fn checkout(&self, profile: &CheckProfile) -> Result<PathBuf, String> {
        self.0
            .projects()
            .iter()
            .find(|project| project.id == profile.project_id && project.path == profile.worktree)
            .and_then(|project| Path::new(&project.path).canonicalize().ok())
            .ok_or_else(|| "The check profile's project is not registered.".into())
    }

    fn read_pull(
        &self,
        job: &TriggerJob,
        repository: u64,
        pull: u64,
        head: &str,
        page: Option<u32>,
    ) -> Result<String, String> {
        if self.0.has_accounts(&job.bot) {
            let arguments = json!({
                "repository": repository, "pull": pull, "head": head, "page": page,
            });
            // A repository none of its accounts cover is still read with this host's `gh`.
            if let Ok(text) =
                ask_desktop(&session_of(job).to_string(), trigger_run::PULL, arguments)
            {
                return Ok(text);
            }
        }
        self.0.read_pull_with_gh(job, repository, pull, head, page)
    }

    fn publish_connected(
        &self,
        job: &Arc<TriggerJob>,
        base_sha: &str,
        draft: &GitHubReviewDraft,
    ) -> Option<Result<String, String>> {
        if !self.0.has_accounts(&job.bot) {
            return None;
        }
        let (repository, pull, head) = match trigger_run::pull_identity(job) {
            Ok(identity) => identity,
            Err(error) => return Some(Err(error)),
        };
        let rules = &self.0.triggers.rules;
        match rules.reserve_publication(job, repository, pull, head) {
            Ok(true) => {}
            Ok(false) => {
                return Some(Err(
                    "A review of this revision has already been attempted by this bot. Check GitHub."
                        .into(),
                ));
            }
            Err(_) => {
                return Some(Err(
                    "This trigger changed or the review could not be recorded safely.".into(),
                ));
            }
        }
        let release = || {
            let _ = rules.release_publication(job, repository, pull, head);
        };
        let arguments = json!({
            "repository": repository, "pull": pull, "head": head,
            "base": base_sha, "draft": draft,
        });
        match ask_desktop(&session_of(job).to_string(), trigger_run::POST, arguments) {
            Ok(text) => {
                let answer: Value = serde_json::from_str(&text).unwrap_or_default();
                if answer["connected"] == false {
                    // None of its accounts publish there.
                    release();
                    None
                } else if let Some(reason) = answer["refused"].as_str() {
                    release();
                    Some(Err(reason.to_owned()))
                } else {
                    Some(Ok(text))
                }
            }
            // No answer is not a refusal: the review may be up, so the revision stays reserved.
            Err(_) => Some(Err(GitHubReviewPublishError::Unconfirmed.to_string())),
        }
    }

    /// A conversation of this host, held to `restricted`'s rules by its id, in a new worktree.
    fn change_code(
        &self,
        job: &TriggerJob,
        repository: &str,
        task: &str,
    ) -> Result<String, String> {
        let daemon = &self.0;
        let mut found = daemon
            .projects()
            .into_iter()
            .filter(|project| admission::origin_is(Path::new(&project.path), repository));
        let project = found
            .next()
            .filter(|_| found.next().is_none())
            .ok_or("No single registered project has this repository as its origin.")?;
        let name = format!(
            "lynx-trigger-{}",
            job.id.chars().take(8).collect::<String>()
        );
        let worktree = daemon.add_worktree(Path::new(&project.path), &name)?;
        let session = format!("{}{}", restricted::PREFIX, uuid::Uuid::new_v4());
        let host = daemon
            .projects
            .open(daemon, &session)
            .map_err(|error| error.to_string())?;
        // Announced first: a desktop that follows it from the start misses nothing.
        daemon.bridge_queue(
            &session_of(job).to_string(),
            "triggered",
            json!({ "session": session, "worktree": worktree }),
        )?;
        let message = Outgoing {
            worktree: worktree.clone(),
            agent: ChatAgent::Claude,
            choice: restricted::restrict(ChatChoice::default()),
            text: admission::task(repository, task),
            images: Vec::new(),
            to: None,
            origin: None,
        };
        host.chat
            .enqueue(&session, &message)
            .map_err(|error| error.to_string())?;
        Ok(format!(
            "An agent started in the new worktree {worktree}. The person follows it and answers what it asks; you will not hear from it."
        ))
    }
}

impl Daemon {
    fn read_pull_with_gh(
        &self,
        job: &TriggerJob,
        repository: u64,
        pull: u64,
        head: &str,
        page: Option<u32>,
    ) -> Result<String, String> {
        // The name comes from the signed event; `gh` is asked for nothing the bot wrote.
        let name = job
            .event
            .repository
            .as_deref()
            .filter(|name| {
                name.split('/').count() == 2
                    && name.split('/').all(|part| {
                        !matches!(part, "" | "." | "..")
                            && part.bytes().all(|b| {
                                b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')
                            })
                    })
            })
            .ok_or("This execution names no repository.")?;
        let details = self.gh(&format!("repos/{name}/pulls/{pull}"))?;
        if details["base"]["repo"]["id"] != repository
            || details["head"]["sha"] != head
            || details["state"] != "open"
        {
            return Err("The pull request changed or closed. Wait for its next event.".into());
        }
        let mut answer = serde_json::json!({
            "title": details["title"],
            "body": details["body"],
            "author": details["user"]["login"],
            "headSha": head,
            "baseSha": details["base"]["sha"],
            "changedFiles": details["changed_files"],
        });
        if let Some(page) = page {
            let page = page.clamp(1, 10);
            let files = self.gh(&format!(
                "repos/{name}/pulls/{pull}/files?per_page=20&page={page}"
            ))?;
            let mut left = DIFF_PAGE;
            answer["files"] = files
                .as_array()
                .into_iter()
                .flatten()
                .map(|file| {
                    let patch = file["patch"].as_str().unwrap_or_default();
                    let mut end = patch.len().min(left);
                    while !patch.is_char_boundary(end) {
                        end -= 1;
                    }
                    left -= end;
                    serde_json::json!({
                        "path": file["filename"],
                        "status": file["status"],
                        "patch": &patch[..end],
                        "truncated": end < patch.len(),
                    })
                })
                .collect();
        }
        Ok(answer.to_string())
    }
}

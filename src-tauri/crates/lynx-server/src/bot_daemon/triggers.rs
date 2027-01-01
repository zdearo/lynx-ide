//! The triggers of this host's bots, run with the desktop away. The queue, the signed receiver (on
//! loopback only) and who may start a run alone are the core's, as on the desktop. A run here only
//! reports: one question to Claude Code with no tools, outside every live conversation. It reads no
//! pull request, runs no check, publishes nothing and starts no code change.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::memory_capture;
use lynx_core::bots::bot_connections::{self, BotConnections, ConnectionAction, ConnectionUpdate};
use lynx_core::bots::bot_triggers::{self, BotTriggers, TriggerJob, TriggerStatus};
use lynx_core::bots::trigger_refusal::Refused;
use lynx_core::bots::{
    bot_folder, bot_move, bot_trigger_admission as admission, claude_launch, claude_models,
};
use lynx_core::changes::commit_message_draft::ask_agent_without_tools;
use lynx_core::chat::ChatEvent;
use lynx_core::chat::conversation_key::SessionKey;
use lynx_core::process::bounded_command::run_bounded;
use lynx_core::storage::NewChatMessage;

use super::Daemon;

const TIMEOUT: Duration = Duration::from_secs(180);

pub(super) struct Triggers {
    pub(super) rules: Arc<BotTriggers>,
    pub(super) connections: Arc<BotConnections>,
    pub(super) running: AtomicBool,
}

impl Triggers {
    pub(super) fn open(dir: &Path, bots: PathBuf) -> Self {
        let connections = Arc::new(BotConnections::without_grants(
            dir.join("bot-connections.json"),
        ));
        Self {
            rules: Arc::new(BotTriggers::new(bots, connections.clone())),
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
    std::thread::spawn(move || {
        let rules = daemon.triggers.rules.clone();
        // The daemon's lock makes this the only runner.
        if rules.recover().is_err() {
            eprintln!("bot trigger runs could not be recovered");
            return;
        }
        rules.desktop_ready();
        loop {
            daemon.triggers.running.store(true, Ordering::Release);
            let claimed = rules.claim();
            if let Ok(Some(job)) = &claimed {
                let (status, detail) = daemon.run_trigger(job);
                if let Err(error) = rules.finish(job, status, detail) {
                    eprintln!("could not record a trigger run: {error}");
                }
            }
            daemon.triggers.running.store(false, Ordering::Release);
            if !matches!(claimed, Ok(Some(_))) {
                rules.wait_for_work(Duration::from_secs(3));
            }
        }
    });
}

impl Daemon {
    fn run_trigger(&self, job: &TriggerJob) -> (TriggerStatus, Option<&'static str>) {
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
        let Ok(input) = bot_triggers::prompt(None, &job.config, &job.event, folder.dir()) else {
            return (
                TriggerStatus::Failed,
                Some("The trigger's instructions use a skill, which a host does not have yet."),
            );
        };
        let input = format!(
            "{input}\n\nThis host gives the run no tools: report from the facts above.\n{}",
            admission::REPORT_ONLY_RULES
        );
        let session = SessionKey::thread(&job.bot, &format!("auto-{}", job.id));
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
        let reply = match memory_capture::other_engine(&settings.provider) {
            Some(agent) => {
                let rules = std::fs::read_to_string(folder.dir().join("INSTRUCTIONS.md"))
                    .unwrap_or_default();
                let prompt = format!("{rules}\n\n{input}");
                ask_agent_without_tools(folder.dir(), agent, model, &prompt).ok()
            }
            None => self.ask_report(folder.dir(), model, &input),
        };
        // A pause or removal while it ran drops what it said.
        if !rules.valid_job(job) {
            let _ = history.delete(&conversation);
            return (
                TriggerStatus::Skipped,
                Some("The trigger was changed while the bot ran."),
            );
        }
        match reply {
            Some(text) if admission::is_silent(&text) => {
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

    /// No tools, no MCP, no settings, hooks or skills of the host's owner or of any folder.
    fn ask_report(&self, dir: &Path, model: Option<&str>, input: &str) -> Option<String> {
        let settings = claude_launch::cli_settings_json(
            claude_launch::claude_md_excludes(dir, &self.home),
            None,
        );
        let mut command = Command::new(claude_models::executable().ok()?);
        command
            .args([
                "-p",
                "--tools",
                "",
                "--strict-mcp-config",
                "--disable-slash-commands",
                "--no-session-persistence",
                "--setting-sources",
                "",
                "--settings",
            ])
            .arg(settings.to_string())
            .arg("--system-prompt-file")
            .arg(dir.join("INSTRUCTIONS.md"))
            .current_dir(dir)
            .env_remove("CLAUDECODE");
        if let Some(model) = model {
            command.args(["--model", model]);
        }
        if let Some(path) = &self.path {
            command.env("PATH", path);
        }
        let output = run_bounded(&mut command, input.as_bytes(), TIMEOUT).ok()?;
        let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        (output.status.success() && !text.is_empty()).then_some(text)
    }
}

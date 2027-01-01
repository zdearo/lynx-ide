//! Memory filed on its own, as the desktop does: every few turns of a conversation, one question to
//! the bot's engine, with no tools, reads what was said since the last time.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use lynx_core::bots::{
    bot_folder, bot_memory, bot_memory_capture, bot_topics, claude_launch, claude_models,
};
use lynx_core::changes::commit_message_draft::ask_agent_without_tools;
use lynx_core::changes::draft_preferences::CommitMessageAgent;
use lynx_core::process::bounded_command::run_bounded;
use lynx_core::storage::Database;

const EVERY: u32 = 4;
const TIMEOUT: Duration = Duration::from_secs(120);

/// The engines asked through their own one-shot command.
pub(super) fn other_engine(provider: &str) -> Option<CommitMessageAgent> {
    match provider {
        "chatgpt" => Some(CommitMessageAgent::Codex),
        "opencode" => Some(CommitMessageAgent::Opencode),
        _ => None,
    }
}

pub(super) struct Capture {
    /// The desktop's setting, as its last message said it.
    pub(super) on: AtomicBool,
    /// Per conversation: turns since the last pass, and how many messages were read.
    // shortcut: kept in memory, so a new daemon reads a conversation again; filing skips what is known.
    read: Mutex<HashMap<String, (u32, usize)>>,
    /// One question at a time.
    asking: Mutex<HashSet<String>>,
    path: Option<String>,
    home: PathBuf,
}

impl Capture {
    pub(super) fn new(home: PathBuf, path: Option<String>) -> Self {
        Self {
            on: AtomicBool::new(false),
            read: Mutex::default(),
            asking: Mutex::default(),
            path,
            home,
        }
    }

    /// Whether a question is running, which keeps the daemon up.
    pub(super) fn busy(&self) -> bool {
        !self
            .asking
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty()
    }

    /// Counts a turn of `session` and says whether it is time to file.
    pub(super) fn turn_ended(&self, session: &str) -> bool {
        if !self.on.load(Ordering::Relaxed) {
            return false;
        }
        let mut read = self.read.lock().unwrap_or_else(PoisonError::into_inner);
        let (turns, _) = read.entry(session.to_owned()).or_default();
        *turns += 1;
        if *turns < EVERY {
            return false;
        }
        *turns = 0;
        self.asking
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(session.to_owned())
    }

    /// Files what `session` said since the last pass. A failure reads the same messages next time.
    pub(super) fn file(&self, database: &Database, bots: &Path, bot: &str, session: &str) {
        let from = self
            .read
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(session)
            .map_or(0, |(_, upto)| *upto);
        if let Some(upto) = self.pass(database, bots, bot, session, from)
            && let Some(state) = self
                .read
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get_mut(session)
        {
            state.1 = upto;
        }
        self.asking
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(session);
    }

    fn pass(
        &self,
        database: &Database,
        bots: &Path,
        bot: &str,
        session: &str,
        from: usize,
    ) -> Option<usize> {
        let folder = bot_folder::BotFolder::existing(bots, bot).ok()?;
        let dir = folder.dir();
        let settings = folder.settings().ok()?;
        let (name, provider, model) = (settings.name, settings.provider, settings.model);
        let said = database.chat_said(session).ok()?;
        let fresh = said.get(from.min(said.len())..)?;
        if !fresh.iter().any(|(kind, _)| kind == "user") {
            return Some(said.len());
        }
        let turns: Vec<String> = fresh
            .iter()
            .map(|(kind, text)| {
                let author = if kind == "user" { "Pessoa" } else { &name };
                format!("{author}: {text}")
            })
            .collect();
        let question = bot_memory_capture::prompt(
            &bot_memory::read(dir),
            &bot_topics::list(dir),
            &turns.join("\n"),
        );
        let answer = match other_engine(&provider) {
            Some(agent) => {
                let prompt = format!("{}\n\n{question}", bot_memory_capture::INSTRUCTIONS);
                ask_agent_without_tools(dir, agent, model.as_deref(), &prompt).ok()?
            }
            None => ask_claude(
                &self.home,
                self.path.as_deref(),
                dir,
                bot_memory_capture::INSTRUCTIONS,
                &question,
            )?,
        };
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let notes = bot_memory_capture::parse(&answer);
        bot_memory_capture::apply(dir, &notes, &today);
        Some(said.len())
    }
}

/// One question to Claude in `dir`, with no tools.
pub(super) fn ask_claude(
    home: &Path,
    path: Option<&str>,
    dir: &Path,
    instructions: &str,
    question: &str,
) -> Option<String> {
    let settings =
        claude_launch::cli_settings_json(claude_launch::claude_md_excludes(dir, home), None);
    let mut command = Command::new(claude_models::executable().ok()?);
    command
        .args([
            "-p",
            "--tools",
            "",
            "--strict-mcp-config",
            "--no-session-persistence",
        ])
        .args(["--setting-sources", "project", "--settings"])
        .arg(settings.to_string())
        .arg("--system-prompt")
        .arg(instructions)
        .current_dir(dir)
        .env_remove("CLAUDECODE");
    if let Some(path) = path {
        command.env("PATH", path);
    }
    let output = run_bounded(&mut command, question.as_bytes(), TIMEOUT).ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

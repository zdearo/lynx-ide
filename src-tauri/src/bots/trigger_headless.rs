//! Host-side admission and shared bot runtime boot, independent of a desktop/window.
//!
//! The owner must explicitly provision a separate private profile. This is not an
//! installation path or a sync mechanism. The first adapter runs report-only Claude turns:
//! no MCP, commands, file tools or Team. Explicitly scoped tool capabilities need a host adapter.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{ErrorKind, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Deserialize;
use uuid::Uuid;

use super::bot_chat::{BotChat, BotReply};
use super::bot_connections::{
    BotConnections, ConnectionAction, ConnectionKind, NewLocalWebhook, read_incarnation,
};
use super::bot_execution_policy::{self, ExecutionMode};
use super::bot_folder::{self, BotFolder};
use super::bot_triggers::{
    self, BotTriggers, TriggerConfig, TriggerEventKind, TriggerJob, TriggerRequest, TriggerStatus,
};
use super::conversation_key::ConversationKey;
use super::trigger_webhook_payload::WebhookPayloadConfig;
use super::trigger_webhook_receiver as receiver;
use super::{bot_mcp, bot_skills, bot_thread, claude_cli::ClaudeCli};
use crate::error::AppError;

const ENROLLMENT: &str = "headless-profile.json";
const LEASE: &str = "bot-trigger-runner.lock";
const CAP: u64 = 64 * 1024;
const INTERVAL: Duration = Duration::from_secs(3);

#[derive(Debug, thiserror::Error)]
pub enum HeadlessError {
    #[error("Use a separate, private Linux host profile owned by an unprivileged account.")]
    Profile,
    #[error("The host bot profile is not enrolled or its enrollment is unreadable.")]
    Enrollment,
    #[error("This host profile already has a running bot service.")]
    InUse,
    #[error("This trigger is not assigned to this host and bot identity.")]
    Assignment,
    #[error("This bot needs a provider or tools the headless host cannot safely run yet.")]
    Unsupported,
    #[error("The host needs an explicitly selected Claude Code executable.")]
    Provider,
    #[error("The host trigger database could not be read or written.")]
    Store,
    #[error("The direct webhook receiver could not listen on the configured loopback port.")]
    Receiver,
    #[error("Use a private, owner-readable JSON webhook configuration.")]
    WebhookConfig,
    #[error("Could not configure the webhook: {0}")]
    WebhookSetup(#[from] AppError),
    #[error("A protected conversation cannot be used for an unattended trigger.")]
    Confidential,
    #[error("The shared bot turn did not complete: {0}")]
    Turn(#[from] bot_folder::BotError),
}

impl From<lynx_core::bots::trigger_refusal::Refused> for HeadlessError {
    fn from(refused: lynx_core::bots::trigger_refusal::Refused) -> Self {
        Self::WebhookSetup(refused.into())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct WebhookSetup {
    name: String,
    instructions: String,
    #[serde(default)]
    public_origin: String,
    #[serde(default)]
    webhook_payload: Option<WebhookPayloadConfig>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Enrollment {
    version: u8,
    instance: UuidText,
    bots: BTreeMap<String, UuidText>,
}

#[derive(Deserialize)]
#[serde(transparent)]
struct UuidText(String);

impl UuidText {
    fn parse(&self) -> Result<Uuid, HeadlessError> {
        Uuid::parse_str(&self.0)
            .ok()
            .filter(|uuid| !uuid.is_nil() && uuid.simple().to_string() == self.0)
            .ok_or(HeadlessError::Enrollment)
    }
}

pub struct HeadlessTurn<'a> {
    /// Provisioned instance, bot incarnation, and durable ID from the authorized queue.
    pub host: Uuid,
    pub bot: &'a str,
    pub incarnation: Uuid,
    pub job: Uuid,
    /// The owner's saved instruction, plus for webhook rules the owner's selected
    /// event fields as data (see `bot_triggers::prompt`); never a raw body, URL, command, or chat.
    pub instruction: &'a str,
}

pub struct HeadlessBotRuntime {
    root: PathBuf,
    bots: PathBuf,
    instance: Uuid,
    uid: u32,
    chat: Arc<BotChat>,
    serial: Mutex<()>,
    // Last field: release the exclusive writer after the bot runtime is gone. The lock is OS-owned
    // and released even after a crash; its inode is not replaced during regular operation.
    _lease: File,
}

impl HeadlessBotRuntime {
    /// Explicitly selected by owner setup, never the desktop data directory. Enrollment must
    /// pre-exist; opening cannot grant a bot, create accounts, or install executables.
    pub fn open(root: &Path, executable: &Path) -> Result<Self, HeadlessError> {
        let uid = fs::metadata("/proc/self")
            .map_err(|_| HeadlessError::Profile)?
            .uid();
        if uid == 0 || !root.is_absolute() || root.canonicalize().ok().as_deref() != Some(root) {
            return Err(HeadlessError::Profile);
        }
        private_dir(root, uid)?;
        let bots = root.join("bots");
        let home = root.join("provider-home");
        private_dir(&bots, uid)?;
        private_dir(&home, uid)?;
        private_dir(&home.join(".claude"), uid)?;
        let enrollment = read_enrollment(root, uid)?;
        let instance = enrollment.instance.parse()?;
        let executable = canonical_executable(executable)?;
        let lease = open_lease(root, uid)?;
        let cli = Arc::new(ClaudeCli::new_headless(bots.clone(), home, executable));
        Ok(Self {
            root: root.to_owned(),
            chat: Arc::new(BotChat::new(bots.clone(), cli)),
            bots,
            instance,
            uid,
            serial: Mutex::new(()),
            _lease: lease,
        })
    }

    /// Dispatch an already-checked owner job. Re-reads enrollment to notice local revocation.
    /// An already completed job returns the same answer without another provider request.
    /// Interrupted turns remain interrupted; the daemon does not retry them autonomously.
    pub fn run(
        &self,
        turn: HeadlessTurn<'_>,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<BotReply, HeadlessError> {
        let _run = self.serial.lock().map_err(|_| HeadlessError::InUse)?;
        if turn.host != self.instance || turn.job.is_nil() || !bot_folder::valid_id(turn.bot) {
            return Err(HeadlessError::Assignment);
        }
        let enrollment = read_enrollment(&self.root, self.uid)?;
        if enrollment.instance.parse()? != self.instance {
            return Err(HeadlessError::Assignment);
        }
        let record = enrollment
            .bots
            .get(turn.bot)
            .ok_or(HeadlessError::Assignment)?;
        if record.parse()? != turn.incarnation {
            return Err(HeadlessError::Assignment);
        }
        let bot_dir = self.bots.join(turn.bot);
        owned_dir(&bot_dir, self.uid)?;
        if read_incarnation(&bot_dir).ok().flatten().as_deref() != Some(record.0.as_str()) {
            return Err(HeadlessError::Assignment);
        }

        let folder = self.report_bot(turn.bot)?;
        // Stable namespace cannot collide with a normal chat turn and binds one bot incarnation.
        let id = self.turn_id(turn.incarnation, turn.job);
        let thread = format!("auto-{}", id.simple());
        let threads_dir = bot_dir.join("threads");
        if threads_dir.exists() || fs::symlink_metadata(&threads_dir).is_ok() {
            owned_dir(&threads_dir, self.uid)?;
        }
        let thread_dir = threads_dir.join(&thread);
        match fs::symlink_metadata(&thread_dir) {
            Ok(_) => {
                owned_dir(&thread_dir, self.uid)?;
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {
                bot_thread::create_trigger(folder.dir(), &id.simple().to_string(), "Automation")?;
            }
            Err(_) => return Err(HeadlessError::Profile),
        }
        if self.chat.thread_is_confidential(turn.bot, &thread)? {
            return Err(HeadlessError::Confidential);
        }
        Ok(self.chat.send_turn(
            turn.bot,
            &thread,
            &id.to_string(),
            turn.instruction,
            on_text,
        )?)
    }
    fn report_bot(&self, bot: &str) -> Result<BotFolder, HeadlessError> {
        report_bot(&self.bots, self.uid, bot)
    }

    fn turn_id(&self, incarnation: Uuid, job: Uuid) -> Uuid {
        let mut bytes = [0; 32];
        bytes[..16].copy_from_slice(incarnation.as_bytes());
        bytes[16..].copy_from_slice(job.as_bytes());
        Uuid::new_v5(&self.instance, &bytes)
    }

    fn triggers(&self) -> Result<BotTriggers, HeadlessError> {
        let path = self.root.join("bot-connections.json");
        let database = owner_open_options()
            .write(true)
            .create(true)
            .mode(0o600)
            .open(self.root.join("bot-triggers.sqlite"))
            .map_err(|_| HeadlessError::Store)?;
        verify_file(&database, self.uid)?;
        // The daemon never follows links to a different machine's credentials or rules.
        for file in [
            "bot-connections.json",
            "bot-triggers.sqlite",
            "bot-triggers.sqlite-wal",
            "bot-triggers.sqlite-shm",
        ] {
            let path = self.root.join(file);
            match owner_open_options().open(path) {
                Ok(handle) => verify_file(&handle, self.uid)?,
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(_) => return Err(HeadlessError::Store),
            }
        }
        Ok(BotTriggers::new(
            self.bots.clone(),
            Arc::new(BotConnections::new(path)),
        ))
    }

    fn scan_once(&self, triggers: &BotTriggers) -> Result<(), HeadlessError> {
        let enrollment = read_enrollment(&self.root, self.uid)?;
        if enrollment.instance.parse()? != self.instance {
            return Err(HeadlessError::Assignment);
        }
        let rules: Vec<_> = triggers
            .active()
            .map_err(|_| HeadlessError::Store)?
            .into_iter()
            .filter(|rule| {
                let (bot, owner) = rule.binding();
                enrollment
                    .bots
                    .get(bot)
                    .is_some_and(|entry| entry.0 == owner)
                    && report_rule(rule.config())
                    && self.report_bot(bot).is_ok()
            })
            .collect();
        let allowed: Vec<&str> = rules.iter().map(|rule| rule.id()).collect();
        if let Some(job) = triggers
            .claim_for(&allowed)
            .map_err(|_| HeadlessError::Store)?
        {
            let (status, detail) = self.process_job(triggers, &job);
            triggers
                .finish(&job, status, detail)
                .map_err(|_| HeadlessError::Store)?;
        }
        Ok(())
    }

    fn process_job(
        &self,
        triggers: &BotTriggers,
        job: &TriggerJob,
    ) -> (TriggerStatus, Option<&'static str>) {
        if job.event.event != TriggerEventKind::WebhookReceived
            || !report_rule(&job.config)
            || !triggers.valid_job(job)
        {
            return (
                TriggerStatus::Skipped,
                Some("This host accepts only enrolled report-only webhook triggers."),
            );
        }
        let Ok(id) = Uuid::parse_str(&job.id) else {
            return (
                TriggerStatus::Failed,
                Some("The stored job identifier is invalid."),
            );
        };
        let dir = self.bots.join(&job.bot);
        let incarnation = read_incarnation(&dir)
            .ok()
            .flatten()
            .and_then(|id| Uuid::parse_str(&id).ok());
        let Some(incarnation) = incarnation else {
            return (
                TriggerStatus::Skipped,
                Some("The assigned bot is no longer available."),
            );
        };
        // Keep only the selected scalars from this enrolled rule, not repository metadata.
        let event = bot_triggers::TriggerEvent {
            id: job.event.id,
            at: job.event.at,
            event: TriggerEventKind::WebhookReceived,
            repository_id: None,
            repository: None,
            branch: None,
            pull_request: None,
            head_sha: None,
            draft: false,
            fork: false,
            labels: Vec::new(),
            run_id: None,
            webhook_context: job.event.webhook_context.clone(),
            sender: None,
            approved: false,
        };
        let Ok(instruction) = bot_triggers::prompt(
            Some(&super::bot_triggers::FolderSkills),
            &job.config,
            &event,
            &dir,
        ) else {
            return (
                TriggerStatus::Failed,
                Some("The saved trigger instruction could not be loaded."),
            );
        };
        if !triggers.valid_job(job) {
            return (
                TriggerStatus::Skipped,
                Some("The rule or connection changed before the host started."),
            );
        }
        let turn = HeadlessTurn {
            host: self.instance,
            bot: &job.bot,
            incarnation,
            job: id,
            instruction: &instruction,
        };
        match self.run(turn, &mut |_| {}) {
            Ok(reply) => {
                let key = ConversationKey::Thread {
                    bot: job.bot.clone(),
                    thread: format!("auto-{}", self.turn_id(incarnation, id).simple()),
                };
                if triggers.conversation(job, &key.to_string()).is_err() {
                    return (
                        TriggerStatus::Failed,
                        Some("The host could not record the conversation link."),
                    );
                }
                if reply.ok {
                    (TriggerStatus::Succeeded, None)
                } else {
                    (
                        TriggerStatus::Failed,
                        Some("The provider could not produce a report."),
                    )
                }
            }
            Err(
                HeadlessError::Assignment
                | HeadlessError::Unsupported
                | HeadlessError::Confidential,
            ) => (
                TriggerStatus::Skipped,
                Some("The host's enrollment or bot capabilities did not allow this run."),
            ),
            Err(HeadlessError::Turn(bot_folder::BotError::TurnInterrupted)) => (
                TriggerStatus::Interrupted,
                Some("This turn was interrupted; it was not replayed automatically."),
            ),
            Err(_) => (
                TriggerStatus::Failed,
                Some("The host could not run this bot."),
            ),
        }
    }

    fn listen(&self, triggers: &Arc<BotTriggers>) -> Result<u16, HeadlessError> {
        let port = receiver::configured_port().map_err(|_| HeadlessError::Receiver)?;
        let root = self.root.clone();
        let bots = self.bots.clone();
        let uid = self.uid;
        let instance = self.instance;
        triggers
            .ensure_receiver(
                port,
                Arc::new(move |bot, owner, cfg| {
                    report_rule(cfg)
                        && report_bot(&bots, uid, bot).is_ok()
                        && read_enrollment(&root, uid).is_ok_and(|enrollment| {
                            enrollment.instance.parse().ok() == Some(instance)
                                && enrollment
                                    .bots
                                    .get(bot)
                                    .is_some_and(|entry| entry.0 == owner)
                        })
                }),
            )
            .map_err(|_| HeadlessError::Receiver)
    }

    fn setup_webhook(&self, bot: &str, path: &Path) -> Result<(), HeadlessError> {
        let folder = self.report_bot(bot)?;
        let owner = read_incarnation(folder.dir())?.ok_or(HeadlessError::Assignment)?;
        let enrollment = read_enrollment(&self.root, self.uid)?;
        if enrollment.instance.parse()? != self.instance
            || !enrollment
                .bots
                .get(bot)
                .is_some_and(|entry| entry.0 == owner)
        {
            return Err(HeadlessError::Assignment);
        }
        let file = owner_open_options()
            .open(path)
            .map_err(|_| HeadlessError::WebhookConfig)?;
        verify_file(&file, self.uid).map_err(|_| HeadlessError::WebhookConfig)?;
        let mut bytes = Vec::new();
        file.take(CAP + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| HeadlessError::WebhookConfig)?;
        if bytes.len() as u64 > CAP {
            return Err(HeadlessError::WebhookConfig);
        }
        let config: WebhookSetup =
            serde_json::from_slice(&bytes).map_err(|_| HeadlessError::WebhookConfig)?;
        let triggers = Arc::new(self.triggers()?);
        let port = self.listen(&triggers)?;
        let service = triggers.connections();
        let (source, secret) = service.create_local(
            bot,
            &owner,
            NewLocalWebhook {
                kind: ConnectionKind::Generic,
                repo: "",
                github_grant: None,
                public_origin: &config.public_origin,
            },
            port,
        )?;
        let mut saved = None;
        let result = (|| {
            let cfg = TriggerConfig {
                name: config.name,
                source_id: source.clone(),
                events: vec![TriggerEventKind::WebhookReceived],
                target_branch: None,
                label: None,
                ignore_drafts: false,
                instructions: config.instructions,
                skill: None,
                allow_publish: false,
                check_profile: None,
                webhook_payload: config.webhook_payload,
            };
            if !report_rule(&cfg) {
                return Err(HeadlessError::Unsupported);
            }
            let view = triggers.handle(
                bot,
                TriggerRequest::Save {
                    id: None,
                    config: Box::new(cfg),
                },
            )?;
            saved = Some(BotTriggers::saved_rule_id(&view, &source)?);
            service.mutate_with_receiver(
                bot,
                &owner,
                ConnectionAction::Test { id: source.clone() },
                Some(port),
            )?;
            let view = service.mutate_with_receiver(
                bot,
                &owner,
                ConnectionAction::SetEnabled {
                    id: source.clone(),
                    enabled: true,
                },
                Some(port),
            )?;
            let item = view
                .connections
                .iter()
                .find(|item| item.id == source)
                .ok_or(HeadlessError::Store)?;
            // Finish activation before presenting a usable URL. No third-party requests are sent.
            triggers.handle(
                bot,
                TriggerRequest::Enable {
                    id: saved.clone().ok_or(HeadlessError::Store)?,
                    enabled: true,
                },
            )?;
            println!(
                "Local URL: {}",
                item.local_url.as_deref().ok_or(HeadlessError::Store)?
            );
            if item.local_url.as_deref() != Some(&item.url) {
                println!("Public URL (configure your proxy separately): {}", item.url);
            }
            println!(
                "Signing: X-Lynx-Timestamp (Unix seconds); HMAC-SHA256 over timestamp.rawJSON"
            );
            println!("Signing secret (shown once): {secret}");
            Ok(())
        })();
        if result.is_err() {
            if let Some(id) = saved {
                let _ = triggers.handle(bot, TriggerRequest::Remove { id });
            }
            let _ = service.mutate_with_receiver(
                bot,
                &owner,
                ConnectionAction::Remove { id: source },
                Some(port),
            );
        }
        result
    }

    fn serve(&self) -> Result<(), HeadlessError> {
        let triggers = Arc::new(self.triggers()?);
        triggers.recover().map_err(|_| HeadlessError::Store)?;
        if triggers
            .has_direct_sources()
            .map_err(|_| HeadlessError::Store)?
        {
            self.listen(&triggers)?;
        }
        let mut backoff = INTERVAL;
        loop {
            match self.scan_once(&triggers) {
                Ok(()) => backoff = INTERVAL,
                Err(error) => {
                    log::error!("headless trigger scan failed: {error}; retrying after backoff");
                    std::thread::sleep(backoff);
                    backoff = (backoff * 2).min(Duration::from_secs(30));
                    continue;
                }
            }
            triggers.wait_for_work(INTERVAL);
        }
    }
}

fn report_bot(bots: &Path, uid: u32, bot: &str) -> Result<BotFolder, HeadlessError> {
    if !bot_folder::valid_id(bot) {
        return Err(HeadlessError::Assignment);
    }
    owned_dir(&bots.join(bot), uid)?;
    let folder = BotFolder::existing(bots, bot)?;
    let settings = folder.settings().map_err(|_| HeadlessError::Enrollment)?;
    let mode = bot_execution_policy::mode_for(bots, bot).map_err(|_| HeadlessError::Enrollment)?;
    let (hosts, once) =
        bot_execution_policy::grants(bots, bot).map_err(|_| HeadlessError::Enrollment)?;
    if settings.provider != "claude"
        || mode != ExecutionMode::Worktree
        || !hosts.is_empty()
        || !once.is_empty()
        || !settings.projects.is_empty()
        || settings.default_project_id.is_some()
        || !settings.commands.is_empty()
        || settings.team.is_some()
        || bot_skills::any(folder.dir())
        || !bot_mcp::servers(folder.dir())?.is_empty()
    {
        return Err(HeadlessError::Unsupported);
    }
    Ok(folder)
}

fn report_rule(config: &TriggerConfig) -> bool {
    !config.allow_publish
        && config.check_profile.is_none()
        && config.skill_names().is_ok_and(|names| names.is_empty())
        && config.events == [TriggerEventKind::WebhookReceived]
}

/// The desktop binary dispatches this mode before initializing Tauri. Run it in the foreground
/// under an explicit unprivileged service account. Local provisioning/sign-in are separate.
pub(crate) fn run_if_requested(args: &[String]) -> Option<i32> {
    if args.get(1).map(String::as_str) != Some("--bot-host") {
        return None;
    }
    const USAGE: &str = "Usage:
  lynx-ide --bot-host serve --profile /absolute/host-profile --claude /absolute/claude
  lynx-ide --bot-host webhook --profile /absolute/host-profile --claude /absolute/claude --bot <id> --config /absolute/webhook.json";
    if args.get(2).map(String::as_str) == Some("--help") && args.len() == 3 {
        println!("{USAGE}");
        return Some(0);
    }
    let result = match args {
        [_, _, mode, profile_flag, profile, claude_flag, claude]
            if mode == "serve" && profile_flag == "--profile" && claude_flag == "--claude" =>
        {
            HeadlessBotRuntime::open(Path::new(profile), Path::new(claude))
                .and_then(|rt| rt.serve())
        }
        [
            _,
            _,
            mode,
            profile_flag,
            profile,
            claude_flag,
            claude,
            bot_flag,
            bot,
            config_flag,
            config,
        ] if mode == "webhook"
            && profile_flag == "--profile"
            && claude_flag == "--claude"
            && bot_flag == "--bot"
            && config_flag == "--config" =>
        {
            HeadlessBotRuntime::open(Path::new(profile), Path::new(claude))
                .and_then(|rt| rt.setup_webhook(bot, Path::new(config)))
        }
        _ => {
            eprintln!("{USAGE}");
            return Some(2);
        }
    };
    match result {
        Ok(()) => Some(0),
        Err(e) => {
            eprintln!("Lynx bot host: {e}");
            Some(1)
        }
    }
}

fn private_dir(path: &Path, uid: u32) -> Result<(), HeadlessError> {
    let metadata = owned_dir(path, uid)?;
    if metadata.permissions().mode() & 0o077 != 0 {
        return Err(HeadlessError::Profile);
    }
    Ok(())
}

fn owned_dir(path: &Path, uid: u32) -> Result<fs::Metadata, HeadlessError> {
    let metadata = fs::symlink_metadata(path).map_err(|_| HeadlessError::Profile)?;
    if !metadata.is_dir() || metadata.uid() != uid {
        return Err(HeadlessError::Profile);
    }
    Ok(metadata)
}

fn canonical_executable(path: &Path) -> Result<PathBuf, HeadlessError> {
    if !path.is_absolute() {
        return Err(HeadlessError::Provider);
    }
    let path = path.canonicalize().map_err(|_| HeadlessError::Provider)?;
    let meta = fs::metadata(&path).map_err(|_| HeadlessError::Provider)?;
    let mode = meta.permissions().mode();
    if !meta.is_file() || mode & 0o111 == 0 || mode & 0o6022 != 0 {
        return Err(HeadlessError::Provider);
    }
    Ok(path)
}

fn owner_open_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    // NONBLOCK keeps a misconfigured FIFO from hanging startup before it is rejected.
    options
        .read(true)
        .custom_flags((rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32);
    options
}

fn read_enrollment(root: &Path, uid: u32) -> Result<Enrollment, HeadlessError> {
    let file = owner_open_options()
        .open(root.join(ENROLLMENT))
        .map_err(|_| HeadlessError::Enrollment)?;
    verify_file(&file, uid).map_err(|_| HeadlessError::Enrollment)?;
    let mut bytes = Vec::new();
    file.take(CAP + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| HeadlessError::Enrollment)?;
    if bytes.len() as u64 > CAP {
        return Err(HeadlessError::Enrollment);
    }
    let data: Enrollment = serde_json::from_slice(&bytes).map_err(|_| HeadlessError::Enrollment)?;
    if data.version != 1 || data.bots.is_empty() || data.bots.len() > 24 {
        return Err(HeadlessError::Enrollment);
    }
    if data
        .bots
        .iter()
        .any(|(id, entry)| !bot_folder::valid_id(id) || entry.parse().is_err())
    {
        return Err(HeadlessError::Enrollment);
    }
    Ok(data)
}

fn open_lease(root: &Path, uid: u32) -> Result<File, HeadlessError> {
    let file = owner_open_options()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(root.join(LEASE))
        .map_err(|_| HeadlessError::Profile)?;
    verify_file(&file, uid)?;
    file.try_lock().map_err(|e| match e {
        TryLockError::WouldBlock => HeadlessError::InUse,
        TryLockError::Error(e) if e.kind() == ErrorKind::WouldBlock => HeadlessError::InUse,
        _ => HeadlessError::Profile,
    })?;
    Ok(file)
}

fn verify_file(file: &File, uid: u32) -> Result<(), HeadlessError> {
    let metadata = file.metadata().map_err(|_| HeadlessError::Profile)?;
    if !metadata.is_file()
        || metadata.uid() != uid
        || metadata.permissions().mode() & 0o077 != 0
        || metadata.nlink() != 1
    {
        return Err(HeadlessError::Profile);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bots::bot_connections::create_incarnation;
    use crate::bots::bot_folder::NewBot;
    use serde_json::json;

    struct Fixture {
        _root: tempfile::TempDir,
        dir: PathBuf,
        exe: PathBuf,
        host: Uuid,
        incarnation: Uuid,
        bot: String,
        job: Uuid,
    }

    impl Fixture {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let dir = root.path().canonicalize().unwrap();
            let home = dir.join("provider-home");
            let bots = dir.join("bots");
            let claude_home = home.join(".claude");
            for path in [&dir, &bots, &home, &claude_home] {
                fs::create_dir_all(path).unwrap();
                fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
            }
            let bot = bot_folder::create(
                &bots,
                NewBot {
                    name: "Reporter".into(),
                    color: "rose".into(),
                    face: None,
                    provider: "claude".into(),
                    model: Some("fixture-model".into()),
                    instructions: "Owner instructions.".into(),
                    team: None,
                },
            )
            .unwrap()
            .id;
            let incarnation =
                Uuid::parse_str(&create_incarnation(&bots.join(&bot)).unwrap()).unwrap();
            let host = Uuid::new_v4();
            let config = json!({
                "version": 1,
                "instance": host.simple().to_string(),
                "bots": { &bot: incarnation.simple().to_string() }
            });
            crate::private_file::write(&dir.join(ENROLLMENT), config.to_string().as_bytes())
                .unwrap();
            let exe = dir.join("claude-fixture");
            fs::write(&exe, r#"#!/bin/sh
set -eu
[ "$CLAUDE_CONFIG_DIR" = "$HOME/.claude" ]
[ -z "${DISPLAY:-}" ]
[ -z "${SSH_AUTH_SOCK:-}" ]
test -d "$HOME/.claude"
flags=0
while [ "$#" -gt 0 ]; do
  case "$1" in
    --tools) shift; [ -z "$1" ]; flags=$((flags + 1));;
    --setting-sources) shift; [ -z "$1" ]; flags=$((flags + 1));;
    --disallowedTools) shift; [ "$1" = "*" ]; flags=$((flags + 1));;
    --model) shift; [ "$1" = "fixture-model" ]; flags=$((flags + 1));;
    --mcp-config) shift; [ "$(cat "$1")" = '{"mcpServers":{}}' ]; flags=$((flags + 1));;
    --system-prompt-file) shift; grep -Fq 'Owner instructions.' "$1"; flags=$((flags + 1));;
    --safe-mode) flags=$((flags + 1));;
    --allowedTools|--add-dir) exit 1;;
  esac
  shift
done
[ "$flags" -eq 7 ]
echo answered >> "$HOME/fixture-calls"
printf '%s\n' '{"type":"stream_event","event":{"delta":{"type":"text_delta","text":"Report"}}}'
printf '%s\n' '{"type":"result","subtype":"success","is_error":false,"result":"Report from the host."}'
"#).unwrap();
            fs::set_permissions(&exe, fs::Permissions::from_mode(0o700)).unwrap();
            Self {
                _root: root,
                dir,
                exe,
                host,
                incarnation,
                bot,
                job: Uuid::new_v4(),
            }
        }

        /// Opens again after a drop. A process another test is starting holds the lock until it execs.
        fn reopen(&self) -> Result<HeadlessBotRuntime, HeadlessError> {
            for _ in 0..50 {
                match HeadlessBotRuntime::open(&self.dir, &self.exe) {
                    Err(HeadlessError::InUse) => {
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                    opened => return opened,
                }
            }
            HeadlessBotRuntime::open(&self.dir, &self.exe)
        }

        fn run(&self, app: &HeadlessBotRuntime) -> Result<BotReply, HeadlessError> {
            app.run(self.turn(), &mut |_| {})
        }

        fn turn(&self) -> HeadlessTurn<'_> {
            HeadlessTurn {
                host: self.host,
                bot: &self.bot,
                incarnation: self.incarnation,
                job: self.job,
                instruction: "Prepare a short status report.",
            }
        }

        fn calls(&self) -> String {
            fs::read_to_string(self.dir.join("provider-home/fixture-calls")).unwrap_or_default()
        }
    }

    #[test]
    fn opens_without_desktop_and_uses_shared_durable_turn_and_provider() {
        let f = Fixture::new();
        let app = HeadlessBotRuntime::open(&f.dir, &f.exe).unwrap();
        let mut received = String::new();
        let reply = app
            .run(f.turn(), &mut |text| received.push_str(text))
            .unwrap();
        assert!(reply.ok, "{}", reply.text);
        assert_eq!(received, "Report");
        assert_eq!(reply.text, "Report from the host.");
        let bot_dir = f.dir.join("bots").join(&f.bot);
        let threads = bot_thread::ids(&bot_dir);
        assert_eq!(threads.len(), 1);
        assert!(super::super::conversation_key::trigger_thread_id(
            &threads[0]
        ));
        assert_eq!(app.chat.history(&f.bot, &threads[0]).unwrap().len(), 2);
        drop(app);

        let resumed = f.reopen().unwrap();
        assert_eq!(f.run(&resumed).unwrap(), reply);
        assert_eq!(f.calls().lines().count(), 1);
    }

    #[test]
    fn a_second_runtime_cannot_write_the_same_profile_and_lock_releases() {
        let f = Fixture::new();
        let app = HeadlessBotRuntime::open(&f.dir, &f.exe).unwrap();
        assert!(matches!(
            HeadlessBotRuntime::open(&f.dir, &f.exe),
            Err(HeadlessError::InUse)
        ));
        drop(app);
        assert!(f.reopen().is_ok());
    }

    #[test]
    fn refuses_unassigned_replaced_and_unsupported_bots_before_the_provider() {
        let f = Fixture::new();
        let app = HeadlessBotRuntime::open(&f.dir, &f.exe).unwrap();
        let wrong = HeadlessTurn {
            host: Uuid::new_v4(),
            ..f.turn()
        };
        assert!(matches!(
            app.run(wrong, &mut |_| {}),
            Err(HeadlessError::Assignment)
        ));
        let wrong = HeadlessTurn {
            incarnation: Uuid::new_v4(),
            ..f.turn()
        };
        assert!(matches!(
            app.run(wrong, &mut |_| {}),
            Err(HeadlessError::Assignment)
        ));
        let dir = f.dir.join("bots").join(&f.bot);
        let file = dir.join("bot.json");
        let mut settings: serde_json::Value =
            serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        settings["provider"] = "chatgpt".into();
        crate::private_file::write(&file, settings.to_string().as_bytes()).unwrap();
        assert!(matches!(f.run(&app), Err(HeadlessError::Unsupported)));
        settings["provider"] = "claude".into();
        settings["commands"] = json!(["owner-command *"]);
        crate::private_file::write(&file, settings.to_string().as_bytes()).unwrap();
        assert!(matches!(f.run(&app), Err(HeadlessError::Unsupported)));
        crate::private_file::write(
            &dir.join(".connections-owner"),
            Uuid::new_v4().simple().to_string().as_bytes(),
        )
        .unwrap();
        assert!(matches!(f.run(&app), Err(HeadlessError::Assignment)));
        assert!(f.calls().is_empty());
    }

    #[test]
    fn never_uses_unenrolled_or_insecure_profile() {
        let f = Fixture::new();
        fs::set_permissions(&f.dir, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(matches!(
            HeadlessBotRuntime::open(&f.dir, &f.exe),
            Err(HeadlessError::Profile)
        ));
        fs::set_permissions(&f.dir, fs::Permissions::from_mode(0o700)).unwrap();
        fs::remove_file(f.dir.join(ENROLLMENT)).unwrap();
        assert!(matches!(
            HeadlessBotRuntime::open(&f.dir, &f.exe),
            Err(HeadlessError::Enrollment)
        ));
    }
}

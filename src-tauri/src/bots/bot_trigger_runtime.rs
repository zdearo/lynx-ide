//! A trigger wakes a normal bot turn. It does not schedule a fixed review workflow.
//! Tool scope comes from the live execution and admitted capabilities, never the message.

use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::Read;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use super::bot_access::RegisteredRepos;
use super::bot_catalog::{BotCatalog, CatalogRead};
use super::bot_chat::BotChat;
use super::bot_folder::BotFolder;
use super::bot_thread;
use super::bot_trigger_admission as admission;
use super::bot_triggers::{BotTriggers, TriggerJob, TriggerStatus};
use super::conversation_key::SessionKey;
use super::trigger_checks::CheckProfile;
use crate::agents::hook_hub::ToolHandler;
use crate::chat::triggered_chat::Starter;

const EVENT: &str = "bot_trigger_event";
const PULL: &str = "bot_trigger_read_pull_request";
const CHECK: &str = "bot_trigger_run_check";
const POST: &str = "bot_trigger_publish_review";
const CODE: &str = "bot_trigger_change_code";
const MAX_PRIVATE_CONFIG: u64 = 96 * 1024;

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct Authority {
    checks: Vec<AdmittedCheck>,
    publishers: Vec<AdmittedPublisher>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AdmittedCheck {
    name: String,
    bot: String,
    source_id: String,
    repository_id: u64,
    profile: CheckProfile,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AdmittedPublisher {
    bot: String,
    source_id: String,
    repository_id: u64,
    installation_id: u64,
    app_id: u64,
    private_key_file: PathBuf,
}

pub struct TriggerRuntime {
    triggers: Arc<BotTriggers>,
    chat: Arc<BotChat>,
    catalog: Arc<BotCatalog>,
    repos: Arc<dyn RegisteredRepos>,
    active: Mutex<HashMap<String, Arc<TriggerJob>>>,
    used_checks: Mutex<HashSet<String>>,
    /// Executions that started a code change: one each.
    changed: Mutex<HashSet<String>>,
    starter: OnceLock<Starter>,
}

impl TriggerRuntime {
    pub fn new(
        triggers: Arc<BotTriggers>,
        chat: Arc<BotChat>,
        catalog: Arc<BotCatalog>,
        repos: Arc<dyn RegisteredRepos>,
    ) -> Self {
        Self {
            triggers,
            chat,
            catalog,
            repos,
            active: Mutex::new(HashMap::new()),
            used_checks: Mutex::new(HashSet::new()),
            changed: Mutex::new(HashSet::new()),
            starter: OnceLock::new(),
        }
    }

    pub fn attach_starter(&self, starter: Starter) {
        let _ = self.starter.set(starter);
    }

    pub fn start(self: &Arc<Self>) {
        let runtime = Arc::clone(self);
        if std::thread::Builder::new()
            .name("lynx-bot-triggers".into())
            .spawn(move || runtime.service())
            .is_err()
        {
            log::warn!("could not start the bot trigger runtime");
        }
    }

    fn service(self: Arc<Self>) {
        // Recover interrupted attempts only while holding the sole owner of this profile's runner.
        let Ok(_lease) = lease(self.triggers.bots_dir()) else {
            log::info!(
                "another runner owns this bot trigger profile, or the lease could not be opened"
            );
            return;
        };
        if self.triggers.recover().is_err() {
            log::warn!("bot trigger runs could not be recovered");
            return;
        }
        self.triggers.desktop_ready();
        loop {
            if self.active.lock().is_ok_and(|active| active.is_empty())
                && let Ok(Some(job)) = self.triggers.claim()
            {
                let job = Arc::new(job);
                let runtime = Arc::clone(&self);
                let session = SessionKey::thread(&job.bot, &format!("auto-{}", job.id));
                let key = session.to_string();
                if let Ok(mut active) = self.active.lock() {
                    active.insert(key.clone(), Arc::clone(&job));
                }
                let work_key = key.clone();
                let work = Arc::clone(&job);
                if std::thread::Builder::new()
                    .name("lynx-trigger-turn".into())
                    .spawn(move || {
                        let status =
                            match catch_unwind(AssertUnwindSafe(|| runtime.run(&work, &session))) {
                                Ok(status) => status,
                                Err(_) => (
                                    TriggerStatus::Failed,
                                    Some("The bot runner stopped unexpectedly."),
                                ),
                            };
                        if let Ok(mut used) = runtime.used_checks.lock() {
                            used.remove(&work.id);
                        }
                        let _ = runtime.triggers.finish(&work, status.0, status.1);
                        if status.0 == TriggerStatus::Held {
                            runtime.triggers.connections().notify_changed(&work.bot);
                        }
                        if let Ok(mut active) = runtime.active.lock() {
                            active.remove(&work_key);
                        }
                        runtime.triggers.notify();
                    })
                    .is_err()
                {
                    if let Ok(mut active) = self.active.lock() {
                        active.remove(&key);
                    }
                    let _ = self.triggers.finish(
                        &job,
                        TriggerStatus::Failed,
                        Some("The bot runner could not start a turn."),
                    );
                }
            }
            self.triggers.wait_for_work(Duration::from_secs(3));
        }
    }

    fn run(&self, job: &TriggerJob, session: &SessionKey) -> (TriggerStatus, Option<&'static str>) {
        if !self.triggers.valid_job(job) {
            return (
                TriggerStatus::Skipped,
                Some("The trigger, bot or source is no longer active."),
            );
        }
        if let Err(reason) = admission::admit(&job.event, |repository, login| {
            admission::can_write(repository, login, None)
        }) {
            return (TriggerStatus::Held, Some(reason));
        }
        let Ok(folder) = BotFolder::existing(self.triggers.bots_dir(), &job.bot) else {
            return (
                TriggerStatus::Skipped,
                Some("The bot is no longer available."),
            );
        };
        let Ok(thread) = bot_thread::create_trigger(
            folder.dir(),
            &job.id,
            &job.config.name.chars().take(54).collect::<String>(),
        ) else {
            return (
                TriggerStatus::Failed,
                Some("The execution conversation could not be created."),
            );
        };
        if thread.id != session.label()
            || self
                .triggers
                .conversation(job, &session.conversation().to_string())
                .is_err()
            || !self.triggers.valid_job(job)
        {
            return (
                TriggerStatus::Skipped,
                Some("The trigger was changed before the bot could start."),
            );
        }
        let input = super::bot_triggers::prompt(
            self.triggers.skills(),
            &job.config,
            &job.event,
            folder.dir(),
        );
        let Ok(input) = input else {
            return (
                TriggerStatus::Failed,
                Some("The configured trigger skill or instruction is unavailable."),
            );
        };
        let input = format!("{input}\n\n{}", admission::RULES);
        let answered = self
            .chat
            .send_turn(&job.bot, &thread.id, &job.id, &input, &mut |_| {});
        let changed = self
            .changed
            .lock()
            .is_ok_and(|mut changed| changed.remove(&job.id));
        match answered {
            Ok(reply) if reply.ok => {
                // Nothing new: no conversation and no notice.
                if !changed && admission::is_silent(&reply.text) {
                    if self.chat.delete_thread(&job.bot, &thread.id).is_ok() {
                        let _ = self.triggers.forget_conversation(job);
                    }
                    self.chat.notify(&job.bot, &thread.id);
                }
                (TriggerStatus::Succeeded, None)
            }
            _ => (
                TriggerStatus::Failed,
                Some(
                    "The bot did not finish successfully. Open the execution conversation for details.",
                ),
            ),
        }
    }

    fn current_job(&self, session: &str) -> Result<Arc<TriggerJob>, String> {
        let job = self
            .active
            .lock()
            .ok()
            .and_then(|a| a.get(session).cloned())
            .ok_or("This trigger execution is not active.")?;
        if !self.triggers.valid_job(&job) {
            return Err("This trigger or its connection is no longer enabled.".into());
        }
        Ok(job)
    }

    fn authority(&self) -> Result<Authority, String> {
        let file = self
            .triggers
            .bots_dir()
            .with_file_name("bot-trigger-authority.json");
        if !file.exists() {
            return Ok(Authority::default());
        }
        let conf = read_private(&file)?;
        serde_json::from_str(&conf)
            .map_err(|_| "The host's trigger permissions file is invalid.".into())
    }

    fn tool(&self, session: &str, tool: &str, args: Value) -> Result<String, String> {
        let job = self.current_job(session)?;
        if !args.is_object() || args.to_string().len() > 44 * 1024 {
            return Err("Check the trigger tool arguments.".into());
        }
        match tool {
            "bot_connector_list" if args.as_object().is_some_and(|o| o.is_empty()) => {
                self.catalog.tool_list(&job.bot)
            }
            "bot_connector_read" => {
                let read: CatalogRead = serde_json::from_value(args)
                    .map_err(|_| "Check the connector read arguments.")?;
                let bot = job.bot.clone();
                let catalog = Arc::clone(&self.catalog);
                let result = await_connector(async move { catalog.tool_read(&bot, read).await });
                self.current_job(session)?;
                result
            }
            EVENT if args.as_object().is_some_and(|o| o.is_empty()) => {
                serde_json::to_string(&job.event).map_err(|_| "Could not read event facts.".into())
            }
            PULL => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct ReadPull {
                    page: Option<u32>,
                }
                let input: ReadPull = serde_json::from_value(args)
                    .map_err(|_| "Only a diff page can be selected.")?;
                let (repository, pull, sha) = pull_identity(&job)?;
                let sha = sha.to_owned();
                let catalog = Arc::clone(&self.catalog);
                let bot = job.bot.clone();
                await_connector(async move {
                    catalog
                        .trigger_pull(&bot, repository, pull, &sha, input.page)
                        .await
                })
            }
            CHECK if args.as_object().is_some_and(|o| o.is_empty()) => {
                let (repository, _, sha) = pull_identity(&job)?;
                if job.event.fork {
                    return Err("Automatic checks are not allowed for fork code.".into());
                }
                let name = job
                    .config
                    .check_profile
                    .as_deref()
                    .ok_or("No test profile was authorized for this trigger.")?;
                let authority = self.authority()?;
                let profile = exactly_one(authority.checks.iter().filter(|p| {
                    p.name == name
                        && p.bot == job.bot
                        && p.source_id == job.source_id
                        && p.repository_id == repository
                }))
                .ok_or("The owner must configure this test profile on the runner.")?;
                if !self.triggers.valid_job(&job) {
                    return Err("This trigger or its connection is no longer enabled.".into());
                }
                if !self
                    .used_checks
                    .lock()
                    .map_err(|_| "The test registry is unavailable.")?
                    .insert(job.id.clone())
                {
                    return Err(
                        "This execution already attempted its one authorized test run.".into(),
                    );
                }
                let result =
                    super::trigger_checks::run(self.repos.as_ref(), &profile.profile, sha)?;
                if !self.triggers.valid_job(&job) {
                    return Err("This trigger or its connection is no longer enabled.".into());
                }
                serde_json::to_string(&result).map_err(|_| "Could not read test results.".into())
            }
            POST => self.publish(&job, args),
            CODE => self.change_code(&job, args),
            _ => Err("That tool is not available during a triggered turn.".into()),
        }
    }

    fn change_code(&self, job: &TriggerJob, args: Value) -> Result<String, String> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Change {
            task: String,
        }
        let input: Change =
            serde_json::from_value(args).map_err(|_| "Say the task, and nothing else.")?;
        let task = input.task.trim();
        if task.is_empty() {
            return Err("Say what must change.".into());
        }
        let repository = admission::code_repository(&job.event)?;
        let project = admission::project_of(self.repos.as_ref(), repository)
            .ok_or("No single registered project has this repository as its origin.")?;
        let starter = self
            .starter
            .get()
            .ok_or("This runner cannot change code.")?;
        if !self.triggers.valid_job(job) {
            return Err("This trigger or its connection is no longer enabled.".into());
        }
        if !self
            .changed
            .lock()
            .map_err(|_| "The run registry is unavailable.")?
            .insert(job.id.clone())
        {
            return Err("This execution already started its one code change.".into());
        }
        let name = format!(
            "lynx-trigger-{}",
            job.id.chars().take(8).collect::<String>()
        );
        let worktree = starter(&project, &name, &admission::task(repository, task))?;
        Ok(format!(
            "An agent started in the new worktree {worktree}. The person follows it and answers what it asks; you will not hear from it."
        ))
    }

    fn publish(&self, job: &Arc<TriggerJob>, args: Value) -> Result<String, String> {
        use lynx_github::catalog_github::GitHubClient;
        use lynx_github::catalog_github_pr::{
            GitHubAppSigner, GitHubPrRevision, GitHubReviewDraft, GitHubReviewPublishError,
        };
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase", deny_unknown_fields)]
        struct Publish {
            base_sha: String,
            review: GitHubReviewDraft,
        }
        let input: Publish = serde_json::from_value(args)
            .map_err(|_| "Check the review content and the base commit.")?;
        let (repository, pull, head) = pull_identity(job)?;
        // An explicitly linked official connection includes COMMENT for this repository.
        // No key path, app ID, installation, repository, event type or PR number comes from the bot.
        if self.catalog.uses_official_scope(&job.bot, repository)? {
            let input = lynx_github::broker_client::Review {
                number: pull,
                revision: GitHubPrRevision {
                    head_sha: head.to_owned(),
                    base_sha: input.base_sha,
                },
                draft: input.review,
            };
            let job = Arc::clone(job);
            let catalog = Arc::clone(&self.catalog);
            let triggers = Arc::clone(&self.triggers);
            return await_connector(async move {
                if !triggers
                    .reserve_publication(&job, repository, pull, &input.revision.head_sha)
                    .map_err(
                        |_| "This trigger changed or the review could not be recorded safely.",
                    )?
                {
                    return Err("A review of this revision has already been attempted by this bot. Check GitHub.".into());
                }
                let head = input.revision.head_sha.clone();
                match catalog.trigger_publish(&job.bot, repository, input).await {
                    Ok(receipt) => serde_json::to_string(&receipt)
                        .map_err(|_| "Could not read the review receipt.".into()),
                    Err(GitHubReviewPublishError::Refused(reason)) => {
                        let _ = triggers.release_publication(&job, repository, pull, &head);
                        Err(reason)
                    }
                    Err(GitHubReviewPublishError::Unconfirmed) => {
                        Err(GitHubReviewPublishError::Unconfirmed.to_string())
                    }
                }
            });
        }
        if !job.config.allow_publish {
            return Err("Publishing reviews was not authorized for this trigger.".into());
        }
        let cfg = self.authority()?;
        let app = exactly_one(cfg.publishers.iter().filter(|p| {
            p.bot == job.bot && p.source_id == job.source_id && p.repository_id == repository
        }))
        .ok_or("Configure a GitHub App installation on the runner before publishing.")?;
        // Only configuration outside the bot's files can select a key. Neither events nor the
        // bot's input can choose a signing path, app ID, API endpoint or repository.
        if !app.private_key_file.is_absolute()
            || app.private_key_file.starts_with(self.triggers.bots_dir())
        {
            return Err("Use a private GitHub App key outside all bot folders.".into());
        }
        let real_key = app
            .private_key_file
            .canonicalize()
            .map_err(|_| "The GitHub App key could not be verified.")?;
        let bot_home = self
            .triggers
            .bots_dir()
            .canonicalize()
            .map_err(|_| "The bot profile could not be verified.")?;
        if real_key != app.private_key_file || real_key.starts_with(bot_home) {
            return Err("Use a regular private key outside all bot profiles.".into());
        }
        let pem = read_private(&real_key)?;
        let signer = GitHubAppSigner::from_trusted_pem(app.app_id, &pem)?;
        let client = GitHubClient::new()?;
        let revision = GitHubPrRevision {
            head_sha: head.to_owned(),
            base_sha: input.base_sha,
        };
        let installation = app.installation_id;
        let job = Arc::clone(job);
        let triggers = Arc::clone(&self.triggers);
        await_connector(async move {
            let publisher = signer
                .mint_review_publisher(&client, installation, repository)
                .await?;
            if !triggers.valid_job(&job) {
                return Err("This trigger or its connection is no longer enabled.".into());
            }
            // Reserve publication before making a non-idempotent provider call. A lost response
            // stays reserved, so another wake/parallel trigger cannot publish the same revision.
            if !triggers
                .reserve_publication(&job, repository, pull, &revision.head_sha)
                .map_err(|_| "Could not record this review safely.")?
            {
                return Err("A review of this revision has already been attempted by this bot. Check GitHub.".into());
            }
            let result = publisher
                .publish_comment_review(pull, &revision, input.review)
                .await;
            let result = match result {
                Ok(result) => result,
                Err(GitHubReviewPublishError::Refused(reason)) => {
                    // Definitive refusal: release the reservation so a corrected retry can publish.
                    let _ =
                        triggers.release_publication(&job, repository, pull, &revision.head_sha);
                    return Err(reason);
                }
                Err(GitHubReviewPublishError::Unconfirmed) => {
                    // Uncertain outcome: keep the reservation so GitHub is not duplicated.
                    return Err(GitHubReviewPublishError::Unconfirmed.to_string());
                }
            };
            serde_json::to_string(&result).map_err(|_| "Could not read the review receipt.".into())
        })
    }
}

impl ToolHandler for TriggerRuntime {
    fn call(&self, session: &str, _agent: &str, tool: &str, arguments: Value) -> Value {
        match self.tool(session, tool, arguments) {
            Ok(text) => json!({"content":[{"type":"text","text":text}]}),
            Err(text) => json!({"content":[{"type":"text","text":text}],"isError":true}),
        }
    }
}

pub(crate) fn definitions() -> Vec<Value> {
    let empty = json!({"type":"object","properties":{},"additionalProperties":false});
    let mut tools: Vec<_> = super::bot_tools::definitions()
        .into_iter()
        .filter(|d| {
            matches!(
                d["name"].as_str(),
                Some("bot_connector_list" | "bot_connector_read")
            )
        })
        .collect();
    tools.extend([
        def(
            EVENT,
            "Read verified facts about the event that started this execution.",
            empty.clone(),
        ),
        def(
            PULL,
            "Read this PR's metadata or one bounded diff page (set page starting at 1). No other PR may be selected.",
            json!({
                "type":"object", "properties":{"page":{"type":"integer","minimum":1,"maximum":10}}, "additionalProperties":false
            }),
        ),
        def(
            CHECK,
            "Run the owner's preconfigured test profile for this PR's exact commit. Do not claim tests ran unless the tool reports a result.",
            empty,
        ),
        def(
            CODE,
            "Ask an agent to change code for this event, in a new worktree and branch of its repository. It asks the person before commands, network and secrets. Once per execution; its result does not come back to you.",
            json!({
                "type":"object","properties":{"task":{"type":"string"}},"required":["task"],"additionalProperties":false
            }),
        ),
        def(
            POST,
            "Publish one COMMENT review on this PR and exact revision if pre-authorized. Do not retry after an uncertain response.",
            json!({
                "type":"object","properties":{
                    "baseSha":{"type":"string"},
                    "review":{"type":"object","properties":{
                        "body":{"type":"string"},
                        "comments":{"type":"array","items":{"type":"object","properties":{
                            "path":{"type":"string"},"line":{"type":"integer"},
                            "side":{"type":"string","enum":["LEFT","RIGHT"]},"body":{"type":"string"}
                        },"required":["path","line","side","body"],"additionalProperties":false}}
                    },"required":["body"],"additionalProperties":false}
                },"required":["baseSha","review"],"additionalProperties":false
            }),
        ),
    ]);
    tools
}

fn def(name: &str, description: &str, parameters: Value) -> Value {
    json!({"name":name,"description":description,"parameters":parameters})
}

fn exactly_one<T>(mut entries: impl Iterator<Item = T>) -> Option<T> {
    let first = entries.next()?;
    if entries.next().is_none() {
        Some(first)
    } else {
        None
    }
}

fn pull_identity(job: &TriggerJob) -> Result<(u64, u64, &str), String> {
    job.event
        .repository_id
        .zip(job.event.pull_request)
        .zip(job.event.head_sha.as_deref())
        .map(|((r, p), s)| (r, p, s))
        .ok_or_else(|| "This execution was not started by a pull request event.".into())
}

fn await_connector(
    task: impl std::future::Future<Output = Result<String, String>> + Send + 'static,
) -> Result<String, String> {
    let (send, recv) = mpsc::sync_channel(1);
    let handle = tauri::async_runtime::spawn(async move {
        let _ = send.send(task.await);
    });
    recv.recv_timeout(Duration::from_secs(50)).unwrap_or_else(|_| {
        handle.abort();
        Err("The connector did not confirm its result in time. Do not retry publication automatically.".into())
    })
}

fn read_private(path: &Path) -> Result<String, String> {
    let invalid = "The runner's private credentials or permissions file could not be loaded.";
    let metadata = std::fs::symlink_metadata(path).map_err(|_| invalid)?;
    if !metadata.is_file() || metadata.len() > MAX_PRIVATE_CONFIG {
        return Err(invalid.into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.mode() & 0o077 != 0 || metadata.nlink() != 1 {
            return Err(invalid.into());
        }
    }
    let mut text = String::new();
    File::open(path)
        .map_err(|_| invalid)?
        .take(MAX_PRIVATE_CONFIG + 1)
        .read_to_string(&mut text)
        .map_err(|_| invalid)?;
    if text.len() as u64 > MAX_PRIVATE_CONFIG {
        return Err(invalid.into());
    }
    Ok(text)
}

fn lease(bots: &Path) -> std::io::Result<File> {
    let path = bots.with_file_name("bot-trigger-runner.lock");
    let mut options = OpenOptions::new();
    options.create(true).truncate(false).read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let lock = options.open(path)?;
    lock.try_lock().map_err(std::io::Error::from)?;
    Ok(lock)
}

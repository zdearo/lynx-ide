//! A trigger wakes a normal bot turn. It does not schedule a fixed review workflow.
//! Tool scope comes from the live execution and admitted capabilities, never the message.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde_json::{Value, json};

use super::bot_access::RegisteredRepos;
use super::bot_catalog::{BotCatalog, CatalogRead};
use super::bot_chat::BotChat;
use super::bot_folder::BotFolder;
use super::bot_thread;
use super::bot_trigger_admission as admission;
use super::bot_triggers::{BotTriggers, TriggerJob, TriggerStatus};
use super::conversation_key::SessionKey;
use crate::agents::hook_hub::ToolHandler;
use crate::chat::triggered_chat::Starter;
use lynx_core::bots::trigger_checks::CheckProfile;
use lynx_core::bots::trigger_run::{
    self, TriggerPorts, TriggerTools, await_connector, pull_identity,
};
use lynx_github::catalog_github_pr::{
    GitHubPrRevision, GitHubReviewDraft, GitHubReviewPublishError,
};

pub struct TriggerRuntime {
    triggers: Arc<BotTriggers>,
    chat: Arc<BotChat>,
    catalog: Arc<BotCatalog>,
    repos: Arc<dyn RegisteredRepos>,
    active: Mutex<HashMap<String, Arc<TriggerJob>>>,
    tools: TriggerTools,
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
            tools: TriggerTools::new(Arc::clone(&triggers)),
            triggers,
            chat,
            catalog,
            repos,
            active: Mutex::new(HashMap::new()),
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
                        runtime.tools.finish(&work.id);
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
        let changed = self.tools.finish(&job.id);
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
        self.tools.still_valid(&job)?;
        Ok(job)
    }

    fn tool(&self, session: &str, tool: &str, args: Value) -> Result<String, String> {
        let job = self.current_job(session)?;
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
            _ => self.tools.call(self, &job, tool, args),
        }
    }
}

impl TriggerPorts for TriggerRuntime {
    fn checkout(&self, profile: &CheckProfile) -> Result<PathBuf, String> {
        checkout(self.repos.as_ref(), profile)
    }

    fn read_pull(
        &self,
        job: &TriggerJob,
        repository: u64,
        pull: u64,
        head: &str,
        page: Option<u32>,
    ) -> Result<String, String> {
        let (bot, sha) = (job.bot.clone(), head.to_owned());
        let catalog = Arc::clone(&self.catalog);
        await_connector(async move {
            catalog
                .trigger_pull(&bot, repository, pull, &sha, page)
                .await
        })
    }

    // An explicitly linked official connection includes COMMENT for this repository.
    // No key path, app ID, installation, repository, event type or PR number comes from the bot.
    fn publish_connected(
        &self,
        job: &Arc<TriggerJob>,
        base_sha: &str,
        draft: &GitHubReviewDraft,
    ) -> Option<Result<String, String>> {
        let (repository, pull, head) = match pull_identity(job) {
            Ok(identity) => identity,
            Err(error) => return Some(Err(error)),
        };
        match self.catalog.uses_official_scope(&job.bot, repository) {
            Ok(false) => return None,
            Err(error) => return Some(Err(error)),
            Ok(true) => {}
        }
        let input = lynx_github::broker_client::Review {
            number: pull,
            revision: GitHubPrRevision {
                head_sha: head.to_owned(),
                base_sha: base_sha.to_owned(),
            },
            draft: draft.clone(),
        };
        let job = Arc::clone(job);
        let catalog = Arc::clone(&self.catalog);
        let triggers = Arc::clone(&self.triggers);
        Some(await_connector(async move {
            if !triggers
                .reserve_publication(&job, repository, pull, &input.revision.head_sha)
                .map_err(|_| "This trigger changed or the review could not be recorded safely.")?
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
        }))
    }

    fn change_code(
        &self,
        job: &TriggerJob,
        repository: &str,
        task: &str,
    ) -> Result<String, String> {
        let project = admission::project_of(self.repos.as_ref(), repository)
            .ok_or("No single registered project has this repository as its origin.")?;
        let starter = self
            .starter
            .get()
            .ok_or("This runner cannot change code.")?;
        let name = format!(
            "lynx-trigger-{}",
            job.id.chars().take(8).collect::<String>()
        );
        let worktree = starter(&project, &name, &admission::task(repository, task))?;
        Ok(format!(
            "An agent started in the new worktree {worktree}. The person follows it and answers what it asks; you will not hear from it."
        ))
    }
}

/// The registered local checkout a check profile names.
fn checkout(repos: &dyn RegisteredRepos, profile: &CheckProfile) -> Result<PathBuf, String> {
    if !repos
        .repos()
        .iter()
        .any(|repo| repo.id == profile.project_id)
    {
        return Err("The check profile's project is not registered.".into());
    }
    let worktrees = repos.project_worktrees(&profile.project_id)?;
    let registered =
        super::bot_access::target_worktree(&worktrees, Some(&profile.worktree), Some("local"))?;
    if registered.destination.is_some() {
        return Err("Trigger checks require a registered local checkout.".into());
    }
    Ok(PathBuf::from(&registered.path))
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
    let mut tools: Vec<_> = super::bot_tools::definitions()
        .into_iter()
        .filter(|d| {
            matches!(
                d["name"].as_str(),
                Some("bot_connector_list" | "bot_connector_read")
            )
        })
        .collect();
    tools.extend(trigger_run::definitions(true));
    tools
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bots::bot_access::RepoRef;
    use crate::workspace::workspace_models::{WorktreeDestination, WorktreeInfo};

    struct Registry(Vec<WorktreeInfo>);
    impl RegisteredRepos for Registry {
        fn repos(&self) -> Vec<RepoRef> {
            vec![RepoRef {
                id: "owner-project".into(),
                name: "Owner project".into(),
            }]
        }
        fn folders_of(&self, _: &str) -> Vec<PathBuf> {
            vec![]
        }
        fn project_worktrees(&self, _: &str) -> Result<Vec<WorktreeInfo>, String> {
            Ok(self.0.clone())
        }
    }

    #[test]
    fn a_check_profile_cannot_use_an_unregistered_or_remote_checkout() {
        let path = Path::new("/srv/project");
        let registered = WorktreeInfo {
            path: path.display().to_string(),
            name: "source".into(),
            branch: None,
            head: None,
            base_ref: None,
            is_main: true,
            locked: false,
            prunable: false,
            destination: None,
        };
        let profile = CheckProfile {
            project_id: "owner-project".into(),
            worktree: path.display().to_string(),
            argv: vec!["true".into()],
        };
        let local = Registry(vec![registered.clone()]);
        assert_eq!(checkout(&local, &profile), Ok(path.to_owned()));
        let other = CheckProfile {
            project_id: "another project".into(),
            ..profile.clone()
        };
        assert!(checkout(&local, &other).is_err_and(|e| e.contains("not registered")));
        let elsewhere = CheckProfile {
            worktree: "/tmp".into(),
            ..profile.clone()
        };
        assert!(checkout(&local, &elsewhere).is_err());
        let remote = Registry(vec![WorktreeInfo {
            destination: Some(WorktreeDestination {
                host_id: "ssh-west".into(),
                label: "Remote".into(),
                path: "/srv/project".into(),
            }),
            ..registered
        }]);
        assert!(checkout(&remote, &profile).is_err());
    }
}

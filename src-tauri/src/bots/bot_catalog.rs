//! First-party bot connectors. Login is installation-wide, but tools depend on a separate
//! owner grant for the exact bot incarnation. Tokens never cross the native IPC boundary.

use std::collections::HashMap;
use std::fs;
use std::io::{ErrorKind, Read};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use specta::Type;
use tauri::{State, WebviewWindow};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use uuid::Uuid;

use super::host_bots;
use crate::error::{IpcError, IpcErrorKind};
use crate::process::blocking_task::run_blocking;

use super::bot_connections::{
    BotConnections, GitEventGrant, HookGrants, create_incarnation, read_incarnation,
};
use super::bot_folder::{self, BotFolder};
use super::catalog_mcp_oauth::{self as oauth, CatalogApp, OAuthGrant};
pub use lynx_core::bots::bot_github_review::PreparedGitHubReview;
use lynx_github::broker_client::{BrokerClient, FilePage, Login, RepoSelection, Review};
use lynx_github::catalog_github::{
    GitHubClient, GitHubCredentials, GitHubRepository, RefreshError as GitHubRefreshError,
};
use lynx_github::catalog_github_pr::{
    GitHubPublishedReview, GitHubReviewPublishError, check_review_draft,
};

const FLOW_LIFETIME: Duration = Duration::from_secs(600);
const MAX_FLOWS: usize = 6;
const STORE_LIMIT: u64 = 512 * 1024;
const MISSING_GRANT: &str = "This bot has not been granted this connection.";
const RECOVERY: &str = "The connection expired or was revoked. Disconnect it and sign in again.";
const REFRESH_LATER: &str =
    "The connection could not be refreshed right now. Try again in a moment.";
const STORE_ERROR: &str = "The Lynx connector settings could not be read or saved.";
const CHANGED: &str = "This connection changed. Open it again before continuing.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum CatalogProvider {
    Github,
    Linear,
    Sentry,
}

impl CatalogProvider {
    fn oauth_app(self) -> Option<CatalogApp> {
        match self {
            Self::Github => None,
            Self::Linear => Some(CatalogApp::Linear),
            Self::Sentry => Some(CatalogApp::Sentry),
        }
    }

    fn accepts_sign_in(self, input: &str) -> bool {
        let (host, path) = match self {
            Self::Github => return lynx_github::broker_client::official_sign_in_url(input),
            Self::Linear => ("mcp.linear.app", "/authorize"),
            Self::Sentry => ("mcp.sentry.dev", "/oauth/authorize"),
        };
        url::Url::parse(input).is_ok_and(|url| {
            url.scheme() == "https"
                && url.host_str() == Some(host)
                && url.path() == path
                && url.port_or_known_default() == Some(443)
                && url.username().is_empty()
                && url.password().is_none()
                && url.fragment().is_none()
        })
    }

    fn account_label(self) -> &'static str {
        match self {
            Self::Github => "GitHub",
            Self::Linear => "Linear account",
            Self::Sentry => "Sentry account",
        }
    }
}

#[derive(Deserialize, Type)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum CatalogRequest {
    List,
    Start {
        provider: CatalogProvider,
    },
    FinishGitHub {
        flow_id: String,
        code: String,
    },
    Poll {
        flow_id: String,
    },
    Cancel {
        flow_id: String,
    },
    Repositories {
        account_id: String,
    },
    Assign {
        account_id: String,
        repository_id: Option<String>,
        #[serde(default)]
        can_comment: bool,
    },
    RevokeRepository {
        account_id: String,
        repository_id: String,
    },
    Revoke {
        account_id: String,
    },
    Disconnect {
        account_id: String,
    },
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CatalogView {
    accounts: Vec<CatalogAccountView>,
    prompt: Option<CatalogPrompt>,
    repositories: Vec<CatalogRepositoryView>,
    official_github_ready: bool,
    // Only the Disconnect answer sets this: whether the provider accepted token revocation.
    remote_revoked: bool,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
struct CatalogAccountView {
    id: String,
    provider: CatalogProvider,
    label: String,
    assigned: bool,
    official_github: bool,
    repository: Option<String>,
    grants: Vec<CatalogGrantView>,
    used_by: Vec<String>,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
struct CatalogGrantView {
    id: String,
    label: String,
    can_comment: bool,
}

#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
struct CatalogPrompt {
    id: String,
    provider: CatalogProvider,
    url: String,
    needs_connection_code: bool,
    retry_after_secs: u32,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
struct CatalogRepositoryView {
    id: String,
    label: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Secret {
    Github {
        client_id: String,
        access_token: String,
        refresh_token: Option<String>,
        #[serde(default)]
        refresh_expires_at: Option<i64>,
        expires_at: Option<i64>,
    },
    OfficialMcp {
        grant: OAuthGrant,
    },
    GithubOfficial {
        origin: String,
        token: String,
    },
}

#[derive(Clone, Serialize, Deserialize)]
struct Account {
    id: String,
    label: String,
    provider: CatalogProvider,
    version: String,
    secret: Secret,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct ScopedRepository {
    installation: u64,
    repository: u64,
    label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    official: Option<OfficialScope>,
    // Existing official grants already included comments. New grants explicitly opt in.
    #[serde(default = "legacy_comment_access")]
    can_comment: bool,
    #[serde(default)]
    webhook_generation: String,
}

impl HookGrants for BotCatalog {
    fn webhook_grant(&self, owner: &str, selector: &str) -> Result<GitEventGrant, String> {
        BotCatalog::webhook_grant(self, owner, selector)
    }

    fn owns_webhook(&self, bot: &str, owner: &str) -> bool {
        BotCatalog::owns_webhook(self, bot, owner)
    }

    fn valid_webhook_grant(&self, owner: &str, grant: &GitEventGrant) -> bool {
        BotCatalog::valid_webhook_grant(self, owner, grant)
    }
}

fn legacy_comment_access() -> bool {
    true
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct OfficialScope {
    origin: String,
    generation: String,
    token: String,
}

impl std::fmt::Debug for OfficialScope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OfficialScope([private])")
    }
}

impl OfficialScope {
    fn client(&self) -> Result<BrokerClient, String> {
        pinned_broker(&self.origin)
    }
    async fn revoke(&self) {
        if let Ok(client) = self.client() {
            client.revoke(&self.token).await;
        }
    }
}

impl ScopedRepository {
    fn selector(installation: u64, repository: u64) -> String {
        format!("{installation}:{repository}")
    }

    fn parse(value: &str) -> Result<(u64, u64), String> {
        let (i, r) = value.split_once(':').ok_or("Choose a GitHub repository.")?;
        let parse = |text: &str| {
            text.parse::<u64>()
                .ok()
                .filter(|id| id.to_string() == text && *id > 0)
        };
        parse(i)
            .zip(parse(r))
            .ok_or_else(|| "Choose a GitHub repository.".to_owned())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Assignment {
    owner: String,
    account_id: String,
    repository: Option<ScopedRepository>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    accounts: Vec<Account>,
    assignments: Vec<Assignment>,
}

struct Flow {
    owner: String,
    prompt: CatalogPrompt,
    began: Instant,
    answer: Option<oneshot::Receiver<Result<(String, Secret), String>>>,
    task: Option<JoinHandle<()>>,
    official: Option<OfficialLogin>,
}

impl Drop for Flow {
    fn drop(&mut self) {
        if let Some(task) = &self.task {
            task.abort();
        }
    }
}

#[derive(Clone)]
struct OfficialLogin {
    client: BrokerClient,
    attempt: Arc<Login>,
}

pub struct BotCatalog {
    /// The identity each `<bot>@<host>` has on its host, as last asked there.
    hosted: Mutex<HashMap<String, String>>,
    bots: PathBuf,
    file: PathBuf,
    writes: Mutex<()>,
    flows: Mutex<HashMap<String, Flow>>,
    // Refresh tokens can rotate. A second caller reads credentials only after the first saved them.
    refresh: tokio::sync::Mutex<()>,
    starting: tokio::sync::Mutex<()>,
    github: OnceLock<Result<GitHubClient, String>>,
}

impl BotCatalog {
    pub fn new(bots: PathBuf) -> Self {
        Self {
            file: bots.with_file_name("bot-catalog-accounts.json"),
            bots,
            hosted: Mutex::new(HashMap::new()),
            writes: Mutex::new(()),
            flows: Mutex::new(HashMap::new()),
            refresh: tokio::sync::Mutex::new(()),
            starting: tokio::sync::Mutex::new(()),
            github: OnceLock::new(),
        }
    }

    fn github(&self) -> Result<GitHubClient, String> {
        self.github.get_or_init(GitHubClient::new).clone()
    }

    /// Grants of a host's bot are kept under its name and what its folder there says it is.
    pub fn remember_host_bot(&self, bot_id: &str, identity: Option<String>) {
        let mut hosted = self.hosted.lock().unwrap_or_else(PoisonError::into_inner);
        match identity {
            Some(identity) => hosted.insert(bot_id.to_owned(), format!("{bot_id}:{identity}")),
            None => hosted.remove(bot_id),
        };
    }

    /// The name of a repository this bot was granted, by the id the screen holds.
    pub fn repository_name(&self, bot_id: &str, repository_id: &str) -> Result<String, String> {
        let owner = self.owner(bot_id, false)?;
        self.view(owner.as_deref())?
            .accounts
            .into_iter()
            .filter(|account| account.assigned)
            .flat_map(|account| account.grants)
            .find(|grant| grant.id == repository_id)
            .map(|grant| grant.label)
            .ok_or_else(|| "Grant this bot access to that repository first.".to_owned())
    }

    /// Whether a host's `<bot>@<host>` was granted an account, without asking its host who it is.
    pub fn has_grants(&self, bot_id: &str) -> bool {
        let owner = format!("{bot_id}:");
        self.load().is_ok_and(|saved| {
            saved
                .assignments
                .iter()
                .any(|assignment| assignment.owner.starts_with(&owner))
        })
    }

    fn owner(&self, bot_id: &str, create: bool) -> Result<Option<String>, String> {
        if bot_id.contains('@') {
            let hosted = self.hosted.lock().unwrap_or_else(PoisonError::into_inner);
            return Ok(hosted.get(bot_id).cloned());
        }
        let folder = BotFolder::existing(&self.bots, bot_id)
            .map_err(|_| "This bot is no longer available.")?;
        if create {
            create_incarnation(folder.dir()).map(Some)
        } else {
            read_incarnation(folder.dir())
        }
        .map_err(|_| "The bot's identity could not be verified.".to_owned())
    }

    fn load(&self) -> Result<Saved, String> {
        let meta = match fs::symlink_metadata(&self.file) {
            Ok(meta) if meta.is_file() && meta.len() <= STORE_LIMIT => meta,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Saved::default()),
            _ => return Err(STORE_ERROR.into()),
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if meta.mode() & 0o077 != 0 || meta.nlink() != 1 {
                return Err(STORE_ERROR.into());
            }
        }
        let file = fs::File::open(&self.file).map_err(|_| STORE_ERROR)?;
        let mut bytes = Vec::with_capacity(meta.len() as usize);
        file.take(STORE_LIMIT + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| STORE_ERROR)?;
        if bytes.len() as u64 > STORE_LIMIT {
            return Err(STORE_ERROR.into());
        }
        serde_json::from_slice(&bytes).map_err(|_| STORE_ERROR.into())
    }

    fn change<T>(&self, edit: impl FnOnce(&mut Saved) -> Result<T, String>) -> Result<T, String> {
        use std::io::Write;
        let _guard = self.writes.lock().map_err(|_| STORE_ERROR)?;
        let mut current = self.load()?;
        let result = edit(&mut current)?;
        let bytes = serde_json::to_vec(&current).map_err(|_| STORE_ERROR)?;
        if bytes.len() as u64 > STORE_LIMIT {
            return Err(STORE_ERROR.into());
        }
        let parent = self.file.parent().ok_or(STORE_ERROR)?;
        let mut staged = tempfile::NamedTempFile::new_in(parent).map_err(|_| STORE_ERROR)?;
        staged.write_all(&bytes).map_err(|_| STORE_ERROR)?;
        staged.as_file().sync_all().map_err(|_| STORE_ERROR)?;
        staged.persist(&self.file).map_err(|_| STORE_ERROR)?;
        Ok(result)
    }

    fn view(&self, owner: Option<&str>) -> Result<CatalogView, String> {
        let saved = self.load()?;
        let known_bots: Vec<_> = if owner.is_none() && !saved.assignments.is_empty() {
            bot_folder::list(&self.bots)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|bot| {
                    self.owner(&bot.id, false)
                        .ok()
                        .flatten()
                        .map(|marker| (marker, bot.name))
                })
                .collect()
        } else {
            Vec::new()
        };
        let accounts = saved
            .accounts
            .into_iter()
            .map(|account| {
                let assigned: Vec<_> = saved
                    .assignments
                    .iter()
                    .filter(|grant| {
                        Some(grant.owner.as_str()) == owner && grant.account_id == account.id
                    })
                    .collect();
                let mut grants: Vec<_> = assigned
                    .iter()
                    .filter_map(|grant| {
                        let repo = grant.repository.as_ref()?;
                        Some(CatalogGrantView {
                            id: ScopedRepository::selector(repo.installation, repo.repository),
                            label: repo.label.clone(),
                            can_comment: repo.official.is_some() && repo.can_comment,
                        })
                    })
                    .collect();
                grants.sort_by(|a, b| a.label.cmp(&b.label).then(a.id.cmp(&b.id)));
                let used_by = known_bots
                    .iter()
                    .filter(|(owner, _)| {
                        saved
                            .assignments
                            .iter()
                            .any(|grant| grant.account_id == account.id && grant.owner == *owner)
                    })
                    .map(|(_, name)| name.clone())
                    .collect();
                CatalogAccountView {
                    id: account.id,
                    label: account.label,
                    provider: account.provider,
                    assigned: !assigned.is_empty(),
                    official_github: matches!(account.secret, Secret::GithubOfficial { .. }),
                    repository: grants.first().map(|repo| repo.label.clone()),
                    grants,
                    used_by,
                }
            })
            .collect();
        Ok(CatalogView {
            accounts,
            repositories: Vec::new(),
            prompt: None,
            official_github_ready: official_broker().ok().flatten().is_some(),
            remote_revoked: false,
        })
    }

    async fn handle(
        &self,
        bot: Option<&str>,
        request: CatalogRequest,
    ) -> Result<CatalogView, String> {
        // Account lifecycle is profile-wide; bot scope may only inspect and manage its own grants.
        let account_action = matches!(
            &request,
            CatalogRequest::Start { .. }
                | CatalogRequest::FinishGitHub { .. }
                | CatalogRequest::Poll { .. }
                | CatalogRequest::Cancel { .. }
                | CatalogRequest::Disconnect { .. }
        );
        let bot_action = matches!(
            &request,
            CatalogRequest::Assign { .. }
                | CatalogRequest::Revoke { .. }
                | CatalogRequest::RevokeRepository { .. }
        );
        if account_action && bot.is_some() || bot_action && bot.is_none() {
            return Err("Manage accounts in Settings and grant access from a bot.".into());
        }
        let owner = bot
            .map(|id| self.owner(id, matches!(&request, CatalogRequest::Assign { .. })))
            .transpose()?
            .flatten();
        // Incarnations are hexadecimal, so the profile flow cannot collide with a bot.
        const PROFILE: &str = "profile";
        match request {
            CatalogRequest::List => {
                let mut view = self.view(owner.as_deref())?;
                let mut flows = self.flows.lock().map_err(|_| STORE_ERROR)?;
                expire(&mut flows);
                view.prompt = flows
                    .values()
                    .filter(|f| bot.is_none() && f.owner == PROFILE)
                    .max_by_key(|f| f.began)
                    .map(|f| f.prompt.clone());
                Ok(view)
            }
            CatalogRequest::Start { provider } => {
                let mut view = self.view(None)?;
                if view
                    .accounts
                    .iter()
                    .any(|account| account.provider == provider)
                {
                    return Err("Disconnect the existing account before signing in again.".into());
                }
                view.prompt = Some(self.start(PROFILE, provider).await?);
                Ok(view)
            }
            CatalogRequest::FinishGitHub { flow_id, code } => {
                // Only one finish can consume the one-time pairing at once.
                let _serial = self.starting.lock().await;
                let pending = {
                    let mut flows = self.flows.lock().map_err(|_| STORE_ERROR)?;
                    expire(&mut flows);
                    flows
                        .get(&flow_id)
                        .filter(|flow| flow.owner == PROFILE)
                        .and_then(|flow| flow.official.clone())
                        .ok_or("The sign-in expired. Start it again.")?
                };
                let linked = pending
                    .client
                    .finish(&pending.attempt, code.trim().to_owned())
                    .await?;
                let secret = Secret::GithubOfficial {
                    origin: pending.client.origin().to_owned(),
                    token: linked.token,
                };
                let flow_exists = self
                    .flows
                    .lock()
                    .map_err(|_| STORE_ERROR)?
                    .remove(&flow_id)
                    .is_some();
                if !flow_exists {
                    Self::revoke_secret(&secret).await;
                    return Err(CHANGED.into());
                }
                self.save_login(CatalogProvider::Github, linked.identity.login, secret)
                    .await
            }
            CatalogRequest::Poll { flow_id } => {
                let (flow, result) = {
                    let mut flows = self.flows.lock().map_err(|_| STORE_ERROR)?;
                    expire(&mut flows);
                    let flow = flows
                        .get_mut(&flow_id)
                        .filter(|flow| flow.owner == PROFILE)
                        .ok_or("The sign-in expired. Start it again.")?;
                    let answer = flow
                        .answer
                        .as_mut()
                        .ok_or("Paste the connection code shown in your browser.")?;
                    let result = match answer.try_recv() {
                        Ok(result) => result,
                        Err(oneshot::error::TryRecvError::Empty) => {
                            let mut v = self.view(None)?;
                            v.prompt = Some(flow.prompt.clone());
                            return Ok(v);
                        }
                        Err(oneshot::error::TryRecvError::Closed) => {
                            Err("Provider sign-in did not complete.".into())
                        }
                    };
                    (flows.remove(&flow_id).ok_or(CHANGED)?, result)
                };
                let (label, secret) = result?;
                self.save_login(flow.prompt.provider, label, secret).await
            }
            CatalogRequest::Cancel { flow_id } => {
                let mut flows = self.flows.lock().map_err(|_| STORE_ERROR)?;
                if flows
                    .get(&flow_id)
                    .is_some_and(|flow| flow.owner == PROFILE)
                {
                    flows.remove(&flow_id);
                }
                self.view(owner.as_deref())
            }
            CatalogRequest::Repositories { account_id } => {
                let rows = match self.live_secret(&account_id).await? {
                    Secret::Github { access_token, .. } => {
                        self.github()?.repositories(&access_token).await?
                    }
                    Secret::GithubOfficial { origin, token } => {
                        pinned_broker(&origin)?.repositories(&token).await?
                    }
                    Secret::OfficialMcp { .. } => {
                        return Err("This connection is not GitHub.".into());
                    }
                };
                let mut v = self.view(owner.as_deref())?;
                v.repositories = rows.into_iter().map(repo_view).collect();
                Ok(v)
            }
            CatalogRequest::Assign {
                account_id,
                repository_id,
                can_comment,
            } => {
                let bot = bot.ok_or(CHANGED)?;
                let owner = owner.as_deref().ok_or(CHANGED)?;
                let account = self.account(&account_id)?;
                let mut repository = match (&account.provider, repository_id) {
                    (CatalogProvider::Github, Some(id)) => {
                        let (installation, repository) = ScopedRepository::parse(&id)?;
                        let (row, official) = match self.live_secret(&account_id).await? {
                            Secret::Github { access_token, .. } => (
                                self.github()?
                                    .repository(&access_token, installation, repository)
                                    .await?,
                                None,
                            ),
                            Secret::GithubOfficial { origin, token } => {
                                let broker = pinned_broker(&origin)?;
                                let result = broker
                                    .grant(
                                        &token,
                                        RepoSelection {
                                            installation_id: installation,
                                            repository_id: repository,
                                        },
                                    )
                                    .await?;
                                (
                                    result.repository,
                                    Some(OfficialScope {
                                        origin,
                                        generation: unique_id(),
                                        token: result.token,
                                    }),
                                )
                            }
                            Secret::OfficialMcp { .. } => return Err(CHANGED.into()),
                        };
                        if row.installation_id != installation || row.id != repository {
                            return Err(CHANGED.into());
                        }
                        Some(ScopedRepository {
                            installation,
                            repository,
                            label: row.full_name,
                            can_comment: can_comment && official.is_some(),
                            webhook_generation: unique_id(),
                            official,
                        })
                    }
                    (CatalogProvider::Github, None) => {
                        return Err("Choose the GitHub repository this bot can access.".into());
                    }
                    (_, Some(_)) => return Err("Only GitHub accepts a repository here.".into()),
                    (_, None) => None,
                };
                let result = (|| {
                    if self.owner(bot, false)?.as_deref() != Some(owner) {
                        return Err(CHANGED.into());
                    }
                    self.change(|saved| {
                        if !saved.accounts.iter().any(|a| a.id == account_id) {
                            return Err(CHANGED.into());
                        }
                        if let Some(repo) = repository.as_mut()
                            && let Some(previous) = saved
                                .assignments
                                .iter()
                                .filter(|row| row.owner == owner && row.account_id == account_id)
                                .filter_map(|row| row.repository.as_ref())
                                .find(|row| {
                                    row.installation == repo.installation
                                        && row.repository == repo.repository
                                })
                        {
                            repo.webhook_generation
                                .clone_from(&previous.webhook_generation);
                        }
                        let retired = take_assignments(
                            saved,
                            owner,
                            &account_id,
                            repository
                                .as_ref()
                                .map(|repo| (repo.installation, repo.repository)),
                        );
                        if saved
                            .assignments
                            .iter()
                            .filter(|row| row.owner == owner && row.account_id == account_id)
                            .count()
                            >= 32
                        {
                            return Err(
                                "Remove a repository before adding another to this bot.".into()
                            );
                        }
                        saved.assignments.push(Assignment {
                            owner: owner.to_owned(),
                            account_id,
                            repository: repository.clone(),
                        });
                        Ok(retired)
                    })
                })();
                match result {
                    Ok(retired) => {
                        for scope in retired {
                            scope.revoke().await;
                        }
                    }
                    Err(error) => {
                        if let Some(scope) = repository.and_then(|repo| repo.official) {
                            scope.revoke().await;
                        }
                        return Err(error);
                    }
                }
                self.view(Some(owner))
            }
            CatalogRequest::Revoke { account_id } => {
                self.revoke_grants(owner.as_deref(), &account_id, None)
                    .await
            }
            CatalogRequest::RevokeRepository {
                account_id,
                repository_id,
            } => {
                self.revoke_grants(
                    owner.as_deref(),
                    &account_id,
                    Some(ScopedRepository::parse(&repository_id)?),
                )
                .await
            }
            CatalogRequest::Disconnect { account_id } => {
                // Detach locally before contacting a provider. Serialize with refresh so
                // we get the latest pair of tokens and none can be saved after removal.
                let removed = {
                    let _serial = self.refresh.lock().await;
                    self.change(|saved| {
                        let account = saved
                            .accounts
                            .iter()
                            .position(|account| account.id == account_id)
                            .map(|index| saved.accounts.remove(index));
                        saved
                            .assignments
                            .retain(|grant| grant.account_id != account_id);
                        Ok(account)
                    })?
                };
                let remote_revoked = match removed {
                    Some(account) => Self::revoke_secret(&account.secret).await,
                    None => false,
                };
                let mut view = self.view(owner.as_deref())?;
                view.remote_revoked = remote_revoked;
                Ok(view)
            }
        }
    }

    async fn revoke_grants(
        &self,
        owner: Option<&str>,
        account_id: &str,
        repository: Option<(u64, u64)>,
    ) -> Result<CatalogView, String> {
        let mut revoked = false;
        if let Some(owner) = owner {
            let scopes =
                self.change(|saved| Ok(take_assignments(saved, owner, account_id, repository)))?;
            for scope in scopes {
                if let Ok(client) = scope.client() {
                    revoked |= client.revoke(&scope.token).await;
                }
            }
        }
        let mut view = self.view(owner)?;
        view.remote_revoked = revoked;
        Ok(view)
    }

    async fn save_login(
        &self,
        provider: CatalogProvider,
        label: String,
        secret: Secret,
    ) -> Result<CatalogView, String> {
        let result = self.change(|saved| {
            if saved
                .accounts
                .iter()
                .any(|account| account.provider == provider)
            {
                return Err(
                    "An account was already connected. Disconnect it before replacing it.".into(),
                );
            }
            saved.accounts.push(Account {
                id: unique_id(),
                version: unique_id(),
                label,
                provider,
                secret: secret.clone(),
            });
            Ok(())
        });
        if let Err(error) = result {
            if matches!(&secret, Secret::GithubOfficial { .. }) {
                Self::revoke_secret(&secret).await;
            }
            return Err(error);
        }
        self.view(None)
    }

    async fn start(&self, owner: &str, provider: CatalogProvider) -> Result<CatalogPrompt, String> {
        // Serialize the creation of external login sessions to avoid doubled provider setup.
        let _setup = self.starting.lock().await;
        {
            let mut flows = self.flows.lock().map_err(|_| STORE_ERROR)?;
            expire(&mut flows);
            if flows.len() >= MAX_FLOWS || flows.values().any(|flow| flow.owner == owner) {
                return Err("Finish or cancel an open sign-in first.".into());
            }
        }
        let (send, answer) = oneshot::channel();
        let id = unique_id();
        let (url, task, official) = if let Some(app) = provider.oauth_app() {
            let pending = oauth::start(app).await?;
            let url = pending.authorization_url.clone();
            let task = tokio::spawn(async move {
                let result = pending.finish().await.map(|grant| {
                    (
                        provider.account_label().to_owned(),
                        Secret::OfficialMcp { grant },
                    )
                });
                let _ = send.send(result);
            });
            (url, Some(task), None)
        } else {
            // Keep legacy accounts readable, but never create a new one outside the broker.
            let client =
                official_broker()?.ok_or("The official Lynx GitHub service is not configured.")?;
            let login = client.begin().await?;
            (
                login.authorization_url.clone(),
                None,
                Some(OfficialLogin {
                    client,
                    attempt: Arc::new(login),
                }),
            )
        };
        let prompt = CatalogPrompt {
            id: id.clone(),
            provider,
            url,
            needs_connection_code: official.is_some(),
            retry_after_secs: 2,
        };
        let flow = Flow {
            owner: owner.to_owned(),
            prompt: prompt.clone(),
            began: Instant::now(),
            answer: task.as_ref().map(|_| answer),
            task,
            official,
        };
        if !provider.accepts_sign_in(&prompt.url) {
            return Err("The browser sign-in address was refused.".into());
        }
        let mut flows = self.flows.lock().map_err(|_| STORE_ERROR)?;
        expire(&mut flows);
        flows.retain(|_, row| row.owner != owner || row.prompt.provider != provider);
        flows.insert(id, flow);
        Ok(prompt)
    }

    fn account(&self, id: &str) -> Result<Account, String> {
        self.load()?
            .accounts
            .into_iter()
            .find(|row| row.id == id)
            .ok_or_else(|| CHANGED.into())
    }

    async fn github_token(&self, id: &str) -> Result<String, String> {
        match self.live_secret(id).await? {
            Secret::Github { access_token, .. } => Ok(access_token),
            _ => Err("This connection does not use local GitHub credentials.".into()),
        }
    }

    /// Broker sessions are invalidated remotely. Legacy GitHub grants are local-only
    /// because the Device Flow client has no app secret.
    async fn revoke_secret(secret: &Secret) -> bool {
        match secret {
            Secret::OfficialMcp { grant } => oauth::revoke(grant).await.unwrap_or(false),
            Secret::GithubOfficial { origin, token } => match pinned_broker(origin) {
                Ok(client) => client.disconnect(token).await,
                Err(_) => false,
            },
            Secret::Github { .. } => false,
        }
    }

    /// Saves a refreshed secret before anything uses it. Refresh tokens can be single-use,
    /// so a failed save is retried: the previously stored token may already be dead.
    fn persist_secret(&self, id: &str, version: &str, secret: &Secret) -> Result<(), String> {
        let mut last = STORE_ERROR.to_owned();
        for _ in 0..3 {
            match self.change(|s| {
                let row = s
                    .accounts
                    .iter_mut()
                    .find(|a| a.id == id && a.version == version)
                    .ok_or(CHANGED)?;
                row.secret = secret.clone();
                row.version = unique_id();
                Ok(())
            }) {
                Ok(()) => return Ok(()),
                Err(error) => last = error,
            }
        }
        Err(last)
    }

    async fn live_secret(&self, id: &str) -> Result<Secret, String> {
        let _serial = self.refresh.lock().await;
        let account = self.account(id)?;
        let next = match &account.secret {
            Secret::Github {
                expires_at: Some(exp),
                client_id,
                refresh_token,
                refresh_expires_at,
                ..
            } if *exp <= now() + 30 => {
                if refresh_expires_at.is_some_and(|end| end <= now()) {
                    return Err(RECOVERY.into());
                }
                let refresh_token = refresh_token.as_deref().ok_or(RECOVERY)?;
                let renewed = self
                    .github()?
                    .refresh(client_id, refresh_token)
                    .await
                    .map_err(|error| match error {
                        GitHubRefreshError::Reconnect => RECOVERY.to_owned(),
                        GitHubRefreshError::Transient(_) => REFRESH_LATER.to_owned(),
                    })?;
                github_secret(client_id.clone(), renewed)
            }
            Secret::OfficialMcp { grant }
                if grant.expires_at.is_some_and(|end| end <= now() + 30) =>
            {
                Secret::OfficialMcp {
                    grant: oauth::refresh(grant).await.map_err(|error| match error {
                        oauth::RefreshError::Reconnect => RECOVERY.to_owned(),
                        oauth::RefreshError::Transient(_) => REFRESH_LATER.to_owned(),
                    })?,
                }
            }
            _ => return Ok(account.secret),
        };
        self.persist_secret(id, &account.version, &next)?;
        Ok(next)
    }

    fn permission_matching(
        &self,
        owner: &str,
        provider: CatalogProvider,
        matches: impl Fn(&Assignment) -> bool,
    ) -> Result<Assignment, String> {
        let saved = self.load()?;
        let mut candidates = saved.assignments.into_iter().filter(|grant| {
            grant.owner == owner
                && matches(grant)
                && saved
                    .accounts
                    .iter()
                    .any(|a| a.id == grant.account_id && a.provider == provider)
        });
        let chosen = candidates.next().ok_or(MISSING_GRANT)?;
        if candidates.next().is_some() {
            return Err("Choose the exact repository ID from your connected repositories.".into());
        }
        Ok(chosen)
    }

    fn permissions(
        &self,
        owner: &str,
        provider: CatalogProvider,
        selector: Option<&str>,
    ) -> Result<Assignment, String> {
        let pair = selector.map(ScopedRepository::parse).transpose()?;
        self.permission_matching(owner, provider, |grant| {
            pair.is_none_or(|pair| {
                grant
                    .repository
                    .as_ref()
                    .is_some_and(|repo| (repo.installation, repo.repository) == pair)
            })
        })
    }

    pub(super) fn owns_webhook(&self, bot: &str, owner: &str) -> bool {
        self.owner(bot, false).ok().flatten().as_deref() == Some(owner)
    }

    pub(super) fn webhook_grant(
        &self,
        owner: &str,
        selector: &str,
    ) -> Result<GitEventGrant, String> {
        let grant = self.permissions(owner, CatalogProvider::Github, Some(selector))?;
        let repo = grant.repository.ok_or(MISSING_GRANT)?;
        Ok(GitEventGrant {
            account_id: grant.account_id,
            selector: selector.to_owned(),
            generation: repo.webhook_generation,
            repository: repo.repository,
            name: repo.label,
        })
    }

    pub(super) fn valid_webhook_grant(&self, owner: &str, grant: &GitEventGrant) -> bool {
        self.webhook_grant(owner, &grant.selector).as_ref() == Ok(grant)
    }

    fn event_grant(&self, owner: &str, repository_id: u64) -> Result<Assignment, String> {
        self.permission_matching(owner, CatalogProvider::Github, |grant| {
            grant
                .repository
                .as_ref()
                .is_some_and(|repo| repo.repository == repository_id)
        })
    }

    pub fn tool_list(&self, bot: &str) -> Result<String, String> {
        let owner = self.owner(bot, false)?;
        let v = self.view(owner.as_deref())?;
        let rows: Vec<Value> = v.accounts.into_iter().filter(|a| a.assigned).map(|a| json!({
            "provider": a.provider, "server": a.provider.oauth_app().map(CatalogApp::server_name), "repository": a.repository, "repositories": a.grants, "commentReviews": a.grants.iter().any(|grant| grant.can_comment),
            "operations": operations(a.provider), "readOnly": true
        })).collect();
        Ok(json!({"connections": rows}).to_string())
    }

    pub(super) async fn trigger_pull(
        &self,
        bot: &str,
        repository_id: u64,
        number: u64,
        head: &str,
        page: Option<u32>,
    ) -> Result<String, String> {
        let owner = self.owner(bot, false)?.ok_or(MISSING_GRANT)?;
        let grant = self.event_grant(&owner, repository_id)?;
        let repo = grant
            .repository
            .as_ref()
            .filter(|r| r.repository == repository_id)
            .ok_or(MISSING_GRANT)?;
        let official = repo
            .official
            .as_ref()
            .map(|scope| scope.client().map(|client| (client, scope)))
            .transpose()?;
        let legacy = if official.is_none() {
            Some((self.github()?, self.github_token(&grant.account_id).await?))
        } else {
            None
        };
        let details = if let Some((client, scope)) = &official {
            client.pull(&scope.token, number).await?
        } else if let Some((client, token)) = &legacy {
            client
                .pull_request(token, repo.installation, repo.repository, number)
                .await?
        } else {
            return Err(MISSING_GRANT.into());
        };
        if details.repository.id != repository_id
            || details.repository.installation_id != repo.installation
            || details.revision.head_sha != head
            || details.state != "open"
        {
            return Err("The pull request changed or closed. Wait for its next event.".into());
        }
        let output = match page {
            None => serde_json::to_string(&details),
            Some(page) => {
                let files = if let Some((client, scope)) = &official {
                    client
                        .files(
                            &scope.token,
                            FilePage {
                                number,
                                revision: details.revision,
                                page,
                            },
                        )
                        .await?
                } else if let Some((client, token)) = &legacy {
                    client
                        .pull_request_files(
                            token,
                            repo.installation,
                            repo.repository,
                            number,
                            &details.revision,
                            page,
                        )
                        .await?
                } else {
                    return Err(MISSING_GRANT.into());
                };
                serde_json::to_string(&files)
            }
        }
        .map_err(|_| "The pull request response could not be read.")?;
        if self.owner(bot, false)?.as_deref() != Some(owner.as_str())
            || self.event_grant(&owner, repository_id)? != grant
        {
            return Err(MISSING_GRANT.into());
        }
        Ok(output)
    }

    fn official_scope(
        &self,
        bot: &str,
        repository_id: u64,
    ) -> Result<Option<OfficialScope>, String> {
        let owner = self.owner(bot, false)?.ok_or(MISSING_GRANT)?;
        let grant = self.event_grant(&owner, repository_id)?;
        let repo = grant.repository.ok_or(MISSING_GRANT)?;
        if repo.official.is_some() && !repo.can_comment {
            return Err("This bot has read-only access to this repository.".into());
        }
        Ok(repo.official)
    }

    pub(super) fn uses_official_scope(
        &self,
        bot: &str,
        repository_id: u64,
    ) -> Result<bool, String> {
        let saved = self.load()?;
        let official = saved.accounts.iter().any(|row| {
            row.provider == CatalogProvider::Github
                && matches!(row.secret, Secret::GithubOfficial { .. })
        });
        if !official {
            return Ok(false);
        }
        self.official_scope(bot, repository_id)?
            .map(|_| true)
            .ok_or_else(|| MISSING_GRANT.into())
    }

    fn direct_scope(
        &self,
        bot: &str,
        selector: Option<&str>,
        write: bool,
    ) -> Result<(ScopedRepository, OfficialScope), String> {
        let owner = self.owner(bot, false)?.ok_or(MISSING_GRANT)?;
        let grant = self.permissions(&owner, CatalogProvider::Github, selector)?;
        let repo = grant.repository.ok_or(MISSING_GRANT)?;
        if write && !repo.can_comment {
            return Err("This bot has read-only access to this repository.".into());
        }
        let scope = repo
            .official
            .clone()
            .ok_or("Connect the official Lynx GitHub App first.")?;
        Ok((repo, scope))
    }

    pub(super) async fn direct_pull(
        &self,
        bot: &str,
        selector: Option<&str>,
        number: u64,
        page: Option<u32>,
    ) -> Result<String, String> {
        let (repo, scope) = self.direct_scope(bot, selector, false)?;
        let client = scope.client()?;
        let details = client.pull(&scope.token, number).await?;
        if details.repository.id != repo.repository
            || details.repository.installation_id != repo.installation
        {
            return Err(CHANGED.into());
        }
        let result = match page {
            None => serde_json::to_string(&details),
            Some(page) => serde_json::to_string(
                &client
                    .files(
                        &scope.token,
                        FilePage {
                            number,
                            revision: details.revision,
                            page,
                        },
                    )
                    .await?,
            ),
        }
        .map_err(|_| "Could not read the pull request.")?;
        if self.direct_scope(bot, selector, false)?.1.generation != scope.generation {
            return Err(CHANGED.into());
        }
        Ok(result)
    }

    pub(super) async fn prepare_review(
        &self,
        bot: &str,
        selector: Option<&str>,
        review: Review,
    ) -> Result<PreparedGitHubReview, String> {
        check_review_draft(&review.revision, &review.draft)?;
        let (repo, scope) = self.direct_scope(bot, selector, true)?;
        let details = scope.client()?.pull(&scope.token, review.number).await?;
        if details.repository.id != repo.repository
            || details.repository.installation_id != repo.installation
            || details.number != review.number
            || details.state != "open"
            || details.revision != review.revision
            || self.direct_scope(bot, selector, true)?.1.generation != scope.generation
        {
            return Err("The repository or pull request changed. Read it again first.".into());
        }
        Ok(PreparedGitHubReview {
            repository: details.repository.full_name,
            generation: scope.generation,
            review,
        })
    }

    pub(super) async fn publish_direct(
        &self,
        bot: &str,
        prepared: PreparedGitHubReview,
    ) -> Result<GitHubPublishedReview, String> {
        let owner = self.owner(bot, false)?.ok_or(MISSING_GRANT)?;
        let scope = self
            .permission_matching(&owner, CatalogProvider::Github, |grant| {
                grant.repository.as_ref().is_some_and(|repo| {
                    repo.can_comment
                        && repo.label.eq_ignore_ascii_case(&prepared.repository)
                        && repo
                            .official
                            .as_ref()
                            .is_some_and(|scope| scope.generation == prepared.generation)
                })
            })
            .ok()
            .and_then(|grant| grant.repository)
            .and_then(|repo| repo.official)
            .ok_or("The GitHub grant changed. Prepare a new review before publishing.")?;
        scope
            .client()?
            .publish(&scope.token, prepared.review)
            .await
            .map_err(|error| error.to_string())
    }

    pub(super) async fn trigger_publish(
        &self,
        bot: &str,
        repository_id: u64,
        input: Review,
    ) -> Result<GitHubPublishedReview, GitHubReviewPublishError> {
        let refused = GitHubReviewPublishError::Refused;
        let scope = self
            .official_scope(bot, repository_id)
            .map_err(refused)?
            .ok_or_else(|| refused(MISSING_GRANT.into()))?;
        let client = scope.client().map_err(refused)?;
        client.publish(&scope.token, input).await
    }

    pub async fn tool_read(&self, bot: &str, read: CatalogRead) -> Result<String, String> {
        let owner = self.owner(bot, false)?.ok_or(MISSING_GRANT)?;
        let selector = if read.provider == CatalogProvider::Github {
            let args = read
                .arguments
                .as_object()
                .ok_or("Arguments must be an object.")?;
            match args.get("repositoryId") {
                None if args.is_empty() => None,
                Some(value) if args.len() == 1 => {
                    Some(value.as_str().ok_or("Choose a GitHub repository ID.")?)
                }
                _ => {
                    return Err(
                        "Pass only the repositoryId from your connected repositories.".into(),
                    );
                }
            }
        } else {
            None
        };
        let grant = self.permissions(&owner, read.provider, selector)?;
        let valid = || {
            self.owner(bot, false).ok().flatten().as_deref() == Some(owner.as_str())
                && self
                    .permissions(&owner, read.provider, selector)
                    .ok()
                    .as_ref()
                    == Some(&grant)
        };
        if !operations(read.provider)
            .iter()
            .any(|(n, _)| *n == read.operation)
        {
            return Err("This connector does not allow that operation.".into());
        }
        let access = self.live_secret(&grant.account_id).await?;
        if !valid() {
            return Err(MISSING_GRANT.into());
        }
        let output = match access {
            Secret::Github { access_token, .. } => {
                let repo = grant.repository.as_ref().ok_or(MISSING_GRANT)?;
                let result = self
                    .github()?
                    .summary(&access_token, repo.installation, repo.repository)
                    .await?;
                serde_json::to_string(&result).map_err(|_| "Could not read the GitHub summary.")?
            }
            Secret::GithubOfficial { .. } => {
                let repo = grant.repository.as_ref().ok_or(MISSING_GRANT)?;
                let scope = repo.official.as_ref().ok_or(MISSING_GRANT)?;
                let result = scope.client()?.summary(&scope.token).await?;
                if result.repository.id != repo.repository
                    || result.repository.installation_id != repo.installation
                {
                    return Err(CHANGED.into());
                }
                serde_json::to_string(&result).map_err(|_| "Could not read the GitHub summary.")?
            }
            Secret::OfficialMcp { grant } => {
                if Some(grant.app) != read.provider.oauth_app() {
                    return Err(CHANGED.into());
                }
                let app = grant.app;
                let arguments = read.arguments.clone();
                if !arguments.is_object() || arguments.to_string().len() > 8192 {
                    return Err("Arguments must be a small JSON object.".into());
                }
                let operation = read.operation.clone();
                let dir = self.bots.join(bot);
                tokio::task::spawn_blocking(move || {
                    super::mcp_client::catalog_read(
                        &dir,
                        app.endpoint(),
                        &grant.access_token,
                        &operation,
                        &arguments,
                    )
                })
                .await
                .map_err(|_| "The connector stopped unexpectedly.")??
            }
        };
        if !valid() {
            return Err(MISSING_GRANT.into());
        }
        Ok(output.chars().take(22000).collect())
    }
}

fn official_broker() -> Result<Option<BrokerClient>, String> {
    let configured = std::env::var("LYNX_OFFICIAL_GITHUB_BROKER_URL")
        .ok()
        .or_else(|| option_env!("LYNX_OFFICIAL_GITHUB_BROKER_URL").map(str::to_owned))
        .filter(|value| !value.is_empty());
    configured.as_deref().map(BrokerClient::new).transpose()
}

fn pinned_broker(origin: &str) -> Result<BrokerClient, String> {
    official_broker()?
        .filter(|client| {
            client.origin() == origin
                || (origin == "https://github-broker.zdearo.dev/"
                    && client.origin() == "https://lynx.zdearo.dev/api/github/")
        })
        .ok_or_else(|| {
            "The configured GitHub service changed. Disconnect GitHub and reconnect.".into()
        })
}

fn take_assignments(
    saved: &mut Saved,
    owner: &str,
    account_id: &str,
    repository: Option<(u64, u64)>,
) -> Vec<OfficialScope> {
    let mut retired = Vec::new();
    saved.assignments.retain(|row| {
        let matches = row.owner == owner
            && row.account_id == account_id
            && repository.is_none_or(|pair| {
                row.repository
                    .as_ref()
                    .is_some_and(|repo| (repo.installation, repo.repository) == pair)
            });
        if matches
            && let Some(scope) = row
                .repository
                .as_ref()
                .and_then(|repo| repo.official.clone())
        {
            retired.push(scope);
        }
        !matches
    });
    retired
}

fn expire(flows: &mut HashMap<String, Flow>) {
    flows.retain(|_, f| f.began.elapsed() < FLOW_LIFETIME);
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}
fn unique_id() -> String {
    Uuid::new_v4().simple().to_string()
}

fn github_secret(client_id: String, credentials: GitHubCredentials) -> Secret {
    Secret::Github {
        client_id,
        access_token: credentials.access_token,
        refresh_token: credentials.refresh_token,
        refresh_expires_at: credentials
            .refresh_expires_in_secs
            .map(|seconds| now().saturating_add(i64::try_from(seconds).unwrap_or(i64::MAX))),
        expires_at: credentials
            .expires_in_secs
            .map(|seconds| now().saturating_add(i64::try_from(seconds).unwrap_or(i64::MAX))),
    }
}

fn repo_view(row: GitHubRepository) -> CatalogRepositoryView {
    CatalogRepositoryView {
        id: ScopedRepository::selector(row.installation_id, row.id),
        label: row.full_name,
    }
}

fn operations(provider: CatalogProvider) -> &'static [(&'static str, &'static str)] {
    match provider {
        CatalogProvider::Github => &[(
            "summarize_repository",
            "Read open pull requests, checks and recent CI runs. Empty arguments.",
        )],
        CatalogProvider::Linear => &[
            (
                "list_issues",
                "Find issues. Optional query, team and limit.",
            ),
            ("get_issue", "Read an issue. Supply id."),
        ],
        CatalogProvider::Sentry => &[
            (
                "find_organizations",
                "List accessible organizations. Empty arguments.",
            ),
            (
                "search_issues",
                "Search issues. Supply organizationSlug and query.",
            ),
            (
                "get_issue_details",
                "Read an issue. Supply organizationSlug and issueId.",
            ),
        ],
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogRead {
    pub provider: CatalogProvider,
    pub operation: String,
    #[serde(default = "empty_arguments")]
    pub arguments: Value,
}

fn empty_arguments() -> Value {
    json!({})
}

#[tauri::command]
#[specta::specta]
pub async fn bots_catalog(
    app: tauri::AppHandle,
    window: WebviewWindow,
    catalog: State<'_, Arc<BotCatalog>>,
    connections: State<'_, Arc<BotConnections>>,
    bot_id: Option<String>,
    request: CatalogRequest,
) -> Result<CatalogView, IpcError> {
    let refusal = |message| IpcError {
        kind: IpcErrorKind::ChangeRefused,
        message,
    };
    if window.label() != "main" {
        return Err(refusal(
            "Open the bot in Lynx to manage its connections.".to_owned(),
        ));
    }
    let invalidates = matches!(
        &request,
        CatalogRequest::Assign { .. }
            | CatalogRequest::Revoke { .. }
            | CatalogRequest::RevokeRepository { .. }
            | CatalogRequest::Disconnect { .. }
    );
    if let Some(id) = &bot_id
        && id.contains('@')
    {
        let create = matches!(&request, CatalogRequest::Assign { .. });
        let (app, known, id) = (app.clone(), Arc::clone(catalog.inner()), id.clone());
        run_blocking(move || host_bots::identify(&app, &known, &id, create)).await?;
    }
    let result = catalog
        .handle(bot_id.as_deref(), request)
        .await
        .map_err(refusal);
    if invalidates && result.is_ok() {
        connections.catalog_changed();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_github_sign_in_cannot_supply_a_device_client_id() {
        assert!(matches!(
            serde_json::from_value(json!({"action": "start", "provider": "github"})).unwrap(),
            CatalogRequest::Start {
                provider: CatalogProvider::Github
            }
        ));
        assert!(
            serde_json::from_value::<CatalogRequest>(json!({
                "action": "start", "provider": "github", "clientId": "Iv1.1234567890"
            }))
            .is_err()
        );
        assert!(!CatalogProvider::Github.accepts_sign_in("https://github.com/login/device"));
        assert!(
            CatalogProvider::Github.accepts_sign_in("https://github.com/login/oauth/authorize")
        );
        assert!(CatalogProvider::Linear.accepts_sign_in("https://mcp.linear.app/authorize"));
        assert!(CatalogProvider::Sentry.accepts_sign_in("https://mcp.sentry.dev/oauth/authorize"));
    }

    fn showcase() -> (tempfile::TempDir, BotCatalog) {
        let root = tempfile::tempdir().unwrap();
        let bots = root.path().join("bots");
        BotFolder::open(&bots, "ada").unwrap();
        BotFolder::open(&bots, "ben").unwrap();
        let service = BotCatalog::new(bots);
        service
            .change(|s| {
                s.accounts.push(Account {
                    id: "test-account".into(),
                    version: "issued".into(),
                    label: "fixture".into(),
                    provider: CatalogProvider::Github,
                    secret: Secret::Github {
                        client_id: "fake-public".into(),
                        access_token: "secret-test-token".into(),
                        refresh_token: Some("fake-refresh".into()),
                        refresh_expires_at: None,
                        expires_at: None,
                    },
                });
                Ok(())
            })
            .unwrap();
        (root, service)
    }

    fn assign_fixture(service: &BotCatalog) -> String {
        let owner = service.owner("ada", true).unwrap().unwrap();
        service
            .change(|s| {
                s.assignments.push(Assignment {
                    owner: owner.clone(),
                    account_id: "test-account".into(),
                    repository: Some(ScopedRepository {
                        installation: 5,
                        repository: 42,
                        label: "qa/only".into(),
                        official: None,
                        can_comment: false,
                        webhook_generation: "fixture-grant".into(),
                    }),
                });
                Ok(())
            })
            .unwrap();
        owner
    }

    #[test]
    fn an_account_does_not_grant_tools_or_expose_credentials() {
        let (_root, service) = showcase();
        assert_eq!(service.tool_list("ada").unwrap(), r#"{"connections":[]}"#);
        let owner = assign_fixture(&service);
        let snapshot = serde_json::to_string(&service.view(Some(&owner)).unwrap()).unwrap();
        assert!(snapshot.contains("qa/only"));
        assert!(!snapshot.contains("secret-test-token"));
        assert!(!snapshot.contains("fake-refresh"));
        assert!(
            service
                .tool_list("ada")
                .unwrap()
                .contains("summarize_repository")
        );
        assert_eq!(service.tool_list("ben").unwrap(), r#"{"connections":[]}"#);
    }

    #[test]
    fn a_recreated_bot_does_not_inherit_the_previous_incarnations_grants() {
        let (_root, service) = showcase();
        let previous = assign_fixture(&service);
        fs::remove_dir_all(service.bots.join("ada")).unwrap();
        BotFolder::open(&service.bots, "ada").unwrap();
        assert_ne!(previous, service.owner("ada", true).unwrap().unwrap());
        assert_eq!(service.tool_list("ada").unwrap(), r#"{"connections":[]}"#);
    }

    #[test]
    fn a_hosts_bot_has_grants_only_for_the_identity_its_host_told() {
        let (_root, service) = showcase();
        let id = "ada@host";
        assert_eq!(service.tool_list(id).unwrap(), r#"{"connections":[]}"#);
        assert!(service.repository_name(id, "5:42").is_err());
        service.remember_host_bot(id, Some("first".into()));
        let owner = service.owner(id, true).unwrap().unwrap();
        service
            .change(|s| {
                s.assignments.push(Assignment {
                    owner: owner.clone(),
                    account_id: "test-account".into(),
                    repository: Some(ScopedRepository {
                        installation: 5,
                        repository: 42,
                        label: "qa/only".into(),
                        official: None,
                        can_comment: false,
                        webhook_generation: "fixture-grant".into(),
                    }),
                });
                Ok(())
            })
            .unwrap();
        let selector = ScopedRepository::selector(5, 42);
        assert_eq!(service.repository_name(id, &selector).unwrap(), "qa/only");
        // A bot made again on the host, or the same name on another one, starts with nothing.
        assert!(!service.tool_list("ada@other").unwrap().contains("qa/only"));
        service.remember_host_bot(id, Some("second".into()));
        assert_eq!(service.tool_list(id).unwrap(), r#"{"connections":[]}"#);
    }

    #[test]
    fn selected_repo_binding_requires_an_exact_canonical_installation_and_repo() {
        assert_eq!(ScopedRepository::parse("5:42").unwrap(), (5, 42));
        for bad in [
            "05:42",
            "5:42:1",
            "0:42",
            "5:qa/repo",
            "5:+42",
            "5: 42",
            "5:0",
        ] {
            assert!(ScopedRepository::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn bot_revoke_keeps_the_shared_login_but_github_disconnect_is_local_to_the_profile() {
        let (_root, service) = showcase();
        let ada = assign_fixture(&service);
        let ben = service.owner("ben", true).unwrap().unwrap();
        service
            .change(|saved| {
                let mut ben_grant = saved.assignments[0].clone();
                ben_grant.owner = ben.clone();
                saved.assignments.push(ben_grant);
                Ok(())
            })
            .unwrap();
        tauri::async_runtime::block_on(async {
            let view = service
                .handle(
                    Some("ada"),
                    CatalogRequest::Revoke {
                        account_id: "test-account".into(),
                    },
                )
                .await
                .unwrap();
            assert!(!view.accounts[0].assigned);
            assert!(service.account("test-account").is_ok());
            assert!(
                service
                    .permissions(&ada, CatalogProvider::Github, None)
                    .is_err()
            );
            assert!(
                service
                    .permissions(&ben, CatalogProvider::Github, None)
                    .is_ok()
            );
            assign_fixture(&service);

            assert_eq!(service.view(None).unwrap().accounts[0].used_by.len(), 2);
            let disconnected = service
                .handle(
                    None,
                    CatalogRequest::Disconnect {
                        account_id: "test-account".into(),
                    },
                )
                .await
                .unwrap();
            assert!(disconnected.accounts.is_empty());
            assert!(!disconnected.remote_revoked);
            assert!(service.github.get().is_none());
            let after = service.load().unwrap();
            assert!(after.accounts.is_empty());
            assert!(after.assignments.is_empty());
            assert!(service.live_secret("test-account").await.is_err());
        });
    }

    #[test]
    fn two_repositories_are_explicit_and_revocation_is_scoped() {
        let (_root, service) = showcase();
        let owner = assign_fixture(&service);
        service
            .change(|saved| {
                let mut second = saved.assignments[0].clone();
                let repo = second.repository.as_mut().unwrap();
                repo.repository = 43;
                repo.label = "qa/another".into();
                repo.official = Some(OfficialScope {
                    origin: "https://test.invalid".into(),
                    generation: "approval".into(),
                    token: "private-grant".into(),
                });
                saved.assignments.push(second);
                Ok(())
            })
            .unwrap();
        assert!(
            service
                .permissions(&owner, CatalogProvider::Github, None)
                .is_err()
        );
        assert!(
            service
                .permissions(&owner, CatalogProvider::Github, Some("6:42"))
                .is_err()
        );
        assert!(service.direct_scope("ada", Some("5:43"), false).is_ok());
        assert_eq!(
            service.direct_scope("ada", Some("5:43"), true).unwrap_err(),
            "This bot has read-only access to this repository."
        );
        assert_eq!(
            service.official_scope("ada", 43).unwrap_err(),
            "This bot has read-only access to this repository."
        );
        assert!(!service.tool_list("ada").unwrap().contains("private-grant"));
        tauri::async_runtime::block_on(async {
            assert!(
                service
                    .handle(
                        Some("ada"),
                        CatalogRequest::Disconnect {
                            account_id: "test-account".into()
                        }
                    )
                    .await
                    .is_err()
            );
            assert!(
                service
                    .handle(
                        None,
                        CatalogRequest::Assign {
                            account_id: "test-account".into(),
                            repository_id: Some("5:43".into()),
                            can_comment: false
                        }
                    )
                    .await
                    .is_err()
            );
            let updated = service
                .handle(
                    Some("ada"),
                    CatalogRequest::RevokeRepository {
                        account_id: "test-account".into(),
                        repository_id: "5:42".into(),
                    },
                )
                .await
                .unwrap();
            assert_eq!(updated.accounts[0].grants.len(), 1);
            assert_eq!(updated.accounts[0].grants[0].id, "5:43");
            assert!(service.account("test-account").is_ok());
        });
    }

    #[test]
    fn shared_webhook_reuses_ingress_without_granting_other_repositories() {
        use super::super::bot_connections::ConnectionAction;
        let (root, service) = showcase();
        let owner = assign_fixture(&service);
        let ben = service.owner("ben", true).unwrap().unwrap();
        let file = root.path().join("bot-connections.json");
        let connections = Arc::new(BotConnections::new(file.clone()));
        let service = Arc::new(service);
        connections.set_catalog(service.clone());
        let hook = "a".repeat(32);
        let url = format!("http://127.0.0.1:47180/hooks/{hook}");
        let rows = json!([{"bot":"ada", "incarnation": owner, "token": "local-signing-secret",
            "github_grant": service.webhook_grant(&owner, "5:42").unwrap(),
            "view": {"id": hook, "relay":"", "url":url, "localUrl":url,
                "kind":"githubEvents", "repo":"qa/only", "enabled":true, "tested":true, "recent":[]}}]);
        crate::private_file::write(&file, &serde_json::to_vec(&rows).unwrap()).unwrap();
        let reusable = || {
            connections.mutate_with_receiver(
                "ben",
                &ben,
                ConnectionAction::ReusableGitHubEvents {
                    repository_id: "5:42".into(),
                },
                None,
            )
        };
        assert!(reusable().is_err());
        service
            .change(|saved| {
                let mut other = saved.assignments[0].clone();
                other.owner.clone_from(&ben);
                saved.assignments.push(other);
                Ok(())
            })
            .unwrap();
        let list = serde_json::to_value(reusable().unwrap()).unwrap();
        assert_eq!(list["connections"][0]["id"], hook);
        assert!(!list.to_string().contains("local-signing-secret"));
        let attach = || {
            connections.mutate_with_receiver(
                "ben",
                &ben,
                ConnectionAction::AttachGitHubEvents {
                    repository_id: "5:42".into(),
                    source_id: hook.clone(),
                },
                None,
            )
        };
        let linked = serde_json::to_value(attach().unwrap()).unwrap();
        let alias = linked["connections"][0]["id"].as_str().unwrap().to_owned();
        assert_ne!(alias, hook);
        assert_eq!(linked["connections"][0]["url"], url);
        assert_eq!(linked["connections"][0]["shared"], true);
        assert!(attach().is_err());
        assert!(connections.trigger_sources("ben", Some(&ben)).unwrap()[0].active);
        {
            use super::super::bot_triggers::{
                BotTriggers, TriggerConfig, TriggerEventKind, TriggerRequest,
            };
            use ring::hmac;
            let triggers = Arc::new(BotTriggers::new(
                root.path().join("bots"),
                Arc::clone(&connections),
            ));
            let port = triggers
                .ensure_receiver(0, Arc::new(|_, _, _| true))
                .unwrap();
            let save_enabled = |bot: &str, source: &str| {
                let view = triggers
                    .handle(
                        bot,
                        TriggerRequest::Save {
                            id: None,
                            config: Box::new(TriggerConfig {
                                name: "Review".into(),
                                source_id: source.to_owned(),
                                events: vec![TriggerEventKind::PullOpened],
                                target_branch: None,
                                label: None,
                                ignore_drafts: false,
                                instructions: "Review the pull request.".into(),
                                skill: None,
                                allow_publish: false,
                                check_profile: None,
                                webhook_payload: None,
                            }),
                        },
                    )
                    .unwrap();
                let id = serde_json::to_value(&view).unwrap()["triggers"]
                    .as_array()
                    .unwrap()
                    .last()
                    .unwrap()["id"]
                    .as_str()
                    .unwrap()
                    .to_owned();
                triggers
                    .handle(
                        bot,
                        TriggerRequest::Enable {
                            id: id.clone(),
                            enabled: true,
                        },
                    )
                    .unwrap();
                id
            };
            save_enabled("ada", &hook);
            save_enabled("ben", &alias);
            let body = json!({
                "action": "opened", "number": 7,
                "repository": {"id": 42, "full_name": "QA/Only"},
                "pull_request": {"number": 7, "draft": false, "base": {"ref": "main"},
                    "head": {"sha": "a".repeat(40), "repo": {"id": 42, "full_name": "qa/only"}},
                    "labels": []}
            })
            .to_string();
            let key = hmac::Key::new(hmac::HMAC_SHA256, b"local-signing-secret");
            let signature: String = hmac::sign(&key, body.as_bytes())
                .as_ref()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            let post = |delivery: &str| {
                ureq::Agent::config_builder()
                    .proxy(None)
                    .http_status_as_error(false)
                    .build()
                    .new_agent()
                    .post(format!("http://127.0.0.1:{port}/hooks/{hook}"))
                    .header("content-type", "application/json")
                    .header("x-github-event", "pull_request")
                    .header("x-github-delivery", delivery)
                    .header("x-hub-signature-256", format!("sha256={signature}"))
                    .send(body.clone())
                    .unwrap()
                    .status()
                    .as_u16()
            };
            assert_eq!(post("delivery-1"), 202);
            assert_eq!(
                post("delivery-2"),
                200,
                "the same signed body never wakes a bot twice"
            );
            let mut bots = vec![
                triggers.claim().unwrap().unwrap().bot,
                triggers.claim().unwrap().unwrap().bot,
            ];
            bots.sort();
            assert_eq!(
                bots,
                ["ada", "ben"],
                "one local delivery fans out to shared bots"
            );
            assert!(triggers.claim().unwrap().is_none());
        }
        assert!(
            connections
                .mutate_with_receiver("ben", &ben, ConnectionAction::Rotate { id: alias }, None)
                .is_err()
        );
        tauri::async_runtime::block_on(async {
            service
                .handle(
                    Some("ada"),
                    CatalogRequest::RevokeRepository {
                        account_id: "test-account".into(),
                        repository_id: "5:42".into(),
                    },
                )
                .await
                .unwrap();
            assert!(!connections.trigger_sources("ada", Some(&owner)).unwrap()[0].active);
            assert!(connections.trigger_sources("ben", Some(&ben)).unwrap()[0].active);
            service
                .handle(
                    None,
                    CatalogRequest::Disconnect {
                        account_id: "test-account".into(),
                    },
                )
                .await
                .unwrap();
            assert!(!connections.trigger_sources("ben", Some(&ben)).unwrap()[0].active);
        });
    }

    #[test]
    fn tools_refuse_ungranted_accounts_and_write_operations_before_network_access() {
        let (_root, service) = showcase();
        let read = |op: &str| CatalogRead {
            provider: CatalogProvider::Github,
            operation: op.into(),
            arguments: json!({}),
        };
        assert_eq!(
            tauri::async_runtime::block_on(service.tool_read("ada", read("summarize_repository")))
                .unwrap_err(),
            MISSING_GRANT
        );
        assign_fixture(&service);
        let outcome =
            tauri::async_runtime::block_on(service.tool_read("ada", read("create_comment")))
                .unwrap_err();
        assert!(outcome.contains("does not allow"));
        let view = tauri::async_runtime::block_on(service.handle(
            Some("ada"),
            CatalogRequest::Revoke {
                account_id: "test-account".into(),
            },
        ))
        .unwrap();
        assert!(!view.accounts[0].assigned);
        assert_eq!(service.tool_list("ada").unwrap(), r#"{"connections":[]}"#);
    }
}

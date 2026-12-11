//! First-party bot connectors. Login is installation-wide, but tools depend on a separate
//! owner grant for the exact bot incarnation. Tokens never cross the native IPC boundary.

use std::collections::HashMap;
use std::fs;
use std::io::{ErrorKind, Read};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use specta::Type;
use tauri::{State, WebviewWindow};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use uuid::Uuid;

use crate::error::{IpcError, IpcErrorKind};

use super::bot_connections::{create_incarnation, read_incarnation};
use super::bot_folder::BotFolder;
use super::catalog_mcp_oauth::{self as oauth, CatalogApp, OAuthGrant};
use lynx_github::broker_client::{BrokerClient, FilePage, Login, RepoSelection, Review};
use lynx_github::catalog_github::{
    GitHubClient, GitHubCredentials, GitHubDevicePoll, GitHubRepository,
    RefreshError as GitHubRefreshError,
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
            Self::Github => ("github.com", "/login/device"),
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
    rename_all_fields = "camelCase"
)]
pub enum CatalogRequest {
    List,
    Start {
        provider: CatalogProvider,
        client_id: Option<String>,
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
    github_configured: bool,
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
}

#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
struct CatalogPrompt {
    id: String,
    provider: CatalogProvider,
    url: String,
    code: Option<String>,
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

/// The exact review shown in the one-shot owner's approval card. `generation` is an opaque
/// identifier, never a bearer credential. Re-linking invalidates a prepared review.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PreparedGitHubReview {
    pub repository: String,
    pub generation: String,
    pub review: Review,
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

    fn owner(&self, bot_id: &str, create: bool) -> Result<Option<String>, String> {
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
        let accounts = saved
            .accounts
            .into_iter()
            .map(|account| {
                let assignment = saved.assignments.iter().find(|grant| {
                    Some(grant.owner.as_str()) == owner && grant.account_id == account.id
                });
                CatalogAccountView {
                    id: account.id,
                    label: account.label,
                    provider: account.provider,
                    assigned: assignment.is_some(),
                    official_github: matches!(account.secret, Secret::GithubOfficial { .. }),
                    repository: assignment
                        .and_then(|grant| grant.repository.as_ref())
                        .map(|repo| repo.label.clone()),
                }
            })
            .collect();
        Ok(CatalogView {
            accounts,
            repositories: Vec::new(),
            prompt: None,
            github_configured: configured_github().is_some(),
            official_github_ready: official_broker().ok().flatten().is_some(),
            remote_revoked: false,
        })
    }

    async fn handle(&self, bot: &str, request: CatalogRequest) -> Result<CatalogView, String> {
        let create_owner = matches!(
            &request,
            CatalogRequest::Start { .. } | CatalogRequest::Assign { .. }
        );
        let owner = self.owner(bot, create_owner)?;
        match request {
            CatalogRequest::List => {
                let mut view = self.view(owner.as_deref())?;
                let mut flows = self.flows.lock().map_err(|_| STORE_ERROR)?;
                expire(&mut flows);
                view.prompt = flows
                    .values()
                    .filter(|f| Some(f.owner.as_str()) == owner.as_deref())
                    .max_by_key(|f| f.began)
                    .map(|f| f.prompt.clone());
                Ok(view)
            }
            CatalogRequest::Start {
                provider,
                client_id,
            } => {
                let owner = owner.as_deref().ok_or(CHANGED)?;
                let mut view = self.view(Some(owner))?;
                if view
                    .accounts
                    .iter()
                    .any(|account| account.provider == provider)
                {
                    return Err("Disconnect the existing account before signing in again.".into());
                }
                view.prompt = Some(self.start(owner, provider, client_id).await?);
                Ok(view)
            }
            CatalogRequest::FinishGitHub { flow_id, code } => {
                let owner = owner.as_deref().ok_or(CHANGED)?;
                // Only one finish can consume the one-time pairing at once.
                let _serial = self.starting.lock().await;
                let pending = {
                    let mut flows = self.flows.lock().map_err(|_| STORE_ERROR)?;
                    expire(&mut flows);
                    flows
                        .get(&flow_id)
                        .filter(|flow| flow.owner == owner)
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
                self.save_login(
                    bot,
                    owner,
                    CatalogProvider::Github,
                    linked.identity.login,
                    secret,
                )
                .await
            }
            CatalogRequest::Poll { flow_id } => {
                let owner = owner.as_deref().ok_or(CHANGED)?;
                let (flow, result) = {
                    let mut flows = self.flows.lock().map_err(|_| STORE_ERROR)?;
                    expire(&mut flows);
                    let flow = flows
                        .get_mut(&flow_id)
                        .filter(|flow| flow.owner == owner)
                        .ok_or("The sign-in expired. Start it again.")?;
                    let answer = flow
                        .answer
                        .as_mut()
                        .ok_or("Paste the connection code shown in your browser.")?;
                    let result = match answer.try_recv() {
                        Ok(result) => result,
                        Err(oneshot::error::TryRecvError::Empty) => {
                            let mut v = self.view(Some(owner))?;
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
                self.save_login(bot, owner, flow.prompt.provider, label, secret)
                    .await
            }
            CatalogRequest::Cancel { flow_id } => {
                let mut flows = self.flows.lock().map_err(|_| STORE_ERROR)?;
                if flows
                    .get(&flow_id)
                    .is_some_and(|flow| Some(flow.owner.as_str()) == owner.as_deref())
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
            } => {
                let owner = owner.as_deref().ok_or(CHANGED)?;
                let account = self.account(&account_id)?;
                let repository = match (&account.provider, repository_id) {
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
                        let retired = take_assignment(saved, owner, &account_id);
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
                        if let Some(scope) = retired {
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
                let mut remote_revoked = false;
                if let Some(owner) = owner.as_deref()
                    && let Some(scope) =
                        self.change(|saved| Ok(take_assignment(saved, owner, &account_id)))?
                    && let Ok(client) = scope.client()
                {
                    remote_revoked = client.revoke(&scope.token).await;
                }
                let mut view = self.view(owner.as_deref())?;
                view.remote_revoked = remote_revoked;
                Ok(view)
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

    async fn save_login(
        &self,
        bot: &str,
        owner: &str,
        provider: CatalogProvider,
        label: String,
        secret: Secret,
    ) -> Result<CatalogView, String> {
        let result = (|| {
            if self.owner(bot, false)?.as_deref() != Some(owner) {
                return Err(CHANGED.into());
            }
            self.change(|saved| {
                if saved
                    .accounts
                    .iter()
                    .any(|account| account.provider == provider)
                {
                    return Err(
                        "An account was already connected. Disconnect it before replacing it."
                            .into(),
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
            })
        })();
        if let Err(error) = result {
            if matches!(&secret, Secret::GithubOfficial { .. }) {
                Self::revoke_secret(&secret).await;
            }
            return Err(error);
        }
        self.view(Some(owner))
    }

    async fn start(
        &self,
        owner: &str,
        provider: CatalogProvider,
        client_id: Option<String>,
    ) -> Result<CatalogPrompt, String> {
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
        let official = if provider == CatalogProvider::Github && client_id.is_none() {
            official_broker().ok().flatten()
        } else {
            None
        };
        let (url, code, task, pending) = if let Some(client) = official {
            let login = client.begin().await?;
            let url = login.authorization_url.clone();
            (
                url,
                None,
                None,
                Some(OfficialLogin {
                    client,
                    attempt: Arc::new(login),
                }),
            )
        } else if let Some(app) = provider.oauth_app() {
            if client_id.is_some() {
                return Err("Use the provider's standard sign-in.".into());
            }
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
            (url, None, Some(task), None)
        } else {
            let client_id = client_id
                .or_else(configured_github)
                .ok_or("Set the public client ID of a GitHub App with Device Flow enabled.")?;
            let client = self.github()?;
            let (mut device, prompt) = client.begin_device(&client_id).await?;
            let url = prompt.verification_uri;
            let code = Some(prompt.user_code);
            let task = tokio::spawn(async move {
                let result = async {
                    let mut delay = u64::from(prompt.interval_secs);
                    loop {
                        tokio::time::sleep(Duration::from_secs(delay.max(1))).await;
                        match client.poll_device(&mut device).await? {
                            GitHubDevicePoll::Pending { retry_after_secs } => {
                                delay = u64::from(retry_after_secs);
                            }
                            GitHubDevicePoll::Authorized(credentials) => {
                                let identity = client.identity(&credentials.access_token).await?;
                                return Ok((identity.login, github_secret(client_id, credentials)));
                            }
                        }
                    }
                }
                .await;
                let _ = send.send(result);
            });
            (url, code, Some(task), None)
        };
        let prompt = CatalogPrompt {
            id: id.clone(),
            provider,
            url,
            code,
            needs_connection_code: pending.is_some(),
            retry_after_secs: 2,
        };
        let flow = Flow {
            owner: owner.to_owned(),
            prompt: prompt.clone(),
            began: Instant::now(),
            answer: task.as_ref().map(|_| answer),
            task,
            official: pending,
        };
        if !(provider.accepts_sign_in(&prompt.url)
            || (prompt.needs_connection_code
                && lynx_github::broker_client::official_sign_in_url(&prompt.url)))
        {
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

    fn permissions(&self, owner: &str, provider: CatalogProvider) -> Result<Assignment, String> {
        let saved = self.load()?;
        saved
            .assignments
            .into_iter()
            .find(|grant| {
                grant.owner == owner
                    && saved
                        .accounts
                        .iter()
                        .any(|a| a.id == grant.account_id && a.provider == provider)
            })
            .ok_or_else(|| MISSING_GRANT.to_owned())
    }

    pub fn tool_list(&self, bot: &str) -> Result<String, String> {
        let owner = self.owner(bot, false)?;
        let v = self.view(owner.as_deref())?;
        let rows: Vec<Value> = v.accounts.into_iter().filter(|a| a.assigned).map(|a| json!({
            "provider": a.provider, "server": a.provider.oauth_app().map(CatalogApp::server_name), "repository": a.repository, "commentReviews": a.official_github,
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
        let grant = self.permissions(&owner, CatalogProvider::Github)?;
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
            || self.permissions(&owner, CatalogProvider::Github)? != grant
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
        let grant = self.permissions(&owner, CatalogProvider::Github)?;
        Ok(grant
            .repository
            .filter(|repo| repo.repository == repository_id)
            .ok_or(MISSING_GRANT)?
            .official)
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

    fn direct_scope(&self, bot: &str) -> Result<(ScopedRepository, OfficialScope), String> {
        let owner = self.owner(bot, false)?.ok_or(MISSING_GRANT)?;
        let grant = self.permissions(&owner, CatalogProvider::Github)?;
        let repo = grant.repository.ok_or(MISSING_GRANT)?;
        let scope = repo
            .official
            .clone()
            .ok_or("Connect the official Lynx GitHub App first.")?;
        Ok((repo, scope))
    }

    pub(super) async fn direct_pull(
        &self,
        bot: &str,
        number: u64,
        page: Option<u32>,
    ) -> Result<String, String> {
        let (repo, scope) = self.direct_scope(bot)?;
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
        if self.direct_scope(bot)?.1.generation != scope.generation {
            return Err(CHANGED.into());
        }
        Ok(result)
    }

    pub(super) async fn prepare_review(
        &self,
        bot: &str,
        review: Review,
    ) -> Result<PreparedGitHubReview, String> {
        check_review_draft(&review.revision, &review.draft)?;
        let (repo, scope) = self.direct_scope(bot)?;
        let details = scope.client()?.pull(&scope.token, review.number).await?;
        if details.repository.id != repo.repository
            || details.repository.installation_id != repo.installation
            || details.number != review.number
            || details.state != "open"
            || details.revision != review.revision
            || self.direct_scope(bot)?.1.generation != scope.generation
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
        let (_, scope) = self.direct_scope(bot)?;
        if scope.generation != prepared.generation {
            return Err("The GitHub grant changed. Prepare a new review before publishing.".into());
        }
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
        let grant = self.permissions(&owner, read.provider)?;
        let valid = || {
            self.owner(bot, false).ok().flatten().as_deref() == Some(owner.as_str())
                && self.permissions(&owner, read.provider).ok().as_ref() == Some(&grant)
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
                let args = read
                    .arguments
                    .as_object()
                    .ok_or("Arguments must be an object.")?;
                if !args.is_empty() {
                    return Err(
                        "GitHub uses the assigned repository. No arguments are needed.".into(),
                    );
                }
                let result = self
                    .github()?
                    .summary(&access_token, repo.installation, repo.repository)
                    .await?;
                serde_json::to_string(&result).map_err(|_| "Could not read the GitHub summary.")?
            }
            Secret::GithubOfficial { .. } => {
                let repo = grant.repository.as_ref().ok_or(MISSING_GRANT)?;
                let scope = repo.official.as_ref().ok_or(MISSING_GRANT)?;
                if !read
                    .arguments
                    .as_object()
                    .is_some_and(serde_json::Map::is_empty)
                {
                    return Err(
                        "GitHub uses the assigned repository. No arguments are needed.".into(),
                    );
                }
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
                let arguments = read.arguments;
                if !arguments.is_object() || arguments.to_string().len() > 8192 {
                    return Err("Arguments must be a small JSON object.".into());
                }
                let operation = read.operation.clone();
                let dir = self.bots.join(bot);
                tokio::task::spawn_blocking(move || {
                    super::chatgpt_mcp::catalog_read(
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
        .filter(|client| client.origin() == origin)
        .ok_or_else(|| {
            "The configured GitHub service changed. Disconnect GitHub and reconnect.".into()
        })
}

fn take_assignment(saved: &mut Saved, owner: &str, account_id: &str) -> Option<OfficialScope> {
    let index = saved
        .assignments
        .iter()
        .position(|grant| grant.owner == owner && grant.account_id == account_id)?;
    saved.assignments.remove(index).repository?.official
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

fn configured_github() -> Option<String> {
    // The environment wins, so a dev run or an installed build can set it without a rebuild.
    select_github_device_client_id(
        std::env::var("LYNX_GITHUB_APP_CLIENT_ID").ok().as_deref(),
        option_env!("LYNX_GITHUB_APP_CLIENT_ID"),
    )
    .map(str::to_owned)
}

fn select_github_device_client_id<'a>(
    runtime: Option<&'a str>,
    embedded: Option<&'a str>,
) -> Option<&'a str> {
    // An invalid override must never silently sign the user into the embedded app.
    // Treat a malformed built-in ID as unconfigured so the Client ID field stays visible.
    runtime
        .or(embedded)
        .map(str::trim)
        .filter(|value| GitHubClient::is_device_flow_client_id(value))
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
    window: WebviewWindow,
    catalog: State<'_, Arc<BotCatalog>>,
    bot_id: String,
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
    catalog.handle(&bot_id, request).await.map_err(refusal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_valid_device_client_ids_hide_the_manual_entry_field() {
        let embedded = "Iv1.1234567890";
        let runtime = "IvAnotherPublicIdentifier";
        assert_eq!(
            select_github_device_client_id(None, Some(embedded)),
            Some(embedded)
        );
        assert_eq!(
            select_github_device_client_id(Some("  IvAnotherPublicIdentifier  "), Some(embedded)),
            Some(runtime),
        );
        for invalid in [
            "",
            "   ",
            "1234567",
            "ghp_not_a_client_id",
            "Iv1.123456789!",
        ] {
            assert_eq!(select_github_device_client_id(None, Some(invalid)), None);
            assert_eq!(
                select_github_device_client_id(Some(invalid), Some(embedded)),
                None
            );
        }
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
                    "ada",
                    CatalogRequest::Revoke {
                        account_id: "test-account".into(),
                    },
                )
                .await
                .unwrap();
            assert!(!view.accounts[0].assigned);
            assert!(service.account("test-account").is_ok());
            assert!(service.permissions(&ada, CatalogProvider::Github).is_err());
            assert!(service.permissions(&ben, CatalogProvider::Github).is_ok());
            assign_fixture(&service);

            let disconnected = service
                .handle(
                    "ada",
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
            "ada",
            CatalogRequest::Revoke {
                account_id: "test-account".into(),
            },
        ))
        .unwrap();
        assert!(!view.accounts[0].assigned);
        assert_eq!(service.tool_list("ada").unwrap(), r#"{"connections":[]}"#);
    }
}

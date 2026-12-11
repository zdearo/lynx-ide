//! A desktop GitHub App device grant. Nothing here installs an app, accesses Git CLI
//! credentials or provides generic GitHub requests to a bot.

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use specta::Type;
use std::{
    collections::BTreeMap,
    fmt,
    io::Read,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use ureq::http::{HeaderMap, HeaderValue};

pub(super) const GITHUB_WEB: &str = "https://github.com";
const GITHUB_API: &str = "https://api.github.com";
const VERIFICATION_URI: &str = "https://github.com/login/device";
const API_VERSION: &str = "2026-03-10";
const MIN_POLL_SECS: u32 = 5;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const READ_BUDGET: Duration = Duration::from_secs(20);
const MAX_REQUESTS: usize = 24;
const MAX_RESPONSE: usize = 2 * 1024 * 1024;
const PAGE_SIZE: usize = 50;
const MAX_REPOSITORIES: usize = 500;
const MAX_INSTALLATIONS: usize = 100;
const MAX_SAFE_ID: u64 = (1 << 53) - 1;
const PULL_LIMIT: usize = 5;
const WORKFLOW_LIMIT: usize = 5;
const CHECK_LIMIT: usize = 10;
const REPO_UNAVAILABLE: &str = "The reviewed GitHub repository is no longer available to this installation. Review its access in GitHub and select it again.";
const PERMISSIONS: &str = "The installation needs read access to Actions, Checks, Pull requests, and Metadata. Use a dedicated GitHub App without write permissions.";

#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitHubDevicePrompt {
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in_secs: u32,
    pub interval_secs: u32,
}

/// Kept in one backend-owned login attempt. Dropping the attempt cancels polling.
/// Deliberately not Debug, Serialize or Type.
pub struct GitHubDeviceFlow {
    client_id: String,
    device_code: String,
    expires_at: Instant,
    next_poll: Instant,
    interval_secs: u32,
    ended: bool,
}

/// Consumed by the backend credential store only. Do not send over IPC.
pub struct GitHubCredentials {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_in_secs: Option<u64>,
    pub refresh_expires_in_secs: Option<u64>,
}

pub enum GitHubDevicePoll {
    Pending { retry_after_secs: u32 },
    Authorized(GitHubCredentials),
}

#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitHubIdentity {
    #[specta(type = f64)]
    pub id: u64,
    pub login: String,
}

#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitHubRepository {
    #[specta(type = f64)]
    pub installation_id: u64,
    #[specta(type = f64)]
    pub id: u64,
    pub full_name: String,
    pub private: bool,
}

#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitHubPullRequest {
    #[specta(type = f64)]
    pub number: u64,
    pub title: String,
    pub draft: bool,
    pub updated_at: String,
    pub url: String,
}

#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitHubWorkflowRun {
    #[specta(type = f64)]
    pub id: u64,
    pub name: String,
    pub status: String,
    pub conclusion: Option<String>,
    pub updated_at: String,
    pub url: String,
}

#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitHubCheck {
    #[specta(type = f64)]
    pub id: u64,
    pub name: String,
    pub status: String,
    pub conclusion: Option<String>,
}

#[derive(Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitHubSummary {
    pub repository: GitHubRepository,
    pub pull_requests: Vec<GitHubPullRequest>,
    pub workflow_runs: Vec<GitHubWorkflowRun>,
    pub checks: Vec<GitHubCheck>,
    #[specta(type = Option<f64>)]
    pub checks_for_run_id: Option<u64>,
}

#[derive(Clone)]
pub struct GitHubClient {
    agent: ureq::Agent,
    api: String,
    web: String,
    retry_at: Arc<Mutex<Option<Instant>>>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum GitHubFailure {
    Message(&'static str),
    NotFound,
    RateLimited(u32),
}

impl fmt::Display for GitHubFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Message(message) => f.write_str(message),
            Self::NotFound => f.write_str(REPO_UNAVAILABLE),
            Self::RateLimited(secs) => write!(
                f,
                "GitHub is rate-limiting requests. Try again in {secs} seconds."
            ),
        }
    }
}

pub(super) type ProviderResult<T> = Result<T, GitHubFailure>;

#[derive(Deserialize)]
#[serde(untagged)]
enum DeviceResponse {
    Refused { error: String },
    Issued(DeviceCode),
}

#[derive(Deserialize)]
struct DeviceCode {
    device_code: String,
    user_code: String,
    verification_uri: String,
    expires_in: u32,
    interval: u32,
}

#[derive(Deserialize)]
struct TokenResponse {
    error: Option<String>,
    interval: Option<u32>,
    access_token: Option<String>,
    refresh_token: Option<String>,
    expires_in: Option<u64>,
    refresh_token_expires_in: Option<u64>,
    token_type: Option<String>,
    scope: Option<String>,
}

#[derive(Deserialize)]
struct IdentityResponse {
    id: u64,
    login: String,
}

#[derive(Deserialize)]
struct Installation {
    id: u64,
    // Only use installations whose current grant is explicitly read-only.
    permissions: BTreeMap<String, String>,
    suspended_at: Option<String>,
}

#[derive(Deserialize)]
struct InstallationPage {
    total_count: usize,
    installations: Vec<Installation>,
}

#[derive(Deserialize)]
struct RepoResponse {
    id: u64,
    full_name: String,
    private: bool,
}

#[derive(Deserialize)]
struct RepoPage {
    total_count: usize,
    repositories: Vec<RepoResponse>,
}

#[derive(Deserialize)]
struct ResourceId {
    id: u64,
}

#[derive(Deserialize)]
struct PullBase {
    repo: ResourceId,
}

#[derive(Deserialize)]
struct PullResponse {
    number: u64,
    title: String,
    draft: bool,
    updated_at: String,
    base: PullBase,
}

#[derive(Deserialize)]
struct WorkflowPage {
    workflow_runs: Vec<WorkflowResponse>,
}

#[derive(Deserialize)]
struct WorkflowResponse {
    id: u64,
    name: Option<String>,
    status: String,
    conclusion: Option<String>,
    updated_at: String,
    check_suite_id: Option<u64>,
    repository: ResourceId,
}

#[derive(Deserialize)]
struct CheckPage {
    check_runs: Vec<CheckResponse>,
}

#[derive(Deserialize)]
struct CheckResponse {
    id: u64,
    name: String,
    status: String,
    conclusion: Option<String>,
    check_suite: ResourceId,
}

pub(super) struct Budget {
    deadline: Instant,
    remaining: usize,
}

impl Budget {
    pub(super) fn new() -> Self {
        Self {
            deadline: Instant::now() + READ_BUDGET,
            remaining: MAX_REQUESTS,
        }
    }

    fn spend(&mut self) -> ProviderResult<Duration> {
        let time = self.deadline.saturating_duration_since(Instant::now());
        if self.remaining == 0 || time.is_zero() {
            return Err(GitHubFailure::Message(
                "GitHub access could not be verified within the request limit. Try again, or select fewer repositories in the GitHub App installation.",
            ));
        }
        self.remaining -= 1;
        Ok(time.min(REQUEST_TIMEOUT))
    }
}

impl GitHubClient {
    pub fn new() -> Result<Self, String> {
        Ok(Self::with_origins(GITHUB_WEB, GITHUB_API, true))
    }

    fn with_origins(web: &str, api: &str, tls_only: bool) -> Self {
        Self {
            agent: ureq::Agent::config_builder()
                .https_only(tls_only)
                .proxy(None)
                .timeout_global(Some(REQUEST_TIMEOUT))
                .max_redirects(0)
                .http_status_as_error(false)
                .build()
                .new_agent(),
            web: web.to_owned(),
            api: api.to_owned(),
            retry_at: Arc::new(Mutex::new(None)),
        }
    }

    pub async fn begin_device(
        &self,
        client_id: &str,
    ) -> Result<(GitHubDeviceFlow, GitHubDevicePrompt), String> {
        let client_id = validated_client_id(client_id)
            .map_err(|error| error.to_string())?
            .to_owned();
        self.blocking(move |this| this.begin_device_sync(client_id))
            .await
    }

    pub async fn poll_device(
        &self,
        flow: &mut GitHubDeviceFlow,
    ) -> Result<GitHubDevicePoll, String> {
        if flow.ended || Instant::now() >= flow.expires_at {
            flow.ended = true;
            return Err("This GitHub sign-in has expired or ended. Start a new sign-in.".into());
        }
        let remaining = seconds_until(flow.next_poll);
        if remaining > 0 {
            return Ok(GitHubDevicePoll::Pending {
                retry_after_secs: remaining,
            });
        }

        // Advance the clock before awaiting I/O, even if the caller cancels its future.
        flow.next_poll = Instant::now() + Duration::from_secs(u64::from(flow.interval_secs));
        let device_code = flow.device_code.clone();
        let client_id = flow.client_id.clone();
        let result = self
            .blocking_result(move |this| {
                this.token_request(&[
                    ("client_id", &client_id),
                    ("device_code", &device_code),
                    ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ])
            })
            .await;
        if Instant::now() >= flow.expires_at {
            flow.ended = true;
            return Err("This GitHub sign-in has expired. Start a new sign-in.".into());
        }
        match result {
            Err(GitHubFailure::RateLimited(seconds)) => Ok(flow.reschedule(seconds)),
            Err(error) => Err(error.to_string()),
            Ok(response) => match response.error.as_deref() {
                Some("authorization_pending") => Ok(flow.reschedule(flow.interval_secs)),
                Some("slow_down") => {
                    flow.interval_secs = flow
                        .interval_secs
                        .saturating_add(5)
                        .max(response.interval.unwrap_or_default());
                    Ok(flow.reschedule(flow.interval_secs))
                }
                Some(code) => {
                    flow.ended = true;
                    Err(oauth_error(code).to_string())
                }
                None => {
                    flow.ended = true;
                    credentials(response)
                        .map(GitHubDevicePoll::Authorized)
                        .map_err(|error| error.to_string())
                }
            },
        }
    }

    pub async fn refresh(
        &self,
        client_id: &str,
        refresh_token: &str,
    ) -> Result<GitHubCredentials, String> {
        let client_id = validated_client_id(client_id)
            .map_err(|error| error.to_string())?
            .to_owned();
        validate_refresh_token(refresh_token).map_err(|error| error.to_string())?;
        let refresh_token = refresh_token.to_owned();
        self.blocking(move |this| {
            let response = this.token_request(&[
                ("client_id", &client_id),
                ("grant_type", "refresh_token"),
                ("refresh_token", &refresh_token),
            ])?;
            if let Some(code) = response.error.as_deref() {
                return Err(oauth_error(code));
            }
            credentials(response)
        })
        .await
    }

    pub async fn identity(&self, token: &str) -> Result<GitHubIdentity, String> {
        let token = token.to_owned();
        self.blocking(move |this| {
            let identity: IdentityResponse = this.get(&mut Budget::new(), &token, "/user")?;
            if !valid_id(identity.id) || !valid_owner(&identity.login) {
                return Err(invalid_reply());
            }
            Ok(GitHubIdentity {
                id: identity.id,
                login: identity.login,
            })
        })
        .await
    }

    pub async fn repositories(&self, token: &str) -> Result<Vec<GitHubRepository>, String> {
        let token = token.to_owned();
        self.blocking(move |this| this.repositories_sync(&token))
            .await
    }

    pub async fn repository(
        &self,
        token: &str,
        installation_id: u64,
        repository_id: u64,
    ) -> Result<GitHubRepository, String> {
        let token = token.to_owned();
        self.blocking(move |this| {
            this.repository_sync(&mut Budget::new(), &token, installation_id, repository_id)
        })
        .await
    }

    pub async fn summary(
        &self,
        token: &str,
        installation_id: u64,
        repository_id: u64,
    ) -> Result<GitHubSummary, String> {
        let token = token.to_owned();
        self.blocking(move |this| this.summary_sync(&token, installation_id, repository_id))
            .await
    }

    pub(super) async fn blocking<T: Send + 'static>(
        &self,
        f: impl FnOnce(Self) -> ProviderResult<T> + Send + 'static,
    ) -> Result<T, String> {
        self.blocking_result(f)
            .await
            .map_err(|error| error.to_string())
    }

    async fn blocking_result<T: Send + 'static>(
        &self,
        f: impl FnOnce(Self) -> ProviderResult<T> + Send + 'static,
    ) -> ProviderResult<T> {
        let client = self.clone();
        tokio::task::spawn_blocking(move || f(client))
            .await
            .map_err(|_| GitHubFailure::Message("The GitHub request could not finish."))?
    }

    fn begin_device_sync(
        &self,
        client_id: String,
    ) -> ProviderResult<(GitHubDeviceFlow, GitHubDevicePrompt)> {
        let reply: DeviceResponse = self.post_form(
            "/login/device/code",
            &[("client_id", &client_id), ("scope", "offline_access")],
        )?;
        let response = match reply {
            DeviceResponse::Refused { error } => return Err(oauth_error(&error)),
            DeviceResponse::Issued(code) => code,
        };
        if !(1..=1800).contains(&response.expires_in)
            || !(1..=120).contains(&response.interval)
            || response.verification_uri != VERIFICATION_URI
            || !secret_shape(&response.device_code, 20)
            || !valid_user_code(&response.user_code)
        {
            return Err(invalid_reply());
        }
        let now = Instant::now();
        let interval_secs = response.interval.max(MIN_POLL_SECS);
        Ok((
            GitHubDeviceFlow {
                client_id,
                device_code: response.device_code,
                expires_at: now + Duration::from_secs(u64::from(response.expires_in)),
                next_poll: now + Duration::from_secs(u64::from(interval_secs)),
                interval_secs,
                ended: false,
            },
            GitHubDevicePrompt {
                user_code: response.user_code,
                verification_uri: VERIFICATION_URI.to_owned(),
                expires_in_secs: response.expires_in,
                interval_secs,
            },
        ))
    }

    fn token_request(&self, form: &[(&str, &str)]) -> ProviderResult<TokenResponse> {
        self.post_form("/login/oauth/access_token", form)
    }

    fn post_form<T: DeserializeOwned>(
        &self,
        path: &str,
        form: &[(&str, &str)],
    ) -> ProviderResult<T> {
        self.check_rate_limit()?;
        // The device/refresh credentials go in the request body, never the URL.
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(form)
            .finish();
        let response = self
            .agent
            .post(format!("{}{path}", self.web))
            .header("user-agent", "Lynx-IDE GitHub connector")
            .header("accept", "application/json")
            .header("content-type", "application/x-www-form-urlencoded")
            .send(body)
            .map_err(|_| network_error())?;
        self.decode(response, true)
    }

    pub(super) fn get<T: DeserializeOwned>(
        &self,
        budget: &mut Budget,
        token: &str,
        path: &str,
    ) -> ProviderResult<T> {
        validate_access_token(token)?;
        self.get_authorized(budget, token, path)
    }

    pub(super) fn get_installation<T: DeserializeOwned>(
        &self,
        budget: &mut Budget,
        token: &str,
        path: &str,
    ) -> ProviderResult<T> {
        validate_installation_token(token)?;
        self.get_authorized(budget, token, path)
    }

    fn get_authorized<T: DeserializeOwned>(
        &self,
        budget: &mut Budget,
        token: &str,
        path: &str,
    ) -> ProviderResult<T> {
        let timeout = budget.spend()?;
        self.check_rate_limit()?;
        let authorization = authorization(token)?;
        let response = self
            .agent
            .get(format!("{}{path}", self.api))
            .config()
            .timeout_global(Some(timeout))
            .build()
            .header("user-agent", "Lynx-IDE GitHub connector")
            .header("accept", "application/vnd.github+json")
            .header("x-github-api-version", API_VERSION)
            .header("authorization", authorization)
            .call()
            .map_err(|_| network_error())?;
        self.decode(response, false)
    }

    /// This is not a general publisher. The outer GitHub PR module validates the
    /// exact PR/revision, inline anchors and sole repository of this installation
    /// token, then sends one prepared COMMENT review. Never retry a lost response.
    pub(super) fn post_installation_review<T: DeserializeOwned>(
        &self,
        budget: &mut Budget,
        token: &str,
        full_name: &str,
        number: u64,
        body: &impl Serialize,
    ) -> Result<T, ReviewPostFailure> {
        if !valid_full_name(full_name) || !valid_id(number) {
            return Err(ReviewPostFailure::Refused(GitHubFailure::NotFound));
        }
        validate_installation_token(token).map_err(ReviewPostFailure::Refused)?;
        let timeout = budget.spend().map_err(ReviewPostFailure::Refused)?;
        self.check_rate_limit()
            .map_err(ReviewPostFailure::Refused)?;
        let authorization = authorization(token).map_err(ReviewPostFailure::Refused)?;
        let json =
            serde_json::to_vec(body).map_err(|_| ReviewPostFailure::Refused(invalid_reply()))?;
        let response = self
            .agent
            .post(format!(
                "{}/repos/{full_name}/pulls/{number}/reviews",
                self.api
            ))
            .config()
            .timeout_global(Some(timeout))
            .build()
            .header("user-agent", "Lynx-IDE GitHub connector")
            .header("accept", "application/vnd.github+json")
            .header("x-github-api-version", API_VERSION)
            .header("authorization", authorization)
            .header("content-type", "application/json")
            .send(json.as_slice())
            .map_err(|_| ReviewPostFailure::Unconfirmed)?;
        let known_refusal = matches!(
            response.status().as_u16(),
            400 | 401 | 403 | 404 | 409 | 422 | 429
        );
        self.decode(response, false).map_err(|error| {
            if known_refusal {
                ReviewPostFailure::Refused(error)
            } else {
                ReviewPostFailure::Unconfirmed
            }
        })
    }

    /// Use a GitHub App JWT to request exactly one repository and exactly the
    /// permissions needed for supported review publication. No installation JWT
    /// originates from GitHub's device flow or via model arguments.
    pub(super) fn mint_installation_review_token<T: DeserializeOwned>(
        &self,
        budget: &mut Budget,
        jwt: &str,
        installation_id: u64,
        repository_id: u64,
    ) -> ProviderResult<T> {
        if !valid_id(installation_id) || !valid_id(repository_id) {
            return Err(GitHubFailure::NotFound);
        }
        let timeout = budget.spend()?;
        self.check_rate_limit()?;
        let authorization = authorization(jwt)?;
        let requested = serde_json::json!({
            "repository_ids": [repository_id],
            "permissions": {"contents":"read", "pull_requests":"write"},
        });
        let response = self
            .agent
            .post(format!(
                "{}/app/installations/{installation_id}/access_tokens",
                self.api
            ))
            .config()
            .timeout_global(Some(timeout))
            .build()
            .header("user-agent", "Lynx-IDE GitHub connector")
            .header("accept", "application/vnd.github+json")
            .header("x-github-api-version", API_VERSION)
            .header("authorization", authorization)
            .header("content-type", "application/json")
            .send(requested.to_string())
            .map_err(|_| network_error())?;
        self.decode(response, false)
    }

    fn decode<T: DeserializeOwned>(
        &self,
        mut response: ureq::http::Response<ureq::Body>,
        oauth: bool,
    ) -> ProviderResult<T> {
        let status = response.status().as_u16();
        let retry_secs = retry_after(status, response.headers());
        if let Some(secs) = retry_secs {
            return Err(self.rate_limit(secs)?);
        }
        if oauth && matches!(status, 400 | 401 | 403 | 422) {
            #[derive(Deserialize)]
            struct Refused {
                error: String,
            }
            if let Ok(body) =
                serde_json::from_reader::<_, Refused>(response.body_mut().as_reader().take(8192))
            {
                return Err(oauth_error(&body.error));
            }
            return Err(GitHubFailure::Message(
                "GitHub did not accept this application or sign-in. Check the GitHub App settings.",
            ));
        }
        match status {
            200..=299 => {}
            401 => {
                return Err(GitHubFailure::Message(
                    "GitHub authorization expired or was revoked. Reconnect GitHub.",
                ));
            }
            403 => {
                // GitHub occasionally omits Retry-After on a secondary rate limit.
                // Read a bounded provider message for classification only; never display it.
                #[derive(Deserialize)]
                struct Forbidden {
                    message: String,
                }
                let limited = response.body_mut().as_reader().take(8192);
                if let Ok(body) = serde_json::from_reader::<_, Forbidden>(limited)
                    && body.message.to_ascii_lowercase().contains("rate limit")
                {
                    return Err(self.rate_limit(60)?);
                }
                return Err(GitHubFailure::Message(
                    "GitHub denied access. Check account access, organization restrictions, and the GitHub App installation.",
                ));
            }
            404 => return Err(GitHubFailure::NotFound),
            300..=399 => {
                return Err(GitHubFailure::Message(
                    "GitHub redirected this request. Review the repository or application configuration.",
                ));
            }
            _ => {
                return Err(GitHubFailure::Message(
                    "GitHub could not complete this request. Check the application configuration and try again.",
                ));
            }
        }
        let mut bytes = Vec::new();
        response
            .body_mut()
            .as_reader()
            .take(MAX_RESPONSE as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| network_error())?;
        if bytes.len() > MAX_RESPONSE {
            return Err(GitHubFailure::Message(
                "GitHub returned more data than the connector can safely read.",
            ));
        }
        serde_json::from_slice(&bytes).map_err(|_| invalid_reply())
    }

    fn check_rate_limit(&self) -> ProviderResult<()> {
        let gate = self.retry_at.lock().map_err(|_| network_error())?;
        if let Some(retry_at) = *gate {
            let seconds = seconds_until(retry_at);
            if seconds > 0 {
                return Err(GitHubFailure::RateLimited(seconds));
            }
        }
        Ok(())
    }

    fn rate_limit(&self, seconds: u32) -> ProviderResult<GitHubFailure> {
        let mut gate = self.retry_at.lock().map_err(|_| network_error())?;
        let proposed = Instant::now() + Duration::from_secs(u64::from(seconds));
        *gate = Some(gate.map_or(proposed, |current| current.max(proposed)));
        Ok(GitHubFailure::RateLimited(seconds_until(
            gate.unwrap_or(proposed),
        )))
    }

    fn repositories_sync(&self, token: &str) -> ProviderResult<Vec<GitHubRepository>> {
        let mut budget = Budget::new();
        let installations = self.installations(&mut budget, token)?;
        let mut repositories = BTreeMap::new();
        let mut eligible = false;
        for installation in &installations {
            if !eligible_installation(installation) {
                continue;
            }
            eligible = true;
            self.visit_repositories(&mut budget, token, installation.id, |repo| {
                let key = (repo.installation_id, repo.id);
                if repositories.len() >= MAX_REPOSITORIES && !repositories.contains_key(&key) {
                    return Err(GitHubFailure::Message("Too many GitHub repositories are installed. Choose fewer repositories on the GitHub App installation."));
                }
                repositories.insert(key, repo);
                Ok(false)
            })?;
        }
        if !installations.is_empty() && !eligible {
            return Err(GitHubFailure::Message(PERMISSIONS));
        }
        let mut repositories = repositories.into_values().collect::<Vec<_>>();
        repositories.sort_by(|a, b| {
            a.full_name
                .cmp(&b.full_name)
                .then(a.installation_id.cmp(&b.installation_id))
        });
        Ok(repositories)
    }

    fn installations(&self, budget: &mut Budget, token: &str) -> ProviderResult<Vec<Installation>> {
        let mut result = Vec::new();
        for page in 1..=MAX_INSTALLATIONS.div_ceil(PAGE_SIZE) {
            let data: InstallationPage = self.get(
                budget,
                token,
                &format!("/user/installations?per_page={PAGE_SIZE}&page={page}"),
            )?;
            if data.total_count > MAX_INSTALLATIONS {
                return Err(GitHubFailure::Message(
                    "Too many GitHub App installations are visible. Use a dedicated GitHub App for this connection.",
                ));
            }
            let count = data.installations.len();
            if count > PAGE_SIZE || result.len() + count > MAX_INSTALLATIONS {
                return Err(invalid_reply());
            }
            result.extend(data.installations);
            if page * PAGE_SIZE >= data.total_count {
                return Ok(result);
            }
            if count < PAGE_SIZE {
                return Err(invalid_reply());
            }
        }
        Err(invalid_reply())
    }

    fn visit_repositories(
        &self,
        budget: &mut Budget,
        token: &str,
        installation_id: u64,
        mut visitor: impl FnMut(GitHubRepository) -> ProviderResult<bool>,
    ) -> ProviderResult<()> {
        for page in 1..=MAX_REPOSITORIES.div_ceil(PAGE_SIZE) {
            let path = format!(
                "/user/installations/{installation_id}/repositories?per_page={PAGE_SIZE}&page={page}"
            );
            let data: RepoPage = self.get(budget, token, &path)?;
            let count = data.repositories.len();
            if count > PAGE_SIZE {
                return Err(invalid_reply());
            }
            for repo in data.repositories {
                if !valid_id(repo.id) || !valid_full_name(&repo.full_name) {
                    return Err(invalid_reply());
                }
                if visitor(GitHubRepository {
                    installation_id,
                    id: repo.id,
                    full_name: repo.full_name,
                    private: repo.private,
                })? {
                    return Ok(());
                }
            }
            if page * PAGE_SIZE >= data.total_count {
                return Ok(());
            }
            if count < PAGE_SIZE {
                return Err(invalid_reply());
            }
        }
        Err(GitHubFailure::Message(
            "Too many GitHub repositories are installed. Choose fewer repositories on the GitHub App installation.",
        ))
    }

    pub(super) fn repository_sync(
        &self,
        budget: &mut Budget,
        token: &str,
        installation_id: u64,
        repository_id: u64,
    ) -> ProviderResult<GitHubRepository> {
        if !valid_id(installation_id) || !valid_id(repository_id) {
            return Err(GitHubFailure::NotFound);
        }
        let installation = self
            .installations(budget, token)?
            .into_iter()
            .find(|row| row.id == installation_id)
            .ok_or(GitHubFailure::NotFound)?;
        if !eligible_installation(&installation) {
            return Err(GitHubFailure::Message(PERMISSIONS));
        }
        self.find_repository(budget, token, installation_id, repository_id)
    }

    fn find_repository(
        &self,
        budget: &mut Budget,
        token: &str,
        installation_id: u64,
        repository_id: u64,
    ) -> ProviderResult<GitHubRepository> {
        let mut found = None;
        self.visit_repositories(budget, token, installation_id, |repo| {
            if repo.id == repository_id {
                found = Some(repo);
            }
            Ok(found.is_some())
        })?;
        found.ok_or(GitHubFailure::NotFound)
    }

    fn summary_sync(
        &self,
        token: &str,
        installation_id: u64,
        repository_id: u64,
    ) -> ProviderResult<GitHubSummary> {
        let mut budget = Budget::new();
        let repository =
            self.repository_sync(&mut budget, token, installation_id, repository_id)?;
        let base = format!("/repos/{}", repository.full_name);
        let link = format!("{GITHUB_WEB}/{}", repository.full_name);
        let pulls: Vec<PullResponse> = self.get(
            &mut budget,
            token,
            &format!("{base}/pulls?state=open&sort=updated&direction=desc&per_page={PULL_LIMIT}"),
        )?;
        let workflows: WorkflowPage = self.get(
            &mut budget,
            token,
            &format!("{base}/actions/runs?exclude_pull_requests=true&per_page={WORKFLOW_LIMIT}"),
        )?;

        // The documented REST paths use owner/name. Bind every returned object to
        // the reviewed ID or an exact validated workflow's check-suite ID; do not
        // return a replacement repository's data if a name is transferred or reused.
        if pulls.len() > PULL_LIMIT || workflows.workflow_runs.len() > WORKFLOW_LIMIT {
            return Err(invalid_reply());
        }
        if pulls
            .iter()
            .any(|row| row.base.repo.id != repository_id || !valid_id(row.number))
            || workflows
                .workflow_runs
                .iter()
                .any(|row| row.repository.id != repository_id || !valid_id(row.id))
        {
            return Err(GitHubFailure::NotFound);
        }
        let latest_suite = workflows.workflow_runs.first().and_then(|row| {
            row.check_suite_id
                .filter(|&id| valid_id(id))
                .map(|suite| (row.id, suite))
        });
        let (checks_for_run_id, checks) = if let Some((run_id, suite_id)) = latest_suite {
            let check_page: CheckPage = self.get(
                &mut budget,
                token,
                &format!(
                    "{base}/check-suites/{suite_id}/check-runs?filter=latest&per_page={CHECK_LIMIT}"
                ),
            )?;
            if check_page.check_runs.len() > CHECK_LIMIT {
                return Err(invalid_reply());
            }
            if check_page
                .check_runs
                .iter()
                .any(|row| row.check_suite.id != suite_id || !valid_id(row.id))
            {
                return Err(GitHubFailure::NotFound);
            }
            let checks = check_page
                .check_runs
                .into_iter()
                .map(|row| GitHubCheck {
                    id: row.id,
                    name: display_name(&row.name, "Check"),
                    status: display_name(&row.status, "unknown"),
                    conclusion: row
                        .conclusion
                        .as_deref()
                        .map(|value| display_name(value, "unknown")),
                })
                .collect();
            (Some(run_id), checks)
        } else {
            (None, Vec::new())
        };
        let latest = self.repository_sync(&mut budget, token, installation_id, repository_id)?;
        if latest.full_name != repository.full_name || latest.private != repository.private {
            return Err(GitHubFailure::NotFound);
        }

        Ok(GitHubSummary {
            repository,
            pull_requests: pulls
                .into_iter()
                .map(|row| GitHubPullRequest {
                    number: row.number,
                    title: display_name(&row.title, "Pull request"),
                    draft: row.draft,
                    updated_at: display_timestamp(&row.updated_at),
                    url: format!("{link}/pull/{}", row.number),
                })
                .collect(),
            workflow_runs: workflows
                .workflow_runs
                .into_iter()
                .map(|row| GitHubWorkflowRun {
                    id: row.id,
                    name: row.name.as_deref().map_or_else(
                        || "Workflow".to_owned(),
                        |name| display_name(name, "Workflow"),
                    ),
                    status: display_name(&row.status, "unknown"),
                    conclusion: row
                        .conclusion
                        .as_deref()
                        .map(|value| display_name(value, "unknown")),
                    updated_at: display_timestamp(&row.updated_at),
                    url: format!("{link}/actions/runs/{}", row.id),
                })
                .collect(),
            checks,
            checks_for_run_id,
        })
    }
}

impl GitHubDeviceFlow {
    fn reschedule(&mut self, seconds: u32) -> GitHubDevicePoll {
        let now = Instant::now();
        self.next_poll = (now + Duration::from_secs(u64::from(self.interval_secs.max(seconds))))
            .min(self.expires_at);
        GitHubDevicePoll::Pending {
            retry_after_secs: seconds_until(self.next_poll).max(1),
        }
    }
}

fn validated_client_id(value: &str) -> ProviderResult<&str> {
    let value = value.trim();
    // GitHub has issued both `Iv1.` followed by an identifier and `Iv`-prefixed
    // alphanumeric IDs. Do not send a mistakenly pasted client secret or PAT.
    let identifier = value
        .strip_prefix("Iv1.")
        .or_else(|| value.strip_prefix("Iv"));
    if !identifier.is_some_and(|suffix| {
        (10..=124).contains(&suffix.len())
            && suffix.bytes().all(|byte| byte.is_ascii_alphanumeric())
    }) {
        return Err(GitHubFailure::Message(
            "Enter the public Client ID from the GitHub App settings, not its App ID or a secret.",
        ));
    }
    Ok(value)
}

fn secret_shape(value: &str, min_len: usize) -> bool {
    (min_len..=512).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

fn valid_user_code(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 9
        && bytes.iter().enumerate().all(|(index, byte)| {
            if index == 4 {
                *byte == b'-'
            } else {
                byte.is_ascii_uppercase() || byte.is_ascii_digit()
            }
        })
}

fn validate_access_token(token: &str) -> ProviderResult<()> {
    if !token.starts_with("ghu_") || !secret_shape(token, 24) {
        return Err(GitHubFailure::Message(
            "A GitHub App user token is required. Reconnect GitHub.",
        ));
    }
    Ok(())
}

pub(super) fn validate_installation_token(token: &str) -> ProviderResult<()> {
    // GitHub also issues stateless installation tokens (`ghs_APPID_JWT`).
    // Syntax is not verification: the separate publisher proves one-repo
    // installation scope through GitHub's installation-only API before writing.
    if !token.starts_with("ghs_")
        || !(24..=8192).contains(&token.len())
        || !token
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
    {
        return Err(GitHubFailure::Message(
            "A scoped GitHub App installation credential is required to publish a review.",
        ));
    }
    Ok(())
}

fn authorization(token: &str) -> ProviderResult<HeaderValue> {
    let mut value =
        HeaderValue::from_str(&format!("Bearer {token}")).map_err(|_| invalid_reply())?;
    value.set_sensitive(true);
    Ok(value)
}

pub(super) enum ReviewPostFailure {
    Refused(GitHubFailure),
    Unconfirmed,
}

fn validate_refresh_token(token: &str) -> ProviderResult<()> {
    if !token.starts_with("ghr_") || !secret_shape(token, 24) {
        return Err(GitHubFailure::Message(
            "The GitHub credential cannot be refreshed. Reconnect GitHub.",
        ));
    }
    Ok(())
}

fn credentials(response: TokenResponse) -> ProviderResult<GitHubCredentials> {
    let token = response.access_token.ok_or_else(invalid_reply)?;
    validate_access_token(&token)?;
    if !response
        .token_type
        .as_deref()
        .is_some_and(|kind| kind.eq_ignore_ascii_case("bearer"))
        || response
            .scope
            .as_deref()
            .is_some_and(|scope| !scope.is_empty())
    {
        return Err(invalid_reply());
    }
    // This client always requests offline_access. Never accept a non-expiring
    // credential or accidentally substitute a different class of GitHub token.
    validate_refresh_token(
        response
            .refresh_token
            .as_deref()
            .ok_or_else(invalid_reply)?,
    )?;
    if !response
        .expires_in
        .is_some_and(|value| (1..=28_800).contains(&value))
        || !response
            .refresh_token_expires_in
            .is_some_and(|value| (1..=15_897_600).contains(&value))
    {
        return Err(invalid_reply());
    }
    Ok(GitHubCredentials {
        access_token: token,
        refresh_token: response.refresh_token,
        expires_in_secs: response.expires_in,
        refresh_expires_in_secs: response.refresh_token_expires_in,
    })
}

fn oauth_error(code: &str) -> GitHubFailure {
    GitHubFailure::Message(match code {
        "expired_token" | "token_expired" => {
            "This GitHub sign-in has expired. Start a new sign-in."
        }
        "access_denied" => "GitHub authorization was canceled. Nothing was connected.",
        "incorrect_client_credentials" | "unauthorized_client" => {
            "GitHub did not accept the GitHub App Client ID. Check the app configuration."
        }
        "device_flow_disabled" => {
            "Turn on Device Flow for this GitHub App, then start sign-in again."
        }
        "incorrect_device_code" => "GitHub did not accept the device code. Start a new sign-in.",
        "bad_refresh_token" | "incorrect_refresh_token" | "invalid_grant" => {
            "GitHub authorization could not be refreshed. Reconnect GitHub."
        }
        _ => "GitHub did not authorize the connection. Check the GitHub App configuration.",
    })
}

fn eligible_installation(row: &Installation) -> bool {
    valid_id(row.id)
        && row.suspended_at.is_none()
        && row
            .permissions
            .values()
            .all(|permission| matches!(permission.as_str(), "read" | "none"))
        && ["metadata", "actions", "checks", "pull_requests"]
            .iter()
            .all(|required| {
                row.permissions
                    .get(*required)
                    .is_some_and(|permission| permission == "read")
            })
}

pub(super) fn valid_id(id: u64) -> bool {
    (1..=MAX_SAFE_ID).contains(&id)
}

pub(super) fn valid_owner(value: &str) -> bool {
    (1..=100).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

pub(super) fn valid_full_name(value: &str) -> bool {
    value.split_once('/').is_some_and(|(owner, repo)| {
        valid_owner(owner)
            && (1..=100).contains(&repo.len())
            && repo != "."
            && repo != ".."
            && repo
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
    })
}

pub(super) fn display_name(value: &str, fallback: &str) -> String {
    let trimmed = value
        .trim()
        .chars()
        .filter(|ch| {
            !ch.is_control() && !matches!(*ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .take(160)
        .collect::<String>();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed
    }
}

pub(super) fn display_timestamp(value: &str) -> String {
    if value.len() <= 40
        && value.bytes().all(|byte| {
            byte.is_ascii_digit() || matches!(byte, b'T' | b'Z' | b'-' | b'+' | b':' | b'.')
        })
    {
        value.to_owned()
    } else {
        String::new()
    }
}

fn retry_after(status: u16, headers: &HeaderMap) -> Option<u32> {
    if !matches!(status, 403 | 429) {
        return None;
    }
    let number = |name| headers.get(name)?.to_str().ok()?.parse::<u64>().ok();
    let seconds = if let Some(after) = number("retry-after") {
        after
    } else if number("x-ratelimit-remaining") == Some(0) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
        number("x-ratelimit-reset").map_or(60, |reset| reset.saturating_sub(now))
    } else if status == 429 {
        60
    } else {
        return None;
    };
    Some(seconds.clamp(5, 86_400) as u32)
}

fn seconds_until(at: Instant) -> u32 {
    // Round up: callers must not poll early just because IPC took a fraction of a second.
    let duration = at.saturating_duration_since(Instant::now());
    (duration.as_secs() + u64::from(duration.subsec_nanos() > 0)).min(u64::from(u32::MAX)) as u32
}

fn network_error() -> GitHubFailure {
    GitHubFailure::Message("Could not reach GitHub securely. Check your connection and try again.")
}

pub(super) fn invalid_reply() -> GitHubFailure {
    GitHubFailure::Message(
        "GitHub returned an unexpected response. Check the GitHub App configuration and try again.",
    )
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        sync::atomic::{AtomicBool, AtomicUsize, Ordering},
        thread,
    };

    const CLIENT: &str = "Iv1.0123456789012345";
    pub(crate) const ACCESS: &str = "ghu_fixture_access_not_a_real_credential";
    const REFRESH: &str = "ghr_fixture_refresh_not_a_real_credential";
    const DEVICE: &str = "fixture_device_is_not_a_real_secret";

    pub(crate) struct Request {
        pub(crate) method: String,
        pub(crate) target: String,
        pub(crate) authorization: Option<String>,
        pub(crate) body: String,
    }

    pub(crate) struct Response(
        pub(crate) u16,
        pub(crate) Vec<(&'static str, &'static str)>,
        pub(crate) Vec<u8>,
    );

    impl Response {
        pub(crate) fn json(body: Value) -> Self {
            Self(200, vec![], body.to_string().into_bytes())
        }
    }

    pub(crate) struct Fixture {
        origin: String,
        stop: Arc<AtomicBool>,
        worker: Option<thread::JoinHandle<()>>,
    }

    impl Fixture {
        pub(crate) fn start(mut handler: impl FnMut(Request) -> Response + Send + 'static) -> Self {
            let socket = TcpListener::bind("127.0.0.1:0").expect("bind GitHub fixture");
            let origin = format!("http://{}", socket.local_addr().unwrap());
            let stop = Arc::new(AtomicBool::new(false));
            let stopped = Arc::clone(&stop);
            socket.set_nonblocking(true).unwrap();
            let worker = thread::spawn(move || {
                while !stopped.load(Ordering::Acquire) {
                    let (mut connection, _) = match socket.accept() {
                        Ok(value) => value,
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(2));
                            continue;
                        }
                        Err(error) => panic!("fixture accept failed: {error}"),
                    };
                    connection
                        .set_read_timeout(Some(Duration::from_secs(3)))
                        .unwrap();
                    connection
                        .set_write_timeout(Some(Duration::from_secs(3)))
                        .unwrap();
                    let mut reader = BufReader::new(&mut connection);
                    let mut first = String::new();
                    assert!(reader.read_line(&mut first).unwrap() > 0);
                    let mut words = first.split_ascii_whitespace();
                    let method = words.next().unwrap().to_owned();
                    let target = words.next().unwrap().to_owned();
                    let mut authorization = None;
                    let mut length = 0usize;
                    loop {
                        let mut line = String::new();
                        assert!(reader.read_line(&mut line).unwrap() > 0);
                        if line == "\r\n" {
                            break;
                        }
                        let (name, value) = line.split_once(':').unwrap();
                        match name.to_ascii_lowercase().as_str() {
                            "authorization" => authorization = Some(value.trim().to_owned()),
                            "content-length" => length = value.trim().parse().unwrap(),
                            _ => {}
                        }
                    }
                    assert!(length <= 4096);
                    let mut bytes = vec![0; length];
                    reader.read_exact(&mut bytes).unwrap();
                    let Response(status, headers, body) = handler(Request {
                        method,
                        target,
                        authorization,
                        body: String::from_utf8(bytes).unwrap(),
                    });
                    let mut head = format!(
                        "HTTP/1.1 {status} fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
                        body.len()
                    );
                    for (name, value) in headers {
                        head.push_str(&format!("{name}: {value}\r\n"));
                    }
                    head.push_str("\r\n");
                    let _ = connection.write_all(head.as_bytes());
                    let _ = connection.write_all(&body);
                }
            });
            Self {
                origin,
                stop,
                worker: Some(worker),
            }
        }

        pub(crate) fn client(&self) -> GitHubClient {
            GitHubClient::with_origins(&self.origin, &self.origin, false)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Release);
            let result = self.worker.take().unwrap().join();
            if !thread::panicking() {
                assert!(result.is_ok());
            }
        }
    }

    pub(crate) fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap()
    }

    fn device() -> Response {
        Response::json(
            json!({"user_code":"LYNX-TEST", "device_code":DEVICE, "verification_uri": VERIFICATION_URI, "expires_in": 900, "interval": 5}),
        )
    }

    fn token(access: &str) -> Response {
        Response::json(
            json!({"access_token":access,"refresh_token":REFRESH,"token_type":"bearer","scope":"","expires_in":28800,"refresh_token_expires_in":15897600}),
        )
    }

    pub(crate) fn good_permissions() -> Value {
        json!({"metadata":"read","actions":"read","checks":"read","pull_requests":"read"})
    }

    #[test]
    fn github_http_device_and_workspace_read_are_bounded_and_repository_scoped() {
        let mut polls = 0;
        let fixture = Fixture::start(move |request| {
            if request.method == "POST" {
                assert!(request.authorization.is_none());
                assert!(!request.target.contains('?'));
                let values = url::form_urlencoded::parse(request.body.as_bytes())
                    .collect::<BTreeMap<_, _>>();
                assert_eq!(values["client_id"], CLIENT);
                assert!(!values.contains_key("client_secret"));
                if request.target == "/login/device/code" {
                    assert_eq!(values["scope"], "offline_access");
                    return device();
                }
                assert_eq!(request.target, "/login/oauth/access_token");
                if values["grant_type"] == "refresh_token" {
                    assert_eq!(values["refresh_token"], REFRESH);
                    return token(ACCESS);
                }
                assert_eq!(values["device_code"], DEVICE);
                assert_eq!(
                    values["grant_type"],
                    "urn:ietf:params:oauth:grant-type:device_code"
                );
                polls += 1;
                return match polls {
                    1 => Response::json(json!({"error":"authorization_pending"})),
                    2 => Response::json(json!({"error":"slow_down", "interval":12})),
                    3 => token(ACCESS),
                    _ => panic!("extra token poll"),
                };
            }
            assert_eq!(request.method, "GET");
            assert!(
                request
                    .authorization
                    .is_some_and(|value| value == format!("Bearer {ACCESS}"))
            );
            assert!(request.body.is_empty());
            match request.target.split('?').next().unwrap() {
                "/user" => Response::json(
                    json!({"id":5,"login":"fixture-user","email":"unrequested@example.invalid"}),
                ),
                "/user/installations" => Response::json(json!({"total_count":2,"installations":[
                    {"id":10,"permissions":good_permissions()},
                    {"id":20,"permissions":{"metadata":"read","actions":"write","checks":"read","pull_requests":"read"}}
                ]})),
                "/user/installations/10/repositories" => Response::json(
                    json!({"total_count":1,"repositories":[{"id":11,"full_name":"acme/demo","private":true}]}),
                ),
                "/repos/acme/demo/pulls" => Response::json(
                    json!([{"number":7,"title":"Hello world","draft":false,"updated_at":"2026-12-11T07:00:00Z","html_url":"https://ignore.invalid/pr", "body":"unrequested PR body", "base":{"repo":{"id":11}}}]),
                ),
                "/repos/acme/demo/actions/runs" => Response::json(
                    json!({"workflow_runs":[{"id":15,"name":"Tests","status":"completed","conclusion":"failure","updated_at":"2026-12-11T07:00:00Z","check_suite_id":30,"repository":{"id":11}}]}),
                ),
                "/repos/acme/demo/check-suites/30/check-runs" => Response::json(
                    json!({"check_runs":[{"id":12,"name":"Test suite","status":"completed","conclusion":"failure","details_url":"https://ignore.invalid/details", "check_suite":{"id":30}}]}),
                ),
                _ => panic!("unexpected fixture endpoint: {}", request.target),
            }
        });
        let client = fixture.client();
        runtime().block_on(async {
            let (mut flow, prompt) = client.begin_device(CLIENT).await.unwrap();
            let surface = serde_json::to_string(&prompt).unwrap();
            assert!(surface.contains("LYNX-TEST"));
            assert!(!surface.contains(DEVICE));
            assert!(matches!(
                client.poll_device(&mut flow).await,
                Ok(GitHubDevicePoll::Pending {
                    retry_after_secs: 5
                })
            ));
            flow.next_poll = Instant::now();
            assert!(matches!(
                client.poll_device(&mut flow).await,
                Ok(GitHubDevicePoll::Pending {
                    retry_after_secs: 5
                })
            ));
            flow.next_poll = Instant::now();
            assert!(matches!(
                client.poll_device(&mut flow).await,
                Ok(GitHubDevicePoll::Pending {
                    retry_after_secs: 12
                })
            ));
            assert!(matches!(
                client.poll_device(&mut flow).await,
                Ok(GitHubDevicePoll::Pending {
                    retry_after_secs: 12
                })
            ));
            flow.next_poll = Instant::now();
            let Ok(GitHubDevicePoll::Authorized(credentials)) = client.poll_device(&mut flow).await
            else {
                panic!("missing authorization")
            };
            assert!(client.poll_device(&mut flow).await.is_err());
            assert!(credentials.access_token == ACCESS);
            let refresh = credentials.refresh_token.as_deref().unwrap();
            let rotated = client.refresh(CLIENT, refresh).await.unwrap();
            assert_eq!(rotated.expires_in_secs, Some(28_800));
            let identity = client.identity(&rotated.access_token).await.unwrap();
            assert_eq!(identity.login, "fixture-user");
            let repos = client.repositories(&rotated.access_token).await.unwrap();
            assert_eq!(repos.len(), 1);
            assert_eq!(repos[0].full_name, "acme/demo");
            assert!(
                client
                    .repository(&rotated.access_token, 20, 11)
                    .await
                    .is_err()
            );
            assert!(
                client
                    .summary(&rotated.access_token, 10, 999)
                    .await
                    .is_err()
            );
            let summary = client.summary(&rotated.access_token, 10, 11).await.unwrap();
            assert_eq!(
                (summary.repository.id, summary.checks_for_run_id),
                (11, Some(15))
            );
            assert_eq!(
                summary.pull_requests[0].url,
                "https://github.com/acme/demo/pull/7"
            );
            assert_eq!(summary.checks[0].conclusion.as_deref(), Some("failure"));
            let view = serde_json::to_string(&summary).unwrap();
            for excluded in [ACCESS, REFRESH, "ignore.invalid", "unrequested PR body"] {
                assert!(!view.contains(excluded));
            }
        });
    }

    #[test]
    fn rate_limit_and_denial_do_not_continue_sending_requests() {
        let calls = Arc::new(AtomicUsize::new(0));
        let provider_calls = Arc::clone(&calls);
        let fixture = Fixture::start(move |request| {
            let count = provider_calls.fetch_add(1, Ordering::Relaxed);
            assert!(request.target.starts_with("/login/"));
            match count {
                0 => device(),
                1 => Response(429, vec![("Retry-After", "30")], vec![]),
                2 => Response::json(json!({"error":"access_denied","error_description":DEVICE})),
                _ => panic!("unexpected network call"),
            }
        });
        let client = fixture.client();
        runtime().block_on(async {
            let (mut flow, _) = client.begin_device(CLIENT).await.unwrap();
            flow.next_poll = Instant::now();
            assert!(matches!(
                client.poll_device(&mut flow).await,
                Ok(GitHubDevicePoll::Pending {
                    retry_after_secs: 30
                })
            ));
            assert!(client.begin_device(CLIENT).await.is_err());
            assert_eq!(calls.load(Ordering::Relaxed), 2);
            *client.retry_at.lock().unwrap() = None;
            flow.next_poll = Instant::now();
            let Err(error) = client.poll_device(&mut flow).await else {
                panic!("expected denial")
            };
            assert!(!error.contains(DEVICE));
            assert!(error.contains("canceled"));
            assert!(client.poll_device(&mut flow).await.is_err());
            assert_eq!(calls.load(Ordering::Relaxed), 3);
        });
    }

    #[test]
    fn cannot_use_a_replaced_repo_or_a_missing_installation() {
        let fixture = Fixture::start(|request| {
            assert_eq!(request.method, "GET");
            assert!(request.authorization.is_some());
            match request.target.split('?').next().unwrap() {
                "/user/installations" => Response::json(
                    json!({"total_count":1,"installations":[{"id":10,"permissions":good_permissions()}]}),
                ),
                "/user/installations/10/repositories" => Response::json(
                    json!({"total_count":1,"repositories":[{"id":11,"full_name":"acme/demo","private":true}]}),
                ),
                "/repos/acme/demo/pulls" => Response::json(
                    json!([{"number":7,"title":"not in the selected repository","draft":false,"updated_at":"2026-12-11T07:00:00Z","base":{"repo":{"id":99}}}]),
                ),
                "/repos/acme/demo/actions/runs" => Response::json(json!({"workflow_runs":[]})),
                _ => panic!("an unreviewed installation or repository was queried"),
            }
        });
        let client = fixture.client();
        runtime().block_on(async {
            assert!(client.summary(ACCESS, 99, 11).await.is_err());
            let Err(message) = client.summary(ACCESS, 10, 11).await else {
                panic!("repo identity mismatch was ignored")
            };
            assert!(message.contains("reviewed GitHub repository"));
            assert!(!message.contains("not in the selected repository"));
        });
    }

    #[test]
    fn rejects_provider_redirect_oversized_reply_and_invalid_client_id() {
        assert_eq!(validated_client_id(CLIENT).unwrap(), CLIENT);
        assert!(validated_client_id("Iv23AnotherSyntheticClient").is_ok());
        assert!(validated_client_id("124536").is_err());
        assert!(validated_client_id(ACCESS).is_err());
        assert!(!valid_full_name("acme/.."));
        let fixture = Fixture::start(|request| match request.target.as_str() {
            "/user" => Response(302, vec![("Location", "/unexpected")], vec![]),
            "/login/device/code" => Response(200, vec![], vec![b' '; MAX_RESPONSE + 1]),
            _ => panic!("the connector must not follow redirects"),
        });
        let client = fixture.client();
        runtime().block_on(async {
            let Err(error) = client.identity(ACCESS).await else {
                panic!("followed redirect")
            };
            assert!(error.contains("redirected"));
            let Err(error) = client.begin_device(CLIENT).await else {
                panic!("read oversize response")
            };
            assert!(error.contains("more data"));
        });
    }
}

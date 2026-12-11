//! GitHub App API reads (identity, installations, repositories, summary) and the shared
//! rate-limit gate every request passes through.

use std::{
    collections::BTreeMap,
    io::Read,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use ureq::http::{HeaderMap, HeaderValue};

use super::catalog_github::*;
use super::catalog_github_tokens::{oauth_error, validate_access_token};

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

impl GitHubClient {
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
        let permissions = if self.official {
            serde_json::json!({"pull_requests":"write"})
        } else {
            serde_json::json!({"contents":"read", "pull_requests":"write"})
        };
        let requested =
            serde_json::json!({"repository_ids": [repository_id], "permissions": permissions});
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

    pub(super) fn decode<T: DeserializeOwned>(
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

    pub(super) fn check_rate_limit(&self) -> ProviderResult<()> {
        let gate = self.retry_at.lock().map_err(|_| network_error())?;
        if let Some(retry_at) = *gate {
            let seconds = seconds_until(retry_at);
            if seconds > 0 {
                return Err(GitHubFailure::RateLimited(seconds));
            }
        }
        Ok(())
    }

    pub(super) fn rate_limit(&self, seconds: u32) -> ProviderResult<GitHubFailure> {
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
            if !eligible_installation(installation, self.official) {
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
        if !eligible_installation(&installation, self.official) {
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

fn authorization(token: &str) -> ProviderResult<HeaderValue> {
    let mut value =
        HeaderValue::from_str(&format!("Bearer {token}")).map_err(|_| invalid_reply())?;
    value.set_sensitive(true);
    Ok(value)
}

fn eligible_installation(row: &Installation, official: bool) -> bool {
    valid_id(row.id)
        && row.suspended_at.is_none()
        && (official
            || row
                .permissions
                .values()
                .all(|permission| matches!(permission.as_str(), "read" | "none")))
        && ["metadata", "actions", "checks", "pull_requests"]
            .iter()
            .all(|required| {
                row.permissions.get(*required).is_some_and(|permission| {
                    permission == "read"
                        || (official && *required == "pull_requests" && permission == "write")
                })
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

//! Typed, HTTPS-only protocol between the Lynx native process and its GitHub
//! App broker. These handles aren't GitHub credentials and must not go over IPC.
use std::time::Duration;

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use ureq::http::HeaderValue;
use url::Url;

use crate::catalog_github::{GitHubIdentity, GitHubRepository, GitHubSummary};
use crate::catalog_github_pr::{
    GitHubPrRevision, GitHubPublishedReview, GitHubPullFilesPage, GitHubPullRequestDetails,
    GitHubReviewDraft, GitHubReviewPublishError,
};

const UNAVAILABLE: &str = "The Lynx GitHub service is unavailable. Try again in a moment.";

#[derive(Clone)]
pub struct BrokerClient {
    origin: Url,
    agent: ureq::Agent,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Login {
    pub attempt_id: String,
    pub proof: String,
    pub authorization_url: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FinishLogin {
    pub attempt_id: String,
    pub code: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LinkedAccount {
    pub identity: GitHubIdentity,
    pub token: String,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RepoSelection {
    pub installation_id: u64,
    pub repository_id: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScopedGrant {
    pub repository: GitHubRepository,
    pub token: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FilePage {
    pub number: u64,
    pub revision: GitHubPrRevision,
    pub page: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Review {
    #[specta(type = f64)]
    pub number: u64,
    pub revision: GitHubPrRevision,
    pub draft: GitHubReviewDraft,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Receipt {
    pub ok: bool,
}

fn scoped_secret(value: &str) -> bool {
    value.len() == 43
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

impl BrokerClient {
    pub fn new(origin: &str) -> Result<Self, String> {
        let mut origin =
            https_origin(origin).ok_or("The Lynx GitHub broker address is invalid.")?;
        if origin.as_str() == "https://lynx.zdearo.dev/" {
            origin.set_path("/api/github/");
        }
        Ok(Self::with_origin(origin, true))
    }

    fn with_origin(origin: Url, tls_only: bool) -> Self {
        Self {
            origin,
            agent: ureq::Agent::config_builder()
                .https_only(tls_only)
                .proxy(None)
                .max_redirects(0)
                .http_status_as_error(false)
                .timeout_global(Some(Duration::from_secs(55)))
                .build()
                .new_agent(),
        }
    }

    pub fn origin(&self) -> &str {
        self.origin.as_str()
    }

    async fn request<T: DeserializeOwned + Send + 'static>(
        &self,
        path: &'static str,
        token: Option<&str>,
        body: Option<impl Serialize>,
    ) -> Result<T, BrokerError> {
        let agent = self.agent.clone();
        let url = self.origin.join(path).map_err(|_| BrokerError::Service)?;
        let payload = body
            .map(|body| serde_json::to_string(&body))
            .transpose()
            .map_err(|_| BrokerError::Request)?;
        let mut auth = None;
        if let Some(token) = token {
            if !scoped_secret(token) {
                return Err(BrokerError::Session);
            }
            let mut header: HeaderValue = format!("Bearer {token}")
                .parse()
                .map_err(|_| BrokerError::Session)?;
            header.set_sensitive(true);
            auth = Some(header);
        }
        tokio::task::spawn_blocking(move || {
            let mut req = agent
                .post(url.as_str())
                .header("accept", "application/json");
            if let Some(auth) = auth {
                req = req.header("authorization", auth);
            }
            let mut resp = req
                .header("content-type", "application/json")
                .send(payload.unwrap_or_else(|| "{}".to_owned()))
                .map_err(|_| BrokerError::Service)?;
            let status = resp.status().as_u16();
            if status != 200 {
                return Err(match status {
                    401 => BrokerError::Session,
                    403 | 404 => BrokerError::Repository,
                    409 => BrokerError::Changed,
                    422 => BrokerError::Request,
                    _ => BrokerError::Service,
                });
            }
            let bytes = resp
                .body_mut()
                .with_config()
                .limit(600_000)
                .read_to_vec()
                .map_err(|_| BrokerError::Service)?;
            serde_json::from_slice(&bytes).map_err(|_| BrokerError::Service)
        })
        .await
        .map_err(|_| BrokerError::Service)?
    }

    pub async fn begin(&self) -> Result<Login, String> {
        let login: Login = self.request("v1/login", None, None::<()>).await?;
        if !scoped_secret(&login.proof)
            || !scoped_secret(&login.attempt_id)
            || !official_sign_in_url(&login.authorization_url)
        {
            return Err(UNAVAILABLE.to_owned());
        }
        Ok(login)
    }

    pub async fn finish(&self, login: &Login, code: String) -> Result<LinkedAccount, String> {
        if !scoped_secret(&code) {
            return Err("Paste the connection code shown in your browser.".into());
        }
        let answer: LinkedAccount = self
            .request(
                "v1/connect",
                Some(&login.proof),
                Some(FinishLogin {
                    attempt_id: login.attempt_id.clone(),
                    code,
                }),
            )
            .await?;
        if !scoped_secret(&answer.token) {
            return Err(UNAVAILABLE.to_owned());
        }
        Ok(answer)
    }

    pub async fn repositories(&self, session: &str) -> Result<Vec<GitHubRepository>, String> {
        self.request("v1/repositories", Some(session), None::<()>)
            .await
            .map_err(Into::into)
    }

    pub async fn grant(
        &self,
        session: &str,
        selection: RepoSelection,
    ) -> Result<ScopedGrant, String> {
        let grant: ScopedGrant = self
            .request("v1/grant", Some(session), Some(selection))
            .await?;
        if grant.repository.installation_id != selection.installation_id
            || grant.repository.id != selection.repository_id
            || !scoped_secret(&grant.token)
        {
            return Err(UNAVAILABLE.to_owned());
        }
        Ok(grant)
    }

    pub async fn revoke(&self, session: &str) -> bool {
        self.request::<Receipt>("v1/revoke", Some(session), None::<()>)
            .await
            .is_ok_and(|r| r.ok)
    }

    pub async fn disconnect(&self, session: &str) -> bool {
        self.request::<Receipt>("v1/disconnect", Some(session), None::<()>)
            .await
            .is_ok_and(|r| r.ok)
    }

    pub async fn summary(&self, scope: &str) -> Result<GitHubSummary, String> {
        self.request("v1/summary", Some(scope), None::<()>)
            .await
            .map_err(Into::into)
    }

    pub async fn pull(&self, scope: &str, number: u64) -> Result<GitHubPullRequestDetails, String> {
        self.request("v1/pull", Some(scope), Some(number))
            .await
            .map_err(Into::into)
    }

    pub async fn files(&self, scope: &str, files: FilePage) -> Result<GitHubPullFilesPage, String> {
        self.request("v1/files", Some(scope), Some(files))
            .await
            .map_err(Into::into)
    }

    pub async fn publish(
        &self,
        scope: &str,
        review: Review,
    ) -> Result<GitHubPublishedReview, GitHubReviewPublishError> {
        self.request("v1/review", Some(scope), Some(review))
            .await
            .map_err(|error| {
                if matches!(error, BrokerError::Service) {
                    GitHubReviewPublishError::Unconfirmed
                } else {
                    GitHubReviewPublishError::Refused(error.into())
                }
            })
    }
}

#[derive(Clone, Copy)]
enum BrokerError {
    Service,
    Session,
    Repository,
    Changed,
    Request,
}

impl From<BrokerError> for String {
    fn from(error: BrokerError) -> Self {
        match error {
            BrokerError::Service => UNAVAILABLE,
            BrokerError::Session => {
                "The Lynx GitHub session expired or was disconnected. Connect again."
            }
            BrokerError::Repository => {
                "GitHub refused access to the selected installation or repository."
            }
            BrokerError::Changed => "The pull request changed or closed. Read the latest revision.",
            BrokerError::Request => {
                "The Lynx GitHub service refused this request. Check the connection code or review."
            }
        }
        .into()
    }
}

pub fn https_origin(input: &str) -> Option<Url> {
    let url = Url::parse(input).ok()?;
    (url.scheme() == "https"
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none())
    .then_some(url)
}

pub fn official_sign_in_url(input: &str) -> bool {
    Url::parse(input).is_ok_and(|url| {
        url.scheme() == "https"
            && url.host_str() == Some("github.com")
            && url.path() == "/login/oauth/authorize"
            && url.port_or_known_default() == Some(443)
            && url.username().is_empty()
            && url.password().is_none()
            && url.fragment().is_none()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog_github::tests::{Fixture, Response, runtime};
    use serde_json::{Value, json};

    #[test]
    fn native_connection_and_comment_use_only_broker_tokens_and_fixed_operations() {
        let proof = "P".repeat(43);
        let attempt = "A".repeat(43);
        let code = "C".repeat(43);
        let account = "U".repeat(43);
        let scope = "S".repeat(43);
        let oauth = "https://github.com/login/oauth/authorize?client_id=Iv1.fixture";
        let head = "a".repeat(40);
        let bind = json!({"installationId":10,"id":11,"fullName":"demo/only","private":true});
        let proof_fixture = proof.clone();
        let account_fixture = account.clone();
        let scope_fixture = scope.clone();
        let head_fixture = head.clone();
        let fixture = Fixture::start(move |r| {
            assert_eq!(r.method, "POST");
            let bearer = |token: &str| assert_eq!(r.authorization, Some(format!("Bearer {token}")));
            let data: Value = serde_json::from_str(&r.body).unwrap();
            match r.target.as_str() {
                "/v1/login" => {
                    assert_eq!(r.authorization, None);
                    assert_eq!(data, json!({}));
                    Response::json(
                        json!({"authorizationUrl":oauth,"attemptId":"A".repeat(43),"proof":proof_fixture}),
                    )
                }
                "/v1/connect" => {
                    bearer(&proof_fixture);
                    assert_eq!(
                        data,
                        json!({"attemptId":"A".repeat(43),"code":"C".repeat(43)})
                    );
                    Response::json(
                        json!({"identity":{"id":91,"login":"tester"},"token":account_fixture}),
                    )
                }
                "/v1/repositories" => {
                    bearer(&account_fixture);
                    Response::json(json!([bind]))
                }
                "/v1/grant" => {
                    bearer(&account_fixture);
                    assert_eq!(data, json!({"installationId":10,"repositoryId":11}));
                    Response::json(json!({"repository":bind,"token":scope_fixture}))
                }
                "/v1/review" => {
                    bearer(&scope_fixture);
                    assert_eq!(data["number"], 12);
                    assert_eq!(data["revision"]["headSha"], head_fixture);
                    assert_eq!(data["draft"]["body"], "Manual fixture");
                    assert!(data.get("event").is_none() && data.get("repositoryId").is_none());
                    Response::json(json!({
                        "id":21, "commitSha":head_fixture, "url":"https://github.com/demo/only/pull/12"
                    }))
                }
                "/v1/revoke" => {
                    bearer(&scope_fixture);
                    Response::json(json!({"ok":true}))
                }
                "/v1/disconnect" => {
                    bearer(&account_fixture);
                    Response::json(json!({"ok":true}))
                }
                _ => panic!("unexpected broker request"),
            }
        });
        let client = BrokerClient::with_origin(fixture.origin().parse().unwrap(), false);
        runtime().block_on(async {
            let pending = client.begin().await.unwrap();
            assert_eq!(pending.authorization_url, oauth);
            assert!(!pending.authorization_url.contains(&proof));
            assert_eq!(pending.attempt_id, attempt);
            let linked = client.finish(&pending, code).await.unwrap();
            assert_eq!(linked.token, account);
            let repos = client.repositories(&linked.token).await.unwrap();
            assert_eq!(repos[0].full_name, "demo/only");
            let grant = client
                .grant(
                    &linked.token,
                    RepoSelection {
                        installation_id: 10,
                        repository_id: 11,
                    },
                )
                .await
                .unwrap();
            assert_eq!(grant.token, scope);
            let receipt = client
                .publish(
                    &grant.token,
                    Review {
                        number: 12,
                        revision: GitHubPrRevision {
                            head_sha: head.clone(),
                            base_sha: "b".repeat(40),
                        },
                        draft: GitHubReviewDraft {
                            body: "Manual fixture".into(),
                            comments: vec![],
                        },
                    },
                )
                .await
                .unwrap();
            assert_eq!(receipt.commit_sha, head);
            let json = serde_json::to_string(&receipt).unwrap();
            assert!(!json.contains(&account) && !json.contains(&scope));
            assert!(client.revoke(&grant.token).await);
            assert!(client.disconnect(&linked.token).await);
        });
    }

    #[test]
    fn only_a_pinned_https_origin_and_the_github_oauth_page_are_admitted() {
        assert!(BrokerClient::new("https://broker.example").is_ok());
        let official = BrokerClient::new("https://lynx.zdearo.dev").unwrap();
        assert_eq!(
            official.origin.join("v1/login").unwrap().as_str(),
            "https://lynx.zdearo.dev/api/github/v1/login"
        );
        for origin in [
            "https://broker.example/v1",
            "http://broker.example",
            "https://broker.example?secret=x",
            "https://user:password@broker.example",
            "https://broker.example/#foo",
        ] {
            assert!(BrokerClient::new(origin).is_err());
        }
        assert!(official_sign_in_url(
            "https://github.com/login/oauth/authorize?client_id=Iv1.fixture"
        ));
        assert!(!official_sign_in_url(
            "https://github.com.example/login/oauth/authorize"
        ));
        assert!(!official_sign_in_url("https://github.com/login/device"));
    }
}

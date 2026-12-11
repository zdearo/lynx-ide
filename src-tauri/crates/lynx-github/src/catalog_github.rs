//! A desktop GitHub App device grant. Nothing here installs an app, accesses Git CLI
//! credentials or provides generic GitHub requests to a bot. The device flow, the API
//! reads and the token handling live in the sibling modules; this file keeps the shared
//! client, types and rate-limit budget they build on.

use std::{
    fmt,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use specta::Type;

pub(super) const GITHUB_WEB: &str = "https://github.com";
pub(super) const GITHUB_API: &str = "https://api.github.com";
pub(super) const VERIFICATION_URI: &str = "https://github.com/login/device";
pub(super) const API_VERSION: &str = "2026-03-10";
pub(super) const MIN_POLL_SECS: u32 = 5;
pub(super) const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
pub(super) const READ_BUDGET: Duration = Duration::from_secs(20);
pub(super) const MAX_REQUESTS: usize = 24;
pub(super) const MAX_RESPONSE: usize = 2 * 1024 * 1024;
pub(super) const PAGE_SIZE: usize = 50;
pub(super) const MAX_REPOSITORIES: usize = 500;
pub(super) const MAX_INSTALLATIONS: usize = 100;
pub(super) const MAX_SAFE_ID: u64 = (1 << 53) - 1;
pub(super) const PULL_LIMIT: usize = 5;
pub(super) const WORKFLOW_LIMIT: usize = 5;
pub(super) const CHECK_LIMIT: usize = 10;
pub(super) const REPO_UNAVAILABLE: &str = "The reviewed GitHub repository is no longer available to this installation. Review its access in GitHub and select it again.";
pub(super) const PERMISSIONS: &str = "The installation needs read access to Actions, Checks, Pull requests, and Metadata. Use a dedicated GitHub App without write permissions.";

#[derive(Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitHubDevicePrompt {
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in_secs: u32,
    pub interval_secs: u32,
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

#[derive(Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitHubIdentity {
    #[specta(type = f64)]
    pub id: u64,
    pub login: String,
}

#[derive(Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitHubRepository {
    #[specta(type = f64)]
    pub installation_id: u64,
    #[specta(type = f64)]
    pub id: u64,
    pub full_name: String,
    pub private: bool,
}

#[derive(Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitHubPullRequest {
    #[specta(type = f64)]
    pub number: u64,
    pub title: String,
    pub draft: bool,
    pub updated_at: String,
    pub url: String,
}

#[derive(Clone, Serialize, Deserialize, Type)]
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

#[derive(Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitHubCheck {
    #[specta(type = f64)]
    pub id: u64,
    pub name: String,
    pub status: String,
    pub conclusion: Option<String>,
}

#[derive(Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GitHubSummary {
    pub repository: GitHubRepository,
    pub pull_requests: Vec<GitHubPullRequest>,
    pub workflow_runs: Vec<GitHubWorkflowRun>,
    pub checks: Vec<GitHubCheck>,
    #[specta(type = Option<f64>)]
    pub checks_for_run_id: Option<u64>,
}

/// Kept in one backend-owned login attempt. Dropping the attempt cancels polling.
/// Deliberately not Debug, Serialize or Type.
pub struct GitHubDeviceFlow {
    pub(super) client_id: String,
    pub(super) device_code: String,
    pub(super) expires_at: Instant,
    pub(super) next_poll: Instant,
    pub(super) interval_secs: u32,
    pub(super) ended: bool,
}

#[derive(Clone)]
pub struct GitHubClient {
    pub(super) agent: ureq::Agent,
    pub(super) api: String,
    pub(super) web: String,
    pub(super) retry_at: Arc<Mutex<Option<Instant>>>,
    pub(super) official: bool,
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

pub(super) enum ReviewPostFailure {
    Refused(GitHubFailure),
    Unconfirmed,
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

    pub(super) fn spend(&mut self) -> ProviderResult<Duration> {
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
            official: false,
        }
    }

    pub(super) async fn blocking<T: Send + 'static>(
        &self,
        f: impl FnOnce(Self) -> ProviderResult<T> + Send + 'static,
    ) -> Result<T, String> {
        self.blocking_result(f)
            .await
            .map_err(|error| error.to_string())
    }

    pub(super) async fn blocking_result<T: Send + 'static>(
        &self,
        f: impl FnOnce(Self) -> ProviderResult<T> + Send + 'static,
    ) -> ProviderResult<T> {
        let client = self.clone();
        tokio::task::spawn_blocking(move || f(client))
            .await
            .map_err(|_| GitHubFailure::Message("The GitHub request could not finish."))?
    }
}
pub(super) fn secret_shape(value: &str, min_len: usize) -> bool {
    (min_len..=512).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

pub(super) fn seconds_until(at: Instant) -> u32 {
    // Round up: callers must not poll early just because IPC took a fraction of a second.
    let duration = at.saturating_duration_since(Instant::now());
    (duration.as_secs() + u64::from(duration.subsec_nanos() > 0)).min(u64::from(u32::MAX)) as u32
}

pub(super) fn network_error() -> GitHubFailure {
    GitHubFailure::Message("Could not reach GitHub securely. Check your connection and try again.")
}

pub(super) fn invalid_reply() -> GitHubFailure {
    GitHubFailure::Message(
        "GitHub returned an unexpected response. Check the GitHub App configuration and try again.",
    )
}

pub(super) use super::catalog_github_api::{
    display_name, display_timestamp, valid_full_name, valid_id, valid_owner,
};
pub use super::catalog_github_tokens::RefreshError;
pub(super) use super::catalog_github_tokens::validate_installation_token;
#[allow(unused_imports)]
use super::catalog_github_tokens::validated_client_id;

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::{
        collections::BTreeMap,
        io::{BufRead, BufReader, Read, Write},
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
                    // Windows can inherit the listener's nonblocking mode on accept.
                    connection.set_nonblocking(false).unwrap();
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

        pub(crate) fn origin(&self) -> &str {
            &self.origin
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

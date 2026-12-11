//! Separate, loopback-only service. Terminate TLS and rate-limit at the reverse proxy.

mod store;

use std::convert::Infallible;
use std::env;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::header;
use hyper::{Method, Request, Response, StatusCode, server::conn::http1, service::service_fn};
use hyper_util::rt::{TokioIo, TokioTimer};
use lynx_github::broker_client::{
    FilePage, FinishLogin, Receipt, RepoSelection, Review, ScopedGrant, https_origin,
};
use lynx_github::broker_provider::{BrokerPublishFailure, OfficialGitHubProvider};
use lynx_github::catalog_github_pr::GitHubReviewPublishError;
use serde::{Serialize, de::DeserializeOwned};
use tokio::net::TcpListener;
use tokio::sync::{RwLock, Semaphore};

use store::{Access, Store};

const MAX_BODY: usize = 100_000;
const MAX_CONNECTIONS: usize = 32;
const CALLBACK: &str = "/v1/oauth/callback";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Failure {
    Session,
    Repository,
    Changed,
    Request,
    Busy,
    Server,
}

type Result<T> = std::result::Result<T, Failure>;
type Reply = Response<Full<Bytes>>;

impl From<rusqlite::Error> for Failure {
    fn from(_: rusqlite::Error) -> Self {
        Self::Server
    }
}

impl Failure {
    fn response(self) -> Reply {
        let status = match self {
            Self::Session => StatusCode::UNAUTHORIZED,
            Self::Repository => StatusCode::FORBIDDEN,
            Self::Changed => StatusCode::CONFLICT,
            Self::Request => StatusCode::UNPROCESSABLE_ENTITY,
            Self::Busy => StatusCode::SERVICE_UNAVAILABLE,
            Self::Server => StatusCode::BAD_GATEWAY,
        };
        respond(
            status,
            "application/json",
            Bytes::from_static(b"{\"ok\":false}"),
        )
    }
}

struct Service {
    store: Store,
    github: OfficialGitHubProvider,
    refresh: tokio::sync::Mutex<()>,
    // A revocation prevents new operations and waits for already started network calls.
    use_scope: RwLock<()>,
}

impl Service {
    async fn access(&self, bearer: &str, scoped: bool) -> Result<Access> {
        let lookup = || {
            if scoped {
                self.store.scope(bearer).map(|row| row.access)
            } else {
                self.store.account(bearer)
            }
        };
        let access = lookup()?;
        if !access.needs_refresh() {
            return Ok(access);
        }
        let _serial = self.refresh.lock().await;
        let access = lookup()?;
        if !access.needs_refresh() {
            return Ok(access);
        }
        if !access.can_refresh() {
            return Err(Failure::Session);
        }
        let keys = self
            .github
            .refresh(access.refresh)
            .await
            .map_err(|_| Failure::Session)?;
        self.store.renewed(access.id, keys)
    }

    async fn call(&self, request: Request<Incoming>) -> Result<Reply> {
        let (parts, body) = request.into_parts();
        if parts.method == Method::GET && parts.uri.path() == CALLBACK {
            let query = parts.uri.query().ok_or(Failure::Request)?;
            if query.len() > 1024 {
                return Err(Failure::Request);
            }
            let (code, state) = callback_query(query)?;
            let attempt = self.store.callback(&state)?;
            let (actor, credentials) = self
                .github
                .exchange(code, attempt.verifier.clone())
                .await
                .map_err(|_| Failure::Session)?;
            let verify = self.store.ready(&attempt, actor, credentials)?;
            // The code never appears in an URL, header, log, provider token, or third-party asset.
            return Ok(respond(
                StatusCode::OK,
                "text/html; charset=utf-8",
                Bytes::from(format!(
                    "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><title>Connect GitHub to Lynx</title>\
                 <h1>Finish connecting GitHub in Lynx</h1><p>Copy this code into your own Lynx window, then close this tab. \
                 Do not share it or enter it anywhere else.</p><p><code>{verify}</code></p></html>"
                )),
            ));
        }
        if parts.method != Method::POST || parts.uri.query().is_some() {
            return Err(Failure::Request);
        }
        let body = tokio::time::timeout(
            Duration::from_secs(5),
            Limited::new(body, MAX_BODY).collect(),
        )
        .await
        .map_err(|_| Failure::Request)?
        .map_err(|_| Failure::Request)?
        .to_bytes();
        if parts.uri.path() == "/v1/login" {
            parse::<Empty>(&body)?;
            let flow = self
                .store
                .begin(|state, challenge| self.github.authorization_url(state, challenge))?;
            return json(flow);
        }

        let bearer = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|raw| raw.to_str().ok())
            .and_then(|raw| raw.strip_prefix("Bearer "))
            .filter(|raw| secret_shape(raw, 43, 43))
            .ok_or(Failure::Session)?;

        match parts.uri.path() {
            "/v1/connect" => {
                let proof: FinishLogin = parse(&body)?;
                if !secret_shape(&proof.attempt_id, 43, 43) || !secret_shape(&proof.code, 43, 43) {
                    return Err(Failure::Request);
                }
                json(self.store.finish(&proof.attempt_id, bearer, &proof.code)?)
            }
            "/v1/disconnect" | "/v1/revoke" => {
                parse::<Empty>(&body)?;
                let _gate = self.use_scope.write().await;
                if parts.uri.path() == "/v1/disconnect" {
                    self.store.disconnect(bearer)?;
                } else {
                    self.store.revoke(bearer)?;
                }
                json(Receipt { ok: true })
            }
            "/v1/repositories" => {
                parse::<Empty>(&body)?;
                let _gate = self.use_scope.read().await;
                let account = self.access(bearer, false).await?;
                json(
                    self.github
                        .github()
                        .repositories(&account.token)
                        .await
                        .map_err(|_| Failure::Repository)?,
                )
            }
            "/v1/grant" => {
                let repo: RepoSelection = parse(&body)?;
                let _gate = self.use_scope.read().await;
                let account = self.access(bearer, false).await?;
                let repository = self
                    .github
                    .github()
                    .repository(&account.token, repo.installation_id, repo.repository_id)
                    .await
                    .map_err(|_| Failure::Repository)?;
                let token = self.store.grant(account.id, repo)?;
                json(ScopedGrant { repository, token })
            }
            "/v1/summary" | "/v1/pull" | "/v1/files" | "/v1/review" => {
                let _gate = self.use_scope.read().await;
                let scope = self.store.scope(bearer)?;
                let access = self.access(bearer, true).await?;
                let gh = self.github.github();
                let id = scope.repository.repository_id;
                let installation = scope.repository.installation_id;
                match parts.uri.path() {
                    "/v1/summary" => {
                        parse::<Empty>(&body)?;
                        json(
                            gh.summary(&access.token, installation, id)
                                .await
                                .map_err(|_| Failure::Repository)?,
                        )
                    }
                    "/v1/pull" => {
                        let number = parse(&body)?;
                        json(
                            gh.pull_request(&access.token, installation, id, number)
                                .await
                                .map_err(|_| Failure::Repository)?,
                        )
                    }
                    "/v1/files" => {
                        let input: FilePage = parse(&body)?;
                        json(
                            gh.pull_request_files(
                                &access.token,
                                installation,
                                id,
                                input.number,
                                &input.revision,
                                input.page,
                            )
                            .await
                            .map_err(|_| Failure::Changed)?,
                        )
                    }
                    _ => {
                        let input: Review = parse(&body)?;
                        if !valid_sha(&input.revision.head_sha)
                            || !valid_sha(&input.revision.base_sha)
                            || !(1..(1u64 << 53)).contains(&input.number)
                        {
                            return Err(Failure::Request);
                        }
                        let head = &input.revision.head_sha;
                        if !self.store.reserve(scope.repository, input.number, head)? {
                            return Err(Failure::Server); // May already have posted: no retry.
                        }
                        let result = self
                            .github
                            .publish(
                                &access.token,
                                installation,
                                id,
                                input.number,
                                &input.revision,
                                input.draft,
                            )
                            .await;
                        match result {
                            Ok(receipt) => json(receipt),
                            Err(BrokerPublishFailure::Review(
                                GitHubReviewPublishError::Refused(_),
                            )) => {
                                self.store.release(scope.repository, input.number, head)?;
                                Err(Failure::Changed) // Definitive, unlike a lost provider response.
                            }
                            Err(BrokerPublishFailure::Access) => {
                                self.store.release(scope.repository, input.number, head)?;
                                Err(Failure::Repository)
                            }
                            Err(BrokerPublishFailure::Review(
                                GitHubReviewPublishError::Unconfirmed,
                            )) => Err(Failure::Server),
                        }
                    }
                }
            }
            _ => Err(Failure::Request),
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

fn parse<T: DeserializeOwned>(body: &[u8]) -> Result<T> {
    serde_json::from_slice(body).map_err(|_| Failure::Request)
}

fn json(value: impl Serialize) -> Result<Reply> {
    Ok(respond(
        StatusCode::OK,
        "application/json",
        Bytes::from(serde_json::to_vec(&value).map_err(|_| Failure::Server)?),
    ))
}

fn respond(status: StatusCode, content_type: &'static str, body: Bytes) -> Reply {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CACHE_CONTROL, "no-store")
        .header("referrer-policy", "no-referrer")
        .header("x-content-type-options", "nosniff")
        .header(
            "content-security-policy",
            "default-src 'none'; frame-ancestors 'none'; base-uri 'none'",
        )
        .body(Full::new(body))
        .expect("static response headers")
}

fn callback_query(query: &str) -> Result<(String, String)> {
    let mut code = None;
    let mut state = None;
    for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        match key.as_ref() {
            "code" if code.is_none() && secret_shape(&value, 8, 512) => {
                code = Some(value.into_owned())
            }
            "state" if state.is_none() && secret_shape(&value, 43, 43) => {
                state = Some(value.into_owned())
            }
            _ => return Err(Failure::Request),
        }
    }
    code.zip(state).ok_or(Failure::Request)
}

fn secret_shape(text: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn valid_sha(value: &str) -> bool {
    value.len() == 40
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn required(name: &str) -> std::result::Result<String, String> {
    env::var(name).map_err(|_| format!("Set {name} before starting the service."))
}

#[cfg(unix)]
fn private(path: &Path, directory: bool) -> bool {
    use std::os::unix::fs::MetadataExt;
    path.symlink_metadata().is_ok_and(|meta| {
        (if directory {
            meta.is_dir()
        } else {
            meta.is_file() && meta.nlink() == 1
        }) && meta.mode() & 0o077 == 0
    })
}

#[cfg(not(unix))]
fn private(_: &Path, _: bool) -> bool {
    false
}

fn file_secret(name: &str) -> std::result::Result<String, String> {
    let path = PathBuf::from(required(name)?);
    if !path.is_absolute() || !private(&path, false) {
        return Err(format!(
            "{name} must point to an absolute, private regular file."
        ));
    }
    use std::io::Read;
    let file = std::fs::File::open(&path).map_err(|_| format!("Could not open {name}."))?;
    let mut value = String::new();
    file.take(96 * 1024 + 1)
        .read_to_string(&mut value)
        .map_err(|_| format!("Could not read {name}."))?;
    if value.len() > 96 * 1024 {
        return Err(format!("{name} is too large."));
    }
    Ok(value)
}

fn database(dir: &Path) -> std::result::Result<Store, String> {
    if !dir.is_absolute() || !private(dir, true) {
        return Err(
            "Set LYNX_GITHUB_STATE_DIR to a private absolute directory (mode 0700).".into(),
        );
    }
    let path = dir.join("github.sqlite");
    #[cfg(unix)]
    if !path.exists() {
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .map_err(|_| "Could not create private GitHub database.")?;
    }
    if !private(&path, false) {
        return Err("The GitHub database must be a private regular file (mode 0600).".into());
    }
    Store::open(&path).map_err(|_| "Could not open the GitHub database.".into())
}

async fn run() -> std::result::Result<(), String> {
    let listen: SocketAddr = env::var("LYNX_GITHUB_LISTEN")
        .unwrap_or_else(|_| "127.0.0.1:8971".into())
        .parse()
        .map_err(|_| "Invalid broker listening address.")?;
    if !listen.ip().is_loopback() {
        return Err("The broker must listen on a loopback address behind HTTPS.".into());
    }
    let origin = https_origin(&required("LYNX_GITHUB_PUBLIC_ORIGIN")?)
        .ok_or("Use a public HTTPS origin.")?;
    let callback = origin
        .join(CALLBACK)
        .map_err(|_| "Invalid broker callback.")?;
    let app = required("LYNX_GITHUB_APP_ID")?
        .parse()
        .map_err(|_| "Use the numeric GitHub App ID.")?;
    let github = OfficialGitHubProvider::new(
        app,
        &file_secret("LYNX_GITHUB_KEY_FILE")?,
        &required("LYNX_GITHUB_CLIENT_ID")?,
        file_secret("LYNX_GITHUB_CLIENT_SECRET_FILE")?.trim(),
        callback,
    )?;
    let service = Arc::new(Service {
        store: database(Path::new(&required("LYNX_GITHUB_STATE_DIR")?))?,
        github,
        refresh: tokio::sync::Mutex::new(()),
        use_scope: RwLock::new(()),
    });
    let listener = TcpListener::bind(listen)
        .await
        .map_err(|_| "Could not listen on the broker port.")?;
    let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let cleanup = service.clone();
    tokio::spawn(async move {
        loop {
            let _ = cleanup.store.cleanup();
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
    });
    loop {
        let (stream, _) = listener
            .accept()
            .await
            .map_err(|_| "Could not accept a connection.")?;
        let Ok(permit) = slots.clone().try_acquire_owned() else {
            continue;
        };
        let service = service.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let handler = service_fn(move |request| {
                let service = service.clone();
                async move {
                    Ok::<_, Infallible>(
                        service
                            .call(request)
                            .await
                            .unwrap_or_else(Failure::response),
                    )
                }
            });
            let _ = http1::Builder::new()
                .timer(TokioTimer::new())
                .header_read_timeout(Duration::from_secs(5))
                .keep_alive(false)
                .serve_connection(TokioIo::new(stream), handler)
                .await;
        });
    }
}

fn main() {
    let result = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|_| "Could not start the broker runtime.".to_owned())
        .and_then(|runtime| runtime.block_on(run()));
    if let Err(error) = result {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oauth_callback_rejects_duplicate_or_missing_state_and_code() {
        let state = "X".repeat(43);
        assert!(callback_query(&format!("code=valid123&state={state}")).is_ok());
        assert_eq!(callback_query("code=valid123"), Err(Failure::Request));
        assert_eq!(
            callback_query(&format!("code=valid123&state={state}&state={state}")),
            Err(Failure::Request)
        );
        assert_eq!(
            callback_query(&format!(
                "code=valid123&state={state}&return_to=https%3A%2F%2Fexample.com"
            )),
            Err(Failure::Request)
        );
    }

    #[test]
    fn broker_protocol_will_not_parse_a_review_action_or_repo_from_a_draft() {
        let json = |fields: &str| {
            format!(
                "{{\"number\":1,\"revision\":{{\"headSha\":\"a\",\"baseSha\":\"b\"}},\"draft\":{{\"body\":\"test\"}}{fields}}}"
            )
        };
        assert!(parse::<Review>(json("").as_bytes()).is_ok());
        for suffix in [
            ",\"event\":\"APPROVE\"",
            ",\"repositoryId\":2",
            ",\"token\":\"fake\"",
        ] {
            assert!(parse::<Review>(json(suffix).as_bytes()).is_err());
        }
    }
}

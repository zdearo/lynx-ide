//! First-party remote MCP sign-in. Only these catalog entries, not arbitrary MCP URLs, may use
//! this OAuth client. All remote URLs are pinned and the public metadata must match the pins.

use std::{
    io::{ErrorKind, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::{
    hmac,
    rand::{SecureRandom, SystemRandom},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use tokio::time::{Instant, sleep, timeout};
use url::Url;

const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(5 * 60);
const NETWORK_TIMEOUT: Duration = Duration::from_secs(12);
const CALLBACK_TIMEOUT: Duration = Duration::from_secs(2);
const RESPONSE_LIMIT: u64 = 64 * 1024;
const CALLBACK_LIMIT: usize = 16 * 1024;
const RETRY: Duration = Duration::from_millis(25);
const CALLBACK_PATH: &str = "/callback";
const EXPIRED: &str = "Sign-in timed out. Start a new connection.";
const INVALID_CALLBACK: &str = "This sign-in callback is invalid or expired.";
const NETWORK_ERROR: &str = "The sign-in service did not respond. Try again.";
const RECONNECT: &str = "This account needs to be reconnected.";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum CatalogApp {
    Linear,
    Sentry,
}

impl CatalogApp {
    pub fn server_name(self) -> &'static str {
        match self {
            Self::Linear => "linear",
            Self::Sentry => "sentry",
        }
    }

    pub fn endpoint(self) -> &'static str {
        self.provider().resource
    }

    fn provider(self) -> Provider<'static> {
        match self {
            Self::Linear => Provider {
                app: self,
                issuer: "https://mcp.linear.app",
                resource: "https://mcp.linear.app/mcp",
                authorize: "https://mcp.linear.app/authorize",
                token: "https://mcp.linear.app/token",
                register: "https://mcp.linear.app/register",
                scope: Some("read"),
            },
            Self::Sentry => Provider {
                app: self,
                issuer: "https://mcp.sentry.dev",
                resource: "https://mcp.sentry.dev/mcp",
                authorize: "https://mcp.sentry.dev/oauth/authorize",
                token: "https://mcp.sentry.dev/oauth/token",
                register: "https://mcp.sentry.dev/oauth/register",
                // The hosted consent page asks the user which Sentry capabilities to grant.
                scope: None,
            },
        }
    }
}

/// Only serialized to Lynx's credential storage. Never return as an IPC/event payload.
#[derive(Clone, Serialize, Deserialize)]
pub struct OAuthGrant {
    pub app: CatalogApp,
    pub access_token: String,
    pub expires_at: Option<i64>,
    client_id: String,
    refresh_token: Option<String>,
}

#[derive(Clone, Copy)]
struct Provider<'a> {
    app: CatalogApp,
    issuer: &'a str,
    resource: &'a str,
    authorize: &'a str,
    token: &'a str,
    register: &'a str,
    scope: Option<&'a str>,
}

#[derive(Deserialize)]
struct ProtectedResource {
    resource: String,
    authorization_servers: Vec<String>,
    #[serde(default)]
    scopes_supported: Vec<String>,
}

#[derive(Deserialize)]
struct AuthorizationServer {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    registration_endpoint: String,
    #[serde(default)]
    revocation_endpoint: Option<String>,
    #[serde(default)]
    scopes_supported: Vec<String>,
    code_challenge_methods_supported: Vec<String>,
    token_endpoint_auth_methods_supported: Vec<String>,
    grant_types_supported: Vec<String>,
    response_types_supported: Vec<String>,
    #[serde(default)]
    authorization_response_iss_parameter_supported: bool,
}

#[derive(Deserialize)]
struct Registration {
    client_id: String,
    token_endpoint_auth_method: Option<String>,
    client_secret: Option<String>,
    redirect_uris: Vec<String>,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    token_type: String,
    expires_in: Option<i64>,
    refresh_token: Option<String>,
}

pub struct PendingLogin {
    /// Only hand this to the OS browser; do not log the link or store it in the profile.
    pub authorization_url: String,
    session: Session,
    client_id: String,
    provider: Provider<'static>,
}

struct Session {
    listener: TcpListener,
    deadline: Instant,
    redirect_uri: String,
    host_header: String,
    issuer: String,
    state_key: hmac::Key,
    state_tag: hmac::Tag,
    verifier: String,
}

enum Callback {
    Code(String),
    Denied,
}

pub async fn start(app: CatalogApp) -> Result<PendingLogin, String> {
    start_for(app.provider()).await
}

async fn start_for(provider: Provider<'static>) -> Result<PendingLogin, String> {
    let (session, state, challenge) = Session::new(provider.issuer)?;
    let redirect_uri = session.redirect_uri.clone();
    let (authorization_url, client_id) =
        blocking(move || prepare_authorization(provider, &redirect_uri, &state, &challenge))
            .await?;
    Ok(PendingLogin {
        authorization_url,
        session,
        client_id,
        provider,
    })
}

impl PendingLogin {
    /// Consumes the listener. Cancellation of this future drops the socket; a replay cannot
    /// cause a second exchange, even while the original token exchange is still running.
    pub async fn finish(self) -> Result<OAuthGrant, String> {
        finish_session(self.session, self.provider, self.client_id).await
    }
}

async fn finish_session(
    session: Session,
    provider: Provider<'static>,
    client_id: String,
) -> Result<OAuthGrant, String> {
    let (mut stream, callback) = session.accept_callback().await?;
    let Session {
        listener,
        redirect_uri,
        verifier,
        ..
    } = session;
    drop(listener);

    let Callback::Code(code) = callback else {
        reply(
            &mut stream,
            "200 OK",
            "Sign-in was canceled. You can close this tab.",
        );
        return Err("You did not authorize this connection.".into());
    };
    let result =
        blocking(move || exchange(provider, client_id, &code, &redirect_uri, &verifier)).await;
    let message = if result.is_ok() {
        "Authorization received. You can close this tab and return to Lynx."
    } else {
        "Sign-in failed. Return to Lynx to try again."
    };
    reply(&mut stream, "200 OK", message);
    result
}

/// Why a refresh failed: the grant is dead (`Reconnect`, sign in again), or the attempt was
/// transient (`Transient`: network, timeout or rate limit; the stored grant may still work).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefreshError {
    Reconnect,
    Transient(String),
}

impl std::fmt::Display for RefreshError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Reconnect => f.write_str(RECONNECT),
            Self::Transient(message) => f.write_str(message),
        }
    }
}

fn classify_refresh(error: String) -> RefreshError {
    if error == RECONNECT {
        RefreshError::Reconnect
    } else {
        RefreshError::Transient(error)
    }
}

/// Refresh by app identity, never by a URL read from local storage. Callers serialize refreshes
/// for a given grant and persist the returned grant before reusing it (refresh tokens can rotate).
pub async fn refresh(grant: &OAuthGrant) -> Result<OAuthGrant, RefreshError> {
    let grant = grant.clone();
    blocking(move || refresh_grant(grant.app.provider(), grant))
        .await
        .map_err(classify_refresh)
}

/// Revokes the grant at the provider when its authorization-server metadata advertises a
/// revocation endpoint on the pinned issuer host. Returns whether a revocation was accepted;
/// `Ok(false)` means the provider advertises none. The token is only sent to that endpoint.
pub async fn revoke(grant: &OAuthGrant) -> Result<bool, String> {
    let grant = grant.clone();
    blocking(move || revoke_grant(&grant)).await
}

fn revoke_grant(grant: &OAuthGrant) -> Result<bool, String> {
    let provider = grant.app.provider();
    let http = agent();
    let auth: AuthorizationServer = read_response(
        http.get(&format!(
            "{}/.well-known/oauth-authorization-server",
            provider.issuer
        ))
        .call(),
    )?;
    if auth.issuer != provider.issuer {
        return Err(NETWORK_ERROR.into());
    }
    let Some(endpoint) = auth.revocation_endpoint else {
        return Ok(false);
    };
    let url = Url::parse(&endpoint).map_err(|_| NETWORK_ERROR.to_owned())?;
    let issuer = Url::parse(provider.issuer).map_err(|_| NETWORK_ERROR.to_owned())?;
    if url.scheme() != "https"
        || url.host_str() != issuer.host_str()
        || url.port_or_known_default() != issuer.port_or_known_default()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.query().is_some()
    {
        return Err(NETWORK_ERROR.into());
    }
    let mut tokens = Vec::new();
    if let Some(refresh) = grant.refresh_token.as_deref() {
        tokens.push((refresh, "refresh_token"));
    }
    if grant.refresh_token.as_deref() != Some(grant.access_token.as_str()) {
        tokens.push((grant.access_token.as_str(), "access_token"));
    }
    for (token, hint) in tokens {
        let response = http
            .post(url.as_str())
            .header("content-type", "application/x-www-form-urlencoded")
            .send_form([
                ("token", token),
                ("token_type_hint", hint),
                ("client_id", grant.client_id.as_str()),
            ])
            .map_err(|_| NETWORK_ERROR.to_owned())?;
        if !response.status().is_success() {
            return Err(NETWORK_ERROR.into());
        }
    }
    Ok(true)
}

async fn blocking<T: Send + 'static>(
    task: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(task)
        .await
        .map_err(|_| NETWORK_ERROR.to_owned())?
}

fn prepare_authorization(
    provider: Provider<'_>,
    redirect_uri: &str,
    state: &str,
    challenge: &str,
) -> Result<(String, String), String> {
    let http = agent();
    verify_metadata(provider, &http)?;
    let mut registration = serde_json::json!({
        "client_name": "Lynx IDE",
        "redirect_uris": [redirect_uri],
        "application_type": "native",
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none",
    });
    if let Some(scope) = provider.scope {
        registration["scope"] = scope.into();
    }
    let registration: Registration = read_response(
        http.post(provider.register)
            .header("content-type", "application/json")
            .send(registration.to_string().as_bytes()),
    )?;
    if !visible(&registration.client_id, 2048)
        || registration.token_endpoint_auth_method.as_deref() != Some("none")
        || registration.client_secret.is_some()
        || registration.redirect_uris != [redirect_uri]
    {
        return Err("The sign-in service did not register the expected desktop client.".into());
    }

    let mut url =
        Url::parse(provider.authorize).map_err(|_| "Invalid catalog authorization URL.")?;
    {
        let mut query = url.query_pairs_mut();
        query.extend_pairs([
            ("response_type", "code"),
            ("client_id", registration.client_id.as_str()),
            ("redirect_uri", redirect_uri),
            ("resource", provider.resource),
            ("state", state),
            ("code_challenge", challenge),
            ("code_challenge_method", "S256"),
        ]);
        if let Some(scope) = provider.scope {
            query.append_pair("scope", scope);
        }
    }
    Ok((url.into(), registration.client_id))
}

fn verify_metadata(provider: Provider<'_>, http: &ureq::Agent) -> Result<(), String> {
    let resource_url = format!(
        "{}/.well-known/oauth-protected-resource/mcp",
        provider.issuer
    );
    let authorization_url = format!("{}/.well-known/oauth-authorization-server", provider.issuer);
    let resource: ProtectedResource = read_response(http.get(&resource_url).call())?;
    let auth: AuthorizationServer = read_response(http.get(&authorization_url).call())?;
    let contains = |values: &[String], value| values.iter().any(|x| x == value);

    if resource.resource != provider.resource
        || !contains(&resource.authorization_servers, provider.issuer)
        || auth.issuer != provider.issuer
        || auth.authorization_endpoint != provider.authorize
        || auth.token_endpoint != provider.token
        || auth.registration_endpoint != provider.register
        || !auth.authorization_response_iss_parameter_supported
        || !contains(&auth.code_challenge_methods_supported, "S256")
        || !contains(&auth.token_endpoint_auth_methods_supported, "none")
        || !contains(&auth.grant_types_supported, "authorization_code")
        || !contains(&auth.grant_types_supported, "refresh_token")
        || !contains(&auth.response_types_supported, "code")
        || provider.scope.is_some_and(|scope| {
            scope.split_ascii_whitespace().any(|needed| {
                !contains(&resource.scopes_supported, needed)
                    || !contains(&auth.scopes_supported, needed)
            })
        })
    {
        return Err("The sign-in service metadata did not match the expected provider.".into());
    }
    Ok(())
}

fn exchange(
    provider: Provider<'_>,
    client_id: String,
    code: &str,
    redirect: &str,
    verifier: &str,
) -> Result<OAuthGrant, String> {
    let token = read_response(agent().post(provider.token).send_form([
        ("grant_type", "authorization_code"),
        ("code", code),
        ("client_id", &client_id),
        ("redirect_uri", redirect),
        ("code_verifier", verifier),
        ("resource", provider.resource),
    ]))?;
    checked_grant(provider.app, client_id, None, token)
}

fn refresh_grant(provider: Provider<'_>, grant: OAuthGrant) -> Result<OAuthGrant, String> {
    let refresh_token = grant.refresh_token.as_deref().ok_or(RECONNECT)?;
    if !visible(refresh_token, 8192) || !visible(&grant.client_id, 2048) {
        return Err(RECONNECT.into());
    }
    let token = read_response(agent().post(provider.token).send_form([
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh_token),
        ("client_id", &grant.client_id),
        ("resource", provider.resource),
    ]))?;
    checked_grant(grant.app, grant.client_id, grant.refresh_token, token)
}

fn checked_grant(
    app: CatalogApp,
    client_id: String,
    previous_refresh: Option<String>,
    token: TokenResponse,
) -> Result<OAuthGrant, String> {
    if !token.token_type.eq_ignore_ascii_case("bearer")
        || !visible(&token.access_token, 8192)
        || token
            .refresh_token
            .as_deref()
            .is_some_and(|r| !visible(r, 8192))
        || token.expires_in.is_some_and(|seconds| seconds <= 0)
    {
        return Err("The sign-in service returned invalid credentials.".into());
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0);
    Ok(OAuthGrant {
        app,
        client_id,
        access_token: token.access_token,
        refresh_token: token.refresh_token.or(previous_refresh),
        expires_at: token.expires_in.map(|seconds| now.saturating_add(seconds)),
    })
}

fn visible(value: &str, cap: usize) -> bool {
    !value.is_empty() && value.len() <= cap && value.bytes().all(|b| b.is_ascii_graphic())
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(NETWORK_TIMEOUT))
        .max_redirects(0)
        .http_status_as_error(false)
        .build()
        .new_agent()
}

fn read_response<T: DeserializeOwned>(
    response: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<T, String> {
    let mut response = response.map_err(|_| NETWORK_ERROR.to_owned())?;
    let status = response.status();
    if !(status.is_success() || status.is_client_error()) {
        return Err(NETWORK_ERROR.into());
    }
    let body = response
        .body_mut()
        .with_config()
        .limit(RESPONSE_LIMIT)
        .read_to_vec()
        .map_err(|_| "The sign-in service returned an unreadable response.")?;
    if status.is_success() {
        serde_json::from_slice(&body)
            .map_err(|_| "The sign-in service returned an invalid response.".into())
    } else {
        // Provider text may echo codes, token material, or personal data. Surface only a fixed
        // explanation for known errors and avoid logging any raw URL, headers, or response body.
        let code = serde_json::from_slice::<serde_json::Value>(&body)
            .ok()
            .and_then(|v| v.get("error")?.as_str().map(str::to_owned));
        let error = match code.as_deref() {
            Some("invalid_grant" | "invalid_client") => RECONNECT,
            Some("access_denied") => "You did not authorize this connection.",
            Some("temporarily_unavailable") => NETWORK_ERROR,
            _ => "The provider declined the sign-in request.",
        };
        Err(error.into())
    }
}

impl Session {
    fn new(issuer: &str) -> Result<(Self, String, String), String> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .map_err(|_| "Lynx could not open a local callback port.")?;
        listener
            .set_nonblocking(true)
            .map_err(|_| "Lynx could not open a local callback port.")?;
        let host_header = listener
            .local_addr()
            .map_err(|_| "Lynx could not open a local callback port.")?
            .to_string();
        let redirect_uri = format!("http://{host_header}{CALLBACK_PATH}");

        let mut entropy = [0; 96];
        SystemRandom::new()
            .fill(&mut entropy)
            .map_err(|_| "Lynx could not securely start sign-in.")?;
        let state = URL_SAFE_NO_PAD.encode(&entropy[..32]);
        let verifier = URL_SAFE_NO_PAD.encode(&entropy[32..64]);
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let state_key = hmac::Key::new(hmac::HMAC_SHA256, &entropy[64..]);
        let state_tag = hmac::sign(&state_key, state.as_bytes());

        Ok((
            Self {
                listener,
                deadline: Instant::now() + SIGN_IN_TIMEOUT,
                redirect_uri,
                host_header,
                issuer: issuer.to_owned(),
                state_key,
                state_tag,
                verifier,
            },
            state,
            challenge,
        ))
    }

    async fn accept_callback(&self) -> Result<(TcpStream, Callback), String> {
        while Instant::now() < self.deadline {
            let mut stream = match self.listener.accept() {
                Ok((stream, address)) if address.ip().is_loopback() => stream,
                Ok(_) => continue,
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    sleep(RETRY).await;
                    continue;
                }
                Err(_) => return Err("Lynx could not accept the sign-in callback.".into()),
            };
            if stream.set_nonblocking(true).is_err() {
                continue;
            }
            let budget =
                (self.deadline.saturating_duration_since(Instant::now())).min(CALLBACK_TIMEOUT);
            if let Ok(Some(request)) = timeout(budget, read_callback_request(&mut stream)).await
                && Instant::now() < self.deadline
                && let Some(callback) = self.parse_callback(&request)
            {
                return Ok((stream, callback));
            }
            reply(&mut stream, "400 Bad Request", INVALID_CALLBACK);
        }
        Err(EXPIRED.into())
    }

    fn parse_callback(&self, request: &str) -> Option<Callback> {
        let (headers, _) = request.split_once("\r\n\r\n")?;
        let mut lines = headers.split("\r\n");
        let mut start = lines.next()?.split(' ');
        if start.next()? != "GET" {
            return None;
        }
        let query = start
            .next()?
            .strip_prefix(CALLBACK_PATH)?
            .strip_prefix('?')?;
        if !matches!(start.next()?, "HTTP/1.1" | "HTTP/1.0")
            || start.next().is_some()
            || query
                .bytes()
                .any(|b| b <= b' ' || matches!(b, b'#' | b'\\'))
        {
            return None;
        }

        let mut host = None;
        for line in lines {
            let (name, value) = line.split_once(':')?;
            if name.is_empty() || name.bytes().any(|b| !b.is_ascii_graphic()) {
                return None;
            }
            if name.eq_ignore_ascii_case("host") {
                if host.replace(value.trim()).is_some() {
                    return None;
                }
            } else if name.eq_ignore_ascii_case("transfer-encoding")
                || (name.eq_ignore_ascii_case("content-length") && value.trim() != "0")
            {
                return None;
            }
        }
        if host != Some(self.host_header.as_str()) {
            return None;
        }

        let mut state = None;
        let mut code = None;
        let mut issuer = None;
        let mut error = None;
        for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
            let slot = match key.as_ref() {
                "state" => &mut state,
                "code" => &mut code,
                "iss" => &mut issuer,
                "error" => &mut error,
                _ => continue,
            };
            if slot.replace(value).is_some() {
                return None;
            }
        }
        if issuer?.as_ref() != self.issuer
            || hmac::verify(&self.state_key, state?.as_bytes(), self.state_tag.as_ref()).is_err()
        {
            return None;
        }
        match (code, error) {
            (Some(code), None) if visible(&code, 4096) => Some(Callback::Code(code.into_owned())),
            (None, Some(error)) if visible(&error, 128) => Some(Callback::Denied),
            _ => None,
        }
    }
}

async fn read_callback_request(stream: &mut TcpStream) -> Option<String> {
    let mut request = Vec::with_capacity(1024);
    let mut buf = [0u8; 1024];
    while request.len() < CALLBACK_LIMIT {
        let size = buf.len().min(CALLBACK_LIMIT - request.len());
        match stream.read(&mut buf[..size]) {
            Ok(0) => return None,
            Ok(n) => {
                let check_from = request.len().saturating_sub(3);
                request.extend_from_slice(&buf[..n]);
                if request[check_from..].windows(4).any(|w| w == b"\r\n\r\n") {
                    return String::from_utf8(request).ok();
                }
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => sleep(RETRY).await,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(_) => return None,
        }
    }
    None
}

fn reply(stream: &mut TcpStream, status: &str, message: &str) {
    // Only static text, no subresources, no reflected query parameters, no caching.
    let body =
        format!("<!doctype html><meta charset=utf-8><title>Lynx IDE</title><p>{message}</p>");
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nContent-Security-Policy: default-src 'none'; frame-ancestors 'none'\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\n\r\n{body}",
        body.len()
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        collections::HashMap,
        io::{BufRead, BufReader},
        net::SocketAddr,
        thread,
    };

    #[test]
    fn follows_public_dcr_pkce_and_refresh_for_linear_and_sentry() {
        for app in [CatalogApp::Linear, CatalogApp::Sentry] {
            runtime().block_on(async {
                let (server, origin) = fixture();
                let provider = fixture_provider(app, origin);
                let fixture = thread::spawn(move || {
                    let redirect_uri = serve_discovery_and_registration(&server, provider);
                    let token = request(&server);
                    let form = form_values(&token.body);
                    assert_eq!(token.path, Url::parse(provider.token).unwrap().path());
                    assert_eq!(form["grant_type"], "authorization_code");
                    assert_eq!(form["client_id"], "client-id");
                    assert_eq!(form["code"], "one-time-code");
                    assert_eq!(form["redirect_uri"], redirect_uri);
                    assert_eq!(form["resource"], provider.resource);
                    assert!(!form.contains_key("client_secret"));
                    let challenge =
                        URL_SAFE_NO_PAD.encode(Sha256::digest(form["code_verifier"].as_bytes()));
                    assert_eq!(challenge.len(), 43);
                    let replay = Url::parse(&redirect_uri)
                        .unwrap()
                        .socket_addrs(|| None)
                        .unwrap()[0];
                    assert!(
                        TcpStream::connect_timeout(&replay, Duration::from_millis(200)).is_err()
                    );
                    token.respond(
                        "200 OK",
                        serde_json::json!({
                            "access_token": "access-1",
                            "token_type": "Bearer",
                            "refresh_token": "refresh-1",
                            "expires_in": 600
                        }),
                    );

                    for (old, replacement, access) in [
                        ("refresh-1", Some("refresh-2"), "access-2"),
                        ("refresh-2", None, "access-3"),
                    ] {
                        let token = request(&server);
                        let form = form_values(&token.body);
                        assert_eq!(form["grant_type"], "refresh_token");
                        assert_eq!(form["refresh_token"], old);
                        assert_eq!(form["client_id"], "client-id");
                        assert_eq!(form["resource"], provider.resource);
                        assert!(!form.contains_key("code_verifier"));
                        token.respond(
                            "200 OK",
                            serde_json::json!({
                                "token_type": "bearer", "access_token": access,
                                "refresh_token": replacement
                            }),
                        );
                    }
                    challenge
                });

                let pending = start_for(provider).await.unwrap();
                let authorize = Url::parse(&pending.authorization_url).unwrap();
                let pairs: HashMap<_, _> = authorize.query_pairs().into_owned().collect();
                assert_eq!(
                    authorize.path(),
                    Url::parse(provider.authorize).unwrap().path()
                );
                assert_eq!(pairs["response_type"], "code");
                assert_eq!(pairs["client_id"], "client-id");
                assert_eq!(pairs["resource"], provider.resource);
                assert_eq!(pairs["code_challenge_method"], "S256");
                assert_eq!(pairs.get("scope").map(String::as_str), provider.scope);
                assert!(!pairs.contains_key("code_verifier"));
                assert_eq!(pairs["state"].len(), 43);
                let callback = Url::parse(&pairs["redirect_uri"]).unwrap();
                let address = callback.socket_addrs(|| None).unwrap()[0];
                assert_eq!(callback.host_str(), Some("127.0.0.1"));
                let state = pairs["state"].clone();

                let browser = thread::spawn(move || {
                    for (request_state, issuer, secret) in [
                        ("bad-state", origin, "bad-state-secret"),
                        (state.as_str(), "http://wrong.test", "bad-issuer-secret"),
                    ] {
                        let reply = visit(
                            address,
                            &callback_query(request_state, issuer, "code", secret),
                        );
                        assert!(reply.starts_with("HTTP/1.1 400"));
                        assert!(!reply.contains(secret));
                    }
                    let reply = visit(
                        address,
                        &callback_query(&state, origin, "code", "one-time-code"),
                    );
                    assert!(reply.starts_with("HTTP/1.1 200"));
                    assert!(!reply.contains("one-time-code"));
                    assert!(reply.contains("Referrer-Policy: no-referrer"));
                });

                let first = pending.finish().await.unwrap();
                assert_eq!(first.access_token, "access-1");
                assert_eq!(first.app, app);
                assert!(first.expires_at.is_some());
                let second = blocking(move || refresh_grant(provider, first))
                    .await
                    .unwrap();
                assert_eq!(second.access_token, "access-2");
                assert_eq!(second.expires_at, None);
                let third = blocking(move || refresh_grant(provider, second))
                    .await
                    .unwrap();
                assert_eq!(third.access_token, "access-3");
                assert_eq!(third.refresh_token.as_deref(), Some("refresh-2"));
                browser.join().unwrap();
                assert_eq!(fixture.join().unwrap(), pairs["code_challenge"]);
            });
        }
    }

    #[test]
    fn rejects_wrong_resource_and_endpoint_before_registration() {
        for incorrect_resource in [true, false] {
            let (server, origin) = fixture();
            let provider = fixture_provider(CatalogApp::Linear, origin);
            let serve = thread::spawn(move || {
                let resource = request(&server);
                let mut body = resource_metadata(provider);
                if incorrect_resource {
                    body["resource"] = "https://other.example/mcp".into();
                }
                resource.respond("200 OK", body);
                let auth = request(&server);
                let mut body = auth_metadata(provider);
                if !incorrect_resource {
                    body["registration_endpoint"] = format!("{origin}/unexpected").into();
                }
                auth.respond("200 OK", body);
                server.set_nonblocking(true).unwrap();
                thread::sleep(Duration::from_millis(150));
                assert!(matches!(server.accept(), Err(e) if e.kind() == ErrorKind::WouldBlock));
            });
            let result = runtime().block_on(start_for(provider));
            assert!(result.err().unwrap().contains("metadata"));
            serve.join().unwrap();
        }
    }

    #[test]
    fn rejects_redirects_and_omits_remote_error_details() {
        let (server, origin) = fixture();
        let provider = fixture_provider(CatalogApp::Sentry, origin);
        let serve = thread::spawn(move || {
            request(&server).write(
                "302 Found",
                Some(&format!("{origin}/unexpected")),
                "{\"private_body\":\"do not expose\"}",
            );
            let registration = request(&server);
            assert_eq!(registration.path, "/test-error");
            registration.respond(
                "400 Bad Request",
                serde_json::json!({
                    "error": "invalid_grant",
                    "error_description": "refresh token and identity must not be returned",
                }),
            );
        });
        let first = verify_metadata(provider, &agent()).unwrap_err();
        assert_eq!(first, NETWORK_ERROR);
        let second =
            read_response::<TokenResponse>(agent().get(format!("{origin}/test-error")).call());
        assert_eq!(second.err().as_deref(), Some(RECONNECT));
        serve.join().unwrap();
    }

    #[test]
    fn validates_host_issuer_state_and_duplicate_parameters_before_consent() {
        let (session, state, _) = Session::new("https://mcp.sentry.dev").unwrap();
        let base = callback_query(&state, "https://mcp.sentry.dev", "error", "access_denied");
        let request = |path: &str| {
            format!(
                "GET {path} HTTP/1.1\r\nHost: {}\r\n\r\n",
                session.host_header
            )
        };
        assert!(matches!(
            session.parse_callback(&request(&base)),
            Some(Callback::Denied)
        ));
        assert!(
            session
                .parse_callback(&request(&format!("{base}&state={state}")))
                .is_none()
        );
        assert!(
            session
                .parse_callback(&request(&format!("{base}&code=ambiguous")))
                .is_none()
        );
        assert!(
            session
                .parse_callback(&request(&format!(
                    "{CALLBACK_PATH}?state={state}&code=without-issuer"
                )))
                .is_none()
        );
        assert!(
            session
                .parse_callback(&request(&base).replace(&session.host_header, "other.example"))
                .is_none()
        );
    }

    #[test]
    fn expired_and_dropped_listeners_cannot_accept_late_callbacks() {
        runtime().block_on(async {
            let (mut session, _, _) = Session::new("https://mcp.sentry.dev").unwrap();
            let addr = session.listener.local_addr().unwrap();
            session.deadline = Instant::now();
            assert_eq!(
                session.accept_callback().await.err().as_deref(),
                Some(EXPIRED)
            );
            drop(session);
            assert!(TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_err());
        });
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap()
    }

    fn fixture() -> (TcpListener, &'static str) {
        let server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let origin = Box::leak(format!("http://{}", server.local_addr().unwrap()).into_boxed_str());
        (server, origin)
    }

    fn fixture_provider(app: CatalogApp, origin: &'static str) -> Provider<'static> {
        let live = app.provider();
        let map = |endpoint: &str| -> &'static str {
            Box::leak(
                format!("{}{}", origin, endpoint.strip_prefix(live.issuer).unwrap())
                    .into_boxed_str(),
            )
        };
        Provider {
            app,
            issuer: origin,
            resource: map(live.resource),
            authorize: map(live.authorize),
            token: map(live.token),
            register: map(live.register),
            scope: live.scope,
        }
    }

    fn resource_metadata(provider: Provider<'_>) -> serde_json::Value {
        serde_json::json!({
            "resource": provider.resource,
            "authorization_servers": [provider.issuer],
            "scopes_supported": ["read", "write"],
        })
    }

    fn auth_metadata(provider: Provider<'_>) -> serde_json::Value {
        serde_json::json!({
            "issuer": provider.issuer,
            "authorization_endpoint": provider.authorize,
            "token_endpoint": provider.token,
            "registration_endpoint": provider.register,
            "scopes_supported": ["read", "write"],
            "code_challenge_methods_supported": ["S256"],
            "token_endpoint_auth_methods_supported": ["none"],
            "grant_types_supported": ["authorization_code", "refresh_token"],
            "response_types_supported": ["code"],
            "authorization_response_iss_parameter_supported": true,
        })
    }

    fn serve_discovery_and_registration(server: &TcpListener, provider: Provider<'_>) -> String {
        let resource = request(server);
        assert_eq!(resource.path, "/.well-known/oauth-protected-resource/mcp");
        resource.respond("200 OK", resource_metadata(provider));
        let auth = request(server);
        assert_eq!(auth.path, "/.well-known/oauth-authorization-server");
        auth.respond("200 OK", auth_metadata(provider));
        let registration = request(server);
        assert_eq!(
            registration.path,
            Url::parse(provider.register).unwrap().path()
        );
        let body: serde_json::Value = serde_json::from_slice(&registration.body).unwrap();
        assert_eq!(body["token_endpoint_auth_method"], "none");
        assert_eq!(body["application_type"], "native");
        assert_eq!(
            body.get("scope").and_then(|scope| scope.as_str()),
            provider.scope
        );
        let redirect_uri = body["redirect_uris"][0].as_str().unwrap().to_owned();
        registration.respond(
            "201 Created",
            serde_json::json!({
                "client_id": "client-id",
                "token_endpoint_auth_method": "none",
                "redirect_uris": [redirect_uri]
            }),
        );
        redirect_uri
    }

    struct FixtureRequest {
        path: String,
        body: Vec<u8>,
        stream: BufReader<TcpStream>,
    }

    impl FixtureRequest {
        fn respond(self, status: &str, body: serde_json::Value) {
            self.write(status, None, &body.to_string());
        }

        fn write(mut self, status: &str, location: Option<&str>, body: &str) {
            let mut location_header = String::new();
            if let Some(location) = location {
                location_header = format!("Location: {location}\r\n");
            }
            write!(
                self.stream.get_mut(),
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n{location_header}\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    }

    fn request(listener: &TcpListener) -> FixtureRequest {
        listener.set_nonblocking(true).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(e)
                    if e.kind() == ErrorKind::WouldBlock
                        && std::time::Instant::now() < deadline =>
                {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(e) => panic!("fixture expected a request: {e}"),
            }
        };
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut stream = BufReader::new(stream);
        let mut start = String::new();
        stream.read_line(&mut start).unwrap();
        let path = start.split_ascii_whitespace().nth(1).unwrap().to_owned();
        let mut content_length = 0;
        loop {
            let mut header = String::new();
            if stream.read_line(&mut header).unwrap() == 0 || header == "\r\n" {
                break;
            }
            if let Some((name, value)) = header.split_once(':')
                && name.eq_ignore_ascii_case("content-length")
            {
                content_length = value.trim().parse::<usize>().unwrap();
            }
        }
        let mut body = vec![0; content_length];
        stream.read_exact(&mut body).unwrap();
        FixtureRequest { path, body, stream }
    }

    fn callback_query(state: &str, issuer: &str, name: &str, value: &str) -> String {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs([("state", state), ("iss", issuer), (name, value)])
            .finish();
        format!("{CALLBACK_PATH}?{query}")
    }

    fn form_values(body: &[u8]) -> HashMap<String, String> {
        url::form_urlencoded::parse(body).into_owned().collect()
    }

    fn visit(address: SocketAddr, path: &str) -> String {
        let mut stream = TcpStream::connect(address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        write!(stream, "GET {path} HTTP/1.1\r\nHost: {address}\r\n\r\n").unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    }
}

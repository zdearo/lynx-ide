//! The ChatGPT sign-in, run in the background. The settings screen reads the status and hears
//! about each change as an event.

use std::fmt::Display;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::AppHandle;
use tauri_specta::Event;
use uuid::Uuid;

use super::bots_events::ChatGptAuthChanged;
use super::chatgpt_credentials::{self as credentials, Credentials, PendingRefresh, Session};
use super::chatgpt_protocol::{
    AGENT_NAME, Authorization, CALLBACK_PATH, Callback, ChatGptError, Identity, JWKS_URL, Jwks,
    REGISTRATION_CLIENT, REVOKE_URL, RefreshResponse, TOKEN_URL, TokenResponse, authorize_url,
    code_exchange_form, error_code, grants_plan_use, machine_label, parse_callback, pkce,
    refresh_form, revoke_form, verify_id_token, verify_refreshed_id_token,
};

/// How long the browser has to answer before the attempt gives up.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(300);
const POLL: Duration = Duration::from_millis(100);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const RENEW_BEFORE_SECONDS: i64 = 60;
/// A browser sends its request at once after connecting; a connection that stays silent is not one.
const VISIT_TIMEOUT: Duration = Duration::from_secs(2);

/// Where the ChatGPT sign-in stands, as the settings screen shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatGptStatus {
    pub phase: ChatGptPhase,
    /// The account signed in, when there is one.
    pub email: Option<String>,
    /// Why the last attempt or sign-out did not finish cleanly, in words.
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ChatGptPhase {
    SignedOut,
    SigningIn,
    SignedIn,
    Failed,
}

pub struct ChatGptLogin {
    app: AppHandle,
    file: PathBuf,
    state: Mutex<LoginState>,
    /// One process owns this file. Rotation, sign-out and sign-in writes cannot race within it.
    credential_io: Mutex<()>,
}

struct LoginState {
    status: ChatGptStatus,
    /// Invalidates a browser callback if the user signs out before it arrives.
    generation: u64,
    signing_out: bool,
}

impl ChatGptLogin {
    /// `file` holds the credentials. A session already saved there starts out signed in.
    pub fn new(app: AppHandle, file: PathBuf) -> Self {
        let status = match credentials::read(&file).and_then(|saved| saved.session) {
            Some(session) => signed_in(&session),
            None => signed_out(None),
        };
        Self {
            app,
            file,
            state: Mutex::new(LoginState {
                status,
                generation: 0,
                signing_out: false,
            }),
            credential_io: Mutex::new(()),
        }
    }

    pub fn status(&self) -> ChatGptStatus {
        self.state().status.clone()
    }

    /// Starts a sign-in in the background and returns at once. The outcome comes as an event.
    pub fn sign_in(self: &Arc<Self>) -> ChatGptStatus {
        let generation = {
            let mut state = self.state();
            if state.signing_out || state.status.phase == ChatGptPhase::SigningIn {
                return state.status.clone();
            }
            state.generation = state.generation.wrapping_add(1);
            state.status.phase = ChatGptPhase::SigningIn;
            state.status.detail = None;
            state.generation
        };
        self.announce();
        let login = Arc::clone(self);
        let started = std::thread::Builder::new()
            .name("chatgpt-sign-in".to_owned())
            .spawn(move || {
                let outcome = login.attempt(generation);
                login.finish(generation, outcome);
            });
        if let Err(error) = started {
            self.finish(generation, Err(local(error)));
        }
        self.status()
    }

    /// Ends the session at OpenAI and forgets it here. The client ID stays, as OpenAI asks.
    pub fn sign_out(&self) -> ChatGptStatus {
        let generation = {
            let mut state = self.state();
            if !state.signing_out {
                state.generation = state.generation.wrapping_add(1);
                state.signing_out = true;
            }
            state.generation
        };
        let next = {
            let _operation = self.io();
            {
                let state = self.state();
                // Another caller may have already completed the same operation.
                if state.generation != generation || !state.signing_out {
                    return state.status.clone();
                }
            }
            let next = match credentials::read(&self.file) {
                Some(saved) => self.end_session(saved),
                None => signed_out(None),
            };
            let mut state = self.state();
            state.status = next.clone();
            state.signing_out = false;
            next
        };
        self.announce();
        next
    }

    fn end_session(&self, mut saved: Credentials) -> ChatGptStatus {
        let Some(session) = saved
            .pending_refresh
            .as_ref()
            .map(|pending| &pending.session)
            .or(saved.session.as_ref())
        else {
            return signed_out(None);
        };
        // The local session goes either way; a failed revocation is only reported.
        let revoked = (!session.refresh_token.is_empty())
            .then(|| revoke(&session.refresh_token, &saved.client_id));
        let detail = revoked.and_then(Result::err).map(|error| {
            log::error!("could not revoke the ChatGPT session: {error}");
            format!(
                "OpenAI did not confirm the sign-out ({error}). Lynx removed the session anyway."
            )
        });
        saved.clear_session();
        match credentials::write(&self.file, &saved) {
            Ok(()) => signed_out(detail),
            Err(error) => ChatGptStatus {
                phase: ChatGptPhase::Failed,
                email: None,
                detail: Some(format!("could not forget the session: {error}")),
            },
        }
    }

    /// Returns the current account's plan credential only to the Rust inference/catalog callers.
    /// This may refresh over the network, so callers run it off the main thread.
    pub(crate) fn access_token(&self) -> Result<String, ChatGptError> {
        let (outcome, changed) = {
            let _operation = self.io();
            let generation = {
                let state = self.state();
                if state.signing_out || state.status.phase == ChatGptPhase::SigningIn {
                    return Err(ChatGptError::ConnectionBusy);
                }
                if state.status.phase != ChatGptPhase::SignedIn {
                    return Err(ChatGptError::SignInRequired);
                }
                state.generation
            };
            let saved = credentials::read(&self.file).ok_or(ChatGptError::SignInRequired)?;
            let outcome = access_token_at(
                &self.file,
                saved,
                unix_now(),
                renew,
                |token, client, received_at| {
                    let keys: Jwks = get_json(JWKS_URL)?;
                    verify_refreshed_id_token(token, &keys, client, received_at)
                },
            );
            let mut state = self.state();
            if state.generation != generation {
                return Err(ChatGptError::ConnectionBusy);
            }
            let changed = match &outcome {
                Err(ChatGptError::ReconnectRequired) => {
                    state.status = signed_out(Some(ChatGptError::ReconnectRequired.to_string()));
                    true
                }
                Err(ChatGptError::PlanNotEnabled) if state.status.detail.is_none() => {
                    state.status.detail = Some(ChatGptError::PlanNotEnabled.to_string());
                    true
                }
                _ => false,
            };
            (outcome, changed)
        };
        if changed {
            self.announce();
        }
        outcome
    }

    /// One pass through the sign-in: the link, the browser, the code, the tokens, the checks, and
    /// the file. The browser wait does not block any other session operation.
    fn attempt(&self, generation: u64) -> Result<ChatGptStatus, ChatGptError> {
        let mut saved = {
            let _operation = self.io();
            self.ensure_attempt(generation)?;
            match credentials::read(&self.file) {
                Some(saved) => saved,
                None => {
                    // Persist the installation's identity before the first browser visit.
                    let saved = Credentials {
                        client_id: String::new(),
                        host_id: format!("urn:uuid:{}", Uuid::new_v4()),
                        account: None,
                        plan_consent_missing: false,
                        session: None,
                        pending_refresh: None,
                    };
                    credentials::write(&self.file, &saved).map_err(local)?;
                    saved
                }
            }
        };
        let previous = saved.identity();
        let pair = pkce(&random_bytes());
        let state = Uuid::new_v4().to_string();
        let nonce = Uuid::new_v4().to_string();

        log::info!(
            "ChatGPT sign-in started: {}",
            if saved.issued_client().is_some() {
                "with the client already registered"
            } else {
                "registering Lynx with OpenAI"
            }
        );
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(local)?;
        let port = listener.local_addr().map_err(local)?.port();
        let redirect_uri = format!("http://127.0.0.1:{port}{CALLBACK_PATH}");

        let issued_client = saved.issued_client();
        let link = authorize_url(&Authorization {
            client_id: issued_client.unwrap_or(REGISTRATION_CLIENT),
            agent_name_hint: issued_client.is_none().then_some(AGENT_NAME),
            host_id: &saved.host_id,
            redirect_uri: &redirect_uri,
            state: &state,
            nonce: &nonce,
            challenge: &pair.challenge,
            login_hint: previous
                .as_ref()
                .and_then(|identity| identity.email.as_deref()),
            reconsent: issued_client.is_some() && saved.plan_consent_missing,
        })
        .map_err(local)?;
        // The opener waits until the browser closes, so it runs apart: waiting here would leave the
        // listener unanswered while the browser spins.
        let opener = open::that_in_background(link.as_str());
        std::thread::spawn(move || {
            if opener.join().is_ok_and(|result| result.is_err()) {
                log::error!("could not open the browser for the ChatGPT sign-in");
            }
        });

        let (code, issued) = match wait_for_callback(&listener, &state, || {
            self.ensure_attempt(generation).is_ok()
        })? {
            Callback::Code {
                code, client_id, ..
            } => (code, client_id),
            Callback::Refused { .. } => return Err(ChatGptError::Refused),
        };
        let _operation = self.io();
        self.ensure_attempt(generation)?;
        let client_id = match (issued_client, issued) {
            (Some(saved_id), Some(issued)) if issued != saved_id => {
                return Err(ChatGptError::AccountChanged);
            }
            (Some(saved_id), _) => saved_id.to_owned(),
            (None, Some(issued)) if credentials::valid_client_id(&issued) => issued,
            _ => return Err(ChatGptError::RegistrationIncomplete),
        };
        // Keep the issued client before the exchange, so a refused exchange retries with it instead
        // of registering a new app with OpenAI each time.
        if issued_client.is_none() {
            saved.client_id = client_id.clone();
            credentials::write(&self.file, &saved).map_err(local)?;
        }

        log::info!("ChatGPT sent the authorization callback; exchanging its one-time code");
        let tokens: TokenResponse = post_form(
            TOKEN_URL,
            code_exchange_form(&code, &pair.verifier, &client_id, &redirect_uri),
        ).map_err(|error| {
            if matches!(&error, ChatGptError::Answer { status: 400, code: Some(code) } if code == "invalid_grant") {
                ChatGptError::CodeNotAccepted
            } else {
                error
            }
        })?;
        let keys: Jwks = get_json(JWKS_URL)?;
        let identity = verify_id_token(&tokens.id_token, &keys, &client_id, &nonce, unix_now())?;
        if previous.is_some_and(|previous| previous.subject != identity.subject) {
            return Err(ChatGptError::AccountChanged);
        }

        let plan_consent_missing = !grants_plan_use(&tokens.scope);
        if !plan_consent_missing
            && !usable_pair(
                &tokens.access_token,
                &tokens.refresh_token,
                &tokens.token_type,
                tokens.expires_in,
            )
        {
            return Err(ChatGptError::InvalidTokenResponse);
        }
        let session = Session {
            subject: identity.subject.clone(),
            email: identity.email.clone(),
            id_token: tokens.id_token,
            access_token: tokens.access_token,
            refresh_token: tokens.refresh_token,
            expires_at: unix_now().saturating_add(tokens.expires_in),
            scope: tokens.scope,
            earliest_refresh_at: tokens.earliest_refresh_at.and_then(|time| time.timestamp()),
        };
        let next = signed_in(&session);
        saved.account = Some(identity);
        saved.plan_consent_missing = plan_consent_missing;
        saved.session = Some(session);
        saved.pending_refresh = None;
        credentials::write(&self.file, &saved).map_err(local)?;
        Ok(next)
    }

    /// Records how the attempt ended, and tells the screen.
    fn finish(&self, generation: u64, outcome: Result<ChatGptStatus, ChatGptError>) {
        {
            let mut state = self.state();
            if state.generation != generation || state.status.phase != ChatGptPhase::SigningIn {
                return;
            }
            state.status = match outcome {
                Ok(status) => {
                    log::info!("ChatGPT sign-in finished");
                    status
                }
                Err(error) => {
                    log::error!("ChatGPT sign-in did not finish: {error}");
                    ChatGptStatus {
                        phase: ChatGptPhase::Failed,
                        email: state.status.email.clone(),
                        detail: Some(error.to_string()),
                    }
                }
            };
        }
        self.announce();
    }

    fn announce(&self) {
        let _ = ChatGptAuthChanged {
            status: self.status(),
        }
        .emit(&self.app);
    }

    fn ensure_attempt(&self, generation: u64) -> Result<(), ChatGptError> {
        let state = self.state();
        (state.generation == generation && state.status.phase == ChatGptPhase::SigningIn)
            .then_some(())
            .ok_or(ChatGptError::Cancelled)
    }

    fn state(&self) -> MutexGuard<'_, LoginState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn io(&self) -> MutexGuard<'_, ()> {
        self.credential_io
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

fn signed_in(session: &Session) -> ChatGptStatus {
    ChatGptStatus {
        phase: ChatGptPhase::SignedIn,
        email: session.email.clone(),
        detail: (!grants_plan_use(&session.scope))
            .then(|| ChatGptError::PlanNotEnabled.to_string()),
    }
}

fn signed_out(detail: Option<String>) -> ChatGptStatus {
    ChatGptStatus {
        phase: ChatGptPhase::SignedOut,
        email: None,
        detail,
    }
}

/// The credential lock is held throughout this operation. A replacement grant is persisted before
/// releasing it, even if the caller no longer wants the resulting access token.
fn access_token_at(
    file: &Path,
    mut saved: Credentials,
    now: i64,
    renew: impl FnOnce(&str, &str) -> Result<RefreshResponse, ChatGptError>,
    verify: impl FnOnce(&str, &str, i64) -> Result<Identity, ChatGptError>,
) -> Result<String, ChatGptError> {
    let client = saved
        .issued_client()
        .ok_or(ChatGptError::SignInRequired)?
        .to_owned();
    let session = saved.session.as_ref().ok_or(ChatGptError::SignInRequired)?;
    let expected = saved.identity().ok_or(ChatGptError::SignInRequired)?;
    if expected.subject.is_empty() || session.subject != expected.subject {
        return end_unusable_grant(file, saved);
    }
    if saved.pending_refresh.is_none() {
        if !grants_plan_use(&session.scope) {
            return Err(ChatGptError::PlanNotEnabled);
        }
        let before_renewal = session.earliest_refresh_at.is_some_and(|at| now < at);
        if before_renewal || session.expires_at > now.saturating_add(RENEW_BEFORE_SECONDS) {
            return plan_token(session, now);
        }
        if !usable_secret(&session.refresh_token) {
            return end_unusable_grant(file, saved);
        }
        let tokens = match renew(&session.refresh_token, &client) {
            Ok(tokens) => tokens,
            Err(error) if error.refresh_rejected() => return end_unusable_grant(file, saved),
            // A malformed successful response can already have consumed the previous grant.
            Err(ChatGptError::InvalidTokenResponse) => return end_unusable_grant(file, saved),
            Err(error) => return Err(error),
        };
        if !usable_pair(
            &tokens.access_token,
            &tokens.refresh_token,
            &tokens.token_type,
            tokens.expires_in,
        ) || tokens.refresh_token == session.refresh_token
            || tokens.id_token.as_deref() == Some("")
        {
            return end_unusable_grant(file, saved);
        }
        let identity_token = tokens.id_token;
        let replacement = Session {
            access_token: tokens.access_token,
            refresh_token: tokens.refresh_token,
            scope: tokens.scope.unwrap_or_else(|| session.scope.clone()),
            expires_at: now.saturating_add(tokens.expires_in),
            earliest_refresh_at: tokens.earliest_refresh_at.and_then(|time| time.timestamp()),
            id_token: identity_token
                .clone()
                .unwrap_or_else(|| session.id_token.clone()),
            ..session.clone()
        };
        if identity_token.is_none() {
            return commit_rotation(file, saved, replacement, now);
        }
        // The previous refresh token has already been consumed. If the key server is unavailable,
        // a later request verifies this checkpoint instead of trying the consumed token again.
        saved.pending_refresh = Some(PendingRefresh {
            session: replacement,
            received_at: now,
        });
        credentials::write(file, &saved).map_err(local)?;
    }

    let pending = saved
        .pending_refresh
        .take()
        .ok_or(ChatGptError::InvalidTokenResponse)?;
    let identity = match verify(&pending.session.id_token, &client, pending.received_at) {
        Ok(identity) if identity.subject == expected.subject => identity,
        Ok(_) => return end_unusable_grant(file, saved),
        Err(ChatGptError::InvalidIdToken("no published key matches")) => {
            return Err(ChatGptError::Network(
                "ChatGPT identity verification is temporarily unavailable".to_owned(),
            ));
        }
        Err(ChatGptError::InvalidIdToken(_)) => return end_unusable_grant(file, saved),
        Err(error) => return Err(error),
    };
    let replacement = Session {
        subject: identity.subject,
        email: identity.email.or(expected.email),
        ..pending.session
    };
    commit_rotation(file, saved, replacement, now)
}

fn usable_secret(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_graphic())
}

fn usable_pair(access: &str, refresh: &str, token_type: &str, expires_in: i64) -> bool {
    token_type.eq_ignore_ascii_case("bearer")
        && expires_in > 0
        && usable_secret(access)
        && usable_secret(refresh)
}

fn plan_token(session: &Session, now: i64) -> Result<String, ChatGptError> {
    if !grants_plan_use(&session.scope) {
        return Err(ChatGptError::PlanNotEnabled);
    }
    if session.expires_at <= now {
        return Err(ChatGptError::RefreshNotReady);
    }
    if !usable_secret(&session.access_token) {
        return Err(ChatGptError::ReconnectRequired);
    }
    Ok(session.access_token.clone())
}

fn commit_rotation(
    file: &Path,
    mut saved: Credentials,
    replacement: Session,
    now: i64,
) -> Result<String, ChatGptError> {
    let result = plan_token(&replacement, now);
    saved.account = Some(Identity {
        subject: replacement.subject.clone(),
        email: replacement.email.clone(),
    });
    saved.plan_consent_missing = !grants_plan_use(&replacement.scope);
    saved.session = Some(replacement);
    saved.pending_refresh = None;
    credentials::write(file, &saved).map_err(local)?;
    result
}

fn end_unusable_grant(file: &Path, mut saved: Credentials) -> Result<String, ChatGptError> {
    saved.clear_session();
    credentials::write(file, &saved).map_err(local)?;
    Err(ChatGptError::ReconnectRequired)
}

/// The loopback listener answers each visit. Visits that are not the callback (a favicon, say)
/// get a 404 and do not end the wait.
fn wait_for_callback(
    listener: &TcpListener,
    state: &str,
    still_active: impl Fn() -> bool,
) -> Result<Callback, ChatGptError> {
    listener.set_nonblocking(true).map_err(local)?;
    let deadline = Instant::now() + ANSWER_TIMEOUT;
    loop {
        if !still_active() {
            return Err(ChatGptError::Cancelled);
        }
        if Instant::now() >= deadline {
            return Err(ChatGptError::TimedOut);
        }
        match listener.accept() {
            Ok((mut stream, _)) => {
                // Some systems hand the listener's non-blocking mode to the accepted socket.
                stream.set_nonblocking(false).map_err(local)?;
                stream
                    .set_read_timeout(Some(VISIT_TIMEOUT))
                    .map_err(local)?;
                stream
                    .set_write_timeout(Some(VISIT_TIMEOUT))
                    .map_err(local)?;
                let target = request_target(&mut stream);
                // A visit without our state cannot consume the sign-in, even on a refusal.
                let callback = target
                    .as_deref()
                    .and_then(parse_callback)
                    .filter(|callback| callback.state() == state && still_active());
                respond(&mut stream, callback.is_some());
                if let Some(callback) = callback {
                    return Ok(callback);
                }
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                std::thread::sleep(POLL);
            }
            Err(error) => return Err(local(error)),
        }
    }
}

/// The target of the request's first line, when it is a GET.
fn request_target(stream: &mut TcpStream) -> Option<String> {
    let mut line = String::new();
    BufReader::new(stream)
        .take(4096)
        .read_line(&mut line)
        .ok()?;
    if !line.ends_with('\n') {
        return None;
    }
    let mut parts = line.split_whitespace();
    if parts.next()? != "GET" {
        return None;
    }
    parts.next().map(str::to_owned)
}

fn respond(stream: &mut TcpStream, answered: bool) {
    let (status, body) = if answered {
        (
            "200 OK",
            "Lynx received the answer. You can close this tab.",
        )
    } else {
        ("404 Not Found", "Nothing to see here.")
    };
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
}

/// 32 bytes of randomness for the PKCE verifier, from the UUID generator's operating-system source.
fn random_bytes() -> [u8; 32] {
    let mut bytes = [0u8; 32];
    bytes[..16].copy_from_slice(Uuid::new_v4().as_bytes());
    bytes[16..].copy_from_slice(Uuid::new_v4().as_bytes());
    bytes
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
        })
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(REQUEST_TIMEOUT))
        .max_redirects(0)
        // A refusal still has a body that says why, so it is read rather than thrown away.
        .http_status_as_error(false)
        .build()
        .new_agent()
}

fn post_form<T, I, K, V>(url: &str, form: I) -> Result<T, ChatGptError>
where
    T: DeserializeOwned,
    I: IntoIterator<Item = (K, V)>,
    K: AsRef<str>,
    V: AsRef<str>,
{
    let mut response = agent().post(url).send_form(form).map_err(network)?;
    let text = answer_text(url, &mut response)?;
    serde_json::from_str(&text).map_err(|_| ChatGptError::InvalidTokenResponse)
}

fn get_json<T: DeserializeOwned>(url: &str) -> Result<T, ChatGptError> {
    let mut response = agent().get(url).call().map_err(network)?;
    let text = answer_text(url, &mut response)?;
    serde_json::from_str(&text)
        .map_err(|_| ChatGptError::Network("the identity keys were unreadable".to_owned()))
}

fn network(_: ureq::Error) -> ChatGptError {
    ChatGptError::Network("the OAuth request did not complete".to_owned())
}

/// The body of an answer. Only status, filtered error code and request ID enter diagnostics,
/// never the OAuth form or a response body that might echo part of it.
fn answer_text(
    url: &str,
    response: &mut ureq::http::Response<ureq::Body>,
) -> Result<String, ChatGptError> {
    let text = response
        .body_mut()
        .with_config()
        .limit(256 * 1024)
        .read_to_string()
        .map_err(network)?;
    let status = response.status();
    if status.is_success() {
        return Ok(text);
    }
    let code = error_code(&text);
    let request_id = response
        .headers()
        .get("x-request-id")
        .and_then(|value| value.to_str().ok())
        .and_then(machine_label)
        .unwrap_or("unavailable");
    log::warn!(
        "OpenAI OAuth {url} returned {status} (code {}, request ID {request_id})",
        code.as_deref().unwrap_or("unavailable")
    );
    Err(ChatGptError::Answer {
        status: status.as_u16(),
        code,
    })
}

fn renew(refresh_token: &str, client: &str) -> Result<RefreshResponse, ChatGptError> {
    post_form(TOKEN_URL, refresh_form(refresh_token, client))
}

fn revoke(refresh_token: &str, client_id: &str) -> Result<(), ChatGptError> {
    let mut response = agent()
        .post(REVOKE_URL)
        .send_form(revoke_form(refresh_token, client_id))
        .map_err(network)?;
    answer_text(REVOKE_URL, &mut response).map(|_| ())
}

fn local(error: impl Display) -> ChatGptError {
    ChatGptError::Local(error.to_string())
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpStream;

    use super::*;

    #[test]
    fn the_wait_goes_on_past_other_visits_to_the_callback() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
        let port = listener.local_addr().expect("address").port();
        let browser = std::thread::spawn(move || {
            for (target, status) in [
                ("/favicon.ico", "404"),
                ("/auth/callback?error=access_denied&state=wrong", "404"),
                ("/auth/callback?code=c1&state=s1", "200"),
            ] {
                let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("connect");
                write!(stream, "GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
                    .expect("request");
                let mut answer = String::new();
                stream.read_to_string(&mut answer).expect("answer");
                assert!(answer.starts_with(&format!("HTTP/1.1 {status}")));
            }
        });

        let callback = wait_for_callback(&listener, "s1", || true).expect("callback");

        browser.join().expect("browser");
        assert_eq!(
            callback,
            Callback::Code {
                code: "c1".to_owned(),
                state: "s1".to_owned(),
                client_id: None,
            }
        );
    }

    const NOW: i64 = 1_800_000_000;
    const SCOPE: &str = "openid offline_access resource.invoke chatgpt.tokens.use.direct";

    fn saved_session(expires_at: i64) -> Credentials {
        Credentials {
            client_id: "oaiapp_saved".to_owned(),
            host_id: "urn:uuid:synthetic".to_owned(),
            account: None,
            plan_consent_missing: false,
            session: Some(Session {
                subject: "account-a".to_owned(),
                email: Some("dev@example.com".to_owned()),
                id_token: "original-identity-token".to_owned(),
                access_token: "original-access".to_owned(),
                refresh_token: "original-refresh".to_owned(),
                expires_at,
                scope: SCOPE.to_owned(),
                earliest_refresh_at: None,
            }),
            pending_refresh: None,
        }
    }

    fn replacement() -> RefreshResponse {
        RefreshResponse {
            access_token: "next-access".to_owned(),
            refresh_token: "next-refresh".to_owned(),
            token_type: "Bearer".to_owned(),
            id_token: None,
            expires_in: 3600,
            scope: None,
            earliest_refresh_at: None,
        }
    }

    fn unneeded_verification(_: &str, _: &str, _: i64) -> Result<Identity, ChatGptError> {
        panic!("the provider did not supply a replacement ID token")
    }

    #[test]
    fn current_access_is_used_without_renewing() {
        let temp = tempfile::tempdir().expect("directory");
        let file = temp.path().join("chatgpt.json");
        assert_eq!(
            access_token_at(
                &file,
                saved_session(NOW + 3600),
                NOW,
                |_, _| panic!("the token is fresh"),
                unneeded_verification
            )
            .expect("credential"),
            "original-access"
        );
        assert!(!file.exists(), "fresh reads do not write credentials");
    }

    #[test]
    fn an_early_renewal_never_spends_the_refresh_token() {
        let temp = tempfile::tempdir().expect("directory");
        let file = temp.path().join("chatgpt.json");
        for (until, should_work) in [(NOW + 10, true), (NOW - 1, false)] {
            let mut saved = saved_session(until);
            saved.session.as_mut().expect("session").earliest_refresh_at = Some(NOW + 20);
            let result = access_token_at(
                &file,
                saved,
                NOW,
                |_, _| panic!("renewing before the allowed time"),
                unneeded_verification,
            );
            if should_work {
                assert_eq!(result.expect("still valid"), "original-access");
            } else {
                assert!(matches!(result, Err(ChatGptError::RefreshNotReady)));
            }
        }
    }

    #[test]
    fn rotation_updates_scope_and_expiry_together_and_reuses_the_saved_identity() {
        let temp = tempfile::tempdir().expect("directory");
        let file = temp.path().join("chatgpt.json");
        let token = access_token_at(
            &file,
            saved_session(NOW + 20),
            NOW,
            |refresh, client| {
                assert_eq!(refresh, "original-refresh");
                assert_eq!(client, "oaiapp_saved");
                Ok(replacement())
            },
            unneeded_verification,
        )
        .expect("rotated access");
        assert_eq!(token, "next-access");
        let saved = credentials::read(&file).expect("persisted");
        let session = saved.session.expect("session");
        assert_eq!(session.refresh_token, "next-refresh");
        assert_eq!(session.access_token, "next-access");
        assert_eq!(session.scope, SCOPE, "an omitted scope keeps the grant");
        assert_eq!(session.expires_at, NOW + 3600);
        assert_eq!(session.subject, "account-a");
        assert!(saved.pending_refresh.is_none());
    }

    #[test]
    fn rotation_can_narrow_plan_permission_but_never_returns_the_resulting_token() {
        let temp = tempfile::tempdir().expect("directory");
        let file = temp.path().join("chatgpt.json");
        let result = access_token_at(
            &file,
            saved_session(NOW + 20),
            NOW,
            |_, _| {
                Ok(RefreshResponse {
                    scope: Some("openid offline_access".to_owned()),
                    ..replacement()
                })
            },
            unneeded_verification,
        );
        assert!(matches!(result, Err(ChatGptError::PlanNotEnabled)));
        let saved = credentials::read(&file).expect("persisted");
        assert!(saved.plan_consent_missing);
        assert_eq!(
            saved.session.expect("session").refresh_token,
            "next-refresh"
        );
    }

    #[test]
    fn a_keys_outage_does_not_discard_a_rotation_or_allow_use_before_verification() {
        let temp = tempfile::tempdir().expect("directory");
        let file = temp.path().join("chatgpt.json");
        let outcome = access_token_at(
            &file,
            saved_session(NOW - 1),
            NOW,
            |_, _| {
                Ok(RefreshResponse {
                    id_token: Some("replacement-identity-token".to_owned()),
                    ..replacement()
                })
            },
            |_, _, _| Err(ChatGptError::Network("synthetic outage".to_owned())),
        );
        assert!(matches!(outcome, Err(ChatGptError::Network(_))));
        let saved = credentials::read(&file).expect("rotation checkpoint");
        assert_eq!(
            saved
                .pending_refresh
                .as_ref()
                .expect("pending")
                .session
                .refresh_token,
            "next-refresh"
        );

        let result = access_token_at(
            &file,
            saved,
            NOW + 10,
            |_, _| panic!("must not replay the previous refresh token"),
            |token, client, at| {
                assert_eq!(token, "replacement-identity-token");
                assert_eq!(client, "oaiapp_saved");
                assert_eq!(at, NOW);
                Ok(Identity {
                    subject: "account-a".to_owned(),
                    email: None,
                })
            },
        );
        assert_eq!(result.expect("verified rotation"), "next-access");
        let saved = credentials::read(&file).expect("persisted");
        assert!(saved.pending_refresh.is_none());
        assert_eq!(
            saved.identity().expect("identity").email.as_deref(),
            Some("dev@example.com")
        );
    }

    #[test]
    fn a_replacement_id_token_cannot_switch_accounts() {
        let temp = tempfile::tempdir().expect("directory");
        let file = temp.path().join("chatgpt.json");
        let result = access_token_at(
            &file,
            saved_session(NOW),
            NOW,
            |_, _| {
                Ok(RefreshResponse {
                    id_token: Some("other-identity-token".to_owned()),
                    ..replacement()
                })
            },
            |_, _, _| {
                Ok(Identity {
                    subject: "account-b".to_owned(),
                    email: None,
                })
            },
        );
        assert!(matches!(result, Err(ChatGptError::ReconnectRequired)));
        let saved = credentials::read(&file).expect("persisted");
        assert!(saved.session.is_none());
        assert!(saved.pending_refresh.is_none());
        assert_eq!(
            saved.identity().expect("original identity").subject,
            "account-a"
        );
    }

    #[test]
    fn only_a_terminal_refresh_denial_removes_credentials() {
        let temp = tempfile::tempdir().expect("directory");
        let file = temp.path().join("chatgpt.json");
        let saved = saved_session(NOW);
        credentials::write(&file, &saved).expect("original credentials");
        let result = access_token_at(
            &file,
            saved.clone(),
            NOW,
            |_, _| {
                Err(ChatGptError::Answer {
                    status: 503,
                    code: None,
                })
            },
            unneeded_verification,
        );
        assert!(matches!(
            result,
            Err(ChatGptError::Answer { status: 503, .. })
        ));
        assert!(credentials::read(&file) == Some(saved.clone()));

        let result = access_token_at(
            &file,
            saved,
            NOW,
            |_, _| {
                Err(ChatGptError::Answer {
                    status: 400,
                    code: Some("invalid_grant".to_owned()),
                })
            },
            unneeded_verification,
        );
        assert!(matches!(result, Err(ChatGptError::ReconnectRequired)));
        let saved = credentials::read(&file).expect("retained registration");
        assert_eq!(saved.issued_client(), Some("oaiapp_saved"));
        assert_eq!(
            saved.identity().expect("saved identity").subject,
            "account-a"
        );
        assert!(saved.session.is_none());
        assert!(saved.pending_refresh.is_none());
    }
}

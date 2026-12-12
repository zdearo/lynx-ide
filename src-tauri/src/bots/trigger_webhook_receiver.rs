//! Opt-in loopback ingress. Publishing this one route is the owner's responsibility.
use std::borrow::Cow;
use std::future::{Future, poll_fn};
use std::net::{Ipv4Addr, TcpListener};
use std::pin::Pin;
use std::sync::{Arc, Weak};
use std::task::Poll;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use ring::{hmac, rand};
use tokio::sync::{Semaphore, oneshot};

use super::bot_triggers::{BotTriggers, TriggerConfig};
use crate::error::AppError;

pub(super) const DEFAULT_PORT: u16 = 47180;
const BODY: usize = 256 * 1024;
const DEADLINE: Duration = Duration::from_secs(12);
const SIGNATURE: &str = "x-hub-signature-256";
pub(super) const TIMESTAMP: &str = "x-lynx-timestamp";
pub(super) const TIMESTAMPED: u8 = 2;
const MAX_SKEW_SECS: u64 = 300;
const TEST: &str = "x-lynx-test";
pub(super) type AdmissionFn = dyn Fn(&str, &str, &TriggerConfig) -> bool + Send + Sync;
pub(super) type Admission = Arc<AdmissionFn>;
const UNAVAILABLE: AppError =
    AppError::ChangeRefused("Could not start the webhook receiver. Check its local port.");

pub(super) struct Receiver {
    port: u16,
    // Closing this sender stops the listener as the executor releases its profile.
    stop: oneshot::Sender<()>,
}

impl Receiver {
    pub(super) fn port(&self) -> u16 {
        self.port
    }

    pub(super) fn running(&self) -> bool {
        !self.stop.is_closed()
    }

    pub(super) fn start(
        triggers: Weak<BotTriggers>,
        port: u16,
        admit: Admission,
    ) -> Result<Self, AppError> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(|_| UNAVAILABLE)?;
        listener.set_nonblocking(true).map_err(|_| UNAVAILABLE)?;
        let port = listener.local_addr().map_err(|_| UNAVAILABLE)?.port();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .max_blocking_threads(4)
            .build()
            .map_err(|_| UNAVAILABLE)?;
        let (stop, mut stopped) = oneshot::channel();
        let (ready, listening) = std::sync::mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("lynx-webhook-receiver".into())
            .spawn(move || {
                runtime.block_on(async move {
                    let listener = tokio::net::TcpListener::from_std(listener);
                    let Ok(listener) = listener else { return };
                    if ready.send(()).is_err() {
                        return;
                    }
                    let connections = Arc::new(Semaphore::new(16));
                    let admissions = Arc::new(Semaphore::new(4));
                    loop {
                        let stream = poll_fn(|cx| {
                            if Pin::new(&mut stopped).poll(cx).is_ready() {
                                Poll::Ready(None)
                            } else {
                                listener.poll_accept(cx).map(Some)
                            }
                        })
                        .await;
                        let Some(Ok((stream, _))) = stream else { break };
                        let Ok(permit) = Arc::clone(&connections).try_acquire_owned() else {
                            // Backpressure at accept: upstream may retry on connection failure.
                            continue;
                        };
                        let triggers = triggers.clone();
                        let admit = Arc::clone(&admit);
                        let admissions = Arc::clone(&admissions);
                        tokio::spawn(async move {
                            let _permit = permit;
                            let conn = http1::Builder::new()
                                .keep_alive(false)
                                .max_headers(32)
                                .max_buf_size(16 * 1024)
                                .timer(TokioTimer::new())
                                .header_read_timeout(Duration::from_secs(3))
                                .serve_connection(
                                    TokioIo::new(stream),
                                    service_fn(move |req| {
                                        handle(
                                            req,
                                            triggers.clone(),
                                            Arc::clone(&admit),
                                            Arc::clone(&admissions),
                                        )
                                    }),
                                );
                            let _ = tokio::time::timeout(DEADLINE, conn).await;
                        });
                    }
                });
            })
            .map_err(|_| UNAVAILABLE)?;
        listening
            .recv_timeout(Duration::from_secs(2))
            .map_err(|_| UNAVAILABLE)?;
        Ok(Self { port, stop })
    }
}

async fn handle(
    req: Request<Incoming>,
    triggers: Weak<BotTriggers>,
    admit: Admission,
    admissions: Arc<Semaphore>,
) -> Result<Response<Full<Bytes>>, std::convert::Infallible> {
    let (parts, body) = req.into_parts();
    let status = async {
        let Some(id) = parts
            .uri
            .path()
            .strip_prefix("/hooks/")
            .filter(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()))
        else {
            return StatusCode::NOT_FOUND;
        };
        if parts.uri.query().is_some() || parts.uri.authority().is_some() {
            return StatusCode::NOT_FOUND;
        }
        if parts.method != Method::POST {
            return StatusCode::METHOD_NOT_ALLOWED;
        }
        if !parts
            .headers
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next())
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("application/json"))
        {
            return StatusCode::UNSUPPORTED_MEDIA_TYPE;
        }
        let mut headers = parts.headers.get_all(SIGNATURE).iter();
        let Some(signature) = headers.next().and_then(|v| decode_signature(v.as_bytes())) else {
            return StatusCode::UNAUTHORIZED;
        };
        if headers.next().is_some() {
            return StatusCode::UNAUTHORIZED;
        }
        let mut timestamps = parts.headers.get_all(TIMESTAMP).iter();
        let timestamp = match timestamps.next() {
            None => None,
            Some(value) => match value.to_str().ok().filter(|s| valid_timestamp(s)) {
                Some(value) if timestamps.next().is_none() => Some(value.to_owned()),
                _ => return StatusCode::BAD_REQUEST,
            },
        };
        let probe = parts.headers.get(TEST).is_some_and(|v| v == "1");
        let github_event = parts
            .headers
            .get("x-github-event")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let body = match Limited::new(body, BODY).collect().await {
            Ok(body) => body,
            Err(error) if error.is::<LengthLimitError>() => return StatusCode::PAYLOAD_TOO_LARGE,
            Err(_) => return StatusCode::BAD_REQUEST,
        };
        let bytes = body.to_bytes();
        let id = id.to_owned();
        // The hot path performs no filesystem read on any desktop target.
        let Some(service) = triggers.upgrade() else {
            return StatusCode::SERVICE_UNAVAILABLE;
        };
        use super::bot_connections::DirectPrecheck;
        match service.connections().verify_direct_cached(
            &id,
            &signature,
            timestamp.as_deref(),
            &bytes,
        ) {
            DirectPrecheck::Unknown => return StatusCode::NOT_FOUND,
            DirectPrecheck::BadSignature => return StatusCode::UNAUTHORIZED,
            DirectPrecheck::Ready => {}
        }
        drop(service);
        let Ok(permit) = admissions.try_acquire_owned() else {
            return StatusCode::SERVICE_UNAVAILABLE;
        };
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let Some(triggers) = triggers.upgrade() else {
                return StatusCode::SERVICE_UNAVAILABLE;
            };
            triggers.receive_direct(
                &super::bot_triggers::DirectDelivery {
                    id: &id,
                    signed: &signature,
                    timestamp: timestamp.as_deref(),
                    body: &bytes,
                    probe,
                    github_event: github_event.as_deref(),
                },
                &*admit,
            )
        })
        .await
        .unwrap_or(StatusCode::SERVICE_UNAVAILABLE)
    }
    .await;
    let mut response = Response::new(Full::default());
    *response.status_mut() = status;
    if status == StatusCode::SERVICE_UNAVAILABLE {
        response
            .headers_mut()
            .insert("retry-after", hyper::header::HeaderValue::from_static("3"));
    }
    if status == StatusCode::METHOD_NOT_ALLOWED {
        response
            .headers_mut()
            .insert("allow", hyper::header::HeaderValue::from_static("POST"));
    }
    Ok(response)
}

pub(super) fn signing_secret() -> Result<String, AppError> {
    use rand::SecureRandom;
    let mut raw = [0; 32];
    rand::SystemRandom::new()
        .fill(&mut raw)
        .map_err(|_| UNAVAILABLE)?;
    Ok(hex(&raw))
}

fn unix_seconds() -> Option<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|elapsed| elapsed.as_secs())
}

pub(super) fn timestamp_now() -> String {
    unix_seconds().unwrap_or_default().to_string()
}

fn valid_timestamp(value: &str) -> bool {
    (1..=12).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_digit())
}

fn fresh_timestamp(value: &str) -> bool {
    valid_timestamp(value)
        && value
            .parse::<u64>()
            .is_ok_and(|sent| unix_seconds().is_some_and(|now| now.abs_diff(sent) <= MAX_SKEW_SECS))
}

fn signing_bytes<'a>(timestamp: Option<&str>, body: &'a [u8]) -> Cow<'a, [u8]> {
    let Some(timestamp) = timestamp else {
        return Cow::Borrowed(body);
    };
    let mut input = Vec::with_capacity(timestamp.len() + 1 + body.len());
    input.extend_from_slice(timestamp.as_bytes());
    input.push(b'.');
    input.extend_from_slice(body);
    Cow::Owned(input)
}

pub(super) fn signature(secret: &str, timestamp: Option<&str>, body: &[u8]) -> String {
    let input = signing_bytes(timestamp, body);
    format!("sha256={}", hex(hmac::sign(&key(secret), &input).as_ref()))
}

pub(super) fn verifies(
    secret: &str,
    version: Option<u8>,
    timestamp: Option<&str>,
    body: &[u8],
    signature: &[u8; 32],
) -> bool {
    let timestamp = match version {
        // Existing sources retain their original format until the owner rotates.
        None | Some(1) => None,
        Some(TIMESTAMPED) => {
            let Some(timestamp) = timestamp.filter(|t| fresh_timestamp(t)) else {
                return false;
            };
            Some(timestamp)
        }
        Some(_) => return false,
    };
    hmac::verify(&key(secret), &signing_bytes(timestamp, body), signature).is_ok()
}

fn key(secret: &str) -> hmac::Key {
    // Same convention as GitHub: use the displayed text as UTF-8, not decoded hex.
    hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes())
}

pub(super) fn hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    bytes
        .iter()
        .flat_map(|byte| {
            [
                HEX[usize::from(byte >> 4)] as char,
                HEX[usize::from(byte & 15)] as char,
            ]
        })
        .collect()
}

fn decode_signature(value: &[u8]) -> Option<[u8; 32]> {
    let hex = value.strip_prefix(b"sha256=")?;
    if hex.len() != 64 {
        return None;
    }
    let mut out = [0; 32];
    for (target, src) in out.iter_mut().zip(hex.as_chunks::<2>().0) {
        fn digit(value: u8) -> Option<u8> {
            match value {
                b'0'..=b'9' => Some(value - b'0'),
                b'a'..=b'f' => Some(value - b'a' + 10),
                _ => None,
            }
        }
        *target = (digit(src[0])? << 4) | digit(src[1])?;
    }
    Some(out)
}

pub(super) fn configured_port() -> Result<u16, AppError> {
    match std::env::var("LYNX_BOT_WEBHOOK_PORT") {
        Err(std::env::VarError::NotPresent) => Ok(DEFAULT_PORT),
        Ok(value) => value
            .parse::<u16>()
            .ok()
            .filter(|p| *p != 0)
            .ok_or(UNAVAILABLE),
        Err(_) => Err(UNAVAILABLE),
    }
}

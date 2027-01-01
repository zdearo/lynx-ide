//! MCP's 2024 HTTP+SSE transport. The GET stream may only return a POST endpoint
//! at the same origin; authorization is never forwarded to another host.

use std::sync::atomic::AtomicUsize;

use super::*;

const MAX_LEGACY_STREAMS: usize = 8;
// At the timeout the reader releases its connection even when the server never
// sends another byte. A dropped turn cannot start new requests through it.
const STREAM_LIFETIME: Duration = Duration::from_secs(205);
static ACTIVE: AtomicUsize = AtomicUsize::new(0);

struct Lease;

impl Lease {
    fn acquire() -> McpResult<Self> {
        let mut count = ACTIVE.load(Ordering::Acquire);
        loop {
            if count >= MAX_LEGACY_STREAMS {
                return Err("Too many legacy MCP streams are already open.".to_owned());
            }
            match ACTIVE.compare_exchange_weak(
                count,
                count + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return Ok(Self),
                Err(current) => count = current,
            }
        }
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        ACTIVE.fetch_sub(1, Ordering::Release);
    }
}

enum Event {
    Endpoint(String),
    Message(Value),
}

pub(super) struct Legacy {
    http: Http,
    endpoint: Url,
    events: Receiver<McpResult<Event>>,
}

impl Legacy {
    pub(super) fn new(entry: &Value, cancel: &AtomicBool, deadline: Instant) -> McpResult<Self> {
        let http = Http::new(entry)?;
        let lease = Lease::acquire()?;
        let url = http.url.clone();
        let headers = http.headers.clone();
        let (channel, events) = sync_channel(8);
        thread::Builder::new()
            .name("lynx-mcp-sse".into())
            .spawn(move || {
                let _lease = lease;
                if let Err(error) = pump(&url, &headers, &channel) {
                    let _ = channel.try_send(Err(error));
                }
            })
            .map_err(|_| "The MCP event stream could not start.".to_owned())?;
        let Event::Endpoint(endpoint) = wait(&events, cancel, deadline)? else {
            return Err(PROTOCOL_ERROR.to_owned());
        };
        let endpoint = endpoint_of(&http.url, &endpoint)?;
        Ok(Self {
            http,
            endpoint,
            events,
        })
    }

    pub(super) fn send(
        &self,
        payload: Vec<u8>,
        id: Option<u32>,
        cancel: &AtomicBool,
        deadline: Instant,
    ) -> McpResult<Option<Value>> {
        check(cancel, deadline)?;
        self.http.post_to(&self.endpoint, &payload, deadline)?;
        let Some(id) = id else {
            return Ok(None);
        };
        for _ in 0..EVENT_COUNT {
            let Event::Message(message) = wait(&self.events, cancel, deadline)? else {
                // The endpoint cannot change during an established session.
                return Err(PROTOCOL_ERROR.to_owned());
            };
            if matches_id(&message, id) {
                return Ok(Some(message));
            }
            if let Some(answer) = server_reply(&message) {
                let answer = serde_json::to_vec(&answer).map_err(|_| PROTOCOL_ERROR.to_owned())?;
                self.http.post_to(&self.endpoint, &answer, deadline)?;
            }
        }
        Err(LIMIT.to_owned())
    }
}

fn wait(
    events: &Receiver<McpResult<Event>>,
    cancel: &AtomicBool,
    deadline: Instant,
) -> McpResult<Event> {
    loop {
        check(cancel, deadline)?;
        match events.recv_timeout(POLL) {
            Ok(event) => return event,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => {
                return Err("The legacy MCP event stream closed.".to_owned());
            }
        }
    }
}

fn endpoint_of(origin: &Url, path: &str) -> McpResult<Url> {
    let endpoint = origin.join(path).map_err(|_| PROTOCOL_ERROR.to_owned())?;
    if endpoint.origin() != origin.origin()
        || !endpoint.username().is_empty()
        || endpoint.password().is_some()
        || endpoint.fragment().is_some()
    {
        return Err(
            "The legacy MCP server returned an endpoint outside its configured origin.".to_owned(),
        );
    }
    Ok(endpoint)
}

fn pump(
    url: &Url,
    headers: &[(String, String)],
    channel: &SyncSender<McpResult<Event>>,
) -> McpResult<()> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(STREAM_LIFETIME))
        .max_redirects(0)
        .build()
        .into();
    let mut request = agent
        .get(url.as_str())
        .header("accept", "text/event-stream");
    for (name, value) in headers {
        request = request.header(name, value);
    }
    let mut response = request.call().map_err(|error| match error {
        ureq::Error::StatusCode(401 | 403) => {
            "The MCP server requires sign-in or rejected the configured credentials.".to_owned()
        }
        ureq::Error::Timeout(_) => NO_RESPONSE.to_owned(),
        _ => "Could not open the legacy MCP event stream.".to_owned(),
    })?;
    if !response.status().is_success()
        || !response
            .headers()
            .get("content-type")
            .and_then(|x| x.to_str().ok())
            .is_some_and(|mime| {
                mime.split(';')
                    .next()
                    .is_some_and(|value| value.trim().eq_ignore_ascii_case("text/event-stream"))
            })
    {
        return Err("The legacy MCP URL did not return a text/event-stream response.".to_owned());
    }
    let mut reader = BufReader::new(response.body_mut().as_reader());
    let mut kind = String::new();
    let mut data = Vec::new();
    for _ in 0..EVENT_COUNT * 8 {
        let Some(line) = bounded_line(&mut reader).map_err(|_| PROTOCOL_ERROR.to_owned())? else {
            break;
        };
        let line = line.trim_ascii_end();
        if line.is_empty() {
            if !data.is_empty() {
                let message = match kind.as_str() {
                    "endpoint" => Event::Endpoint(
                        String::from_utf8(std::mem::take(&mut data))
                            .map_err(|_| PROTOCOL_ERROR.to_owned())?,
                    ),
                    "" | "message" => Event::Message(
                        serde_json::from_slice(&data).map_err(|_| PROTOCOL_ERROR.to_owned())?,
                    ),
                    _ => {
                        data.clear();
                        kind.clear();
                        continue;
                    }
                };
                if channel.send(Ok(message)).is_err() {
                    return Ok(());
                }
            }
            kind.clear();
            data.clear();
        } else if let Some(value) = line.strip_prefix(b"event:") {
            kind = std::str::from_utf8(value.trim_ascii())
                .map_err(|_| PROTOCOL_ERROR.to_owned())?
                .to_owned();
        } else if let Some(part) = line.strip_prefix(b"data:") {
            let part = part.strip_prefix(b" ").unwrap_or(part);
            if data.len() + part.len() + 1 >= FRAME_BYTES {
                return Err(LIMIT.to_owned());
            }
            if !data.is_empty() {
                data.push(b'\n');
            }
            data.extend_from_slice(part);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forbids_cross_origin_endpoints_and_userinfo() {
        let base = Url::parse("https://mcp.example:443/sse").unwrap();
        assert!(endpoint_of(&base, "https://other.example/receive").is_err());
        assert!(endpoint_of(&base, "https://mcp.example:444/receive").is_err());
        assert!(endpoint_of(&base, "http://mcp.example/receive").is_err());
        assert!(endpoint_of(&base, "https://username@mcp.example/receive").is_err());
        assert_eq!(
            endpoint_of(&base, "/messages?session=real").unwrap().path(),
            "/messages"
        );
    }
}

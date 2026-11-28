//! `lynx-ide --agent-hook <harness> [event]`: what a harness runs for each hook event. It hands the
//! event to the running app over loopback, then prints the harness's answer, which is `{}` for most.
//! `lynx-ide --agent-gate <harness>` is the hook before a gated tool call: it prints the verdict, and
//! anything but an explicit allow is a deny.

use std::env;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::Path;
use std::time::Duration;

use lynx_pty_daemon::client::{Client, DIR_ENV};
use lynx_pty_daemon::message::{Message, Request};
use serde_json::{Value, json};

use super::harness::{HarnessId, harness_named};
use super::hook_events::EVENT_KEY;
use super::hook_hub::{GATE_PATH, GateVerdict, HOOK_PATH, SESSION_ENV, TOKEN_HEADER};
use super::hub_address::{self, HubAddress};

const FLAG: &str = "--agent-hook";
const GATE_FLAG: &str = "--agent-gate";
const TIMEOUT: Duration = Duration::from_secs(1);
/// A gate waits for the verdict, so it allows longer than an observed event; the hook's own timeout is longer still.
const GATE_TIMEOUT: Duration = Duration::from_secs(5);
/// A verdict is a short JSON line; anything longer is not one.
const MAX_ANSWER_BYTES: u64 = 16 * 1024;
/// The same limit the listener applies, so nothing larger is sent in the first place.
const MAX_PAYLOAD_BYTES: u64 = 1024 * 1024;

/// Runs the relay when the arguments ask for it and returns the exit code. None means the app
/// should start normally.
pub fn run_if_requested(arguments: &[String]) -> Option<i32> {
    let mode = arguments.get(1).map(String::as_str);
    if mode != Some(FLAG) && mode != Some(GATE_FLAG) {
        return None;
    }
    let mut raw = String::new();
    let _ = std::io::stdin()
        .lock()
        .take(MAX_PAYLOAD_BYTES)
        .read_to_string(&mut raw);
    let name = arguments.get(2).map_or("", String::as_str);
    if mode == Some(GATE_FLAG) {
        println!("{}", gate_output(gate_verdict(name, &raw)));
        return Some(0);
    }
    let event = arguments.get(3).map(String::as_str);
    if let (Some(_), Some(payload)) = (harness_named(name), relay_payload(&raw, event)) {
        relay(name, &payload);
    }
    // The harness reads stdout as the hook's answer. Lynx only watches, so it always carries on.
    println!("{{}}");
    Some(0)
}

/// Sends the event to the app when it is open. When it is not, the daemon that keeps the session
/// holds the event, and the app takes it when it opens.
fn relay(harness: &str, payload: &Value) {
    if Target::from_env().is_some_and(|target| forward(&target, harness, payload)) {
        return;
    }
    let (Ok(session), Some(folder)) = (env::var(SESSION_ENV), env::var_os(DIR_ENV)) else {
        return;
    };
    deliver_to_daemon(Path::new(&folder), &session, harness, payload);
}

/// Leaves the event with the daemon in `folder`. False when no daemon answers there.
pub fn deliver_to_daemon(folder: &Path, session: &str, harness: &str, payload: &Value) -> bool {
    let Ok(mut client) = Client::connect(folder) else {
        return false;
    };
    let request = Request::Event {
        session: session.to_owned(),
        harness: harness.to_owned(),
        payload: payload.to_string(),
    };
    if client.send(&request).is_err() {
        return false;
    }
    matches!(client.next(TIMEOUT), Some(Message::Ok))
}

/// The payload the app receives: the harness's JSON, with the event from the command's argument
/// filled in when the payload does not name it. Input that is neither JSON nor a named event is
/// dropped.
fn relay_payload(raw: &str, event: Option<&str>) -> Option<Value> {
    let mut payload = match serde_json::from_str::<Value>(raw) {
        Ok(value @ Value::Object(_)) => value,
        _ if event.is_some() => json!({}),
        _ => return None,
    };
    if let (Some(event), Some(object)) = (event, payload.as_object_mut())
        && !object.contains_key(EVENT_KEY)
    {
        object.insert(EVENT_KEY.to_owned(), json!(event));
    }
    Some(payload)
}

/// Where the relay posts: the session it runs in and the listener the app opened for it.
struct Target {
    session: String,
    address: HubAddress,
}

impl Target {
    /// None outside a Lynx session, or when the app did not open its listener.
    fn from_env() -> Option<Self> {
        Some(Self {
            session: env::var(SESSION_ENV).ok()?,
            address: hub_address::current()?,
        })
    }
}

/// Sends the event to the app, and returns whether the app took it. A hook must never break the
/// agent, so a failure is not reported: the caller falls back to the daemon.
fn forward(target: &Target, harness: &str, payload: &Value) -> bool {
    let body = json!({
        "sessionId": target.session,
        "harness": harness,
        "payload": payload,
    })
    .to_string();
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, target.address.port));
    let Ok(mut stream) = TcpStream::connect_timeout(&address, TIMEOUT) else {
        return false;
    };
    let _ = stream.set_write_timeout(Some(TIMEOUT));
    let request = format!(
        "POST {HOOK_PATH} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\n{TOKEN_HEADER}: {token}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}",
        token = target.address.token,
        length = body.len(),
    );
    if stream.write_all(request.as_bytes()).is_err() {
        return false;
    }
    let _ = stream.set_read_timeout(Some(TIMEOUT));
    let mut reply = [0u8; 16];
    let read = stream.read(&mut reply).unwrap_or(0);
    reply[..read].starts_with(b"HTTP/1.1 2")
}

/// The verdict on a gated call, or None when the app gives none. None is a deny, never an allow.
fn gate_verdict(name: &str, raw: &str) -> Option<GateVerdict> {
    if harness_named(name)? != HarnessId::Claude {
        return None;
    }
    let payload = relay_payload(raw, None)?;
    ask_gate(&Target::from_env()?, name, &payload)
}

/// Asks the app for the verdict on one call of the session the relay runs in.
fn ask_gate(target: &Target, harness: &str, payload: &Value) -> Option<GateVerdict> {
    let body = json!({
        "sessionId": target.session,
        "harness": harness,
        "payload": payload,
    })
    .to_string();
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, target.address.port));
    let mut stream = TcpStream::connect_timeout(&address, GATE_TIMEOUT).ok()?;
    let _ = stream.set_write_timeout(Some(GATE_TIMEOUT));
    let _ = stream.set_read_timeout(Some(GATE_TIMEOUT));
    let request = format!(
        "POST {GATE_PATH} HTTP/1.1\r\nHost: 127.0.0.1\r\n{TOKEN_HEADER}: {token}\r\nContent-Type: application/json\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}",
        token = target.address.token,
        length = body.len(),
    );
    stream.write_all(request.as_bytes()).ok()?;
    let mut answer = String::new();
    (&mut stream)
        .take(MAX_ANSWER_BYTES)
        .read_to_string(&mut answer)
        .ok()?;
    let (head, reply) = answer.split_once("\r\n\r\n")?;
    head.starts_with("HTTP/1.1 200")
        .then(|| verdict_of(reply))
        .flatten()
}

/// The verdict the app wrote. Only a boolean `allow` counts; anything else is no verdict.
fn verdict_of(reply: &str) -> Option<GateVerdict> {
    let reply: Value = serde_json::from_str(reply).ok()?;
    Some(GateVerdict {
        allow: reply.get("allow")?.as_bool()?,
        reason: reply
            .get("reason")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
    })
}

/// The answer the CLI reads on a gated call. Only an allow lets the call run.
fn gate_output(verdict: Option<GateVerdict>) -> Value {
    let (decision, reason) = match verdict {
        Some(GateVerdict {
            allow: true,
            reason,
        }) => ("allow", reason),
        Some(GateVerdict { reason, .. }) => ("deny", reason),
        None => (
            "deny",
            "Lynx's approval check is unavailable, so this call did not run.".to_owned(),
        ),
    };
    json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": decision,
            "permissionDecisionReason": reason,
        }
    })
}

#[cfg(test)]
mod gate_relay_tests {
    use std::sync::Arc;
    use std::sync::mpsc;

    use super::*;
    use crate::agents::hook_hub::{GateHandler, HookHub, PORT_ENV, TOKEN_ENV};

    /// Answers every call with the verdict it was given.
    struct Fixed(GateVerdict);

    impl GateHandler for Fixed {
        fn decide(&self, _session_id: &str, _payload: &Value) -> GateVerdict {
            self.0.clone()
        }
    }

    /// A hub with one open bot session that answers with `verdict`, and the target the relay uses there.
    fn hub_and_target(verdict: GateVerdict) -> (HookHub, Target) {
        let hub = HookHub::start();
        let (input, _inbox) = mpsc::channel();
        hub.register("bot:ada:t1", input);
        hub.set_gate_handler(Arc::new(Fixed(verdict)));
        let env = hub.session_env("bot:ada:t1");
        let value = |key: &str| {
            env.iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value.clone())
                .expect("the hub sets it")
        };
        let target = Target {
            session: "bot:ada:t1".to_owned(),
            address: HubAddress {
                port: value(PORT_ENV).parse().expect("a port"),
                token: value(TOKEN_ENV),
            },
        };
        (hub, target)
    }

    fn decision(output: &Value) -> &str {
        output["hookSpecificOutput"]["permissionDecision"]
            .as_str()
            .unwrap_or_default()
    }

    #[test]
    fn an_allow_from_the_app_is_an_allow_on_the_call() {
        let (_hub, target) = hub_and_target(GateVerdict::allow("read-only"));

        let verdict = ask_gate(
            &target,
            "claude",
            &json!({"tool_name": "mcp__crm__get_contact"}),
        );

        assert_eq!(verdict, Some(GateVerdict::allow("read-only")));
        let output = gate_output(verdict);
        assert_eq!(decision(&output), "allow");
        assert_eq!(output["hookSpecificOutput"]["hookEventName"], "PreToolUse");
    }

    #[test]
    fn a_deny_from_the_app_stays_a_deny_with_its_reason() {
        let (_hub, target) = hub_and_target(GateVerdict::deny("needs approval"));

        let output = gate_output(ask_gate(
            &target,
            "claude",
            &json!({"tool_name": "mcp__crm__send_email"}),
        ));

        assert_eq!(decision(&output), "deny");
        assert_eq!(
            output["hookSpecificOutput"]["permissionDecisionReason"],
            "needs approval"
        );
    }

    #[test]
    fn no_verdict_is_a_deny_for_a_wrong_token_or_a_session_the_app_does_not_know() {
        let (_hub, target) = hub_and_target(GateVerdict::allow("read-only"));
        let wrong_token = Target {
            session: target.session.clone(),
            address: HubAddress {
                port: target.address.port,
                token: "nope".to_owned(),
            },
        };
        let stranger = Target {
            session: "bot:ada:other".to_owned(),
            address: target.address.clone(),
        };

        assert_eq!(ask_gate(&wrong_token, "claude", &json!({})), None);
        assert_eq!(ask_gate(&stranger, "claude", &json!({})), None);
        assert_eq!(decision(&gate_output(None)), "deny");
    }

    #[test]
    fn a_reply_that_does_not_say_allow_in_so_many_words_is_no_verdict() {
        assert_eq!(
            verdict_of(r#"{"allow":true,"reason":"ok"}"#),
            Some(GateVerdict::allow("ok"))
        );
        for reply in [
            r#"{"allow":"true"}"#,
            r#"{"allow":1}"#,
            r#"{"reason":"ok"}"#,
            "not json",
            "",
        ] {
            assert_eq!(verdict_of(reply), None, "{reply}");
        }
    }

    #[test]
    fn only_claude_is_asked_and_an_unreadable_payload_gets_no_verdict() {
        assert_eq!(gate_verdict("codex", r#"{"tool_name":"mcp__x__y"}"#), None);
        assert_eq!(gate_verdict("claude", "not json"), None);
        assert_eq!(gate_verdict("claude", "[1,2]"), None);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;
    use crate::agents::agent_monitor::AgentInput;
    use crate::agents::harness::HarnessId;
    use crate::agents::hook_hub::{HookHub, PORT_ENV, TOKEN_ENV};

    /// The relay's request must be the one the listener reads: same path, token and envelope.
    #[test]
    fn a_relayed_event_reaches_the_session_it_came_from() {
        let hub = HookHub::start();
        let (input, inbox) = mpsc::channel();
        hub.register("s1", input);
        let env = hub.session_env("s1");
        let value = |key: &str| {
            env.iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value.clone())
                .expect("variable is set")
        };
        let target = Target {
            session: "s1".to_owned(),
            address: HubAddress {
                port: value(PORT_ENV).parse().expect("port"),
                token: value(TOKEN_ENV),
            },
        };

        assert!(forward(
            &target,
            "claude",
            &json!({ "hook_event_name": "UserPromptSubmit" }),
        ));

        match inbox.recv_timeout(Duration::from_secs(2)) {
            Ok(AgentInput::Hook { harness, payload }) => {
                assert_eq!(harness, HarnessId::Claude);
                assert_eq!(payload["hook_event_name"], "UserPromptSubmit");
            }
            _ => panic!("the relayed event did not arrive"),
        }
    }

    /// The app restarted under a running agent: the session still has the old port and token, and
    /// the file names the new hub.
    #[test]
    fn an_event_reaches_the_restarted_app_through_the_published_address() {
        let hub = HookHub::start();
        let (input, inbox) = mpsc::channel();
        hub.register("s1", input);
        let dir = tempfile::tempdir().expect("temp dir");
        let file = dir.path().join("hub.json");
        hub.publish_address(&file).expect("publish");
        let target = Target {
            session: "s1".to_owned(),
            address: hub_address::read(&file).expect("address"),
        };

        assert!(forward(
            &target,
            "claude",
            &json!({ "hook_event_name": "Stop" }),
        ));

        assert!(matches!(
            inbox.recv_timeout(Duration::from_secs(2)),
            Ok(AgentInput::Hook { .. })
        ));
    }

    #[test]
    fn a_failed_relay_is_silent() {
        // Nothing listens on port 1, so the connection is refused and the event is dropped.
        let target = Target {
            session: "s1".to_owned(),
            address: HubAddress {
                port: 1,
                token: "t".to_owned(),
            },
        };
        assert!(!forward(
            &target,
            "claude",
            &json!({ "hook_event_name": "Stop" }),
        ));
    }

    #[test]
    fn the_event_argument_names_a_payload_that_does_not_say_it() {
        let payload = relay_payload(r#"{"tool":"x"}"#, Some("preToolUse")).expect("payload");
        assert_eq!(payload[EVENT_KEY], "preToolUse");
        assert_eq!(payload["tool"], "x");
    }

    #[test]
    fn a_payload_that_names_its_own_event_keeps_it() {
        let payload =
            relay_payload(r#"{"hook_event_name":"Stop"}"#, Some("ignored")).expect("payload");
        assert_eq!(payload[EVENT_KEY], "Stop");
    }

    #[test]
    fn input_that_is_not_json_is_dropped_unless_an_event_names_it() {
        assert!(relay_payload("not json", None).is_none());
        let named = relay_payload("not json", Some("agentSpawn")).expect("payload");
        assert_eq!(named, json!({ EVENT_KEY: "agentSpawn" }));
    }
}

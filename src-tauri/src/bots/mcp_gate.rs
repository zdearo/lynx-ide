//! Decides the MCP calls of a bot's gated servers, and keeps the requests the person answers. A running turn
//! registers which servers the gate answers for, with each connection's identity and what needs approval in
//! it. A protected call without an approval is held as a request, shown in the conversation it came from. The
//! person's answer applies to that one request, in that conversation, once. Anything the gate cannot place is
//! a deny, so nothing reaches a protected server without a decision.
//!
//! The arguments of a held call are kept here, in memory, so the screen can show exactly what would run. They
//! are never logged, never written to a conversation, and never given back to a bot.

use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::agents::hook_hub::{GateHandler, GateVerdict};

use super::mcp_policy::Protection;

/// How long an approval holds, and how long a request waits for an answer.
const VALIDITY: Duration = Duration::from_secs(24 * 60 * 60);
/// Requests waiting for an answer, at most. Past it a call is still denied, and not kept.
const MAX_PENDING: usize = 64;

const NOT_A_GATED_TURN: &str = "Lynx has no approval check for this turn, so the call did not run.";
const NOT_A_GATED_SERVER: &str =
    "Lynx has no approval check for this server in this turn, so the call did not run.";
const NOT_AN_MCP_CALL: &str = "Lynx only checks MCP tool calls, so this call did not run.";
const NOT_AUTHORIZED: &str =
    "This tool is not authorized for this confidential source, so it did not run.";
const NO_ARGUMENTS: &str =
    "The call has no arguments field, so Lynx cannot check it, and it did not run.";
const TRUSTED_TOOL: &str = "The approval rules do not name this tool.";
const APPROVED: &str = "The person approved this exact call.";
const NEEDS_APPROVAL: &str = "This call needs the person's approval, so it did not run. Lynx has asked \
     them in this conversation. Do not retry it until they approve.";

/// A connection the gate answers for: its identity, where it goes, and what needs approval in it.
/// `authorized` is set only for a confidential source: the tools it lists are the only ones that may run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GatedServer {
    pub identity: String,
    pub target: String,
    pub protection: Protection,
    pub authorized: Option<BTreeSet<String>>,
}

/// One running turn: the servers the gate answers for, and whether the turn runs in protected mode.
#[derive(Debug, Clone, Default)]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the conversation and the grant screens call it in the next window"
    )
)]
struct Turn {
    servers: HashMap<String, GatedServer>,
    confidential: bool,
}

/// The identity of a connection: its name and its whole configuration, secrets included. Only the hash is
/// kept, so an approval stops matching when any part of the connection changes.
pub fn connection_identity(name: &str, entry: &Value) -> String {
    digest(&json!({ "name": name, "config": canonical(entry) }))
}

/// The short form of a connection's identity, for a person to compare with what they expect.
pub fn fingerprint(identity: &str) -> String {
    identity.chars().take(12).collect()
}

/// What the person answers to a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Approve,
    /// The caller dispatches the captured request directly. Leave no grant for a later retry.
    ApproveForDispatch,
    Reject,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum DecideError {
    /// No request with that id waits in this conversation: it was answered, it expired, or it belongs to
    /// another conversation. The same error for all three, so an id reveals nothing about another one.
    #[error("no approval request with that id is waiting in this conversation")]
    NotPending,
}

/// A held call the person can answer. Its arguments are the exact ones an approval would run.
#[derive(Clone)]
pub struct PendingApproval {
    /// Names the request: the conversation, the connection's identity, the tool and the exact arguments.
    pub id: String,
    /// The conversation the request waits in: a bot's thread, or the bot's channel label.
    pub session: String,
    pub server: String,
    pub target: String,
    pub identity: String,
    pub tool: String,
    pub arguments: Value,
    held_at: Instant,
}

impl fmt::Debug for PendingApproval {
    /// The arguments stay out, so a log line that formats a request cannot leak them.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PendingApproval")
            .field("id", &self.id)
            .field("session", &self.session)
            .field("server", &self.server)
            .field("tool", &self.tool)
            .finish_non_exhaustive()
    }
}

/// Told the session whose requests changed, once the change is made.
type ChangeListener = Arc<dyn Fn(&str) + Send + Sync>;

#[derive(Default)]
pub struct McpGate {
    /// The gated servers of each running turn, by session.
    turns: Mutex<HashMap<String, Turn>>,
    state: Mutex<State>,
    /// Told the session whose requests changed, once the change is made. Attached by the app.
    changes: OnceLock<ChangeListener>,
}

#[derive(Default)]
struct State {
    /// Requests waiting for an answer, by id.
    pending: HashMap<String, PendingApproval>,
    /// Approved calls, by id, with when each stops holding. Taking one spends it.
    approved: HashMap<String, Instant>,
}

impl State {
    fn prune(&mut self, now: Instant) {
        self.pending
            .retain(|_, request| now.duration_since(request.held_at) < VALIDITY);
        self.approved.retain(|_, until| now < *until);
    }
}

impl McpGate {
    /// Tells `listener` the session whose requests changed, so the screen reads them again.
    pub fn attach_changes(&self, listener: ChangeListener) {
        let _ = self.changes.set(listener);
    }

    fn changed(&self, session: &str) {
        if let Some(listener) = self.changes.get() {
            listener(session);
        }
    }

    /// Registers a turn's gated servers until the guard drops. A call from a session with no registered turn
    /// is denied, so a turn that ended cannot be answered for.
    pub fn open_turn(
        self: &Arc<Self>,
        session: &str,
        servers: HashMap<String, GatedServer>,
        confidential: bool,
    ) -> TurnGuard {
        self.turns
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(
                session.to_owned(),
                Turn {
                    servers,
                    confidential,
                },
            );
        TurnGuard {
            gate: Arc::clone(self),
            session: session.to_owned(),
        }
    }

    /// The requests a conversation is waiting on, oldest first.
    pub fn pending_for(&self, session: &str, now: Instant) -> Vec<PendingApproval> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.prune(now);
        let mut waiting: Vec<PendingApproval> = state
            .pending
            .values()
            .filter(|request| request.session == session)
            .cloned()
            .collect();
        waiting.sort_by_key(|request| request.held_at);
        waiting
    }

    /// Records the person's answer to one request. It applies only if the request waits in `session`. An
    /// approval is spent by the first run of that exact call; a rejection leaves the call denied.
    pub fn answer(
        &self,
        session: &str,
        id: &str,
        decision: Decision,
        now: Instant,
    ) -> Result<(), DecideError> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.prune(now);
        let waits_here = state
            .pending
            .get(id)
            .is_some_and(|request| request.session == session);
        if !waits_here {
            return Err(DecideError::NotPending);
        }
        state.pending.remove(id);
        if decision == Decision::Approve {
            state.approved.insert(id.to_owned(), now + VALIDITY);
        }
        drop(state);
        self.changed(session);
        Ok(())
    }

    /// Whether a running turn runs in protected mode. Set before the engine starts, and kept until the turn ends.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the conversation and the grant screens call it in the next window"
        )
    )]
    pub fn turn_is_confidential(&self, session: &str) -> bool {
        self.turns
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(session)
            .is_some_and(|turn| turn.confidential)
    }

    fn decide_at(&self, session: &str, payload: &Value, now: Instant) -> GateVerdict {
        match self.check(session, payload, now) {
            Ok(verdict) => verdict,
            Err(reason) => GateVerdict::deny(reason),
        }
    }

    fn check(
        &self,
        session: &str,
        payload: &Value,
        now: Instant,
    ) -> Result<GateVerdict, &'static str> {
        let name = payload
            .get("tool_name")
            .and_then(Value::as_str)
            .ok_or(NOT_AN_MCP_CALL)?;
        let (server, tool) = server_and_tool(name).ok_or(NOT_AN_MCP_CALL)?;
        let gated = {
            let turns = self.turns.lock().unwrap_or_else(PoisonError::into_inner);
            let turn = turns.get(session).ok_or(NOT_A_GATED_TURN)?;
            turn.servers
                .get(server)
                .cloned()
                .ok_or(NOT_A_GATED_SERVER)?
        };
        // A confidential source runs only what it lists. Checked before anything is held, so an unauthorized
        // call never waits for an answer it could not be given.
        if gated
            .authorized
            .as_ref()
            .is_some_and(|tools| !tools.contains(tool))
        {
            return Ok(GateVerdict::deny(NOT_AUTHORIZED));
        }
        if !gated.protection.covers(tool) {
            return Ok(GateVerdict::allow(TRUSTED_TOOL));
        }
        let input = payload.get("tool_input").ok_or(NO_ARGUMENTS)?;
        let id = call_key(session, &gated.identity, tool, input);

        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.prune(now);
        // Spending the approval is the same step as checking it, so two runs cannot both use it.
        if state.approved.remove(&id).is_some() {
            return Ok(GateVerdict::allow(APPROVED));
        }
        if state.pending.contains_key(&id) || state.pending.len() < MAX_PENDING {
            state
                .pending
                .entry(id.clone())
                .or_insert_with(|| PendingApproval {
                    id,
                    session: session.to_owned(),
                    server: server.to_owned(),
                    target: gated.target.clone(),
                    identity: gated.identity.clone(),
                    tool: tool.to_owned(),
                    arguments: input.clone(),
                    held_at: now,
                });
        }
        drop(state);
        self.changed(session);
        log::info!("an MCP call of a bot waits for the person's answer: {server}/{tool}");
        Ok(GateVerdict::deny(NEEDS_APPROVAL))
    }
}

impl GateHandler for McpGate {
    fn decide(&self, session_id: &str, payload: &Value) -> GateVerdict {
        self.decide_at(session_id, payload, Instant::now())
    }
}

/// Keeps a turn registered with the gate. Dropping it ends the turn: its later calls are denied.
pub struct TurnGuard {
    gate: Arc<McpGate>,
    session: String,
}

impl Drop for TurnGuard {
    fn drop(&mut self) {
        self.gate
            .turns
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.session);
    }
}

/// The server and the tool of an MCP call's name, `mcp__<server>__<tool>`.
fn server_and_tool(name: &str) -> Option<(&str, &str)> {
    if name == "Bash" {
        return Some(("lynx-actions", "Bash"));
    }
    let (server, tool) = name.strip_prefix("mcp__")?.split_once("__")?;
    (!server.is_empty() && !tool.is_empty()).then_some((server, tool))
}

/// The identity of one call: the conversation it is in, the connection it goes to, the tool, and the exact
/// arguments. A change to any of them is another call and needs its own answer.
fn call_key(session: &str, connection: &str, tool: &str, input: &Value) -> String {
    digest(&json!({
        "session": session,
        "connection": connection,
        "tool": tool,
        "input": canonical(input),
    }))
}

fn digest(value: &Value) -> String {
    Sha256::digest(value.to_string().as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The value with its keys sorted at every level, so the same value always has the same text.
fn canonical(value: &Value) -> Value {
    match value {
        Value::Object(fields) => {
            let mut sorted: Vec<(&String, &Value)> = fields.iter().collect();
            sorted.sort_by(|a, b| a.0.cmp(b.0));
            Value::Object(
                sorted
                    .into_iter()
                    .map(|(key, value)| (key.clone(), canonical(value)))
                    .collect(),
            )
        }
        Value::Array(items) => Value::Array(items.iter().map(canonical).collect()),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bots::conversation_key::SessionKey;

    const TURN: &str = "bot:ada:t1";

    fn entry() -> Value {
        json!({ "command": "crm-server", "args": ["--stdio"], "env": { "TOKEN": "a" } })
    }

    fn crm(entry: &Value) -> GatedServer {
        GatedServer {
            identity: connection_identity("crm", entry),
            target: "crm-server".to_owned(),
            protection: Protection::tools(&["send_email"]).expect("a rule"),
            authorized: None,
        }
    }

    /// A gate with one running turn of `ada`: `crm`, whose `send_email` needs an answer.
    fn gate_with_turn(entry: &Value) -> (Arc<McpGate>, TurnGuard) {
        let gate = Arc::new(McpGate::default());
        let turn = gate.open_turn(TURN, HashMap::from([("crm".to_owned(), crm(entry))]), false);
        (gate, turn)
    }

    fn call(tool: &str, input: Value) -> Value {
        json!({ "tool_name": tool, "tool_input": input })
    }

    fn waiting(gate: &McpGate, session: &str) -> Vec<PendingApproval> {
        gate.pending_for(session, Instant::now())
    }

    #[test]
    fn a_call_the_rules_do_not_name_runs_without_an_answer() {
        let (gate, _turn) = gate_with_turn(&entry());

        let verdict = gate.decide_at(
            TURN,
            &call("mcp__crm__get_contact", json!({"id": 7})),
            Instant::now(),
        );

        assert_eq!(verdict, GateVerdict::allow(TRUSTED_TOOL));
        assert!(waiting(&gate, TURN).is_empty());
    }

    #[test]
    fn a_named_call_waits_for_an_answer_and_the_answer_is_spent_by_one_run() {
        let (gate, _turn) = gate_with_turn(&entry());
        let now = Instant::now();
        let send = call(
            "mcp__crm__send_email",
            json!({ "to": "ana@example.com", "body": "oi" }),
        );

        assert_eq!(
            gate.decide_at(TURN, &send, now),
            GateVerdict::deny(NEEDS_APPROVAL)
        );
        let shown = waiting(&gate, TURN);
        assert_eq!(shown.len(), 1);
        assert_eq!(
            shown[0].arguments,
            json!({ "to": "ana@example.com", "body": "oi" })
        );
        assert!(
            gate.answer(TURN, &shown[0].id, Decision::Approve, now)
                .is_ok()
        );

        assert_eq!(
            gate.decide_at(TURN, &send, now),
            GateVerdict::allow(APPROVED)
        );
        assert_eq!(
            gate.decide_at(TURN, &send, now),
            GateVerdict::deny(NEEDS_APPROVAL),
            "a second run of the same call is asked again"
        );
    }

    #[test]
    fn a_person_answers_only_a_request_waiting_in_their_own_conversation() {
        let (gate, _turn) = gate_with_turn(&entry());
        let now = Instant::now();
        gate.decide_at(
            TURN,
            &call("mcp__crm__send_email", json!({ "to": "ana" })),
            now,
        );
        let id = waiting(&gate, TURN)[0].id.clone();

        let other_thread = SessionKey::of("ada", "t2").to_string();
        let other_bot = SessionKey::of("bia", "t1").to_string();
        let channel = SessionKey::of("ada", "ch-dev").to_string();
        for session in [other_thread.as_str(), other_bot.as_str(), channel.as_str()] {
            assert_eq!(
                gate.answer(session, &id, Decision::Approve, now),
                Err(DecideError::NotPending),
                "{session}"
            );
        }
        assert_eq!(
            waiting(&gate, TURN).len(),
            1,
            "the request is still waiting"
        );
        assert_eq!(
            gate.answer(TURN, "not-a-request", Decision::Approve, now),
            Err(DecideError::NotPending)
        );
    }

    #[test]
    fn an_answer_is_given_once() {
        let (gate, _turn) = gate_with_turn(&entry());
        let now = Instant::now();
        gate.decide_at(
            TURN,
            &call("mcp__crm__send_email", json!({ "to": "ana" })),
            now,
        );
        let id = waiting(&gate, TURN)[0].id.clone();
        assert!(gate.answer(TURN, &id, Decision::Approve, now).is_ok());

        assert_eq!(
            gate.answer(TURN, &id, Decision::Reject, now),
            Err(DecideError::NotPending)
        );
    }

    #[test]
    fn a_rejected_call_stays_denied_and_is_asked_again_as_the_same_request() {
        let (gate, _turn) = gate_with_turn(&entry());
        let now = Instant::now();
        let send = call("mcp__crm__send_email", json!({ "to": "ana" }));
        gate.decide_at(TURN, &send, now);
        let id = waiting(&gate, TURN)[0].id.clone();

        assert!(gate.answer(TURN, &id, Decision::Reject, now).is_ok());
        assert!(waiting(&gate, TURN).is_empty());
        assert_eq!(
            gate.decide_at(TURN, &send, now),
            GateVerdict::deny(NEEDS_APPROVAL)
        );
        let again = waiting(&gate, TURN);
        assert_eq!(again.len(), 1);
        assert_eq!(again[0].id, id, "the same call is the same request");
    }

    #[test]
    fn changed_arguments_or_a_changed_connection_need_their_own_answer() {
        let (gate, turn) = gate_with_turn(&entry());
        let now = Instant::now();
        let shown = call("mcp__crm__send_email", json!({ "to": "ana@example.com" }));
        gate.decide_at(TURN, &shown, now);
        let id = waiting(&gate, TURN)[0].id.clone();
        assert!(gate.answer(TURN, &id, Decision::Approve, now).is_ok());

        let changed_arguments = call("mcp__crm__send_email", json!({ "to": "bia@example.com" }));
        assert!(!gate.decide_at(TURN, &changed_arguments, now).allow);
        assert_ne!(waiting(&gate, TURN)[0].id, id);
        drop(turn);

        let _changed_connection = gate.open_turn(
            TURN,
            HashMap::from([(
                "crm".to_owned(),
                GatedServer {
                    identity: connection_identity(
                        "crm",
                        &json!({ "command": "crm-server", "args": ["--stdio", "--other"], "env": { "TOKEN": "a" } }),
                    ),
                    target: "crm-server".to_owned(),
                    protection: Protection::tools(&["send_email"]).expect("a rule"),
                    authorized: None,
                },
            )]),
            false,
        );
        assert!(
            !gate.decide_at(TURN, &shown, now).allow,
            "the approval was for the old connection"
        );
    }

    #[test]
    fn every_part_of_the_connection_is_part_of_its_identity() {
        let base = connection_identity("crm", &entry());

        assert_ne!(base, connection_identity("other", &entry()));
        assert_ne!(
            base,
            connection_identity(
                "crm",
                &json!({ "command": "crm-server", "args": ["--stdio"], "env": { "TOKEN": "b" } })
            )
        );
        assert_ne!(
            base,
            connection_identity(
                "crm",
                &json!({ "command": "crm-server", "args": ["--stdio"], "env": { "TOKEN": "a" }, "type": "http" })
            )
        );
        assert_eq!(base, connection_identity("crm", &entry()));
        assert_eq!(fingerprint(&base).len(), 12);
    }

    #[test]
    fn an_approval_that_has_expired_does_not_run_the_call() {
        let (gate, _turn) = gate_with_turn(&entry());
        let now = Instant::now();
        let send = call("mcp__crm__send_email", json!({ "to": "ana" }));
        gate.decide_at(TURN, &send, now);
        let id = waiting(&gate, TURN)[0].id.clone();
        assert!(gate.answer(TURN, &id, Decision::Approve, now).is_ok());

        let later = now + VALIDITY + Duration::from_secs(1);

        assert_eq!(
            gate.decide_at(TURN, &send, later),
            GateVerdict::deny(NEEDS_APPROVAL)
        );
        assert_eq!(
            waiting(&gate, TURN).len(),
            1,
            "the call is asked again, as a new request"
        );
    }

    #[test]
    fn a_request_nobody_answered_in_time_cannot_be_answered_any_more() {
        let (gate, _turn) = gate_with_turn(&entry());
        let now = Instant::now();
        gate.decide_at(
            TURN,
            &call("mcp__crm__send_email", json!({ "to": "ana" })),
            now,
        );
        let id = waiting(&gate, TURN)[0].id.clone();

        let later = now + VALIDITY + Duration::from_secs(1);

        assert_eq!(
            gate.answer(TURN, &id, Decision::Approve, later),
            Err(DecideError::NotPending)
        );
    }

    #[test]
    fn a_waiting_request_is_not_listed_after_it_expires() {
        let (gate, _turn) = gate_with_turn(&entry());
        let now = Instant::now();
        gate.decide_at(
            TURN,
            &call("mcp__crm__send_email", json!({ "to": "ana" })),
            now,
        );

        assert_eq!(gate.pending_for(TURN, now).len(), 1);
        assert!(
            gate.pending_for(TURN, now + VALIDITY + Duration::from_secs(1))
                .is_empty()
        );
    }

    #[test]
    fn a_call_outside_a_running_turn_or_to_a_server_not_gated_in_it_is_denied_and_not_held() {
        let (gate, _turn) = gate_with_turn(&entry());
        let now = Instant::now();
        let send = call("mcp__crm__send_email", json!({ "to": "ana@example.com" }));

        for session in ["agent-1", "bot:ghost:t1", "bot:ada:t9"] {
            assert!(!gate.decide_at(session, &send, now).allow, "{session}");
        }
        assert!(
            !gate
                .decide_at(TURN, &call("mcp__other__send_email", json!({})), now)
                .allow
        );
        assert!(
            waiting(&gate, TURN).is_empty(),
            "a call the gate does not own is not even held"
        );
    }

    #[test]
    fn a_call_after_its_turn_ended_is_denied() {
        let (gate, turn) = gate_with_turn(&entry());
        drop(turn);

        assert!(
            !gate
                .decide_at(
                    TURN,
                    &call("mcp__crm__send_email", json!({})),
                    Instant::now()
                )
                .allow
        );
    }

    #[test]
    fn a_payload_without_a_tool_name_or_arguments_is_denied() {
        let (gate, _turn) = gate_with_turn(&entry());
        let now = Instant::now();

        for payload in [
            json!({}),
            json!({ "tool_name": "Bash", "tool_input": {} }),
            json!({ "tool_name": "mcp__crm__send_email" }),
            json!({ "tool_name": 3, "tool_input": {} }),
        ] {
            assert!(!gate.decide_at(TURN, &payload, now).allow, "{payload}");
        }
    }

    #[test]
    fn the_same_arguments_in_another_key_order_are_the_same_request() {
        let one = call_key(
            TURN,
            "c",
            "send_email",
            &json!({ "to": "a", "body": { "x": 1, "y": [2, { "p": 1, "q": 2 }] } }),
        );
        let other = call_key(
            TURN,
            "c",
            "send_email",
            &json!({ "body": { "y": [2, { "q": 2, "p": 1 }], "x": 1 }, "to": "a" }),
        );

        assert_eq!(one, other);
        assert_ne!(
            one,
            call_key("bot:ada:t2", "c", "send_email", &json!({ "to": "a" }))
        );
    }

    #[test]
    fn a_waiting_request_never_shows_its_arguments_in_a_log_line() {
        let (gate, _turn) = gate_with_turn(&entry());
        gate.decide_at(
            TURN,
            &call("mcp__crm__send_email", json!({ "to": "ana@example.com" })),
            Instant::now(),
        );
        let request = waiting(&gate, TURN)[0].clone();

        let formatted = format!("{request:?}");

        assert!(!formatted.contains("ana@example.com"), "{formatted}");
        assert!(formatted.contains("send_email"));
        assert_eq!(
            request.arguments,
            json!({ "to": "ana@example.com" }),
            "the screen still has them"
        );
    }

    #[test]
    fn a_full_list_of_waiting_requests_still_denies_the_next_call_and_keeps_none_of_it() {
        let (gate, _turn) = gate_with_turn(&entry());
        let now = Instant::now();
        for index in 0..MAX_PENDING {
            gate.decide_at(
                TURN,
                &call("mcp__crm__send_email", json!({ "n": index })),
                now,
            );
        }

        assert!(
            !gate
                .decide_at(
                    TURN,
                    &call("mcp__crm__send_email", json!({ "n": "extra" })),
                    now
                )
                .allow
        );
        assert_eq!(waiting(&gate, TURN).len(), MAX_PENDING);
    }

    /// A gate with one running confidential turn of `ada`. Its `crm` server lists `get_contact` and
    /// `send_email`; `dump_all` is not listed. `send_email` waits for an answer only when `needs_answer` is set.
    fn confidential_gate(needs_answer: bool) -> (Arc<McpGate>, TurnGuard) {
        let gate = Arc::new(McpGate::default());
        let protection = if needs_answer {
            Protection::tools(&["send_email"]).expect("a rule")
        } else {
            Protection::Trusted
        };
        let server = GatedServer {
            identity: connection_identity("crm", &entry()),
            target: "crm-server".to_owned(),
            protection,
            authorized: Some(BTreeSet::from([
                "get_contact".to_owned(),
                "send_email".to_owned(),
            ])),
        };
        let turn = gate.open_turn(TURN, HashMap::from([("crm".to_owned(), server)]), true);
        (gate, turn)
    }

    #[test]
    fn a_confidential_source_runs_only_the_tools_it_lists_and_asks_nobody_about_the_rest() {
        let (gate, _turn) = confidential_gate(true);
        let now = Instant::now();

        assert_eq!(
            gate.decide_at(TURN, &call("mcp__crm__dump_all", json!({})), now),
            GateVerdict::deny(NOT_AUTHORIZED)
        );
        assert!(
            waiting(&gate, TURN).is_empty(),
            "an unlisted call is refused, not held for an answer"
        );
        assert_eq!(
            gate.decide_at(
                TURN,
                &call("mcp__crm__get_contact", json!({ "id": 7 })),
                now
            ),
            GateVerdict::allow(TRUSTED_TOOL)
        );
    }

    #[test]
    fn a_listed_tool_that_needs_an_answer_is_held_and_runs_once_when_approved() {
        let (gate, _turn) = confidential_gate(true);
        let now = Instant::now();
        let send = call("mcp__crm__send_email", json!({ "to": "ana@example.com" }));
        gate.decide_at(TURN, &send, now);
        let id = waiting(&gate, TURN)[0].id.clone();
        assert!(gate.answer(TURN, &id, Decision::Approve, now).is_ok());

        assert_eq!(
            gate.decide_at(TURN, &send, now),
            GateVerdict::allow(APPROVED)
        );
        assert_eq!(
            gate.decide_at(TURN, &send, now),
            GateVerdict::deny(NEEDS_APPROVAL)
        );
    }

    #[test]
    fn a_turn_is_confidential_only_while_it_runs() {
        let gate = Arc::new(McpGate::default());
        let turn = gate.open_turn(TURN, HashMap::new(), true);
        let ordinary = gate.open_turn("bot:ada:t2", HashMap::new(), false);

        assert!(gate.turn_is_confidential(TURN));
        assert!(!gate.turn_is_confidential("bot:ada:t2"));
        drop(turn);
        assert!(
            !gate.turn_is_confidential(TURN),
            "the mark ends with the turn"
        );
        drop(ordinary);
    }

    #[test]
    fn parallel_calls_waiting_for_one_answer_make_one_request() {
        let (gate, _turn) = confidential_gate(true);
        let send = call("mcp__crm__send_email", json!({ "to": "ana@example.com" }));

        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| gate.decide_at(TURN, &send, Instant::now()));
            }
        });

        assert_eq!(
            waiting(&gate, TURN).len(),
            1,
            "the same call in parallel is one request"
        );
    }

    #[test]
    fn parallel_calls_of_one_approved_request_run_it_exactly_once() {
        let (gate, _turn) = confidential_gate(true);
        let send = call("mcp__crm__send_email", json!({ "to": "ana@example.com" }));
        gate.decide_at(TURN, &send, Instant::now());
        let id = waiting(&gate, TURN)[0].id.clone();
        assert!(
            gate.answer(TURN, &id, Decision::Approve, Instant::now())
                .is_ok()
        );

        let allowed = std::thread::scope(|scope| {
            let runs: Vec<_> = (0..8)
                .map(|_| scope.spawn(|| gate.decide_at(TURN, &send, Instant::now()).allow))
                .collect();
            runs.into_iter()
                .map(|run| run.join().expect("the call finished"))
                .filter(|allow| *allow)
                .count()
        });

        assert_eq!(
            allowed, 1,
            "one approval is spent by one run, however many calls race for it"
        );
    }
}

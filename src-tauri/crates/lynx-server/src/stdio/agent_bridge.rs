use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, PoisonError, mpsc};
use std::time::Duration;

use lynx_core::agents::harness::{harness_name, harness_named};
use lynx_core::agents::hook_hub::{HookHub, HookReport, ToolHandler};
use lynx_core::agents::hook_relay::deliver_to_daemon;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{Output, send_event};
use crate::protocol::ServerEvent;
use crate::terminal_daemon;

const HOOK_QUEUE: usize = 32;
// Leave time for the relay to fall back to the daemon before its HTTP timeout.
const HOOK_WAIT: Duration = Duration::from_millis(200);

#[derive(Default)]
struct HookState {
    reports: VecDeque<HookReport>,
    closed: bool,
    lagged: bool,
}

#[derive(Default)]
struct HookQueue {
    state: Mutex<HookState>,
    space: Condvar,
}

impl HookQueue {
    fn push(&self, report: HookReport, timeout: Duration) -> bool {
        let Ok(state) = self.state.lock() else {
            return false;
        };
        let Ok((mut state, _)) = self.space.wait_timeout_while(state, timeout, |state| {
            !state.closed && !state.lagged && state.reports.len() == HOOK_QUEUE
        }) else {
            return false;
        };
        if state.closed || state.lagged {
            return false;
        }
        if state.reports.len() == HOOK_QUEUE {
            state.lagged = true;
            self.space.notify_all();
            return false;
        }
        state.reports.push_back(report);
        true
    }
}

fn save_hook(session: &str, report: &HookReport) -> bool {
    deliver_to_daemon(
        &terminal_daemon::dir(),
        session,
        harness_name(report.harness),
        &report.payload,
    )
}

fn forward_hook(output: &Mutex<Output>, channel: u32, session: &str, report: HookReport) -> bool {
    send_event(
        output,
        channel,
        ServerEvent::AgentHook {
            session: session.to_owned(),
            report,
        },
    )
}

#[derive(Default)]
struct Routes {
    terminals: HashMap<String, u32>,
    pending: HashMap<Uuid, (u32, mpsc::Sender<Value>)>,
}

/// Only a session attached on this connection may send a request to the desktop.
pub(super) struct AgentBridge {
    pub hub: HookHub,
    routes: Arc<Mutex<Routes>>,
}

impl AgentBridge {
    pub(super) fn new(home: &Path, output: &Arc<Mutex<Output>>) -> Self {
        let hub = HookHub::start(home);
        let routes = Arc::new(Mutex::new(Routes::default()));
        hub.set_tool_handler(Arc::new(Tools {
            routes: Arc::clone(&routes),
            output: Arc::clone(output),
        }));
        Self { hub, routes }
    }

    pub(super) fn attach(&self, channel: u32, session: &str) -> Attachment<'_> {
        let mut routes = self.routes.lock().unwrap_or_else(PoisonError::into_inner);
        routes.terminals.insert(session.to_owned(), channel);
        let hooks = Arc::new(HookQueue::default());
        let queue = Arc::clone(&hooks);
        self.hub.register_sink(
            session,
            Arc::new(move |report| queue.push(report, HOOK_WAIT)),
        );
        Attachment {
            channel,
            session: session.to_owned(),
            bridge: self,
            hooks,
        }
    }

    pub(super) fn reply(&self, channel: u32, id: Uuid, result: Value) {
        let mut routes = self.routes.lock().unwrap_or_else(PoisonError::into_inner);
        if routes
            .pending
            .get(&id)
            .is_some_and(|(owner, _)| *owner == channel)
            && let Some((_, sender)) = routes.pending.remove(&id)
        {
            let _ = sender.send(result);
        }
    }
}

pub(super) struct Attachment<'a> {
    channel: u32,
    session: String,
    bridge: &'a AgentBridge,
    hooks: Arc<HookQueue>,
}

impl Attachment<'_> {
    pub(super) fn forward_hooks(&self, output: &Mutex<Output>) -> bool {
        for _ in 0..HOOK_QUEUE {
            let report = {
                let Ok(mut state) = self.hooks.state.lock() else {
                    return false;
                };
                if state.lagged {
                    return false;
                }
                let Some(report) = state.reports.pop_front() else {
                    return true;
                };
                self.hooks.space.notify_one();
                report
            };
            if !forward_hook(output, self.channel, &self.session, report.clone()) {
                let mut state = self
                    .hooks
                    .state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                state.reports.push_front(report);
                return false;
            }
        }
        true
    }
}

impl Drop for Attachment<'_> {
    fn drop(&mut self) {
        {
            let mut routes = self
                .bridge
                .routes
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            routes
                .pending
                .retain(|_, (owner, _)| *owner != self.channel);
            if routes.terminals.get(&self.session) == Some(&self.channel) {
                routes.terminals.remove(&self.session);
                self.bridge.hub.unregister(&self.session);
            }
        }
        let reports = {
            let mut state = self
                .hooks
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            state.closed = true;
            self.hooks.space.notify_all();
            std::mem::take(&mut state.reports)
        };
        // The relay already received an answer for these reports.
        for report in reports {
            if !save_hook(&self.session, &report) {
                eprintln!("Could not return a pending hook to the terminal daemon");
            }
        }
    }
}

struct Tools {
    routes: Arc<Mutex<Routes>>,
    output: Arc<Mutex<Output>>,
}

impl ToolHandler for Tools {
    fn call(&self, session: &str, _agent: &str, tool: &str, arguments: Value) -> Value {
        match self.forward(session, tool, arguments) {
            Some(result) => result,
            None => json!({
                "isError": true,
                "content": [{"type": "text", "text": "The Lynx desktop did not answer. Check the connection."}]
            }),
        }
    }
}

impl Tools {
    fn forward(&self, session: &str, tool: &str, arguments: Value) -> Option<Value> {
        let id = Uuid::new_v4();
        let (sender, receiver) = mpsc::channel();
        let channel = {
            let mut routes = self.routes.lock().ok()?;
            let channel = *routes.terminals.get(session)?;
            routes.pending.insert(id, (channel, sender));
            channel
        };
        let sent = send_event(
            &self.output,
            channel,
            ServerEvent::AgentTool {
                session: session.to_owned(),
                id,
                tool: tool.to_owned(),
                arguments,
            },
        );
        let result = if sent {
            receiver.recv_timeout(Duration::from_secs(570)).ok()
        } else {
            None
        };
        self.routes.lock().ok()?.pending.remove(&id);
        result
    }
}

pub(super) fn replay_hooks(
    client: &mut lynx_pty_daemon::client::Client,
    session: &str,
    output: &Mutex<Output>,
    channel: u32,
) -> bool {
    use lynx_pty_daemon::message::{Message, Request};

    if client
        .send(&Request::Take {
            session: session.to_owned(),
        })
        .is_err()
    {
        return false;
    }
    match client.next(Duration::from_secs(2)) {
        Some(Message::Events { events }) => {
            forward_replayed_hooks(events, output, channel, session)
        }
        _ => true,
    }
}

pub(super) fn forward_replayed_hooks(
    events: Vec<lynx_pty_daemon::message::PendingEvent>,
    output: &Mutex<Output>,
    channel: u32,
    session: &str,
) -> bool {
    let mut delivered = true;
    for event in events {
        if let (Some(harness), Ok(payload)) = (
            harness_named(&event.harness),
            serde_json::from_str(&event.payload),
        ) {
            let report = HookReport { harness, payload };
            if delivered && forward_hook(output, channel, session, report.clone()) {
                continue;
            }
            delivered = false;
            if !save_hook(session, &report) {
                eprintln!("Could not return a replayed hook to the terminal daemon");
            }
        }
    }
    delivered
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::agents::harness::HarnessId;

    #[test]
    fn full_hook_queue_preserves_accepted_reports_and_rejects_new_reports_for_replay() {
        let queue = HookQueue::default();
        let hook = |seq| HookReport {
            harness: HarnessId::Codex,
            payload: json!(seq),
        };
        for seq in 0..HOOK_QUEUE {
            assert!(queue.push(hook(seq), Duration::ZERO));
        }
        assert!(!queue.push(hook(HOOK_QUEUE), Duration::ZERO));
        let state = queue.state.lock().unwrap();
        assert!(state.lagged);
        assert_eq!(
            state
                .reports
                .iter()
                .map(|report| &report.payload)
                .cloned()
                .collect::<Vec<_>>(),
            (0..HOOK_QUEUE).map(|seq| json!(seq)).collect::<Vec<_>>()
        );
    }
}

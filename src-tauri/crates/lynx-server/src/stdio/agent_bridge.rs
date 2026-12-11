use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::Duration;

use lynx_core::agents::hook_hub::{HookHub, HookReport, ToolHandler};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{Output, send_event};
use crate::protocol::ServerEvent;

const HOOK_QUEUE: usize = 32;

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
        let (sender, hooks) = mpsc::sync_channel(HOOK_QUEUE);
        self.hub.register_sink(
            session,
            Arc::new(move |report| sender.try_send(report).is_ok()),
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
    hooks: mpsc::Receiver<HookReport>,
}

impl Attachment<'_> {
    pub(super) fn forward_hooks(&self, output: &Mutex<Output>) -> bool {
        self.hooks.try_iter().take(HOOK_QUEUE).all(|report| {
            send_event(
                output,
                self.channel,
                ServerEvent::AgentHook {
                    session: self.session.clone(),
                    report,
                },
            )
        })
    }
}

impl Drop for Attachment<'_> {
    fn drop(&mut self) {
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
) {
    use lynx_core::agents::harness::harness_named;
    use lynx_pty_daemon::message::{Message, Request};

    if client
        .send(&Request::Take {
            session: session.to_owned(),
        })
        .is_ok()
        && let Some(Message::Events { events }) = client.next(Duration::from_secs(2))
    {
        for event in events {
            if let (Some(harness), Ok(payload)) = (
                harness_named(&event.harness),
                serde_json::from_str(&event.payload),
            ) {
                send_event(
                    output,
                    channel,
                    ServerEvent::AgentHook {
                        session: session.to_owned(),
                        report: HookReport { harness, payload },
                    },
                );
            }
        }
    }
}

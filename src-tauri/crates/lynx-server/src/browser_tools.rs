//! The one way an agent on this host reaches the `browser_*` tools, whatever runs the agent: the
//! host's browser process passes the call to the desktop attached to it, which owns the tools.
//! Their definitions are `lynx_core::agents::agent_tool_definitions`.

use std::io::BufReader;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use lynx_browser_protocol::remote::{ClientMessage, DaemonMessage, HostTool};
use serde_json::Value;

use crate::browser_daemon::{self, NO_DESKTOP, refusal};
use crate::protocol::{self, Frame, Message, ServerEvent};

/// The longest wait one of the tools has, and some.
const TOOL_WAIT: Duration = Duration::from_secs(570);

/// Runs one tool and returns its MCP `tools/call` result. Blocks while the tool works.
pub fn call(tool: HostTool) -> Value {
    call_at(&browser_daemon::dir(), tool)
}

fn call_at(dir: &Path, tool: HostTool) -> Value {
    // No browser process means no desktop attached to one, so none is started here.
    let Ok(stream) = UnixStream::connect(dir.join(browser_daemon::SOCKET)) else {
        return refusal(NO_DESKTOP);
    };
    ask(stream, tool).unwrap_or_else(|| refusal(NO_DESKTOP))
}

fn ask(mut stream: UnixStream, tool: HostTool) -> Option<Value> {
    stream.set_read_timeout(Some(TOOL_WAIT)).ok()?;
    let frame = Frame {
        channel: 1,
        seq: 0,
        ack: 0,
        body: Message::Browser(Box::new(ClientMessage::Tool(Box::new(tool)))),
    };
    protocol::write(&mut stream, &frame).ok()?;
    let mut input = BufReader::new(stream);
    while let Ok(Some(frame)) = protocol::read(&mut input) {
        if let Message::Event(ServerEvent::Browser(message)) = frame.body
            && let DaemonMessage::ToolDone { result } = *message
        {
            return Some(result);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use std::thread;

    use serde_json::json;

    use super::*;

    fn snapshot() -> HostTool {
        HostTool {
            worktree: "/repo".to_owned(),
            session: "s".to_owned(),
            agent: "claude".to_owned(),
            name: "browser_snapshot".to_owned(),
            arguments: json!({}),
        }
    }

    fn say(stream: &mut UnixStream, message: ClientMessage) {
        let frame = Frame {
            channel: 1,
            seq: 0,
            ack: 0,
            body: Message::Browser(Box::new(message)),
        };
        protocol::write(stream, &frame).expect("write");
    }

    #[test]
    fn a_tool_goes_to_the_attached_desktop_and_is_refused_without_one() {
        let home = tempfile::tempdir().expect("folder");
        let dir = home.path().join("browser");
        assert_eq!(call_at(&dir, snapshot()), refusal(NO_DESKTOP));

        let served = dir.clone();
        thread::spawn(move || browser_daemon::serve(&served));
        let socket = dir.join(browser_daemon::SOCKET);
        let mut desktop = loop {
            match UnixStream::connect(&socket) {
                Ok(stream) => break stream,
                Err(_) => thread::sleep(Duration::from_millis(10)),
            }
        };
        assert_eq!(call_at(&dir, snapshot()), refusal(NO_DESKTOP));

        say(&mut desktop, ClientMessage::Desktop);
        // The desktop's own messages are read in order, so this reply means `Desktop` was heard.
        say(
            &mut desktop,
            ClientMessage::PrepareDownload {
                request: 1,
                owner: "?".to_owned(),
                file_name: "a".to_owned(),
            },
        );
        let mut input = BufReader::new(desktop.try_clone().expect("clone"));
        let mut next = move || loop {
            let frame = protocol::read(&mut input).expect("read").expect("open");
            let Message::Event(ServerEvent::Browser(message)) = frame.body else {
                continue;
            };
            if !matches!(*message, DaemonMessage::Status { .. }) {
                break *message;
            }
        };
        assert!(matches!(next(), DaemonMessage::DownloadPlace { .. }));

        let asked = dir.clone();
        let asking = thread::spawn(move || call_at(&asked, snapshot()));
        let DaemonMessage::Tool { request, tool } = next() else {
            panic!("expected the tool");
        };
        assert_eq!(tool.worktree, "/repo");
        let result = json!({ "content": [] });
        say(
            &mut desktop,
            ClientMessage::ToolResult {
                request,
                result: result.clone(),
            },
        );
        assert_eq!(asking.join().expect("caller"), result);
    }
}

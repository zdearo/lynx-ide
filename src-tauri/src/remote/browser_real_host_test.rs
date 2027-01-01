//! Opt-in: the browser of a real SSH host, driven through the desktop's own service.
//! `LYNX_REMOTE_REAL_HOST=<alias> cargo test real_host_browser -- --ignored --nocapture`, on a host
//! with the engine in `~/.lynx-server/engine/current` and `python3`.

use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lynx_browser_protocol::message::{EditCommand, PageCommand, PageId};
use serde_json::{Value, json};

use super::hosts::RemoteHost;
use super::server_connection::ConnectionStatus;
use super::{server_fixture, ssh};
use crate::agents::hook_hub::ToolHandler;
use crate::browser::BrowserState;
use crate::browser::engine_link::{RemoteEngine, RemoteEngines};
use crate::browser::{
    AgentBrowser, AgentBrowserAccess, AgentBrowserActivity, AgentBrowserPolicy, BrowserEvents,
    BrowserService, Caller, Frame, FrameSink,
};
use crate::browser::{PageOwner, SessionOwners};

struct Allow;
impl AgentBrowserPolicy for Allow {
    fn access(&self) -> AgentBrowserAccess {
        AgentBrowserAccess::Full
    }
    fn allowed_sites(&self) -> Vec<String> {
        Vec::new()
    }
    fn upload_allowed(&self) -> bool {
        true
    }
    fn download_allowed(&self) -> bool {
        true
    }
}

struct Quiet;
impl AgentBrowserActivity for Quiet {
    fn used(&self, _agent: &str, _page: PageId, _tool: &str, _summary: &str) {}
}

const KEY: &str = "lynx-ssh://real-browser";
const PATH: &str = "/tmp/lynx-test-browser";

#[derive(Default)]
struct Desk {
    clipboard: Mutex<String>,
    frames: AtomicUsize,
    last: Mutex<(u32, u32, usize)>,
}

struct Events(Arc<Desk>);
impl BrowserEvents for Events {
    fn state_changed(&self, _state: &BrowserState) {}
    fn clipboard_read(&self) -> Option<String> {
        Some(self.0.clipboard.lock().unwrap().clone())
    }
    fn clipboard_write(&self, text: String) {
        *self.0.clipboard.lock().unwrap() = text;
    }
}

struct Sink(Arc<Desk>);
impl FrameSink for Sink {
    fn frame(&self, _page: PageId, frame: Frame) {
        self.0.frames.fetch_add(1, Ordering::Relaxed);
        let painted = frame
            .pixels
            .chunks(4)
            .filter(|pixel| *pixel != [0, 0, 0, 0])
            .count();
        *self.0.last.lock().unwrap() = (frame.width, frame.height, painted);
    }
}

struct Engines(RemoteHost);
impl RemoteEngines for Engines {
    fn resolve(&self, key: &str) -> Result<Option<RemoteEngine>, String> {
        Ok((key == KEY).then(|| RemoteEngine {
            host_id: self.0.id.clone(),
            host_name: self.0.alias.clone(),
            path: PATH.to_owned(),
            endpoint: server_fixture::endpoint(&self.0).unwrap(),
        }))
    }

    fn worktree_key(&self, host_id: &str, path: &str) -> Option<String> {
        (host_id == self.0.id && path == PATH).then(|| KEY.to_owned())
    }
}

struct Tools(SessionOwners);
impl ToolHandler for Tools {
    fn call(&self, session: &str, agent: &str, tool: &str, _arguments: Value) -> Value {
        json!({ "session": session, "agent": agent, "tool": tool,
                "owned": self.0.get(session).is_some() })
    }
}

fn on_host(alias: &str, script: &str, input: &str) -> String {
    let mut child = ssh::command(alias)
        .unwrap()
        .args(["-o", "ClearAllForwardings=yes", "--", alias, script])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(40);
    while !done() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn evaluate(service: &BrowserService, page: PageId, expression: &str) -> Value {
    service
        .cdp(
            page,
            "Runtime.evaluate",
            json!({ "expression": expression, "returnByValue": true }),
            Duration::from_secs(10),
        )
        .map(|answer| answer["result"]["value"].clone())
        .unwrap_or(Value::Null)
}

/// An agent on the host asking for a tool, as `browser_tools::call` does.
const ASK: &str = r#"
import json, os, socket, struct, sys
s = socket.socket(socket.AF_UNIX)
s.connect(os.path.expanduser("~/.lynx-server/browser/p5/socket"))
tool = {"type": "tool", "worktree": sys.argv[1], "session": "s", "agent": "claude",
        "name": "browser_snapshot", "arguments": {}}
header = json.dumps({"channel": 1, "seq": 0, "ack": 0, "body": {"type": "browser", "data": tool}}).encode()
s.sendall(struct.pack(">II", 4 + len(header), len(header)) + header)
f = s.makefile("rb")
while True:
    size, head = struct.unpack(">II", f.read(8))
    message = json.loads(f.read(head))["body"]["data"]["data"]
    f.read(size - 4 - head)
    if message["type"] == "toolDone":
        print(json.dumps(message["result"]))
        break
"#;

#[test]
#[ignore = "needs LYNX_REMOTE_REAL_HOST with the browser engine installed"]
fn real_host_browser() {
    let alias = std::env::var("LYNX_REMOTE_REAL_HOST").expect("LYNX_REMOTE_REAL_HOST");
    let host = RemoteHost {
        id: uuid::Uuid::new_v4().to_string(),
        label: "Real host".into(),
        alias: alias.clone(),
        server_directory: None,
        status: ConnectionStatus::default(),
        connection_detail: None,
    };
    let home = tempfile::tempdir().unwrap();
    let desk = Arc::new(Desk::default());
    let service = Arc::new(BrowserService::new(
        home.path().to_path_buf(),
        Arc::new(Events(desk.clone())),
        Arc::new(Sink(desk.clone())),
    ));
    service.set_remote_engines(Arc::new(Engines(host.clone())));
    let owners = SessionOwners::default();
    service.set_host_tools(Arc::new(Tools(owners.clone())), owners);
    service.set_default_size(800, 600, 1.0);
    service.set_visible(true);
    let owner = PageOwner::Workspace {
        worktree_path: KEY.to_owned(),
    };

    on_host(
        &alias,
        "mkdir -p /tmp/lynx-test-browser && cd /tmp/lynx-test-browser && printf '<meta charset=utf-8><title>one</title><input id=i autofocus>' > one.html && printf '<h1 id=n></h1><script>let n=0;setInterval(()=>document.getElementById(\"n\").textContent=n++,16)</script>' > count.html && echo '<title>from host</title>' > index.html && echo conteudo > upload.txt && echo '<input type=file id=f aria-label=Arquivo><a href=upload.txt download>Baixar</a>' > files.html && (nohup python3 -m http.server 8741 >/dev/null 2>&1 & echo $! > pid)",
        "",
    );
    std::thread::sleep(Duration::from_secs(1));

    let started = Instant::now();
    let page = service
        .new_page(owner.clone(), Some("http://localhost:8741/one.html"))
        .expect("a page on the host")
        .id;
    until("the page loads", || {
        evaluate(&service, page, "!!document.getElementById('i')") == json!(true)
    });
    println!("first page ready in {:?}", started.elapsed());
    until("a painted frame", || {
        let (width, height, painted) = *desk.last.lock().unwrap();
        (width, height) == (800, 600) && painted > 0
    });

    // Text with accents, as an input method commits it, then the person's clipboard both ways.
    evaluate(&service, page, "document.getElementById('i').focus()");
    let value = || evaluate(&service, page, "document.getElementById('i').value");
    let input = |command| service.person_input(page, command).expect("input");
    input(PageCommand::Text {
        text: "olá ção".to_owned(),
    });
    until("the text", || value() == json!("olá ção"));
    let edit = |command| PageCommand::Edit { command };
    input(edit(EditCommand::SelectAll));
    input(edit(EditCommand::Copy));
    until("copy", || *desk.clipboard.lock().unwrap() == "olá ção");
    *desk.clipboard.lock().unwrap() = "colado".to_owned();
    input(edit(EditCommand::Paste));
    until("paste", || value() == json!("colado"));
    input(edit(EditCommand::SelectAll));
    input(edit(EditCommand::Cut));
    until("cut", || value() == json!(""));
    assert_eq!(*desk.clipboard.lock().unwrap(), "colado");

    // Frames of a page that keeps changing.
    service
        .navigate_page(page, "http://localhost:8741/count.html")
        .expect("navigates");
    until("the counter", || {
        evaluate(&service, page, "!!document.getElementById('n')") == json!(true)
    });
    let before = desk.frames.load(Ordering::Relaxed);
    std::thread::sleep(Duration::from_secs(5));
    let frames = desk.frames.load(Ordering::Relaxed) - before;
    println!("{:.1} frames/s", frames as f32 / 5.0);
    let ping = Instant::now();
    evaluate(&service, page, "1");
    println!("round trip {:?}", ping.elapsed());
    assert!(frames > 10);

    // A second page, and `localhost` being the host.
    let second = service
        .new_page(owner.clone(), Some("http://localhost:8741/"))
        .expect("a second page")
        .id;
    until("the host's localhost", || {
        evaluate(&service, second, "document.title") == json!("from host")
    });

    // An agent on the host reaches the desktop's tools.
    let answer = on_host(&alias, &format!("python3 - {PATH}"), ASK);
    println!("tool: {answer}");
    let answer: Value = serde_json::from_str(&answer).expect("an answer");
    assert_eq!(answer["owned"], true);
    assert_eq!(answer["session"], format!("host:{}:s", host.id));

    // Upload reads a file of the host's worktree, and a download lands on the host.
    let agent = AgentBrowser::new(service.clone(), Arc::new(Allow), Arc::new(Quiet));
    let caller = Caller {
        session: "s".to_owned(),
        harness: "claude".to_owned(),
        name: "Claude Code".to_owned(),
    };
    let run = |name: &str, arguments: Value| {
        agent
            .call(&caller, &owner, name, &arguments)
            .map(|output| output.to_mcp(false)["content"][0]["text"].to_string())
    };
    run(
        "browser_navigate",
        json!({ "url": "http://localhost:8741/files.html" }),
    )
    .expect("navigates");
    // The agent works its own tab, a third page on the host.
    let worked = service
        .pages()
        .into_iter()
        .find(|open| open.url.ends_with("/files.html"))
        .expect("the agent's page")
        .id;
    let snapshot = run("browser_snapshot", json!({})).expect("a snapshot");
    println!("snapshot: {snapshot}");
    let reference = |label: &str| {
        let line = snapshot
            .split("\\n")
            .find(|line| line.contains(label))
            .expect("the element");
        let start = line
            .find("[ref=")
            .map_or_else(|| line.find('[').unwrap() + 1, |at| at + 5);
        line[start..].split(']').next().unwrap().to_owned()
    };
    let uploaded = run(
        "browser_upload",
        json!({ "ref": reference("Arquivo"), "path": "upload.txt" }),
    )
    .expect("uploads");
    println!("upload: {uploaded}");
    assert_eq!(
        evaluate(
            &service,
            worked,
            "document.getElementById('f').files[0].name"
        ),
        json!("upload.txt")
    );
    let saved = run(
        "browser_download",
        json!({ "ref": reference("Baixar"), "fileName": "baixado.txt" }),
    )
    .expect("downloads");
    println!("download: {saved}");
    assert_eq!(
        on_host(
            &alias,
            "cat ~/.lynx-server/browser-downloads/*/baixado.txt; rm -rf ~/.lynx-server/browser-downloads",
            ""
        ),
        "conteudo"
    );

    // The connection drops; the pages stay on the host and are taken up as they were.
    evaluate(&service, second, "window.kept = 7");
    on_host(&alias, &format!("pkill -f 'stdio {} bulk'", host.id), "");
    std::thread::sleep(Duration::from_secs(1));
    let started = Instant::now();
    until("the page comes back", || {
        evaluate(&service, second, "window.kept") == json!(7)
    });
    println!("reattached in {:?}", started.elapsed());

    let (link, _) = service.host_of(&owner).unwrap().expect("a host");
    println!("engine: {:?}", link.status().expect("status"));
    service.close_page(second).expect("closes");
    service.close_page(page).expect("closes");
    service.shutdown();
    on_host(
        &alias,
        "kill $(cat /tmp/lynx-test-browser/pid); rm -rf /tmp/lynx-test-browser",
        "",
    );
}

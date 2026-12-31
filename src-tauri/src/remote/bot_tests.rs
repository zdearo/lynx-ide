//! A bot on a fixture host over real OpenSSH: the turn goes on with the connection gone. Start the
//! fixture with a `claude` stand-in first on its PATH (e2e/remote/README.md).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use lynx_core::bots::bot_folder::{BotSummary, NewBot};
use lynx_core::bots::bot_move::{self, MoveRequest};
use lynx_core::chat::ChatEvent;
use lynx_server::bot_rpc::{BotRequest, Cursor, HostEvents, HostHistory, HostUpdate};

use super::server_fixture;

fn said_until(
    remote: &super::RemoteState,
    host: &str,
    cursor: &mut Cursor,
    done: fn(&ChatEvent) -> bool,
) -> String {
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut said = String::new();
    while Instant::now() < deadline {
        let events: HostEvents = remote
            .bot_call(
                host,
                BotRequest::Events {
                    epoch: Some(cursor.epoch),
                    after: cursor.seq,
                    wait_ms: 1000,
                },
            )
            .expect("events");
        assert!(!events.reset);
        *cursor = events.cursor;
        let mut finished = false;
        for item in events.items {
            if let HostUpdate::Event { event } = item.update {
                finished |= done(&event);
                if let ChatEvent::Message { text } = event {
                    said.push_str(&text);
                }
            }
        }
        if finished {
            return said;
        }
    }
    panic!("the event never came: {said}");
}

#[test]
#[ignore = "requires the disposable two-host fixture via LYNX_REMOTE_SSH_FIXTURE"]
fn a_bot_over_ssh_keeps_its_turn_across_a_dropped_connection() {
    let path = std::env::var("LYNX_REMOTE_SSH_FIXTURE").expect("fixture path");
    let fixture: serde_json::Value =
        serde_json::from_slice(&std::fs::read(path).expect("fixture")).expect("JSON");
    let chosen = &fixture["hosts"]["alpha"];
    let home = PathBuf::from(chosen["home"].as_str().expect("home"));
    let profile = tempfile::tempdir().expect("profile");
    let remote = server_fixture::state(profile.path());
    let host = remote
        .hosts
        .save(
            None,
            "alpha",
            chosen["alias"].as_str().expect("alias"),
            None,
        )
        .expect("register host")
        .id;

    let bot: BotSummary = remote
        .bot_call(
            &host,
            BotRequest::Create {
                bot: NewBot {
                    name: "Bia".into(),
                    color: "sky".into(),
                    face: None,
                    provider: "claude".into(),
                    model: None,
                    instructions: "Be Bia.".into(),
                    team: None,
                },
            },
        )
        .expect("create");
    let session = format!("bot:{}:main", bot.id);
    let history = || -> HostHistory {
        remote
            .bot_call(
                &host,
                BotRequest::History {
                    session: session.clone(),
                    before: None,
                },
            )
            .expect("history")
    };
    let mut cursor = history().cursor;
    let _: serde_json::Value = remote
        .bot_call(
            &host,
            BotRequest::Send {
                session: session.clone(),
                text: "go".into(),
                images: Vec::new(),
                plan: false,
                capture: false,
                setup: Default::default(),
            },
        )
        .expect("send");
    let first = said_until(&remote, &host, &mut cursor, |event| {
        matches!(event, ChatEvent::Message { .. })
    });
    assert_eq!(first, "one ");

    remote.servers.remove(&host);
    std::fs::write(home.join("gate"), "").expect("gate");
    let rest = said_until(&remote, &host, &mut cursor, |event| {
        matches!(event, ChatEvent::TurnEnded { .. })
    });
    assert_eq!(rest, "two");
    assert!(history().page.items.contains("one two"));

    // Over the same channel, to the other host: there with its conversation, gone from here.
    let other = &fixture["hosts"]["beta"];
    let beta = remote
        .hosts
        .save(None, "beta", other["alias"].as_str().expect("alias"), None)
        .expect("register host")
        .id;
    let step = |on: &str| {
        let (remote, on) = (&remote, on.to_owned());
        move |request: MoveRequest| {
            remote
                .bot_call::<serde_json::Value>(&on, BotRequest::Move { request })
                .map_err(|error| format!("{error:?}"))
        }
    };
    bot_move::transfer(&mut step(&host), &mut step(&beta), &bot.id, &beta).expect("move");
    let moved: HostHistory = remote
        .bot_call(
            &beta,
            BotRequest::History {
                session: session.clone(),
                before: None,
            },
        )
        .expect("history there");
    assert!(moved.page.items.contains("one two"));
    let gone =
        remote.bot_call::<serde_json::Value>(&host, BotRequest::Delete { id: bot.id.clone() });
    assert!(gone.is_err(), "the bot is still on the old host");
    let _: serde_json::Value = remote
        .bot_call(&beta, BotRequest::Delete { id: bot.id })
        .expect("delete");
    for host in [&host, &beta] {
        let _: bool = remote.bot_call(host, BotRequest::Retire).expect("retire");
    }
}

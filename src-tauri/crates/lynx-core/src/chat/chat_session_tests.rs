use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::Duration;

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::schema::{
    CancelNotification, ContentBlock, ContentChunk, InitializeRequest, InitializeResponse,
    NewSessionRequest, NewSessionResponse, PermissionOption, PermissionOptionKind, PromptRequest,
    PromptResponse, RequestPermissionOutcome, RequestPermissionRequest, SessionNotification,
    SessionUpdate, StopReason, TextContent, ToolCallUpdate, ToolCallUpdateFields,
};
use agent_client_protocol::{Agent, Channel};

use super::{ChatError, ChatEvent, ChatSession};

/// An agent in memory: it asks one permission per prompt and says what it was answered.
/// The prompt "hang" is never answered until a cancel arrives.
fn start() -> (ChatSession, Receiver<ChatEvent>) {
    let (client, agent) = Channel::duplex();
    thread::spawn(move || {
        let hung = std::sync::Arc::new(std::sync::Mutex::new(None));
        let cancelled = hung.clone();
        let _ = async_io::block_on(
            Agent
                .v1()
                .on_receive_request(
                    async move |_: InitializeRequest, responder, _| {
                        responder.respond(InitializeResponse::new(ProtocolVersion::V1))
                    },
                    agent_client_protocol::on_receive_request!(),
                )
                .on_receive_request(
                    async move |_: NewSessionRequest, responder, _| {
                        responder.respond(NewSessionResponse::new("session"))
                    },
                    agent_client_protocol::on_receive_request!(),
                )
                .on_receive_request(
                    async move |request: PromptRequest, responder, connection| {
                        if matches!(&request.prompt[0], ContentBlock::Text(text) if text.text == "hang")
                        {
                            *hung.lock().unwrap() = Some(responder);
                            return Ok(());
                        }
                        let ask = RequestPermissionRequest::new(
                            request.session_id.clone(),
                            ToolCallUpdate::new("call", ToolCallUpdateFields::new()),
                            vec![PermissionOption::new("once", "Allow", PermissionOptionKind::AllowOnce)],
                        );
                        let session = request.session_id;
                        let updates = connection.clone();
                        connection.send_request(ask).on_receiving_result(async move |answer| {
                            let said = match answer?.outcome {
                                RequestPermissionOutcome::Selected(chosen) => chosen.option_id.to_string(),
                                _ => "cancelled".to_owned(),
                            };
                            let chunk = ContentChunk::new(ContentBlock::Text(TextContent::new(said)));
                            updates.send_notification(SessionNotification::new(
                                session,
                                SessionUpdate::AgentMessageChunk(chunk),
                            ))?;
                            responder.respond(PromptResponse::new(StopReason::EndTurn))
                        })
                    },
                    agent_client_protocol::on_receive_request!(),
                )
                .on_receive_notification(
                    async move |_: CancelNotification, _| {
                        match cancelled.lock().unwrap().take() {
                            Some(responder) => responder.respond(PromptResponse::new(StopReason::Cancelled)),
                            None => Ok(()),
                        }
                    },
                    agent_client_protocol::on_receive_notification!(),
                )
                .connect_to(agent),
        );
    });
    let (sent, events) = channel();
    let session = ChatSession::connect(client, PathBuf::from("/"), None, move |event| {
        let _ = sent.send(event);
    })
    .unwrap();
    (session, events)
}

fn next(events: &Receiver<ChatEvent>) -> ChatEvent {
    events.recv_timeout(Duration::from_secs(5)).unwrap()
}

fn ended(reason: &str) -> ChatEvent {
    ChatEvent::TurnEnded {
        stop_reason: reason.to_owned(),
    }
}

#[test]
fn a_turn_waits_for_the_permission_answer() {
    let (session, events) = start();
    session.prompt("go".to_owned()).unwrap();
    assert!(matches!(
        session.prompt("again".to_owned()),
        Err(ChatError::Busy)
    ));

    let ChatEvent::Permission { id, choices, .. } = next(&events) else {
        panic!("expected a permission request");
    };
    assert_eq!(choices[0].kind, "allow_once");
    session.answer(id, choices[0].id.clone()).unwrap();
    assert!(matches!(
        session.answer(id, "once".to_owned()),
        Err(ChatError::UnknownPermission)
    ));

    assert_eq!(
        next(&events),
        ChatEvent::Message {
            text: "once".to_owned()
        }
    );
    assert_eq!(next(&events), ended("end_turn"));
    session.prompt("again".to_owned()).unwrap();
}

#[test]
fn cancel_answers_the_open_permission() {
    let (session, events) = start();
    session.prompt("go".to_owned()).unwrap();
    assert!(matches!(next(&events), ChatEvent::Permission { .. }));
    session.cancel().unwrap();
    assert_eq!(
        next(&events),
        ChatEvent::Message {
            text: "cancelled".to_owned()
        }
    );
}

#[test]
fn cancel_reaches_an_agent_that_is_mid_turn() {
    let (session, events) = start();
    session.prompt("hang".to_owned()).unwrap();
    session.cancel().unwrap();
    assert_eq!(next(&events), ended("cancelled"));
}

#[test]
fn dropping_the_session_closes_it() {
    let (session, events) = start();
    drop(session);
    assert_eq!(next(&events), ChatEvent::Closed);
}

/// `cargo test -p lynx-core agent_that_exits -- --nocapture`
#[cfg(unix)]
#[test]
fn an_agent_that_exits_before_answering_fails_the_start() {
    let command = std::process::Command::new("true");
    let started = std::time::Instant::now();
    assert!(ChatSession::start(command, PathBuf::from("/"), None, |_| {}).is_err());
    assert!(started.elapsed() < Duration::from_secs(10));
}

/// Needs a logged-in `opencode` and spends its model:
/// `cargo test -p lynx-core real_opencode -- --ignored --nocapture`
#[cfg(unix)]
#[test]
#[ignore]
fn real_opencode_cancels_a_running_command() {
    use super::opencode_environment::{LYNX_CONTEXT, VARIABLE, config_content};

    let directory = tempfile::tempdir().unwrap();
    let context = directory.path().join("lynx.md");
    std::fs::write(&context, LYNX_CONTEXT).unwrap();
    let mut command = std::process::Command::new("opencode");
    command
        .arg("acp")
        .env(VARIABLE, config_content(None, &context, None).unwrap());
    let (sent, events) = channel();
    let session = ChatSession::start(
        command,
        directory.path().to_path_buf(),
        None,
        move |event| {
            let _ = sent.send(event);
        },
    )
    .unwrap();

    session
        .prompt("Run this exact command with bash, nothing else: sleep 97".to_owned())
        .unwrap();
    let next = || events.recv_timeout(Duration::from_secs(90)).unwrap();
    loop {
        match next() {
            ChatEvent::Permission { id, choices, .. } => {
                session.answer(id, choices[0].id.clone()).unwrap();
            }
            ChatEvent::Tool(tool) if tool.status.as_deref() == Some("in_progress") => break,
            ChatEvent::TurnEnded { .. } => panic!("the turn ended before the command ran"),
            _ => {}
        }
    }
    thread::sleep(Duration::from_secs(2));
    session.cancel().unwrap();
    let reason = loop {
        if let ChatEvent::TurnEnded { stop_reason } = next() {
            break stop_reason;
        }
    };
    println!("stop reason: {reason}");
    drop(session);
    while next() != ChatEvent::Closed {}
}

/// A screen that is never told would show the chat as working forever.
#[cfg(unix)]
#[test]
fn an_agent_that_dies_mid_session_is_reported() {
    let script = r#"
        answer() {
            read -r line
            id=$(printf '%s' "$line" | sed 's/.*"id":"\([^"]*\)".*/\1/')
            printf '{"jsonrpc":"2.0","id":"%s","result":%s}\n' "$id" "$1"
        }
        answer '{"protocolVersion":1}'
        answer '{"sessionId":"session"}'
        read -r prompt
    "#;
    let mut command = std::process::Command::new("sh");
    command.args(["-c", script]);
    let (sent, events) = channel();
    let session = ChatSession::start(command, PathBuf::from("/"), None, move |event| {
        let _ = sent.send(event);
    })
    .unwrap();

    // The script exits as soon as it has read the prompt, without answering it.
    session.prompt("go".to_owned()).unwrap();
    loop {
        if next(&events) == ChatEvent::Closed {
            break;
        }
    }
}

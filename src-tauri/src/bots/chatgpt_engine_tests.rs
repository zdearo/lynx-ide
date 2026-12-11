use std::collections::VecDeque;
use std::io::{Cursor, Write};
use std::net::TcpListener;
use std::sync::Mutex;

use super::*;

fn turn(cancel: &AtomicBool) -> Turn<'_> {
    Turn {
        model: "real-model-slug",
        instructions: "Answer in Portuguese.",
        message: "Previous chat: oi. New message: tudo bem?",
        image: None,
        cancel,
    }
}

fn message(text: &str) -> Value {
    json!({
        "type":"message",
        "role":"assistant",
        "content":[{"type":"output_text","text":text,"annotations":[]}],
    })
}

fn call(namespace: &str, name: &str, id: &str) -> Value {
    json!({
        "type": "function_call",
        "namespace": namespace,
        "name": name,
        "call_id": id,
        "status": "completed",
        "arguments": "{\"id\":\"one\"}",
    })
}

fn definition() -> Value {
    json!({
        "name": "bot_memory_topic",
        "description": "Read a topic in the bot's own memory.",
        "inputSchema": {"type":"object","properties":{"id":{"type":"string"}}},
    })
}

fn received(events: Vec<Event>) -> Receiver<Result<Event, String>> {
    let (send, receive) = mpsc::channel();
    for event in events {
        send.send(Ok(event)).expect("fixture channel is open");
    }
    receive
}

#[test]
fn image_uses_a_multimodal_user_part_and_has_its_own_byte_budget() {
    let cancel = AtomicBool::new(false);
    let image = "a".repeat(1_200_000);
    let spec = Turn {
        image: Some(&image),
        ..turn(&cancel)
    };
    let got = Mutex::new(Vec::new());
    let mut on_text = |_: &str| {};
    let mut reply = Reply::new(&mut on_text);
    let result = run_turn(&spec, &mut reply, None, |payload, _| {
        got.lock()
            .unwrap()
            .push(serde_json::from_slice::<Value>(&payload).unwrap());
        Ok(received(vec![Event::Completed(vec![message("I see it.")])]))
    });
    assert!(result.is_ok());
    let body = got.into_inner().unwrap().remove(0);
    let blocks = &body["input"][0]["content"];
    assert_eq!(blocks[0]["type"], "input_text");
    assert_eq!(blocks[0]["text"], spec.message);
    assert_eq!(blocks[1]["type"], "input_image");
    assert_eq!(
        blocks[1]["image_url"],
        format!("data:image/png;base64,{image}")
    );
    assert!(user_message("plain", None)["content"].is_string());
}

#[test]
fn catalog_contains_only_listed_unique_slugs_in_provider_order() {
    let rows = parse_models(&json!({"models": [
        {"slug":"hidden","display_name":"Hidden","visibility":"hidden"},
        {"slug":"model-two","display_name":"Friendly 2","visibility":"list"},
        {"slug":"model-one","display_name":"Friendly 1","visibility":"list","description":"Reasoning"},
        {"slug":"model-two","display_name":"Duplicate","visibility":"list"},
        {"slug":"","display_name":"Missing ID","visibility":"list"},
        {"slug":"unlisted","display_name":"Unlisted"},
    ]})).expect("catalog");
    assert_eq!(
        rows.iter()
            .map(|row| (
                row.id.as_str(),
                row.name.as_str(),
                row.description.as_deref()
            ))
            .collect::<Vec<_>>(),
        vec![
            ("model-two", "Friendly 2", None),
            ("model-one", "Friendly 1", Some("Reasoning")),
        ]
    );
    assert!(parse_models(&json!({"data": []})).is_err());
    assert!(
        parse_models(&json!({"models": []}))
            .expect("empty catalog")
            .is_empty()
    );
}

#[test]
fn catalog_can_include_large_model_metadata_without_losing_listed_models() {
    let catalog = json!({"models": [
        {"slug":"first","display_name":"First","visibility":"list","base_instructions":"x".repeat(600 * 1024)},
        {"slug":"second","display_name":"Second","visibility":"list"},
    ]});
    let bytes = serde_json::to_vec(&catalog).expect("fixture");
    assert!(bytes.len() > 512 * 1024);
    let models = read_model_catalog(Cursor::new(bytes)).expect("catalog fits");
    assert_eq!(
        models
            .iter()
            .map(|model| model.id.as_str())
            .collect::<Vec<_>>(),
        vec!["first", "second"]
    );
}

#[test]
fn catalog_limit_still_bounds_the_read_and_has_its_own_error() {
    let error = read_model_catalog(io::repeat(b'x')).unwrap_err();
    assert!(error.contains("4 MiB limit"));
}

#[test]
fn catalog_transport_errors_are_distinct_and_do_not_surface_body_details() {
    struct FailedRead(io::ErrorKind);

    impl Read for FailedRead {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::new(self.0, "private response details"))
        }
    }

    for (kind, hint) in [
        (io::ErrorKind::TimedOut, "timed out"),
        (io::ErrorKind::UnexpectedEof, "interrupted"),
        (io::ErrorKind::InvalidData, "could not finish reading"),
    ] {
        let message = read_model_catalog(FailedRead(kind)).unwrap_err();
        assert!(message.contains(hint));
        assert!(!message.contains("private response details"));
    }
}

#[test]
fn stream_handles_crlf_comments_multiline_frames_and_only_exposes_reply_text() {
    let input = concat!(
        ": keepalive\r\n\r\n",
        "event: response.reasoning_text.delta\r\n",
        "data: {\"type\":\"response.reasoning_text.delta\",\"delta\":\"not visible\"}\r\n\r\n",
        "data: {\"type\":\"response.function_call_arguments.delta\",\"delta\":\"not a call yet\"}\n\n",
        "event: response.output_text.delta\n",
        "data: {\"type\":\"response.output_text.delta\",\n",
        "data: \"delta\":\"Olá \"}\n\n",
        "data: {\"type\":\"response.refusal.delta\",\"delta\":\"Adryel\"}\n\n",
        "data: {\"type\":\"response.completed\",\"response\":{\"status\":\"completed\",\"output\":[]}}\n\n",
    );
    let mut chunks = Vec::new();
    stream_sse(Cursor::new(input), |event| {
        match event {
            Event::Delta(delta) => chunks.push(delta),
            Event::Completed(_) => chunks.push("complete".to_owned()),
        }
        true
    })
    .expect("complete stream");
    assert_eq!(chunks, ["Olá ", "Adryel", "complete"]);
}

#[test]
fn incomplete_and_interrupted_streams_cannot_report_success() {
    for data in [
        "data: {\"type\":\"response.output_text.delta\",\"delta\":\"partial\"}\n\n",
        "data: {\"type\":\"response.completed\",\"response\":{\"status\":\"failed\",\"output\":[]}}\n\n",
        "data: {\"type\":\"response.incomplete\"}\n\n",
        "data: [DONE]\n\n",
        "data: [malformed\n\n",
    ] {
        assert!(stream_sse(Cursor::new(data), |_| true).is_err(), "{data}");
    }
    let error = stream_sse(
        Cursor::new(concat!(
            "data: {\"type\":\"response.failed\",\"response\":{\"error\":{",
            "\"code\":\"subscription_sharing_usage_limit_exceeded\",",
            "\"message\":\"do not repeat arbitrary bodies\"}}}\n\n"
        )),
        |_| true,
    )
    .expect_err("plan error");
    assert!(error.contains("Usage"));
    assert!(!error.contains("arbitrary"));
}

#[test]
fn stateless_function_round_replays_context_reasoning_and_approved_output() {
    let cancel = AtomicBool::new(false);
    let mut visible = String::new();
    let mut emit = |text: &str| visible.push_str(text);
    let mut reply = Reply::new(&mut emit);
    let mut invocation = Vec::new();
    let mut invoke = |name: &str, args: &Value| {
        invocation.push((name.to_owned(), args.clone()));
        Ok("approved result".to_owned())
    };
    let mut tools = ResponseTools {
        definitions: vec![definition()],
        invoke: &mut invoke,
    };
    let round = Mutex::new(VecDeque::from([
        vec![Event::Completed(vec![
            json!({"type":"reasoning","id":"rs_one","summary":[],"encrypted_content":"cipher"}),
            call("lynx", "bot_memory_topic", "call_one"),
        ])],
        vec![
            Event::Delta("Entendi.".to_owned()),
            Event::Completed(vec![message("Entendi. Tudo bem.")]),
        ],
    ]));
    let requests = Mutex::new(Vec::new());
    let result = run_turn(&turn(&cancel), &mut reply, Some(&mut tools), |body, _| {
        let payload = serde_json::from_slice::<Value>(&body).expect("request JSON");
        requests.lock().expect("requests").push(payload);
        Ok(received(
            round
                .lock()
                .expect("round")
                .pop_front()
                .expect("fixture round"),
        ))
    });
    assert!(result.is_ok());
    assert_eq!(reply.text, "Entendi. Tudo bem.");
    assert_eq!(visible, "Entendi. Tudo bem.");
    assert_eq!(
        invocation,
        [("bot_memory_topic".to_owned(), json!({"id":"one"}))]
    );

    let requests = requests.into_inner().expect("requests");
    assert_eq!(requests.len(), 2);
    for request in &requests {
        assert_eq!(request["model"], "real-model-slug");
        assert_eq!(request["instructions"], "Answer in Portuguese.");
        assert_eq!(request["store"], false);
        assert_eq!(request["stream"], true);
        assert!(request.get("previous_response_id").is_none());
        assert_eq!(request["tools"][0]["type"], "namespace");
        assert_eq!(request["tools"][0]["name"], "lynx");
        assert_eq!(request["tools"][0]["tools"][0]["type"], "function");
        assert_eq!(request["tools"][0]["tools"][0]["name"], "bot_memory_topic");
    }
    assert_eq!(requests[1]["input"][0], requests[0]["input"][0]);
    assert_eq!(requests[1]["input"][1]["encrypted_content"], "cipher");
    assert_eq!(requests[1]["input"][2]["call_id"], "call_one");
    assert_eq!(
        requests[1]["input"][3],
        json!({"type":"function_call_output","call_id":"call_one","output":"approved result"})
    );
}

#[test]
fn a_malformed_or_foreign_tool_batch_never_runs_even_its_valid_first_call() {
    for bad in [
        call("foreign", "bot_memory_topic", "call_two"),
        call("lynx", "bot_unknown", "call_two"),
        call("lynx", "bot_memory_topic", "call_one"),
        json!({
            "type":"function_call","name":"bot_memory_topic","namespace":"lynx",
            "call_id":"call_two","status":"in_progress","arguments":"{}"
        }),
        json!({
            "type":"function_call","name":"bot_memory_topic","namespace":"lynx",
            "call_id":"call_two","status":"completed","arguments":"[]"
        }),
    ] {
        let cancel = AtomicBool::new(false);
        let mut emit = |_: &str| {};
        let mut reply = Reply::new(&mut emit);
        let mut invoke = |_: &str, _: &Value| panic!("no function runs for an invalid batch");
        let mut tools = ResponseTools {
            definitions: vec![definition()],
            invoke: &mut invoke,
        };
        let result = run_turn(&turn(&cancel), &mut reply, Some(&mut tools), |_, _| {
            Ok(received(vec![Event::Completed(vec![
                call("lynx", "bot_memory_topic", "call_one"),
                bad.clone(),
            ])]))
        });
        assert!(matches!(result, Err(TurnError::Failed(_))));
    }
}

#[test]
fn cancel_wins_over_a_ready_completed_function_and_prevents_network_when_already_stopped() {
    let cancel = AtomicBool::new(false);
    let mut emit = |_: &str| {};
    let mut reply = Reply::new(&mut emit);
    let mut invoke = |_: &str, _: &Value| panic!("no function runs after Stop");
    let mut tools = ResponseTools {
        definitions: vec![definition()],
        invoke: &mut invoke,
    };
    let result = run_turn(&turn(&cancel), &mut reply, Some(&mut tools), |_, _| {
        cancel.store(true, Ordering::Release);
        Ok(received(vec![Event::Completed(vec![call(
            "lynx",
            "bot_memory_topic",
            "call_one",
        )])]))
    });
    assert!(matches!(result, Err(TurnError::Stopped)));

    let result = run_turn(&turn(&cancel), &mut reply, None, |_, _| {
        panic!("must not connect after Stop");
    });
    assert!(matches!(result, Err(TurnError::Stopped)));
}

#[test]
fn stop_cancels_a_stalled_stream_and_retains_what_has_already_been_displayed() {
    let cancel = AtomicBool::new(false);
    let (send, receive) = mpsc::channel();
    let mut emit = |_: &str| cancel.store(true, Ordering::Release);
    let mut reply = Reply::new(&mut emit);
    send.send(Ok(Event::Delta("partial".to_owned())))
        .expect("send");
    let result = collect(
        &receive,
        Instant::now() + Duration::from_secs(5),
        &cancel,
        &mut reply,
    );
    assert!(matches!(result, Err(TurnError::Stopped)));
    assert_eq!(reply.text, "partial");
    drop(send);
}

#[test]
fn completed_message_is_authoritative_over_its_partial_preview() {
    let cancel = AtomicBool::new(false);
    let mut visible = String::new();
    let mut emit = |text: &str| visible.push_str(text);
    let mut reply = Reply::new(&mut emit);
    let receive = received(vec![
        Event::Delta("Partial".to_owned()),
        Event::Completed(vec![message("Completed text")]),
    ]);
    assert!(
        collect(
            &receive,
            Instant::now() + Duration::from_secs(5),
            &cancel,
            &mut reply
        )
        .is_ok()
    );
    assert_eq!(reply.text, "Completed text");
    assert_eq!(visible, "Partial");
}

#[test]
fn real_http_post_uses_the_gateway_body_and_delivers_sse_to_the_caller() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("local listener");
    let url = format!(
        "http://{}/responses",
        listener.local_addr().expect("socket address")
    );
    let fixture = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().expect("request");
        let mut headers = String::new();
        let mut reader = BufReader::new(&socket);
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).expect("read headers") == 0 || line == "\r\n" {
                break;
            }
            headers.push_str(&line);
        }
        assert!(headers.starts_with("POST /responses "));
        let headers = headers.to_lowercase();
        assert!(headers.contains("authorization: bearer test-fixture-token"));
        assert!(headers.contains("accept: text/event-stream"));
        let length = headers
            .lines()
            .find_map(|line| line.strip_prefix("content-length: "))
            .and_then(|value| value.parse::<usize>().ok())
            .expect("request body length");
        let mut body = vec![0; length];
        reader.read_exact(&mut body).expect("read JSON");
        let body: Value = serde_json::from_slice(&body).expect("valid JSON body");
        assert_eq!(body["model"], "real-model-slug");
        assert_eq!(body["store"], false);
        assert_eq!(body["stream"], true);
        assert_eq!(body["input"][0]["role"], "user");
        assert!(body.get("tools").is_none());
        let events = concat!(
            "data: {\"type\":\"response.output_text.delta\",\"delta\":\"Oi!\"}\n\n",
            "data: {\"type\":\"response.completed\",\"response\":{\"output\":[{\"type\":\"message\",",
            "\"content\":[{\"type\":\"output_text\",\"text\":\"Oi!\"}]}]}}\n\n",
        );
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{events}",
            events.len(),
        )
        .expect("stream response");
    });

    let cancel = AtomicBool::new(false);
    let mut streamed = String::new();
    let mut emit = |text: &str| streamed.push_str(text);
    let mut reply = Reply::new(&mut emit);
    assert!(
        run_turn(&turn(&cancel), &mut reply, None, |body, _| {
            start_stream(&url, "test-fixture-token", body, Duration::from_secs(5))
        })
        .is_ok()
    );
    assert_eq!(reply.text, "Oi!");
    assert_eq!(streamed, "Oi!");
    fixture.join().expect("fixture thread");
}

#[test]
fn catalog_uses_bearer_auth_and_does_not_follow_redirects() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("local listener");
    let origin = format!("http://{}", listener.local_addr().expect("socket address"));
    let sink = TcpListener::bind(("127.0.0.1", 0)).expect("local redirect sink");
    let redirected = format!(
        "http://{}/elsewhere",
        sink.local_addr().expect("sink address")
    );
    let thread = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().expect("request");
        let mut request = String::new();
        let mut reader = BufReader::new(&socket);
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).expect("read") == 0 || line == "\r\n" {
                break;
            }
            request.push_str(&line);
        }
        assert!(request.starts_with("GET /models "));
        assert!(
            request
                .to_lowercase()
                .contains("authorization: bearer test-fixture-token")
        );
        write!(
            socket,
            "HTTP/1.1 302 Found\r\nLocation: {redirected}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )
        .expect("redirect");
    });
    assert!(list_models_at(&format!("{origin}/models"), "test-fixture-token").is_err());
    thread.join().expect("fixture thread");
    sink.set_nonblocking(true).expect("nonblocking sink");
    assert!(matches!(sink.accept(), Err(error) if error.kind() == io::ErrorKind::WouldBlock));
}

#[cfg(unix)]
#[test]
fn responses_tool_round_uses_native_mcp_without_shipping_its_configuration() {
    use crate::bots::chatgpt_mcp::McpTools;

    if !std::path::Path::new("/usr/bin/python3").is_file() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let server = dir.path().join("fixture.py");
    std::fs::write(&server, r#"
import json,os,sys
for text in sys.stdin:
    request = json.loads(text)
    rpc_id = request.get("id")
    if rpc_id is None:
        continue
    method = request["method"]
    if method == "initialize":
        data = {"protocolVersion":"2025-06-18","capabilities":{"tools":{}}}
    elif method == "tools/list":
        data = {"tools":[{"name":"lookup","description":"Fetch demo record","inputSchema":{"type":"object","properties":{"id":{"type":"string"}}}}]}
    elif method == "tools/call":
        assert request["params"]["name"] == "lookup"
        ident = request["params"]["arguments"]["id"]
        data = {"content":[{"type":"text","text":"record:" + ident + " token:" + os.environ["API_TOKEN"]}]}
    else:
        raise ValueError(method)
    print(json.dumps({"jsonrpc":"2.0","id":rpc_id,"result":data}),flush=True)
"#).unwrap();
    let config = json!({"sample": {"type":"stdio","command":"/usr/bin/python3","args":[server],"env":{"API_TOKEN":"fixture-only-token"}}});
    let cancel = AtomicBool::new(false);
    let mut tools = McpTools::discover(dir.path(), config.as_object().unwrap(), &cancel);
    let definitions = tools.definitions().to_vec();
    assert_eq!(definitions.len(), 1);
    let tool = definitions[0]["name"].as_str().unwrap().to_owned();
    let mut invoke = |name: &str, arguments: &Value| tools.call(name, arguments, &cancel);
    let mut functions = ResponseTools {
        definitions,
        invoke: &mut invoke,
    };
    let mut visible = String::new();
    let mut emit = |text: &str| visible.push_str(text);
    let mut reply = Reply::new(&mut emit);
    let sends = Mutex::new(Vec::new());
    assert!(
        run_turn(
            &turn(&cancel),
            &mut reply,
            Some(&mut functions),
            |body, _| {
                let wire = serde_json::from_slice::<Value>(&body).unwrap();
                let mut sent = sends.lock().unwrap();
                let events = if sent.is_empty() {
                    vec![Event::Completed(vec![call(
                        "lynx",
                        &tool,
                        "custom_mcp_call",
                    )])]
                } else {
                    vec![Event::Completed(vec![message("Terminei a consulta.")])]
                };
                sent.push(wire);
                Ok(received(events))
            }
        )
        .is_ok()
    );
    let requests = sends.into_inner().unwrap();
    assert_eq!(requests[0]["tools"][0]["tools"][0]["name"], tool);
    let swire = requests[0].to_string() + &requests[1].to_string();
    assert!(!swire.contains("fixture-only-token"));
    assert!(!swire.contains("fixture.py"));
    assert!(!swire.contains("API_TOKEN"));
    assert_eq!(
        requests[1]["input"][2]["output"],
        "record:one token:[redacted]"
    );
    assert_eq!(reply.text, "Terminei a consulta.");
}

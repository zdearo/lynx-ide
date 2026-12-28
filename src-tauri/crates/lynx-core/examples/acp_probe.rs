//! Records what a real ACP agent announces and streams.
//! Usage: cargo run -p lynx-core --example acp_probe -- <directory> "<prompt>" <command>...
//! Every permission request is allowed, so point it at a throwaway directory.
//!
//! Findings with OpenCode 1.19.6 (2026-12-28):
//! - Works: streaming, permissions (once/always/reject, edits carry a diff), list, load,
//!   model and mode config options, context usage and cost. Advertises resume, fork, close.
//! - No ACP subagents: a subagent is only the `task` tool call, with the child session id in
//!   `rawOutput.metadata.sessionId`. Nothing the child does is streamed.
//! - A permission asked by a subagent never reaches the client and the turn hangs.
//!   Running the agent with OPENCODE_CONFIG_CONTENT='{"permission":{"task":"deny"}}' removes
//!   the `task` tool for that process only, leaving the user's config untouched.
//! - The same variable takes `"instructions":["<file>"]`, and the model follows that file: this
//!   is how a chat session gets Lynx context (no `systemPrompt` capability was advertised).
//! - Calls `fs/write_text_file` without the client advertising it; the file is written anyway.

use std::path::PathBuf;

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::ConnectionTo;
use agent_client_protocol::v1::schema::{
    ClientCapabilities, ContentBlock, InitializeRequest, ListSessionsRequest, LoadSessionRequest,
    NewSessionRequest, PermissionOptionKind, PromptRequest, RequestPermissionOutcome,
    RequestPermissionRequest, RequestPermissionResponse, SelectedPermissionOutcome,
    SessionNotification, SubagentCapabilities, TextContent,
};
use agent_client_protocol::{AcpAgent, Agent, Client, LineDirection};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let usage = "usage: acp_probe <directory> <prompt> <command>...";
    let directory = PathBuf::from(args.next().ok_or(usage)?).canonicalize()?;
    let prompt = args.next().ok_or(usage)?;
    let agent = AcpAgent::from_args(args)?.with_debug(|line, direction| match direction {
        LineDirection::Stdin => println!("> {line}"),
        LineDirection::Stdout => println!("< {line}"),
        LineDirection::Stderr => eprintln!("{line}"),
    });

    async_io::block_on(
        Client
            .v1()
            // The raw traffic is what we read; this only keeps updates from being rejected.
            .on_receive_notification(
                async move |_: SessionNotification, _| Ok(()),
                agent_client_protocol::on_receive_notification!(),
            )
            .on_receive_request(
                async move |request: RequestPermissionRequest, responder, _| {
                    let allow = request
                        .options
                        .iter()
                        .find(|option| option.kind == PermissionOptionKind::AllowOnce);
                    responder.respond(RequestPermissionResponse::new(match allow {
                        Some(option) => RequestPermissionOutcome::Selected(
                            SelectedPermissionOutcome::new(option.option_id.clone()),
                        ),
                        None => RequestPermissionOutcome::Cancelled,
                    }))
                },
                agent_client_protocol::on_receive_request!(),
            )
            .connect_with(agent, async move |connection: ConnectionTo<Agent>| {
                connection
                    .send_request(
                        InitializeRequest::new(ProtocolVersion::V1).client_capabilities(
                            ClientCapabilities::new().subagents(SubagentCapabilities::new()),
                        ),
                    )
                    .block_task()
                    .await?;
                let session = connection
                    .send_request(NewSessionRequest::new(directory.clone()))
                    .block_task()
                    .await?
                    .session_id;
                connection
                    .send_request(PromptRequest::new(
                        session.clone(),
                        vec![ContentBlock::Text(TextContent::new(prompt))],
                    ))
                    .block_task()
                    .await?;
                // Optional for agents, so a refusal is a finding rather than a failure.
                let list = ListSessionsRequest::new().cwd(directory.clone());
                if let Err(error) = connection.send_request(list).block_task().await {
                    eprintln!("session/list: {error}");
                }
                let load = LoadSessionRequest::new(session, directory);
                if let Err(error) = connection.send_request(load).block_task().await {
                    eprintln!("session/load: {error}");
                }
                Ok(())
            }),
    )?;
    Ok(())
}

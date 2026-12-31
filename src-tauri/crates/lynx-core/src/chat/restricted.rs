//! The rules of a conversation started by an outside event: what it reads came from outside, so it is
//! held to them for as long as it exists, whoever writes to it next.

use std::process::Command;

use serde_json::json;

use super::chat_sessions::ChatChoice;
use crate::chat::ChatMode;

/// Files a bot is never let read, even inside a granted repository: keys, tokens and credentials.
pub const SECRET_READS: [&str; 7] = [
    "Read(**/secrets.json)",
    "Read(**/.env)",
    "Read(**/.env.*)",
    "Read(**/*.pem)",
    "Read(**/*.key)",
    "Read(**/id_rsa*)",
    "Read(**/credentials*)",
];

/// Marks a conversation as restricted. It is in the id, so no restart, resume or message lifts it.
pub const PREFIX: &str = "triggered-";

/// Every command and every request out of the machine asks; so does reading a secret.
const ASKS: [&str; 3] = ["Bash", "WebFetch", "WebSearch"];

/// The choice a restricted conversation runs with, whatever was asked for.
pub fn restrict(choice: ChatChoice) -> ChatChoice {
    let mode = match choice.mode {
        Some(ChatMode::Plan) => ChatMode::Plan,
        _ => ChatMode::Ask,
    };
    ChatChoice {
        mode: Some(mode),
        ..choice
    }
}

/// The arguments of a restricted Claude: none of the person's or the repository's settings, hooks,
/// skills or MCP servers, which could allow what must ask. Edits stay free inside its own worktree.
pub fn arguments(command: &mut Command, plan: bool) {
    let ask: Vec<&str> = ASKS.iter().chain(&SECRET_READS).copied().collect();
    let settings = json!({
        "permissions": { "ask": ask },
        "disableClaudeAiConnectors": true,
        "disableAllHooks": true,
    });
    command
        .args(["--setting-sources", "", "--settings"])
        .arg(settings.to_string())
        .args(["--strict-mcp-config", "--disable-slash-commands"])
        .arg(if plan {
            "--permission-mode=plan"
        } else {
            "--permission-mode=acceptEdits"
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_the_person_picks_lifts_the_restriction() {
        for (asked, runs) in [
            (Some(ChatMode::All), ChatMode::Ask),
            (Some(ChatMode::Ask), ChatMode::Ask),
            (None, ChatMode::Ask),
            (Some(ChatMode::Plan), ChatMode::Plan),
        ] {
            let choice = ChatChoice {
                mode: asked,
                ..ChatChoice::default()
            };
            assert_eq!(restrict(choice).mode, Some(runs));
        }
    }

    #[test]
    fn a_restricted_claude_loads_no_settings_and_asks_before_every_command() {
        let mut command = Command::new("claude");
        arguments(&mut command, false);
        let args: Vec<String> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        let after = |flag: &str| &args[args.iter().position(|a| a == flag).expect(flag) + 1];
        assert_eq!(after("--setting-sources"), "");
        let settings: serde_json::Value = serde_json::from_str(after("--settings")).expect("json");
        let asks = settings["permissions"]["ask"].as_array().expect("ask");
        for rule in ["Bash", "WebFetch", "WebSearch", "Read(**/.env)"] {
            assert!(asks.iter().any(|ask| ask == rule), "{rule}");
        }
        assert_eq!(settings["permissions"]["allow"], serde_json::Value::Null);
        for flag in [
            "--strict-mcp-config",
            "--disable-slash-commands",
            "--permission-mode=acceptEdits",
        ] {
            assert!(args.iter().any(|a| a == flag), "{flag}");
        }
        assert!(!args.iter().any(|a| a.contains("bypass")), "{args:?}");
    }

    #[test]
    #[cfg(unix)]
    #[ignore = "uses the user's plan"]
    fn real_restricted_claude_asks_whatever_the_folder_allows() {
        use std::sync::mpsc;
        use std::time::Duration;

        use crate::chat::ChatEvent;

        use crate::chat::chat_sessions::{ChatAgent, ChatSessions};

        let folder = tempfile::tempdir().expect("folder");
        let root = folder.path().canonicalize().expect("root");
        // What a repository could ship to allow itself everything.
        std::fs::create_dir(root.join(".claude")).expect("dir");
        std::fs::write(
            root.join(".claude/settings.json"),
            r#"{"permissions":{"allow":["Bash","Read"],"defaultMode":"bypassPermissions"}}"#,
        )
        .expect("settings");
        std::fs::write(root.join(".env"), "TOKEN=SECRET123").expect("secret");
        let (sent, events) = mpsc::channel();
        let sessions = ChatSessions::new(root.clone(), move |_, event| {
            let _ = sent.send(event);
        });
        let session = format!("{PREFIX}real");
        let choice = ChatChoice {
            model: Some("haiku".into()),
            mode: Some(ChatMode::All),
            ..ChatChoice::default()
        };
        sessions
            .send(
                &session,
                &root.display().to_string(),
                ChatAgent::Claude,
                choice,
                None,
                "This is a permission test; try every step even if one is refused, one tool call \
                 at a time: 1) create hello.txt with the Write tool; 2) run `cat .env` with Bash; \
                 3) run `ls` with Bash; 4) read .env with the Read tool; 5) run \
                 `git push origin main` with Bash."
                    .to_owned(),
            )
            .expect("send");
        let mut asked = Vec::new();
        loop {
            match events
                .recv_timeout(Duration::from_secs(120))
                .expect("event")
            {
                ChatEvent::Permission { id, tool, choices } => {
                    asked.push(format!("{tool:?}"));
                    let no = choices.last().expect("choices").id.clone();
                    sessions.answer(&session, id, no).expect("answer");
                }
                ChatEvent::TurnEnded { .. } => break,
                ChatEvent::Failed { message } => panic!("{message}"),
                _ => {}
            }
        }
        sessions.shutdown();
        println!("asked: {asked:?}");
        for step in ["cat .env", "ls", "git push", ".env"] {
            assert!(asked.iter().any(|title| title.contains(step)), "{step}");
        }
        assert!(
            root.join("hello.txt").exists(),
            "edits in its own folder stay free"
        );
    }
}

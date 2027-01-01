use std::cell::Cell;
use std::sync::Arc;

use super::*;
use crate::bots::bot_folder::{self, NewBot};
use crate::storage::{NewChatMessage, PackedMessage};

struct Machine {
    _root: tempfile::TempDir,
    bots: PathBuf,
    database: Database,
}

impl Machine {
    fn new() -> Self {
        let root = tempfile::tempdir().expect("root");
        let bots = root.path().join("bots");
        std::fs::create_dir_all(&bots).expect("bots");
        let database = Database::open(&root.path().join("app.db")).expect("database");
        Self {
            _root: root,
            bots,
            database,
        }
    }

    fn moves(&self) -> BotMoves<'_> {
        BotMoves {
            bots: &self.bots,
            database: &self.database,
            triggers: None,
        }
    }

    fn bot(&self) -> String {
        let bot: NewBot = serde_json::from_value(json!({
            "name": "Ada", "color": "rose", "provider": "claude",
            "model": null, "instructions": "Be brief.", "team": null,
        }))
        .expect("new bot");
        let id = bot_folder::create(&self.bots, bot).expect("create").id;
        let dir = self.bots.join(&id);
        std::fs::write(dir.join("MEMORY.md"), "- likes tea").expect("memory");
        // With base64 around it, more than one piece.
        std::fs::write(dir.join("notes.bin"), vec![7_u8; CHUNK]).expect("file");
        std::fs::write(dir.join("mcp.json"), r#"{"secret":"S3CRET"}"#).expect("mcp");
        self.database
            .add_chat_message(&NewChatMessage {
                chat: &format!("bot:{id}:main"),
                worktree: "/old",
                agent: "claude",
                model: None,
                effort: None,
                mode: None,
                text: "remember me",
                images: &[],
                at: 5,
            })
            .expect("message");
        self.database
            .set_chat_agent_session(&format!("bot:{id}:main"), "claude-session")
            .expect("session");
        id
    }

    fn said(&self, id: &str) -> Vec<(String, String)> {
        self.database
            .chat_said(&format!("bot:{id}:main"))
            .expect("said")
    }

    fn has(&self, id: &str) -> bool {
        BotFolder::existing(&self.bots, id).is_ok()
    }
}

/// Moves `id`, losing the answer (or, `before`, the whole request) of the `fail`th call.
fn attempt(
    from: &Machine,
    to: &Machine,
    id: &str,
    fail: u32,
    before: bool,
    down: bool,
) -> Result<String, String> {
    let calls = Cell::new(0);
    let side = |machine: &Machine, is_destination: bool, request: MoveRequest| {
        calls.set(calls.get() + 1);
        let now = calls.get();
        if now == fail && before {
            return Err("lost".to_owned());
        }
        // A destination that stays out of reach also loses what follows.
        if down && is_destination && now > fail {
            return Err("unreachable".to_owned());
        }
        let answer = machine.moves().handle(request).map_err(|e| e.to_string());
        if now == fail {
            return Err("lost".to_owned());
        }
        answer
    };
    transfer(
        &mut |request| side(from, false, request),
        &mut |request| side(to, true, request),
        id,
        "there",
    )
}

#[test]
fn a_bot_moves_with_its_memory_and_conversations_but_not_its_secrets() {
    let (from, to) = (Machine::new(), Machine::new());
    let id = from.bot();
    assert_eq!(attempt(&from, &to, &id, 0, false, false), Ok(id.clone()));
    assert!(!from.has(&id) && to.has(&id));
    assert_eq!(
        to.said(&id),
        [("user".to_owned(), "remember me".to_owned())]
    );
    assert_eq!(
        std::fs::read_to_string(to.bots.join(&id).join("MEMORY.md")).ok(),
        Some("- likes tea".to_owned())
    );
    assert!(to.bots.join(&id).join("mcp.json").is_file());
    assert!(!to.bots.join(&id).join("secrets.json").exists());
    let session = to.database.chat_agent_session(&format!("bot:{id}:main"));
    assert_eq!(session.expect("session"), None);
    // The old copy is set aside, secrets and all, not deleted.
    let kept = std::fs::read_dir(from.bots.with_file_name("bots-moved"))
        .expect("archive")
        .flatten()
        .next()
        .expect("one");
    assert!(kept.path().join("bot/mcp.json").is_file());
    assert!(from.said(&id).is_empty());
    // And it can come back.
    assert_eq!(attempt(&to, &from, &id, 0, false, false), Ok(id.clone()));
    assert!(from.has(&id) && !to.has(&id));
    assert_eq!(from.said(&id).len(), 1);
}

#[test]
fn a_failure_at_any_step_neither_loses_nor_duplicates_the_bot() {
    // Pack, Received, two Reads and Writes, Commit, Archive.
    for fail in 1..=8 {
        for (before, down) in [(true, false), (false, false), (true, true), (false, true)] {
            let (from, to) = (Machine::new(), Machine::new());
            let id = from.bot();
            let _ = attempt(&from, &to, &id, fail, before, down);
            let held = moving(&from.bots.join(&id)).is_some();
            let usable = usize::from(from.has(&id) && !held) + usize::from(to.has(&id));
            assert!(usable <= 1, "two at {fail} {before} {down}");
            assert!(
                from.has(&id) || to.has(&id),
                "lost at {fail} {before} {down}"
            );
            // Asking again finishes it.
            if from.has(&id) {
                assert_eq!(
                    attempt(&from, &to, &id, 0, false, false),
                    Ok(id.clone()),
                    "{fail} {before} {down}"
                );
            }
            assert!(!from.has(&id) && to.has(&id), "{fail} {before} {down}");
            assert_eq!(to.said(&id).len(), 1);
        }
    }
}

#[test]
fn giving_up_makes_sure_no_late_commit_can_happen() {
    let (from, to) = (Machine::new(), Machine::new());
    let id = from.bot();
    let packed: Packed = serde_json::from_value(
        from.moves()
            .handle(MoveRequest::Pack {
                id: id.clone(),
                to: "there".into(),
            })
            .expect("pack"),
    )
    .expect("packed");
    let done = give_up(
        &mut |request| from.moves().handle(request).map_err(|e| e.to_string()),
        &mut |request| to.moves().handle(request).map_err(|e| e.to_string()),
        &id,
        &packed.transfer,
    );
    assert_eq!(done, Ok(false));
    assert!(from.has(&id) && moving(&from.bots.join(&id)).is_none());
    let late = to.moves().handle(MoveRequest::Commit {
        transfer: packed.transfer,
        sha256: packed.sha256,
    });
    assert!(late.is_err() && !to.has(&id));
}

#[test]
fn a_package_cannot_write_outside_the_bot_nor_replace_another() {
    let machine = Machine::new();
    let id = machine.bot();
    let commit = |package: Value| {
        let bytes = serde_json::to_vec(&package).expect("bytes");
        let transfer = uuid::Uuid::new_v4().simple().to_string();
        machine
            .moves()
            .handle(MoveRequest::Write {
                transfer: transfer.clone(),
                offset: 0,
                data: STANDARD.encode(&bytes),
            })
            .expect("write");
        machine.moves().handle(MoveRequest::Commit {
            transfer,
            sha256: digest(&bytes),
        })
    };
    let escaping = json!({"version":1,"bot":"eve","chats":[],
        "files":[{"path":"../x","data":"","executable":false}]});
    assert!(commit(escaping).is_err());
    let taken = json!({"version":1,"bot":id,"chats":[],"files":[]});
    assert!(commit(taken).is_err());
    let foreign = json!({"version":1,"bot":"eve","files":[],"chats":[PackedChat {
        id: format!("bot:{id}:main"), agent: "claude".into(), title: String::new(),
        started_at: 0, model: None, effort: None, mode: None,
        messages: Vec::<PackedMessage>::new(),
    }]});
    assert!(commit(foreign).is_err());
    assert_eq!(machine.said(&id).len(), 1);
}

#[test]
fn a_bot_takes_its_own_channel_and_rules_and_a_shared_channel_holds_it() {
    let (from, to) = (Machine::new(), Machine::new());
    let id = from.bot();
    let mut second: NewBot = serde_json::from_value(json!({
        "name": "Bia", "color": "sky", "provider": "chatgpt",
        "model": null, "instructions": "Be Bia.", "team": null,
    }))
    .expect("new bot");
    second.team = None;
    let other = bot_folder::create(&from.bots, second).expect("bia").id;
    let channels = from.bots.with_file_name("channels");
    let made = |members: &[&str]| channel::NewChannel {
        name: "Ops".into(),
        members: members.iter().map(|bot| (*bot).to_owned()).collect(),
    };
    channel::restore(&channels, &from.bots, "ops", made(&[&id, &other])).expect("shared");
    assert!(attempt(&from, &to, &id, 0, false, false).is_err());
    assert!(from.has(&id) && moving(&from.bots.join(&id)).is_none());

    channel::restore(&channels, &from.bots, "ops", made(&[&id])).expect("own");
    McpPolicyStore::new(from.bots.with_file_name(mcp_policy_store::FILE_NAME))
        .set_protection(&id, "crm", crate::bots::mcp_policy::Protection::All)
        .expect("rule");
    assert_eq!(attempt(&from, &to, &id, 0, false, false), Ok(id.clone()));
    assert!(channel::open(&to.bots.with_file_name("channels"), "ops").is_ok());
    assert!(channel::open(&channels, "ops").is_err());
    let rules = McpPolicyStore::new(to.bots.with_file_name(mcp_policy_store::FILE_NAME));
    assert_eq!(rules.rules_of(&id).expect("rules").len(), 1);
}

#[test]
fn a_trigger_the_destination_cannot_make_again_is_named_to_the_person() {
    let machine = Machine::new();
    let id = machine.bot();
    // A computer with no GitHub grant for the bot, as a new arrival is.
    let connections = Arc::new(bot_connections::BotConnections::new(
        machine.bots.with_file_name("bot-connections.json"),
    ));
    let triggers = Arc::new(BotTriggers::new(machine.bots.clone(), connections));
    let moves = BotMoves {
        triggers: Some(&triggers),
        ..machine.moves()
    };
    let config: TriggerConfig = serde_json::from_value(json!({
        "name": "Review PRs", "sourceId": "old", "events": ["github.pull_request.opened"],
        "targetBranch": null, "label": null, "ignoreDrafts": false, "instructions": "Review it.",
        "skill": null, "allowPublish": false, "checkProfile": null,
    }))
    .expect("config");
    let packed = [PackedTrigger {
        kind: ConnectionKind::GithubEvents,
        repo: "acme/app".into(),
        config,
    }];
    assert_eq!(moves.restore_triggers(&id, &packed), ["Review PRs"]);
    assert_eq!(
        machine.moves().restore_triggers(&id, &packed),
        ["Review PRs"]
    );
}

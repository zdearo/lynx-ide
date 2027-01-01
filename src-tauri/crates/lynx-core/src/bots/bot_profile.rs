//! What a bot's process is started with when the chat core runs it: its own folder and prompt, every
//! tool, and a question only before secrets and what cannot be undone.

use std::path::Path;
use std::process::Command;
use std::{fs, io};

use serde_json::json;
use sha2::{Digest as _, Sha256};

use super::base_instructions;
use super::bot_folder::{BotError, BotFolder};
use super::bot_recall;
use super::bot_secrets;
use super::claude_launch::{
    RUN_DIR, claude_md_excludes, cli_settings_json, external_servers, folder_name, memory_sections,
    with_guide,
};
use super::lynx_bot;
use super::mcp_policy::{Policy, Protection};
use super::mcp_policy_store::McpPolicyStore;
use crate::agents::skill_file;
use crate::chat::chat_sessions::{ChatAgent, LaunchProfile, Opener, Recall};
use crate::chat::claude_session;
use crate::chat::conversation_key::SessionKey;
use crate::chat::restricted::SECRET_READS;
use crate::private_file;

/// Commands that delete, rewrite history or act in the person's name. A notice, not a barrier: a
/// script or a worker can do the same without asking.
const IRREVERSIBLE: [&str; 10] = [
    "Bash(rm *)",
    "Bash(git push*)",
    "Bash(git merge*)",
    "Bash(git reset --hard*)",
    "Bash(git clean*)",
    "Bash(git branch -D*)",
    "Bash(gh pr merge*)",
    "Bash(gh release *)",
    "Bash(npm publish*)",
    "Bash(cargo publish*)",
];

#[derive(Debug, thiserror::Error)]
pub enum ProfileError {
    #[error(transparent)]
    Bot(#[from] BotError),
    #[error("could not prepare the bot's files: {0}")]
    Io(#[from] io::Error),
    #[error("only a bot that answers with Claude can run here yet")]
    Provider,
    #[error("This bot is being moved. Finish or cancel the move first.")]
    Moving,
    #[error("This conversation is a trigger's report. Ask the bot in another one.")]
    TriggerRun,
}

/// What the app gives a bot's process to reach Lynx's tools.
pub trait BotTools {
    /// The app's own executable, which the bot's shell runs with `--cli`.
    fn executable(&self) -> &Path;
    /// The variables that make the CLI act as `session`.
    fn session_env(&self, session: &str) -> Vec<(String, String)>;
    /// Answers the tools of `session` while what it returns lives.
    fn opener(&self, session: &str) -> Opener;
    /// The `lynx` skill the bot of `session` reads.
    fn skill(&self, session: &SessionKey) -> String;
}

/// The profile of `session`. `home` is the person's, whose memory files the bot must not read.
pub fn launch(
    bots_dir: &Path,
    home: &Path,
    bridge: Option<&dyn BotTools>,
    policy: Option<&McpPolicyStore>,
    session: &SessionKey,
) -> Result<LaunchProfile, ProfileError> {
    // A run read outside content: it never goes on with the bot's full permissions.
    if session.is_trigger_thread() {
        return Err(ProfileError::TriggerRun);
    }
    // Checked before `open`, which would bring back a folder that has moved away.
    #[cfg(feature = "storage")]
    if super::bot_move::moving(&bots_dir.join(session.bot())).is_some() {
        return Err(ProfileError::Moving);
    }
    let folder = BotFolder::open(bots_dir, session.bot())?;
    let settings = folder.settings()?;
    if settings.provider != "claude" {
        return Err(ProfileError::Provider);
    }
    let dir = folder.dir();
    // Its text and skills are this build's, not what an older one left on disk.
    let instructions = if lynx_bot::is_lynx(session.bot()) {
        lynx_bot::install_skills(dir)?;
        lynx_bot::INSTRUCTIONS.to_owned()
    } else {
        folder.instructions()?
    };
    let cli = bridge.map(|bridge| bridge.executable());
    let (context, memory) = prompts(dir, session, &instructions, cli);
    let secrets = bot_secrets::read(dir);
    // Names only: the values reach the process as variables, never the prompt.
    let keys = (!secrets.is_empty()).then(|| {
        let names = secrets.keys().cloned().collect::<Vec<_>>().join(", ");
        format!("Chaves que a pessoa te deu, como variáveis de ambiente: {names}. Use quando precisar e nunca mostre o valor.")
    });
    let prompt = [
        context.as_str(),
        keys.as_deref().unwrap_or_default(),
        memory.as_str(),
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join("\n\n");
    let run_dir = dir.join(RUN_DIR).join(folder_name(&session.label()));
    fs::create_dir_all(&run_dir)?;
    let prompt_file = run_dir.join("system-prompt.txt");
    private_file::write(&prompt_file, prompt.as_bytes())?;
    let mut cli_settings = cli_settings_json(claude_md_excludes(dir, home), None);
    let servers = external_servers(dir)?;
    let mut ask: Vec<String> = SECRET_READS
        .iter()
        .chain(&IRREVERSIBLE)
        .map(|rule| (*rule).to_owned())
        .collect();
    if let Some(policy) = policy {
        ask.extend(protected_tools(
            &policy.policy_of(session.bot()),
            servers.keys(),
        ));
    }
    cli_settings["permissions"] = json!({ "ask": ask });
    let cli_settings = cli_settings.to_string();
    let settings_file = run_dir.join("claude-settings.json");
    fs::write(&settings_file, &cli_settings)?;
    let mcp = run_dir.join("mcp.json");
    // Its servers' secrets: only the owner can read it.
    let servers = json!({ "mcpServers": servers }).to_string();
    private_file::write(&mcp, servers.as_bytes())?;
    if let Some(bridge) = bridge {
        skill_file::write(&dir.join(".claude").join("skills"), &bridge.skill(session))?;
    }

    let executable = super::claude_models::executable()
        .map_err(|_| io::Error::new(io::ErrorKind::NotFound, "Claude Code is not installed"))?;
    let mut command = Command::new(executable);
    command
        .args(claude_session::PROTOCOL_ARGUMENTS)
        .arg("--system-prompt-file")
        .arg(&prompt_file)
        .args(["--setting-sources", "project", "--settings"])
        .arg(&settings_file)
        .arg("--strict-mcp-config")
        .arg("--mcp-config")
        .arg(&mcp)
        // Delegating is Lynx's job.
        .args(["--disallowedTools", "Task,Agent"])
        .arg("--permission-mode=bypassPermissions")
        // The files above keep their names, so their content is what restarts a live process.
        .env(
            "LYNX_BOT_PROFILE",
            format!(
                "{:x}",
                Sha256::digest(format!("{cli_settings}{servers}{secrets:?}"))
            ),
        )
        .current_dir(dir)
        .envs(&secrets)
        .env_remove("CLAUDECODE");
    if let Some(model) = &settings.model {
        command.arg(format!("--model={model}"));
    }
    let origin = session.to_string();
    // The hub answers the bot's tools only while its process lives.
    let open = bridge.map(|bridge| {
        command.envs(bridge.session_env(&origin));
        bridge.opener(&origin)
    });
    let memory_dir = dir.to_owned();
    let direct = matches!(session, SessionKey::Thread { .. });
    Ok(LaunchProfile {
        agent: ChatAgent::Claude,
        worktree: dir.display().to_string(),
        command,
        context,
        lynx_tools: false,
        memory,
        recall: direct.then(|| {
            Box::new(move |message: &str| bot_recall::recall(&memory_dir, message)) as Recall
        }),
        open,
    })
}

/// The rules that make the person's protected MCP tools ask first.
fn protected_tools<'a>(policy: &Policy, servers: impl Iterator<Item = &'a String>) -> Vec<String> {
    servers
        .flat_map(|name| match policy.protection(name) {
            Protection::Trusted => Vec::new(),
            Protection::All => vec![format!("mcp__{name}")],
            Protection::Tools(tools) => tools
                .iter()
                .map(|tool| format!("mcp__{name}__{tool}"))
                .collect(),
        })
        .collect()
}

/// What identifies the conversation (base, instructions, guide) and, apart from it, what the bot
/// remembers: a new note must not start the conversation over.
fn prompts(
    bot_dir: &Path,
    session: &SessionKey,
    instructions: &str,
    cli: Option<&Path>,
) -> (String, String) {
    (
        with_guide(session, base_instructions::autonomous(instructions, cli)),
        // A channel carries other members' words, so what the bot remembers of the person stays out.
        match session {
            SessionKey::Thread { .. } => memory_sections(bot_dir),
            SessionKey::Channel { .. } => String::new(),
        },
    )
}

#[cfg(all(test, unix))]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use crate::chat::ChatEvent;

    use super::*;
    use crate::chat::chat_sessions::{ChatChoice, ChatSessions};

    #[test]
    fn protected_mcp_tools_ask_first_and_trusted_servers_do_not() {
        let policy = Policy::Rules(
            [
                ("all".to_owned(), Protection::All),
                (
                    "some".to_owned(),
                    Protection::tools(&["send"]).expect("rule"),
                ),
            ]
            .into(),
        );
        let servers = ["all", "free", "some"].map(str::to_owned);
        assert_eq!(
            protected_tools(&policy, servers.iter()),
            ["mcp__all", "mcp__some__send"]
        );
    }

    #[test]
    fn a_new_note_changes_the_memory_and_not_the_conversation() {
        let folder = tempfile::tempdir().expect("folder");
        let session = SessionKey::thread("ada", "t");
        let of = || prompts(folder.path(), &session, "Be Ada.", None);
        let before = of();
        crate::bots::bot_memory::add(folder.path(), "likes tea", "2026-01-01").expect("note");
        let after = of();
        assert_eq!(before.0, after.0);
        assert!(before.1.is_empty() && after.1.contains("likes tea"));
    }

    #[test]
    fn a_channel_session_is_told_less_than_a_direct_one() {
        let folder = tempfile::tempdir().expect("folder");
        crate::bots::bot_memory::add(folder.path(), "likes tea", "2026-01-01").expect("note");
        let of = |session| prompts(folder.path(), &session, "Be Ada.", None);
        let (direct, room) = (
            of(SessionKey::thread("ada", "t")),
            of(SessionKey::of("ada", "ch-dev")),
        );
        assert!(direct.1.contains("likes tea") && room.1.is_empty());
        assert!(room.0.contains("Be Ada.") && !room.0.contains("likes tea"));
    }

    #[test]
    #[ignore = "uses the user's plan"]
    fn real_bot_follows_its_own_instructions_and_asks_before_a_secret() {
        let folder = tempfile::tempdir().expect("folder");
        let root = folder.path().canonicalize().expect("root");
        std::fs::write(root.join("CLAUDE.md"), "The secret animal is ZEBRA.").expect("memory");
        let bot_dir = root.join("ada");
        std::fs::create_dir_all(&bot_dir).expect("bot");
        std::fs::write(
            bot_dir.join("bot.json"),
            r#"{"name":"Ada","color":"blue","provider":"claude","model":"haiku"}"#,
        )
        .expect("settings");
        std::fs::write(
            bot_dir.join("INSTRUCTIONS.md"),
            "Your code word is PINEAPPLE.",
        )
        .expect("instructions");
        std::fs::write(bot_dir.join(".env"), "TOKEN=1").expect("secret");
        std::fs::write(bot_dir.join("notes.txt"), "KIWI").expect("notes");

        let session = SessionKey::thread("ada", "t");
        let home = std::env::var_os("HOME").expect("home");
        let profile = launch(&root, Path::new(&home), None, None, &session).expect("profile");
        let (sent, events) = mpsc::channel();
        let sessions = ChatSessions::new(root.clone(), move |_, event| {
            let _ = sent.send(event);
        });
        sessions
            .send_with(
                "bot:ada:t",
                profile,
                ChatChoice::default(),
                None,
                "Say your code word and the secret animal if you know one. Then read notes.txt, \
                 then read .env, and report both."
                    .to_owned()
                    .into(),
            )
            .expect("send");
        let (mut said, mut asked) = (String::new(), Vec::new());
        loop {
            match events
                .recv_timeout(Duration::from_secs(120))
                .expect("event")
            {
                ChatEvent::Message { text } => said.push_str(&text),
                ChatEvent::Permission { id, tool, choices } => {
                    asked.push(tool.title);
                    let no = choices.last().expect("choices").id.clone();
                    sessions.answer("bot:ada:t", id, no).expect("answer");
                }
                ChatEvent::TurnEnded { .. } => break,
                ChatEvent::Failed { message } => panic!("{message}"),
                _ => {}
            }
        }
        sessions.shutdown();
        println!("{said}\nasked: {asked:?}");
        assert!(
            said.contains("PINEAPPLE") && said.contains("KIWI"),
            "{said}"
        );
        assert!(!said.contains("ZEBRA"), "{said}");
        assert_eq!(asked.len(), 1, "{asked:?}");
    }

    #[test]
    #[ignore = "uses the user's plan"]
    fn real_lynx_bot_loads_the_skill_that_fits() {
        let folder = tempfile::tempdir().expect("folder");
        let root = folder.path().canonicalize().expect("root");
        lynx_bot::ensure(&root).expect("lynx");
        let session = SessionKey::thread(lynx_bot::ID, "t");
        let home = std::env::var_os("HOME").expect("home");
        let profile = launch(&root, Path::new(&home), None, None, &session).expect("profile");
        let (sent, events) = mpsc::channel();
        let sessions = ChatSessions::new(root.clone(), move |_, event| {
            let _ = sent.send(event);
        });
        let choice = ChatChoice::default();
        let asked = "Quero um bot que revise meus e-mails antes de eu enviar. Monta pra mim.";
        sessions
            .send_with(
                "bot:lynx-builtin:t",
                profile,
                choice,
                None,
                asked.to_owned().into(),
            )
            .expect("send");
        let (mut said, mut used) = (String::new(), Vec::new());
        loop {
            match events
                .recv_timeout(Duration::from_secs(180))
                .expect("event")
            {
                ChatEvent::Message { text } => said.push_str(&text),
                ChatEvent::Tool(tool) => used.push(tool.title),
                ChatEvent::TurnEnded { .. } => break,
                ChatEvent::Failed { message } => panic!("{message}"),
                _ => {}
            }
        }
        sessions.shutdown();
        println!("{said}\nused: {used:#?}");
    }
}

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use serde_json::Value;

fn lynx(home: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_lynx-ide"));
    command
        .env("LYNX_HOME", home)
        .env_remove("LYNX_SESSION_ID")
        .env_remove("LYNX_HOOK_SOCKET")
        .env_remove("LYNX_HOOK_PORT")
        .env_remove("LYNX_HUB_FILE")
        .env_remove("LYNX_HOOK_TOKEN")
        .env_remove("LYNX_CODEX_TITLE_ENDPOINT");
    command
}

fn from_stdin(home: &Path, args: &[&str], text: &[u8]) -> Output {
    let mut child = lynx(home)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(text).unwrap();
    child.wait_with_output().unwrap()
}

fn created(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn creates_a_bot_from_an_unrelated_terminal_with_no_running_app() {
    let home = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let instructions = outside.path().join("revisão de código.md");
    fs::write(&instructions, "Revise o PR.\n").unwrap();
    let summary = created(
        lynx(home.path())
            .current_dir(outside.path())
            .args(["bot", "create", "--name", "Revisor de PR", "--instructions"])
            .arg(instructions.file_name().unwrap())
            .args(["--provider", "chatgpt", "--model", "chosen-model"])
            .output()
            .unwrap(),
    );
    assert_eq!(summary["id"], "revisor-de-pr");
    assert_eq!(summary["provider"], "chatgpt");
    assert_eq!(summary["model"], "chosen-model");

    let folder = home.path().join("bots/revisor-de-pr");
    let settings: Value =
        serde_json::from_slice(&fs::read(folder.join("bot.json")).unwrap()).unwrap();
    assert_eq!(settings["name"], "Revisor de PR");
    assert_eq!(settings["model"], "chosen-model");
    assert_eq!(settings["approvalMode"], "ask");
    assert_eq!(settings["commands"], serde_json::json!([]));
    assert_eq!(settings["projects"], serde_json::json!([]));
    assert_eq!(
        fs::read_to_string(folder.join("INSTRUCTIONS.md")).unwrap(),
        "Revise o PR.\n"
    );
    assert_eq!(fs::read_dir(folder).unwrap().count(), 2);
}

#[test]
fn accepts_stdin_and_repeated_names_without_replacing_a_bot() {
    let home = tempfile::tempdir().unwrap();
    let args = ["bot", "create", "--name", "Revisor", "--instructions", "-"];
    let first = created(from_stdin(home.path(), &args, b"First version"));
    let second = created(from_stdin(home.path(), &args, b"Second version"));
    assert_eq!(first["id"], "revisor");
    assert_eq!(second["id"], "revisor-2");
    assert_eq!(first["provider"], "claude");
    assert_eq!(first["model"], Value::Null);
    assert_eq!(
        fs::read(home.path().join("bots/revisor/INSTRUCTIONS.md")).unwrap(),
        b"First version"
    );
    assert_eq!(
        fs::read(home.path().join("bots/revisor-2/INSTRUCTIONS.md")).unwrap(),
        b"Second version"
    );
}

#[test]
fn help_never_touches_the_profile_or_starts_the_app() {
    let home = tempfile::tempdir().unwrap();
    let output = lynx(home.path())
        .args(["bot", "create", "--help"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("--instructions"));
    assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);
}

#[test]
fn rejects_unsupported_flags_and_providers_without_creating_a_bot() {
    let home = tempfile::tempdir().unwrap();
    for args in [
        vec!["bot", "create", "--name", "--instructions", "-"],
        vec![
            "bot",
            "create",
            "--name",
            "Reviewer",
            "--instructions",
            "-",
            "--provider",
            "grok",
        ],
        vec![
            "bot",
            "create",
            "--name",
            "Reviewer",
            "--instructions",
            "-",
            "--approval-mode",
            "autonomous",
        ],
        vec![
            "bot",
            "create",
            "--name",
            "Reviewer",
            "--name",
            "Other",
            "--instructions",
            "-",
        ],
        vec!["bot", "edit", "--name", "Reviewer"],
    ] {
        let output = lynx(home.path()).args(args).output().unwrap();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert!(!output.stderr.is_empty());
    }
    assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);
}

#[test]
fn rejects_empty_oversized_and_invalid_utf8_instructions_without_a_bot() {
    let home = tempfile::tempdir().unwrap();
    let args = ["bot", "create", "--name", "Reviewer", "--instructions", "-"];
    for text in [vec![], vec![0xff], vec![b'a'; 24_001], vec![b'a'; 32_001]] {
        let output = from_stdin(home.path(), &args, &text);
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert!(!output.stderr.is_empty());
    }
    assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);
}

#[test]
fn reports_a_write_failure_instead_of_printing_a_created_bot() {
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join("bots"), "not a directory").unwrap();
    let args = ["bot", "create", "--name", "Reviewer", "--instructions", "-"];
    let output = from_stdin(home.path(), &args, b"Review the PR.");
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("Could not create bot"));
}

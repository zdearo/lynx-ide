//! The agent CLIs Lynx knows by name. A session started from one of them is an agent session:
//! it gets a status and shows up in the sidebar. Plain shells never do.

use serde::{Deserialize, Serialize};
use specta::Type;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Type,
)]
#[serde(rename_all = "camelCase")]
pub enum HarnessId {
    Claude,
    Codex,
    Opencode,
    Omp,
}

struct HarnessSpec {
    id: HarnessId,
    /// The name the relay and the hook commands use: `--agent-hook <name>`.
    name: &'static str,
    /// The program the user types, which is how Lynx finds the agent on the computer.
    executable: &'static str,
    /// The name the screen shows for the agent, such as on a team member's card.
    label: &'static str,
    /// The flag that starts the agent without its permission prompts (YOLO mode). Read from each
    /// CLI's --help where it is installed.
    yolo: &'static str,
}

const HARNESSES: &[HarnessSpec] = &[
    HarnessSpec {
        id: HarnessId::Claude,
        name: "claude",
        executable: "claude",
        label: "Claude Code",
        yolo: "--dangerously-skip-permissions",
    },
    HarnessSpec {
        id: HarnessId::Codex,
        name: "codex",
        executable: "codex",
        label: "Codex",
        yolo: "--dangerously-bypass-approvals-and-sandbox",
    },
    HarnessSpec {
        id: HarnessId::Opencode,
        name: "opencode",
        executable: "opencode",
        label: "OpenCode",
        yolo: "--auto",
    },
    HarnessSpec {
        id: HarnessId::Omp,
        name: "omp",
        executable: "omp",
        label: "OMP",
        yolo: "--auto-approve",
    },
];

/// The harness a typed command starts, judged by its program name: `claude`, `/usr/bin/codex`
/// and `opencode.exe` all match. Arguments after the program do not matter.
pub fn harness_for_command(command: &str) -> Option<HarnessId> {
    harness_of_program(command.split_whitespace().next()?)
}

/// The harness a single program is, by its file name. The program may be a path with spaces in it.
fn harness_of_program(program: &str) -> Option<HarnessId> {
    let name = program_name(program)?;
    HARNESSES
        .iter()
        .find(|spec| spec.executable.eq_ignore_ascii_case(name))
        .map(|spec| spec.id)
}

/// A program's name without its folder or extension, for both `/` and `\` paths:
/// `/usr/bin/codex`, `C:\Users\Some Name\claude.exe`.
fn program_name(path: &str) -> Option<&str> {
    let file = path.rsplit(['/', '\\']).next()?;
    let name = match file.rfind('.') {
        Some(dot) if dot > 0 => &file[..dot],
        _ => file,
    };
    (!name.is_empty()).then_some(name)
}

pub const CODEX_TUI_FLAG: &str = "--codex-tui";

/// Programs that run a script, so the script is what names the agent: `node .../claude`.
const RUNTIMES: &[&str] = &[
    "node", "nodejs", "bun", "deno", "python", "python3", "sh", "bash", "zsh", "dash",
];

/// The harness a running job is, from its argument list. The job's program names the agent, or
/// the script a runtime was given. Other arguments do not count, so `vim claude.md` is not an agent.
pub fn harness_of_job(argv: &[String]) -> Option<HarnessId> {
    let program = argv.first()?;
    // The local App Server and TUI run under Lynx's foreground terminal job.
    if argv.get(1).is_some_and(|arg| arg == CODEX_TUI_FLAG) {
        return Some(HarnessId::Codex);
    }
    if let Some(harness) = harness_of_program(program) {
        return Some(harness);
    }
    let name = program_name(program)?;
    if RUNTIMES
        .iter()
        .any(|runtime| runtime.eq_ignore_ascii_case(name))
    {
        return harness_of_program(argv.get(1)?);
    }
    None
}

/// Every harness Lynx supports, in the order the settings list them.
pub fn supported() -> impl Iterator<Item = HarnessId> {
    HARNESSES.iter().map(|spec| spec.id)
}

/// The program a harness runs as, which is also how Lynx finds it on the computer.
pub fn executable_name(harness: HarnessId) -> &'static str {
    HARNESSES
        .iter()
        .find(|spec| spec.id == harness)
        .map_or("", |spec| spec.executable)
}

/// The name a harness goes by in hook commands and in the relay.
pub fn harness_name(harness: HarnessId) -> &'static str {
    HARNESSES
        .iter()
        .find(|spec| spec.id == harness)
        .map_or("", |spec| spec.name)
}

/// The name the screen shows for a harness.
pub fn harness_label(harness: HarnessId) -> &'static str {
    HARNESSES
        .iter()
        .find(|spec| spec.id == harness)
        .map_or("", |spec| spec.label)
}

/// The flag that starts a harness's agent without its permission prompts.
pub fn yolo_flag(harness: HarnessId) -> &'static str {
    HARNESSES
        .iter()
        .find(|spec| spec.id == harness)
        .map_or("", |spec| spec.yolo)
}

/// The arguments that resume a conversation of this harness by the id the agent gave it.
pub fn resume_arguments(harness: HarnessId, resume_id: &str) -> Vec<String> {
    let flag = match harness {
        HarnessId::Claude | HarnessId::Omp => "--resume",
        HarnessId::Opencode => "--session",
        HarnessId::Codex => return vec!["resume".to_owned(), resume_id.to_owned()],
    };
    vec![flag.to_owned(), resume_id.to_owned()]
}

/// The harness with this name, as a relay or a hook command names it.
pub fn harness_named(name: &str) -> Option<HarnessId> {
    HARNESSES
        .iter()
        .find(|spec| spec.name.eq_ignore_ascii_case(name))
        .map(|spec| spec.id)
}

/// The settings an unattended agent starts with, as JSON. Nobody answers its first-run prompts, so the ones that
/// would stop it are turned off: the bypass warning and the renderer choice. Only Claude Code takes these keys.
pub fn unattended_settings(harness: HarnessId) -> Option<&'static str> {
    match harness {
        HarnessId::Claude => Some(r#"{"skipDangerousModePermissionPrompt":true,"tui":"default"}"#),
        HarnessId::Codex | HarnessId::Opencode | HarnessId::Omp => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bare_program_name_is_recognised() {
        assert_eq!(harness_for_command("claude"), Some(HarnessId::Claude));
        assert_eq!(harness_for_command("codex"), Some(HarnessId::Codex));
        assert_eq!(harness_for_command("opencode"), Some(HarnessId::Opencode));
    }

    #[test]
    fn arguments_and_paths_do_not_hide_the_program() {
        assert_eq!(
            harness_for_command("claude --resume  abc"),
            Some(HarnessId::Claude)
        );
        assert_eq!(
            harness_for_command("/opt/bin/codex --model x"),
            Some(HarnessId::Codex)
        );
        assert_eq!(
            harness_for_command("  OpenCode.exe"),
            Some(HarnessId::Opencode)
        );
    }

    #[test]
    fn a_harness_can_be_named_directly() {
        assert_eq!(harness_named("claude"), Some(HarnessId::Claude));
        assert_eq!(harness_named("Codex"), Some(HarnessId::Codex));
        assert_eq!(harness_named("mystery"), None);
    }

    #[test]
    fn other_commands_are_not_agents() {
        assert_eq!(harness_for_command("npm test"), None);
        assert_eq!(harness_for_command("claude-tools"), None);
        assert_eq!(harness_for_command("echo claude"), None);
        assert_eq!(harness_for_command("   "), None);
    }

    #[test]
    fn a_job_is_the_agent_it_runs_as_a_program_or_as_a_script() {
        let job = |args: &[&str]| args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            harness_of_job(&job(&["claude", "--model", "x"])),
            Some(HarnessId::Claude)
        );
        assert_eq!(
            harness_of_job(&job(&["node", "/usr/local/bin/codex"])),
            Some(HarnessId::Codex)
        );
        assert_eq!(
            harness_of_job(&job(&["/bin/sh", "/tmp/fake/claude"])),
            Some(HarnessId::Claude)
        );
    }

    #[test]
    fn a_job_that_only_mentions_an_agent_is_not_one() {
        let job = |args: &[&str]| args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
        assert_eq!(harness_of_job(&job(&["vim", "claude.md"])), None);
        assert_eq!(harness_of_job(&job(&["node", "server.js", "codex"])), None);
        assert_eq!(harness_of_job(&[]), None);
    }

    #[test]
    fn a_windows_path_with_spaces_still_names_the_agent() {
        let job = |args: &[&str]| args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            harness_of_job(&job(&[
                r"C:\Users\Some Name\AppData\Roaming\npm\claude.cmd",
                "--model",
                "x",
            ])),
            Some(HarnessId::Claude)
        );
        assert_eq!(
            harness_of_job(&job(&[
                r"C:\Program Files\nodejs\node.exe",
                r"C:\Users\Some Name\AppData\Roaming\npm\codex",
            ])),
            Some(HarnessId::Codex)
        );
        assert_eq!(
            harness_for_command(r"C:\Tools\opencode.exe --help"),
            Some(HarnessId::Opencode)
        );
    }

    #[test]
    fn each_harness_resumes_a_conversation_by_its_own_arguments() {
        assert_eq!(
            resume_arguments(HarnessId::Claude, "abc"),
            ["--resume", "abc"]
        );
        assert_eq!(resume_arguments(HarnessId::Codex, "abc"), ["resume", "abc"]);
        assert_eq!(
            resume_arguments(HarnessId::Opencode, "abc"),
            ["--session", "abc"]
        );
    }
}

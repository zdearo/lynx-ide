//! The presets a new terminal offers: a plain shell, then one per agent Lynx supports. The screen
//! only lists them; the command, the label and the YOLO flag come from `harness.rs`.

use serde::Serialize;
use specta::Type;

use super::harness::{
    HarnessId, executable_name, harness_label, harness_name, supported, yolo_flag,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum PresetKind {
    Shell,
    Agent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TerminalPreset {
    pub id: String,
    pub label: String,
    /// The program typed into the shell; null for a plain shell.
    pub command: Option<String>,
    /// The flag that starts the agent without its permission prompts; null when there is none.
    pub yolo: Option<String>,
    /// The agent this preset starts; null for a plain shell.
    pub harness: Option<HarnessId>,
    pub kind: PresetKind,
}

/// The shell first, then every supported agent in the order Settings lists them.
pub fn presets() -> Vec<TerminalPreset> {
    let shell = TerminalPreset {
        id: "shell".to_owned(),
        label: "Shell".to_owned(),
        command: None,
        yolo: None,
        harness: None,
        kind: PresetKind::Shell,
    };
    std::iter::once(shell)
        .chain(supported().map(|harness| TerminalPreset {
            id: harness_name(harness).to_owned(),
            label: harness_label(harness).to_owned(),
            command: Some(executable_name(harness).to_owned()),
            yolo: Some(yolo_flag(harness).to_owned()),
            harness: Some(harness),
            kind: PresetKind::Agent,
        }))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_agent_has_a_command_a_label_and_a_yolo_flag() {
        let agents: Vec<_> = presets()
            .into_iter()
            .filter(|preset| preset.kind == PresetKind::Agent)
            .collect();
        assert_eq!(agents.len(), supported().count());
        for preset in agents {
            assert!(preset.command.is_some_and(|command| !command.is_empty()));
            assert!(!preset.label.is_empty());
            assert!(preset.yolo.is_some_and(|flag| flag.starts_with("--")));
            assert!(preset.harness.is_some());
        }
    }

    #[test]
    fn the_shell_comes_first_and_names_no_agent() {
        let list = presets();
        assert_eq!(list[0].id, "shell");
        assert_eq!(list[0].kind, PresetKind::Shell);
        assert_eq!(list[0].command, None);
        assert_eq!(list[0].yolo, None);
        assert_eq!(list[0].harness, None);
    }
}

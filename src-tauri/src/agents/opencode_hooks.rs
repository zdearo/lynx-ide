//! OpenCode 1 loads a server plugin. OpenCode 2 discovers a TUI entry point, which
//! owns the correct terminal even when several terminals share one OpenCode server.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::activity::HookEvent;
use super::hook_install::{HookInstallError, HookInstallState, HookInstallStatus};
use super::plugin_file::PluginFileTarget;

/// The plugin's file name. Its first line marks it as Lynx's, so removal never touches another.
const FILE_NAME: &str = "lynx-agent-status.js";
const TUI_DIR: &str = "lynx-agent-status-tui";
const STATUS_EVENT: &str = "lynx.session.status";
const PLUGIN: &str = include_str!("opencode_status.js");
const MARKER: &str = "// Installed by Lynx: OpenCode status plugin.";

/// OpenCode status signals shown in Settings. The plugin coalesces them before relaying.
const STATUS_SIGNALS: &[&str] = &[
    "session.created",
    "session.status",
    "session.idle",
    "session.error",
    "session.deleted",
    "permission.asked",
    "permission.replied",
    "session.execution.started",
    "session.execution.succeeded",
    "session.execution.failed",
    "session.execution.interrupted",
];

/// The event a forwarded OpenCode event stands for, or None when Lynx does not track it.
pub fn event_from_payload(payload: &Value) -> Option<HookEvent> {
    match payload.get("type")?.as_str()? {
        STATUS_EVENT => match payload.pointer("/properties/state")?.as_str()? {
            "ready" => Some(HookEvent::Started),
            "working" => Some(HookEvent::Working),
            "needsYou" => Some(HookEvent::NeedsYou),
            "finished" => Some(HookEvent::Finished),
            "unknown" => Some(HookEvent::Unconfirmed),
            _ => None,
        },
        "session.created" => Some(HookEvent::Started),
        "session.status" => {
            let kind = payload
                .pointer("/properties/status/type")
                .and_then(Value::as_str)
                .or_else(|| {
                    payload
                        .pointer("/properties/status")
                        .and_then(Value::as_str)
                })?;
            // Accept canonical idle from a still-installed legacy plugin as well.
            match kind {
                "idle" => Some(HookEvent::Finished),
                "busy" | "retry" | "pending" | "running" | "working" | "streaming" | "active" => {
                    Some(HookEvent::Working)
                }
                _ => None,
            }
        }
        "session.idle" | "session.error" => Some(HookEvent::Finished),
        "permission.asked" => Some(HookEvent::NeedsYou),
        "permission.replied" => Some(HookEvent::Working),
        "session.deleted" => Some(HookEvent::Ended),
        _ => None,
    }
}

/// Session identity from the pane-local reporter; the legacy format names it at creation.
pub fn session_id(payload: &Value) -> Option<&str> {
    if payload.get("type").and_then(Value::as_str) == Some(STATUS_EVENT) {
        payload.pointer("/properties/sessionID")?.as_str()
    } else {
        payload.pointer("/properties/info/id")?.as_str()
    }
}

pub fn plugin_source(executable: &Path) -> String {
    let relay = serde_json::to_string(&executable.to_string_lossy()).unwrap_or_default();
    PLUGIN.replace("\"__LYNX_RELAY_PATH__\"", &relay)
}

/// Separate entry points let V1 keep discovering its file and V2 run status
/// inside each terminal's TUI without editing the user's OpenCode configuration.
#[derive(Clone)]
pub struct OpencodeHookTarget {
    legacy: PluginFileTarget,
    tui: PluginFileTarget,
    plugins: PathBuf,
}

impl OpencodeHookTarget {
    pub fn status(&self) -> HookInstallStatus {
        let mut legacy = self.legacy.status();
        let tui = self.tui.status();
        if tui.state == HookInstallState::Error {
            return tui;
        }
        if legacy.state == HookInstallState::Error || legacy.state == tui.state {
            return legacy;
        }
        legacy.state = HookInstallState::Partial;
        legacy.detail =
            Some("Repair the connection to update both OpenCode status plugins.".to_owned());
        legacy
    }

    pub fn install(&self) -> Result<HookInstallStatus, HookInstallError> {
        // Check both paths before writing either, so an unrelated existing
        // file with the reserved name is never overwritten.
        self.tui.check_install()?;
        self.legacy.check_install()?;
        self.tui.install()?;
        self.legacy.install()?;
        Ok(self.status())
    }

    pub fn remove(&self) -> Result<HookInstallStatus, HookInstallError> {
        self.legacy.remove()?;
        let owned = matches!(
            self.tui.status().state,
            HookInstallState::Installed | HookInstallState::Partial
        );
        self.tui.remove()?;
        if owned {
            // Never remove other files from the user's plugin directory.
            let _ = std::fs::remove_dir(self.plugins.join(TUI_DIR));
        }
        Ok(self.status())
    }
}

pub fn target(config_dir: PathBuf, executable: Option<&Path>) -> OpencodeHookTarget {
    let plugins = config_dir.join("plugins");
    let source = executable.map(plugin_source);
    let entry = |file, code| PluginFileTarget::new(file, MARKER.to_owned(), code, STATUS_SIGNALS);
    OpencodeHookTarget {
        legacy: entry(plugins.join(FILE_NAME), source.clone()),
        tui: entry(plugins.join(TUI_DIR).join("tui.js"), source),
        plugins,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::json;

    use super::*;
    use crate::agents::activity::{AgentActivity, AgentStatus};
    use crate::agents::hook_install::HookInstallState;
    use crate::orchestration::agent_wake::free_to_type;

    const EXE: &str = "/opt/lynx/lynx-ide";

    #[test]
    fn opencode_events_map_to_what_the_activity_tracks() {
        let event = |kind: &str| json!({ "type": kind });
        assert_eq!(
            event_from_payload(&event("session.created")),
            Some(HookEvent::Started)
        );
        assert_eq!(
            event_from_payload(&event("session.idle")),
            Some(HookEvent::Finished)
        );
        assert_eq!(
            event_from_payload(&event("session.error")),
            Some(HookEvent::Finished)
        );
        assert_eq!(
            event_from_payload(&event("permission.asked")),
            Some(HookEvent::NeedsYou)
        );
        assert_eq!(
            event_from_payload(&event("permission.replied")),
            Some(HookEvent::Working)
        );
        assert_eq!(
            event_from_payload(&event("session.deleted")),
            Some(HookEvent::Ended)
        );
        assert_eq!(event_from_payload(&event("message.part.updated")), None);
    }

    #[test]
    fn canonical_idle_and_legacy_idle_both_end_a_turn() {
        let status = |kind: &str| json!({ "type": "session.status", "properties": { "status": { "type": kind } } });
        assert_eq!(
            event_from_payload(&status("busy")),
            Some(HookEvent::Working)
        );
        assert_eq!(
            event_from_payload(&status("idle")),
            Some(HookEvent::Finished)
        );
        assert_eq!(
            event_from_payload(
                &json!({"type": "session.status", "properties": {"status": "idle"}})
            ),
            Some(HookEvent::Finished)
        );
    }

    #[test]
    fn the_same_worker_can_take_new_input_only_after_confirmed_idle() {
        let mut activity = AgentActivity::default();
        let mut on_status = |status: &str| {
            let event = json!({
                "type": "session.status",
                "properties": { "status": { "type": status } }
            });
            activity.on_hook(event_from_payload(&event).expect("known status"))
        };
        let busy = on_status("busy");
        assert_eq!(busy, Some(AgentStatus::Working));
        assert!(!free_to_type(busy, false));
        let done = on_status("idle");
        assert_eq!(done, Some(AgentStatus::Done));
        assert!(free_to_type(done, false));
        assert!(!free_to_type(done, true));
        assert_eq!(
            activity.on_hook(HookEvent::Unconfirmed),
            Some(AgentStatus::Unknown)
        );
        assert!(!free_to_type(Some(AgentStatus::Unknown), false));
    }

    #[test]
    fn pane_reports_only_valid_state_and_its_own_session() {
        let report = |state: &str| {
            json!({
                "type": STATUS_EVENT,
                "properties": { "state": state, "sessionID": "ses_pane" }
            })
        };
        assert_eq!(
            event_from_payload(&report("finished")),
            Some(HookEvent::Finished)
        );
        assert_eq!(
            event_from_payload(&report("ready")),
            Some(HookEvent::Started)
        );
        assert_eq!(
            event_from_payload(&report("unknown")),
            Some(HookEvent::Unconfirmed)
        );
        assert_eq!(event_from_payload(&report("bogus")), None);
        assert_eq!(session_id(&report("finished")), Some("ses_pane"));
    }

    #[test]
    fn the_plugin_names_the_relay_and_the_forwarded_events() {
        let source = plugin_source(Path::new(EXE));
        assert!(source.starts_with(MARKER));
        assert!(source.contains("const relay = \"/opt/lynx/lynx-ide\";"));
        assert!(source.contains("\"permission.asked\""));
        assert!(source.contains("--agent-hook"));
    }

    #[test]
    fn install_writes_the_plugin_and_status_sees_it() {
        let dir = tempfile::tempdir().expect("temp dir");
        let target = target(dir.path().to_path_buf(), Some(Path::new(EXE)));
        assert_eq!(target.status().state, HookInstallState::NotInstalled);

        target.install().expect("install");

        assert_eq!(target.status().state, HookInstallState::Installed);
        assert!(dir.path().join("plugins").join(FILE_NAME).exists());
        assert!(
            dir.path()
                .join("plugins")
                .join(TUI_DIR)
                .join("tui.js")
                .exists()
        );
    }

    #[test]
    fn an_existing_legacy_only_install_can_be_repaired_without_touching_config() {
        let dir = tempfile::tempdir().expect("temp dir");
        let config = dir.path().join("opencode.jsonc");
        let contents = "{ /* a user config comment */ }";
        fs::write(&config, contents).expect("config");
        let plugin = target(dir.path().to_path_buf(), Some(Path::new(EXE)));
        plugin.legacy.install().expect("legacy only");
        assert_eq!(plugin.status().state, HookInstallState::Partial);

        plugin.install().expect("repair");
        assert_eq!(plugin.status().state, HookInstallState::Installed);
        assert_eq!(fs::read_to_string(config).expect("config"), contents);
    }

    #[test]
    fn an_unrelated_tui_entry_does_not_get_overwritten() {
        let dir = tempfile::tempdir().expect("temp dir");
        let plugins = dir.path().join("plugins");
        let tui = plugins.join(TUI_DIR);
        fs::create_dir_all(&tui).expect("tui dir");
        fs::write(tui.join("tui.js"), "// not ours").expect("external plugin");
        let plugin = target(dir.path().to_path_buf(), Some(Path::new(EXE)));
        assert!(plugin.install().is_err());
        assert!(!plugins.join(FILE_NAME).exists());
        assert_eq!(
            fs::read_to_string(tui.join("tui.js")).expect("external plugin"),
            "// not ours"
        );
    }

    #[test]
    fn a_plugin_from_another_build_is_partial_until_updated() {
        let dir = tempfile::tempdir().expect("temp dir");
        let old = target(dir.path().to_path_buf(), Some(Path::new("/old/lynx-ide")));
        old.install().expect("install old");

        let current = target(dir.path().to_path_buf(), Some(Path::new(EXE)));
        assert_eq!(current.status().state, HookInstallState::Partial);
        current.install().expect("update");
        assert_eq!(current.status().state, HookInstallState::Installed);
    }

    #[test]
    fn remove_deletes_only_lynx_plugin_and_leaves_other_plugins_alone() {
        let dir = tempfile::tempdir().expect("temp dir");
        let plugins = dir.path().join("plugins");
        fs::create_dir_all(&plugins).expect("plugins dir");
        fs::write(plugins.join("herdr.js"), "// someone else\n").expect("write other");
        let target = target(dir.path().to_path_buf(), Some(Path::new(EXE)));
        target.install().expect("install");

        target.remove().expect("remove");

        assert!(!plugins.join(FILE_NAME).exists());
        assert!(plugins.join("herdr.js").exists());
    }

    #[test]
    fn install_refuses_to_overwrite_a_file_that_is_not_lynx_s() {
        let dir = tempfile::tempdir().expect("temp dir");
        let plugins = dir.path().join("plugins");
        fs::create_dir_all(&plugins).expect("plugins dir");
        fs::write(plugins.join(FILE_NAME), "// not ours\n").expect("write");
        let target = target(dir.path().to_path_buf(), Some(Path::new(EXE)));

        assert!(target.install().is_err());
        assert_eq!(
            fs::read_to_string(plugins.join(FILE_NAME)).expect("read"),
            "// not ours\n"
        );
    }
}

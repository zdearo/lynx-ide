use super::{
    EmulatorService,
    types::{EmulatorInput, EmulatorSessionState},
};
use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

fn executable(path: &Path, script: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, script).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

// Use a fresh process so parallel tests and the user's SDK never see the mock environment.
#[test]
fn isolated_android_sdk() {
    if std::env::var_os("LYNX_TEST_ANDROID_CHILD").is_some() {
        exercise_sessions();
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    executable(
        &path.join("platform-tools/adb"),
        r#"#!/bin/sh
echo "$*" >> "$ANDROID_HOME/calls"
case "$*" in
  devices*) echo "List of devices attached"
    echo "external device model:TestPhone"
    echo "forbidden unauthorized"
    echo "lost offline"
    echo "locked no permissions"
    if test -f "$ANDROID_HOME/boot"; then echo "emulator-5560 device model:Pixel"; fi ;;
  *"emu avd name") echo Pixel; echo OK ;;
  *"getprop sys.boot_completed") echo 1 ;;
  *"wm size") echo "Physical size: 1080x2400"; echo "Override size: 720x1280" ;;
  *"exec-out screencap -p") printf '\211PNG\r\n\032\n' ;;
  *"settings get system accelerometer_rotation") echo 1 ;;
  *"settings get system user_rotation") echo 0 ;;
  *"settings put system "*) exit 0 ;;
  *"shell uiautomator dump /sdcard/lynx-ui-"*)
    if ! test -f "$ANDROID_HOME/ui_attempt"; then
      echo retry > "$ANDROID_HOME/ui_attempt"
      echo "ERROR: null root node returned by UiTestAutomationBridge." >&2
      exit 1
    fi ;;
  *"exec-out cat /sdcard/lynx-ui-"*) echo '<hierarchy><node text="Hello"/></hierarchy>' ;;
  *"shell rm -f /sdcard/lynx-ui-"*) exit 0 ;;
  *"input tap"*|*"emu kill") exit 0 ;;
  *) exit 1 ;;
esac
"#,
    );
    executable(
        &path.join("emulator/emulator"),
        r#"#!/bin/sh
if test "$1" = -list-avds; then echo Pixel; exit 0; fi
case "$*" in
  *"-avd Pixel"*"-no-window"*) echo active > "$ANDROID_HOME/boot"; exec /bin/sleep 30 ;;
  *) exit 2 ;;
esac
"#,
    );
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "emulator::tests::isolated_android_sdk",
            "--nocapture",
        ])
        .env("LYNX_TEST_ANDROID_CHILD", "1")
        .env("ANDROID_HOME", path)
        .env("ANDROID_SDK_ROOT", path)
        .env("HOME", path)
        .env("PATH", path)
        .env("LYNX_EMULATOR_BOOT_TIMEOUT_MS", "3000")
        .env("LYNX_EMULATOR_BOOT_POLL_MS", "50")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let calls = fs::read_to_string(path.join("calls")).unwrap();
    let dumps: Vec<_> = calls
        .lines()
        .filter_map(|line| line.split_once("uiautomator dump ").map(|(_, path)| path))
        .collect();
    assert_eq!(dumps.len(), 2);
    assert_eq!(dumps[0], dumps[1]);
    assert!(calls.contains(&format!("shell rm -f {}", dumps[0])));
    assert!(!calls.contains("external emu kill"));
    assert!(calls.contains("input tap 360 640"));
    assert!(calls.contains("input tap 640 360"));
    assert!(calls.contains("settings put system accelerometer_rotation 1"));
    assert!(calls.contains("settings put system user_rotation 0"));
}

fn exercise_sessions() {
    let service = std::sync::Arc::new(EmulatorService::new());
    let devices = service.list_devices(None).unwrap();
    assert_eq!(devices.len(), 5);
    for (id, reason) in [
        ("forbidden", "unauthorized"),
        ("lost", "offline"),
        ("locked", "permissions"),
    ] {
        let device = devices.iter().find(|d| d.id == id).unwrap();
        assert!(!device.is_available);
        assert!(
            device
                .availability_error
                .as_deref()
                .unwrap()
                .contains(reason)
        );
        assert!(service.open("/first", Some(id), None, false).is_err());
    }
    let external = service
        .open("/first", Some("external"), None, false)
        .unwrap();
    assert!(!external.managed);
    assert_eq!((external.width, external.height), (Some(720), Some(1280)));
    let other = service
        .open("/second", Some("external"), None, false)
        .unwrap();
    assert_ne!(external.id, other.id);
    assert_eq!(service.sessions(Some("/first")).len(), 1);
    assert_eq!(
        service
            .open("/first", Some("external"), None, false)
            .unwrap()
            .id,
        external.id
    );
    service.set_visibility(&external.id, true).unwrap();
    service
        .input(&external.id, &EmulatorInput::Tap { x: 0.5, y: 0.5 })
        .unwrap();
    assert!(
        service
            .input(&external.id, &EmulatorInput::Tap { x: 1.1, y: 0.0 })
            .is_err()
    );
    let tree = service.accessibility_tree(&external.id).unwrap();
    assert_eq!(tree.children[0].text.as_deref(), Some("Hello"));
    service.rotate(&external.id, 90).unwrap();
    service.set_visibility(&other.id, true).unwrap();
    service
        .input(&other.id, &EmulatorInput::Tap { x: 0.5, y: 0.5 })
        .unwrap();
    service.disconnect(&external.id).unwrap();
    let denied = service.screenshot_png(&external.id).is_err();
    assert_eq!(
        service.reconnect(&external.id).unwrap().state,
        EmulatorSessionState::Connected
    );
    assert!(!service.stop(&external.id).unwrap().shutdown);
    assert!(!service.stop(&other.id).unwrap().shutdown);
    let dir = tempfile::tempdir().unwrap();
    let worktree = dir.path().to_str().unwrap();
    let owner = uuid::Uuid::new_v4().to_string();
    let avd = service
        .open(worktree, Some("Pixel"), Some(&owner), false)
        .unwrap();
    assert!(avd.managed);
    assert_eq!(avd.device_id, "emulator-5560");
    assert_eq!(service.list_devices(None).unwrap().len(), devices.len());
    let guest = service
        .open("/second", Some("emulator-5560"), None, false)
        .unwrap();
    assert!(!guest.managed);
    assert!(!service.stop(&guest.id).unwrap().shutdown);
    exercise_agent_access(service.clone(), worktree, &owner, &avd.id);
    assert!(service.stop(&avd.id).unwrap().shutdown);
    service.shutdown();
    assert!(service.sessions(None).is_empty());
    assert!(denied, "disconnected session retained screenshot access");
}

fn exercise_agent_access(
    service: std::sync::Arc<EmulatorService>,
    worktree: &str,
    owner: &str,
    id: &str,
) {
    use crate::agents::{harness::HarnessId, hook_hub::ToolHandler};
    use crate::browser::{PageOwner, SessionOwners};
    use crate::persistence::AppDatabase;
    use crate::team::{team_model::NewTeamMember, team_service::TeamService};
    use serde_json::json;
    use std::sync::Arc;
    let db = AppDatabase::open(&Path::new(worktree).join("app.db")).unwrap();
    let team = Arc::new(TeamService::new(Arc::new(db), Box::new(|_| false)));
    let owners = SessionOwners::default();
    let member = |role: &str, session: &str, parent: Option<String>| {
        owners.set(
            session,
            PageOwner::Workspace {
                worktree_path: worktree.into(),
            },
        );
        team.add_member(NewTeamMember::Agent {
            role: role.into(),
            harness: Some(HarnessId::Codex),
            orchestrator: parent.is_none(),
            parent_id: parent,
            task: "Check screen".into(),
            acceptance: "Screen is visible".into(),
            depends_on: vec![],
            worktree: worktree.into(),
            session_id: Some(session.into()),
            key: None,
            start_when_released: false,
        })
        .unwrap()
    };
    let lead = member("Lead", owner, None);
    let peer = uuid::Uuid::new_v4().to_string();
    let child = member("Peer", &peer, Some(lead.id));
    let app = tauri::test::mock_builder()
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let bridge =
        super::EmulatorToolBridge::new(service, owners.clone(), team, app.handle().clone());
    let call = |caller: &str, action: &str| {
        bridge.call(
            caller,
            "codex",
            action,
            json!({"sessionId":id,"memberId":child.id}),
        )
    };
    assert_eq!(call(owner, "emulator_screenshot")["isError"], false);
    assert_eq!(call(&peer, "emulator_screenshot")["isError"], true);
    assert_eq!(call(owner, "emulator_share")["isError"], false);
    assert_eq!(call(&peer, "emulator_screenshot")["isError"], false);
    assert_eq!(call(&peer, "emulator_close")["isError"], true);
    assert_eq!(call(owner, "emulator_revoke")["isError"], false);
    assert_eq!(call(&peer, "emulator_screenshot")["isError"], true);
    assert_eq!(call(owner, "emulator_share")["isError"], false);
    owners.remove(owner);
    assert_eq!(call(&peer, "emulator_screenshot")["isError"], true);
    assert_eq!(call("bot:demo", "emulator_list")["isError"], true);
}

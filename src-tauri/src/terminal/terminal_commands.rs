use std::sync::Arc;

use tauri::ipc::Channel;
use tauri::{Manager, State, WebviewWindow};

use crate::config::config_store::ConfigStore;
use crate::error::{AppError, IpcError};
use crate::orchestration::agent_wake::AgentWakes;
use crate::process::blocking_task::run_blocking;
use crate::terminal::TerminalError;
use crate::windows::{
    MAIN_WINDOW_LABEL, WindowClaim, WindowClaimKind, WindowService, is_app_window,
};

use super::daemon_host::DaemonStatus;
use super::output_channels::{OutputBytes, OutputChannels};
use super::session_members::Owner;
use super::terminal_manager::TerminalManager;
use super::terminal_session::{TerminalInfo, TerminalSnapshot};
use super::terminal_view_lease::LeaseError;

fn app_window_label(window: &WebviewWindow) -> Result<String, IpcError> {
    let label = window.label().to_owned();
    if !is_app_window(&label) {
        return Err(AppError::from(TerminalError::Refused(format!(
            "window {label} cannot access terminals"
        )))
        .into());
    }
    Ok(label)
}

/// The window that owns a session, resolved by the window registry's claim hierarchy. In a
/// process without the registry (the terminal's own tests), unclaimed sessions belong to main.
fn claimed_terminal_owner(window: &WebviewWindow, manager: &TerminalManager, id: &str) -> String {
    let app = window.app_handle();
    if let Some(service) = app.try_state::<Arc<WindowService>>() {
        if let Some(owner) = service.owner_of_terminal(id) {
            return owner;
        }
        if let Ok(info) = manager.info(id) {
            return service.resolved_claim_owner(&WindowClaim {
                kind: WindowClaimKind::Worktree,
                id: info.worktree_path,
            });
        }
        return MAIN_WINDOW_LABEL.to_owned();
    }
    MAIN_WINDOW_LABEL.to_owned()
}

fn lease_error(error: LeaseError) -> AppError {
    AppError::Terminal(TerminalError::Refused(error.to_string()))
}

fn terminal_attach_core(
    manager: &TerminalManager,
    channels: &Arc<OutputChannels>,
    window_label: &str,
    owner: &str,
    id: String,
    on_output: Channel<OutputBytes>,
) -> Result<TerminalSnapshot, IpcError> {
    if !is_app_window(window_label) {
        return Err(AppError::from(TerminalError::Refused(format!(
            "window {window_label} cannot access terminals"
        )))
        .into());
    }
    let generation = channels
        .attach_exclusive(&id, window_label, owner, on_output)
        .map_err(|error| IpcError::from(lease_error(error)))?;
    match manager.replay(&id) {
        Ok(mut snapshot) => {
            snapshot.generation = generation;
            Ok(snapshot)
        }
        Err(error) => {
            channels.detach_if(&id, window_label, generation);
            Err(AppError::from(error).into())
        }
    }
}

#[tauri::command]
#[specta::specta]
/// Starts a terminal. With `member_id` the session is that member's; without it the team gets a member for it.
pub async fn create_terminal(
    manager: State<'_, TerminalManager>,
    worktree_path: String,
    command: Option<String>,
    cols: u16,
    rows: u16,
    member_id: Option<String>,
) -> Result<TerminalInfo, IpcError> {
    let manager = manager.inner().clone();
    let owner = member_id.map_or(Owner::Loose, Owner::Member);
    run_blocking(move || {
        Ok(manager.create(&worktree_path, command.as_deref(), cols, rows, owner)?)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn pty_daemon_status(
    manager: State<'_, TerminalManager>,
) -> Result<DaemonStatus, IpcError> {
    Ok(manager.daemon_status())
}

/// The memory the daemon's sessions hold, in MiB; None when the daemon is off or does not answer.
#[tauri::command]
#[specta::specta]
pub async fn pty_daemon_memory(
    manager: State<'_, TerminalManager>,
) -> Result<Option<u32>, IpcError> {
    let manager = manager.inner().clone();
    run_blocking(move || Ok(manager.daemon_memory_mib())).await
}

/// Freezes a terminal of the background process that the user is not using. Refused, with the
/// reason as the message, while it cannot sleep.
#[tauri::command]
#[specta::specta]
pub async fn hibernate_terminal(
    manager: State<'_, TerminalManager>,
    id: String,
) -> Result<(), IpcError> {
    let manager = manager.inner().clone();
    run_blocking(move || Ok(manager.hibernate(&id)?)).await
}

/// Starts again a session that was open when the app stopped, under the same id. Refused when the
/// session does not wait to be restored.
#[tauri::command]
#[specta::specta]
pub async fn restore_terminal(
    manager: State<'_, TerminalManager>,
    channels: State<'_, Arc<OutputChannels>>,
    window: WebviewWindow,
    config: State<'_, Arc<ConfigStore>>,
    bots: State<'_, Arc<crate::bots::bot_folder::BotsRoot>>,
    id: String,
) -> Result<TerminalInfo, IpcError> {
    let _window_label = app_window_label(&window)?;
    let manager = manager.inner().clone();
    let channels = Arc::clone(channels.inner());
    let bots = Arc::clone(bots.inner());
    let agents = config.config().agents;
    run_blocking(move || {
        let one_task = crate::bots::bot_execution_policy::one_task_sessions(&bots.0)
            .map_err(crate::error::AppError::TaskFailed)?;
        if one_task.contains(&id) {
            return Err(crate::error::AppError::TaskFailed(
                "This worker had one-task host access. Start a new worker with a fresh grant."
                    .into(),
            ));
        }
        let info = manager.relaunch(&id, agents.launch_mode, &agents.launch_arguments)?;
        channels.reset_session(&id);
        Ok(info)
    })
    .await
}

/// Chooses what closing the app does with the daemon's sessions, before the window closes.
#[tauri::command]
#[specta::specta]
pub async fn prepare_quit(
    manager: State<'_, TerminalManager>,
    keep_sessions: bool,
) -> Result<(), IpcError> {
    manager.set_keep_on_exit(keep_sessions);
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn list_terminals(
    manager: State<'_, TerminalManager>,
) -> Result<Vec<TerminalInfo>, IpcError> {
    Ok(manager.list())
}

/// Starts the output stream of a session to `on_output` and returns what it printed so far, behind the
/// state its dropped output left. The channel is attached first, so a chunk printed meanwhile is in both
/// and the view skips the repeat by its `seq`; attached second, it could fall in the gap between them.
///
/// Not `async`: Tauri runs it in the order the page sent it. Two attaches in a row (a view that is
/// mounted twice) must end with the second one attached, which tasks racing on a pool would not promise.
#[tauri::command]
#[specta::specta]
pub fn terminal_attach(
    manager: State<'_, TerminalManager>,
    channels: State<'_, Arc<OutputChannels>>,
    window: WebviewWindow,
    id: String,
    on_output: Channel<OutputBytes>,
) -> Result<TerminalSnapshot, IpcError> {
    let window_label = app_window_label(&window)?;
    channels.hook_window_destroy(&window);
    let owner = claimed_terminal_owner(&window, manager.inner(), &id);
    terminal_attach_core(
        manager.inner(),
        channels.inner(),
        &window_label,
        &owner,
        id,
        on_output,
    )
}

#[tauri::command]
#[specta::specta]
pub async fn write_terminal(
    manager: State<'_, TerminalManager>,
    channels: State<'_, Arc<OutputChannels>>,
    wakes: State<'_, Arc<AgentWakes>>,
    window: WebviewWindow,
    id: String,
    data: String,
) -> Result<(), IpcError> {
    let window_label = app_window_label(&window)?;
    let owner = claimed_terminal_owner(&window, manager.inner(), &id);
    let channels = Arc::clone(channels.inner());
    let wakes = wakes.inner().clone();
    // Writes can block when the program is not reading, so they stay off the async runtime.
    run_blocking(move || {
        channels
            .authorize_control(&id, &window_label, &owner)
            .map_err(lease_error)?;
        wakes.user_write(&id, &data)?;
        Ok(())
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn resize_terminal(
    manager: State<'_, TerminalManager>,
    channels: State<'_, Arc<OutputChannels>>,
    window: WebviewWindow,
    id: String,
    cols: u16,
    rows: u16,
) -> Result<(), IpcError> {
    let window_label = app_window_label(&window)?;
    let owner = claimed_terminal_owner(&window, manager.inner(), &id);
    channels
        .authorize_control(&id, &window_label, &owner)
        .map_err(lease_error)?;
    manager
        .resize(&id, cols, rows)
        .map_err(|error| AppError::from(error).into())
}

#[tauri::command]
#[specta::specta]
pub async fn mark_agent_seen(
    manager: State<'_, TerminalManager>,
    id: String,
) -> Result<(), IpcError> {
    manager
        .mark_seen(&id)
        .map_err(|error| AppError::from(error).into())
}

#[tauri::command]
#[specta::specta]
pub async fn close_terminal(
    manager: State<'_, TerminalManager>,
    channels: State<'_, Arc<OutputChannels>>,
    window: WebviewWindow,
    id: String,
) -> Result<(), IpcError> {
    let _window_label = app_window_label(&window)?;
    let manager = manager.inner().clone();
    let channels = Arc::clone(channels.inner());
    run_blocking(move || {
        manager.close(&id)?;
        channels.detach_session(&id);
        Ok(())
    })
    .await
}

#[cfg(all(test, unix))]
mod tests {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use tauri::ipc::{CallbackFn, InvokeBody, InvokeResponseBody};
    use tauri::test::{INVOKE_KEY, get_ipc_response, mock_builder, mock_context, noop_assets};
    use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

    use crate::agents::hook_hub::HookHub;
    use crate::browser::SessionOwners;
    use crate::terminal::Shell;
    use crate::terminal::output_channels::OutputChannels;
    use crate::terminal::terminal_events::TerminalEventSink;
    use crate::terminal::terminal_test_support::AcceptingTeam;

    use super::*;

    /// The frames the page would receive, with the index each was sent under.
    type Delivered = Arc<Mutex<Vec<(usize, Vec<u8>)>>>;

    #[tauri::command]
    fn terminal_attach_test(
        manager: State<'_, TerminalManager>,
        channels: State<'_, Arc<OutputChannels>>,
        id: String,
        on_output: Channel<OutputBytes>,
    ) -> Result<TerminalSnapshot, IpcError> {
        terminal_attach_core(
            manager.inner(),
            channels.inner(),
            crate::windows::MAIN_WINDOW_LABEL,
            crate::windows::MAIN_WINDOW_LABEL,
            id,
            on_output,
        )
    }

    /// What the app's sink does with output, without an app handle.
    struct ChannelSink(Arc<OutputChannels>);

    impl TerminalEventSink for ChannelSink {
        fn output(&self, id: &str, seq: u32, data: String) {
            self.0.send(id, seq, &data);
        }
        fn exit(&self, id: &str, _exit_code: Option<i32>) {
            self.0.reset_session(id);
        }
    }

    fn wait_until(what: &str, condition: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !condition() {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The command as the page calls it, through Tauri's own argument handling: the channel
    /// arrives as `__CHANNEL__:<id>`, and what Rust sends on it is read here as the page would get it.
    #[test]
    fn attaching_returns_the_snapshot_and_then_streams_raw_frames_in_order() {
        let channels = Arc::new(OutputChannels::default());
        let manager = TerminalManager::new(
            Arc::new(|| Shell {
                program: "/bin/sh".to_owned(),
                args: Vec::new(),
            }),
            Arc::new(ChannelSink(Arc::clone(&channels))),
            HookHub::disabled(),
            SessionOwners::default(),
            None,
            None,
        );
        manager.set_session_members(Arc::new(AcceptingTeam));
        let dir = tempfile::tempdir().expect("dir");
        let info = manager
            .create(
                &dir.path().to_string_lossy(),
                Some("echo first-$((1+1))"),
                80,
                24,
                Owner::Loose,
            )
            .expect("create");
        wait_until("the first output", || {
            manager
                .snapshot(&info.id)
                .is_ok_and(|s| s.data.contains("first-2"))
        });

        let delivered: Delivered = Arc::default();
        let store = Arc::clone(&delivered);
        let app = mock_builder()
            .manage(manager.clone())
            .manage(Arc::clone(&channels))
            .invoke_handler(tauri::generate_handler![terminal_attach_test])
            // Takes the place of the delivery to the page, so the frames can be read.
            .channel_interceptor(move |_, _, index, body| {
                if let InvokeResponseBody::Raw(bytes) = body {
                    store.lock().expect("lock").push((index, bytes.clone()));
                }
                true
            })
            .build(mock_context(noop_assets()))
            .expect("app");
        let webview = WebviewWindowBuilder::new(&app, "main", WebviewUrl::default())
            .build()
            .expect("window");

        let request = tauri::webview::InvokeRequest {
            cmd: "terminal_attach_test".into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: "tauri://localhost".parse().expect("url"),
            body: InvokeBody::Json(serde_json::json!({
                "id": info.id,
                "onOutput": "__CHANNEL__:7",
            })),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.into(),
        };
        let response = get_ipc_response(&webview, request).expect("attach");
        let InvokeResponseBody::Json(json) = response else {
            panic!("the snapshot is JSON");
        };
        let snapshot: serde_json::Value = serde_json::from_str(&json).expect("json");
        assert!(snapshot["data"].as_str().expect("data").contains("first-2"));
        let last_seq = snapshot["lastSeq"].as_u64().expect("seq");
        assert!(last_seq >= 1);

        manager
            .write(&info.id, "echo second-$((2+2))\r")
            .expect("write");
        wait_until("the streamed output", || {
            delivered
                .lock()
                .expect("lock")
                .iter()
                .any(|(_, frame)| String::from_utf8_lossy(&frame[4..]).contains("second-4"))
        });

        let frames = delivered.lock().expect("lock");
        let indexes: Vec<usize> = frames.iter().map(|(index, _)| *index).collect();
        assert_eq!(
            indexes,
            (0..frames.len()).collect::<Vec<_>>(),
            "numbered from 0, in order"
        );
        let seqs: Vec<u32> = frames
            .iter()
            .map(|(_, frame)| u32::from_le_bytes(frame[..4].try_into().expect("four bytes")))
            .collect();
        assert!(
            seqs.iter().all(|seq| u64::from(*seq) > last_seq),
            "only what came after the snapshot: {seqs:?}"
        );
        assert!(
            seqs.windows(2).all(|pair| pair[0] < pair[1]),
            "increasing: {seqs:?}"
        );
        drop(frames);
        let _ = app.state::<TerminalManager>();
        manager.close_all();
    }

    fn manager_for(channels: Arc<OutputChannels>) -> TerminalManager {
        let manager = TerminalManager::new(
            Arc::new(|| Shell {
                program: "/bin/sh".to_owned(),
                args: Vec::new(),
            }),
            Arc::new(ChannelSink(Arc::clone(&channels))),
            HookHub::disabled(),
            SessionOwners::default(),
            None,
            None,
        );
        manager.set_session_members(Arc::new(AcceptingTeam));
        manager
    }

    fn recorder() -> (Channel<OutputBytes>, Delivered) {
        let received: Delivered = Arc::default();
        let store = Arc::clone(&received);
        let channel = Channel::new(move |body| {
            if let InvokeResponseBody::Raw(bytes) = body {
                store.lock().expect("lock").push((0, bytes));
            }
            Ok(())
        });
        (channel, received)
    }

    #[test]
    fn attach_rejects_an_untrusted_window_and_gives_each_attach_a_new_generation() {
        let channels = Arc::new(OutputChannels::default());
        let manager = manager_for(Arc::clone(&channels));
        let dir = tempfile::tempdir().expect("dir");
        let info = manager
            .create(
                &dir.path().to_string_lossy(),
                Some("echo first-$((1+1))"),
                80,
                24,
                Owner::Loose,
            )
            .expect("create");
        wait_until("the first output", || {
            manager
                .snapshot(&info.id)
                .is_ok_and(|snapshot| snapshot.data.contains("first-2"))
        });

        let (browser_channel, _) = recorder();
        assert!(
            terminal_attach_core(
                &manager,
                &channels,
                "browser",
                crate::windows::MAIN_WINDOW_LABEL,
                info.id.clone(),
                browser_channel,
            )
            .is_err()
        );
        assert!(!channels.is_attached(&info.id));

        let (first_channel, _) = recorder();
        let first = terminal_attach_core(
            &manager,
            &channels,
            crate::windows::MAIN_WINDOW_LABEL,
            crate::windows::MAIN_WINDOW_LABEL,
            info.id.clone(),
            first_channel,
        )
        .expect("first attach");
        assert_eq!(first.generation, 1);
        assert!(first.data.contains("first-2"));

        let (second_channel, _) = recorder();
        let second = terminal_attach_core(
            &manager,
            &channels,
            crate::windows::MAIN_WINDOW_LABEL,
            crate::windows::MAIN_WINDOW_LABEL,
            info.id.clone(),
            second_channel,
        )
        .expect("second attach");
        assert!(second.generation > first.generation);
        assert_eq!(
            channels.attached_window(&info.id).as_deref(),
            Some(crate::windows::MAIN_WINDOW_LABEL)
        );
        manager.close_all();
    }

    #[test]
    fn transfer_and_window_close_preserve_the_session_and_replay_every_chunk() {
        let channels = Arc::new(OutputChannels::default());
        let manager = manager_for(Arc::clone(&channels));
        let dir = tempfile::tempdir().expect("dir");
        let info = manager
            .create(
                &dir.path().to_string_lossy(),
                Some("echo start-$((2+2))"),
                80,
                24,
                Owner::Loose,
            )
            .expect("create");
        wait_until("start output", || {
            manager
                .snapshot(&info.id)
                .is_ok_and(|snapshot| snapshot.data.contains("start-4"))
        });

        let (main_channel, _) = recorder();
        let main_generation = channels
            .attach_exclusive(&info.id, "main", "main", main_channel)
            .expect("main attach");
        let before = manager.replay(&info.id).expect("replay");

        assert_eq!(channels.release_window("main"), 1);
        assert!(!channels.is_attached(&info.id));
        assert!(manager.info(&info.id).expect("info").running);

        manager
            .write(&info.id, "echo moved-$((6*7))\r")
            .expect("write while detached");
        wait_until("output while detached", || {
            manager
                .snapshot(&info.id)
                .is_ok_and(|snapshot| snapshot.data.contains("moved-42"))
        });

        let (work_channel, _) = recorder();
        let work_generation = channels
            .attach_exclusive(&info.id, "work-a", "work-a", work_channel)
            .expect("transfer attach");
        assert!(work_generation > main_generation);
        let after = manager.replay(&info.id).expect("replay after transfer");
        assert!(after.data.contains("start-4"));
        assert!(after.data.contains("moved-42"));
        assert!(after.last_seq > before.last_seq);
        assert!(after.data.len() >= before.data.len());

        let (stale_channel, _) = recorder();
        assert!(
            channels
                .attach_exclusive(&info.id, "main", "work-a", stale_channel)
                .is_err()
        );
        assert_eq!(
            channels.attached_window(&info.id).as_deref(),
            Some("work-a")
        );
        assert!(!channels.detach_if(&info.id, "main", main_generation));
        assert!(channels.is_attached(&info.id));

        manager.close(&info.id).expect("close");
        channels.detach_session(&info.id);
        manager.close_all();
    }

    #[test]
    fn attaching_to_a_session_that_does_not_exist_is_an_error_and_leaves_no_channel() {
        let channels = Arc::new(OutputChannels::default());
        let manager = TerminalManager::new(
            Arc::new(|| Shell {
                program: "/bin/sh".to_owned(),
                args: Vec::new(),
            }),
            Arc::new(ChannelSink(Arc::clone(&channels))),
            HookHub::disabled(),
            SessionOwners::default(),
            None,
            None,
        );
        manager.set_session_members(Arc::new(AcceptingTeam));
        let app = mock_builder()
            .manage(manager)
            .manage(Arc::clone(&channels))
            .invoke_handler(tauri::generate_handler![terminal_attach_test])
            .build(mock_context(noop_assets()))
            .expect("app");
        let webview = WebviewWindowBuilder::new(&app, "main", WebviewUrl::default())
            .build()
            .expect("window");

        let request = tauri::webview::InvokeRequest {
            cmd: "terminal_attach_test".into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: "tauri://localhost".parse().expect("url"),
            body: InvokeBody::Json(serde_json::json!({
                "id": "missing",
                "onOutput": "__CHANNEL__:9",
            })),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.into(),
        };

        assert!(get_ipc_response(&webview, request).is_err());
        assert!(!channels.is_attached("missing"));
    }
}

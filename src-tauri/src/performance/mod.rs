#[cfg(target_os = "linux")]
mod linux;
mod live;

use std::collections::VecDeque;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;
use tauri_plugin_dialog::DialogExt;

use crate::config::ConfigStore;
use crate::terminal::terminal_manager::TerminalManager;
use live::{LiveCredentials, LiveServer};

const WINDOW: Duration = Duration::from_secs(300);
const SAMPLE_INTERVAL: Duration = Duration::from_secs(2);
const MAX_UI_BATCH: usize = 5;
const MAX_UI_OBSERVATIONS: usize = 3_000;

#[derive(Clone, Default)]
pub struct PerformanceCapture {
    recording: Arc<Mutex<Recording>>,
    exporting: Arc<Mutex<()>>,
}

#[derive(Default)]
struct Recording {
    active: bool,
    generation: u32,
    samples: VecDeque<(Instant, NativeSample)>,
    ui_delays: VecDeque<(Instant, UiDelay)>,
    ui_observations: VecDeque<(Instant, UiObservation)>,
    live: Option<LiveServer>,
    live_ui: LiveUiWindow,
}

impl Recording {
    fn trim(&mut self, now: Instant) {
        self.samples
            .retain(|(at, _)| now.saturating_duration_since(*at) < WINDOW);
        self.ui_delays
            .retain(|(at, _)| now.saturating_duration_since(*at) < WINDOW);
        self.ui_observations
            .retain(|(at, _)| now.saturating_duration_since(*at) < WINDOW);
    }

    fn status(&self) -> PerformanceStatus {
        PerformanceStatus {
            active: self.active,
            generation: self.generation,
            has_data: !self.samples.is_empty()
                || !self.ui_delays.is_empty()
                || !self.ui_observations.is_empty(),
        }
    }
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PerformanceStatus {
    active: bool,
    generation: u32,
    has_data: bool,
}

#[derive(Clone, Serialize)]
struct NativeSample {
    unix_ms: i64,
    #[cfg(target_os = "linux")]
    linux: linux::SystemSample,
    #[serde(skip_serializing_if = "Option::is_none")]
    daemon_sessions: Option<lynx_pty_daemon::client::SessionUsageTotals>,
}

/// The local stream is deliberately narrower than the diagnostic file: no raw
/// process rows, session identifiers, paths, or buffered conversation/work data.
#[derive(Serialize)]
struct LiveSample {
    schema_version: u32,
    unix_ms: i64,
    ui: LiveUiWindow,
    #[cfg(target_os = "linux")]
    linux: linux::LiveUsage,
    #[serde(skip_serializing_if = "Option::is_none")]
    daemon_sessions: Option<lynx_pty_daemon::client::SessionUsageTotals>,
}

#[derive(Default, Serialize)]
struct LiveUiWindow {
    max_heartbeat_delay_ms: Option<u32>,
    max_frame_gap_ms: Option<u32>,
    max_input_to_frame_ms: Option<u32>,
    team_node_expanded: bool,
    team_panned: bool,
    bot_stream_seen: bool,
}

impl LiveUiWindow {
    fn observe(&mut self, kind: UiObservationKind, duration_ms: u32) {
        match kind {
            UiObservationKind::FrameGap => {
                self.max_frame_gap_ms = self.max_frame_gap_ms.max(Some(duration_ms));
            }
            UiObservationKind::InputToFrame => {
                self.max_input_to_frame_ms = self.max_input_to_frame_ms.max(Some(duration_ms));
            }
            UiObservationKind::TeamNodeExpand => self.team_node_expanded = true,
            UiObservationKind::TeamPan => self.team_panned = true,
            UiObservationKind::BotStream => self.bot_stream_seen = true,
        }
    }
}

#[derive(Clone, Serialize)]
struct UiDelay {
    unix_ms: i64,
    delay_ms: u32,
}

#[derive(Clone, Copy, Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum UiObservationKind {
    FrameGap,
    InputToFrame,
    TeamNodeExpand,
    TeamPan,
    BotStream,
}

impl UiObservationKind {
    fn accepts_duration(self, duration_ms: u32) -> bool {
        match self {
            Self::FrameGap => (34..=300_000).contains(&duration_ms),
            Self::InputToFrame => (1..=300_000).contains(&duration_ms),
            Self::TeamNodeExpand | Self::TeamPan | Self::BotStream => duration_ms == 0,
        }
    }
}

#[derive(Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UiObservationInput {
    kind: UiObservationKind,
    duration_ms: u32,
    age_ms: u32,
}

#[derive(Clone, Serialize)]
struct UiObservation {
    unix_ms: i64,
    kind: UiObservationKind,
    duration_ms: u32,
}

#[derive(Serialize)]
struct Report {
    #[serde(skip)]
    generation: u32,
    #[serde(skip)]
    was_active: bool,
    schema_version: u32,
    lynx_version: &'static str,
    os: &'static str,
    arch: &'static str,
    exported_unix_ms: i64,
    samples: Vec<NativeSample>,
    ui_delays: Vec<UiDelay>,
    ui_observations: Vec<UiObservation>,
}

#[derive(Debug, thiserror::Error)]
pub enum PerformanceError {
    #[error("Enable performance capture in Settings first")]
    Disabled,
    #[error("Could not start performance capture")]
    Start(#[source] io::Error),
    #[error("Collect a performance sample before exporting")]
    Empty,
    #[error("A performance report is already being exported")]
    ExportInProgress,
    #[error("Stop recording before discarding, or reload the current capture")]
    CaptureChanged,
    #[error("Could not save the performance report")]
    Save(#[source] io::Error),
}

impl PerformanceCapture {
    fn recording(&self) -> MutexGuard<'_, Recording> {
        self.recording
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    fn set_active(
        &self,
        active: bool,
        terminals: Option<TerminalManager>,
        allowed: impl FnOnce() -> bool,
    ) -> Result<PerformanceStatus, PerformanceError> {
        let mut recording = self.recording();
        if active && !allowed() {
            return Err(PerformanceError::Disabled);
        }
        if recording.active == active {
            return Ok(recording.status());
        }
        if active {
            let generation = recording.generation.wrapping_add(1);
            let capture = self.clone();
            std::thread::Builder::new()
                .name("lynx-performance-capture".into())
                .spawn(move || capture.collect(generation, terminals))
                .map_err(PerformanceError::Start)?;
            *recording = Recording {
                active: true,
                generation,
                // A busy/unavailable loopback stack should not block local JSON capture.
                live: LiveServer::start().ok(),
                ..Recording::default()
            };
        } else {
            recording.active = false;
            let live = recording.live.take();
            let status = recording.status();
            drop(recording);
            drop(live);
            return Ok(status);
        }
        Ok(recording.status())
    }

    /// Native gate for both the Settings form and out-of-band config file edits.
    /// Keep the stopped capture available if the user later re-enables diagnostics.
    pub(crate) fn stop_if_disabled(&self, config: &ConfigStore) {
        self.stop_if_not_allowed(|| config.performance_enabled());
    }

    fn stop_if_not_allowed(&self, allowed: impl FnOnce() -> bool) {
        let mut recording = self.recording();
        if allowed() {
            return;
        }
        recording.active = false;
        let live = recording.live.take();
        drop(recording);
        drop(live);
    }

    fn live_credentials(&self, allowed: impl FnOnce() -> bool) -> Option<LiveCredentials> {
        let recording = self.recording();
        if !recording.active || !allowed() {
            return None;
        }
        recording.live.as_ref().map(LiveServer::credentials)
    }

    #[cfg(target_os = "linux")]
    fn copy_live_command(
        &self,
        generation: u32,
        allowed: impl FnOnce() -> bool,
        copy: impl FnOnce(&str) -> Result<(), String>,
    ) -> Result<bool, String> {
        let Some(connection) = ({
            let recording = self.recording();
            if !recording.active || recording.generation != generation || !allowed() {
                return Ok(false);
            }
            recording.live.as_ref().map(LiveServer::credentials)
        }) else {
            return Ok(false);
        };
        // Both values are generated by LiveServer, never supplied as clipboard
        // IPC arguments. The token stays native and passes into curl via stdin.
        let command = format!(
            r#"printf '%s\n' 'header = "Authorization: Bearer {}"' | curl --disable --config - --noproxy 127.0.0.1 --no-buffer --fail --silent --show-error "{}""#,
            connection.token, connection.url,
        );
        copy(&command)?;
        Ok(true)
    }

    fn collect(&self, generation: u32, terminals: Option<TerminalManager>) {
        let mut iteration = 0u32;
        #[cfg(target_os = "linux")]
        let mut daemon_peer = None;
        loop {
            {
                let recording = self.recording();
                if !recording.active || recording.generation != generation {
                    return;
                }
            }
            let started = Instant::now();
            let deeper_sample = iteration.is_multiple_of(8);
            let daemon_usage = terminals
                .as_ref()
                .filter(|_| deeper_sample)
                .and_then(TerminalManager::daemon_usage);
            #[cfg(target_os = "linux")]
            if let Some(usage) = &daemon_usage {
                daemon_peer = usage.linux_peer;
            }
            let at = Instant::now();
            let sample = NativeSample {
                unix_ms: Utc::now().timestamp_millis(),
                #[cfg(target_os = "linux")]
                linux: linux::sample(deeper_sample, daemon_peer),
                daemon_sessions: daemon_usage.map(|usage| usage.totals),
            };
            {
                let mut recording = self.recording();
                if !recording.active || recording.generation != generation {
                    return;
                }
                recording.trim(at);
                let ui = std::mem::take(&mut recording.live_ui);
                if let Some(live) = &recording.live {
                    live.publish(&LiveSample {
                        schema_version: 1,
                        unix_ms: sample.unix_ms,
                        ui,
                        #[cfg(target_os = "linux")]
                        linux: sample.linux.live_usage(),
                        daemon_sessions: sample.daemon_sessions.clone(),
                    });
                }
                recording.samples.push_back((at, sample));
            }
            iteration = iteration.wrapping_add(1);
            std::thread::sleep(SAMPLE_INTERVAL.saturating_sub(started.elapsed()));
        }
    }

    fn record_ui_delay(&self, generation: u32, delay_ms: u32) {
        if !(50..=300_000).contains(&delay_ms) {
            return;
        }
        let mut recording = self.recording();
        if !recording.active || recording.generation != generation {
            return;
        }
        if recording.live.is_some() {
            let previous = recording.live_ui.max_heartbeat_delay_ms;
            recording.live_ui.max_heartbeat_delay_ms = previous.max(Some(delay_ms));
        }
        let now = Instant::now();
        if let Some((at, previous)) = recording.ui_delays.back_mut()
            && now.saturating_duration_since(*at) < Duration::from_millis(250)
        {
            if delay_ms > previous.delay_ms {
                *previous = UiDelay {
                    unix_ms: Utc::now().timestamp_millis(),
                    delay_ms,
                };
            }
            return;
        }
        recording.trim(now);
        recording.ui_delays.push_back((
            now,
            UiDelay {
                unix_ms: Utc::now().timestamp_millis(),
                delay_ms,
            },
        ));
    }

    fn discard(&self, generation: u32) -> Result<PerformanceStatus, PerformanceError> {
        let mut recording = self.recording();
        if recording.active || recording.generation != generation {
            return Err(PerformanceError::CaptureChanged);
        }
        *recording = Recording {
            generation,
            ..Recording::default()
        };
        Ok(recording.status())
    }

    fn record_ui_observations(&self, generation: u32, batch: Vec<UiObservationInput>) {
        if batch.is_empty() || batch.len() > MAX_UI_BATCH {
            return;
        }
        let mut recording = self.recording();
        if !recording.active || recording.generation != generation {
            return;
        }

        let now = Instant::now();
        let unix_ms = Utc::now().timestamp_millis();
        recording.trim(now);
        for UiObservationInput {
            kind,
            duration_ms,
            age_ms,
        } in batch
        {
            let age = Duration::from_millis(u64::from(age_ms));
            if age >= WINDOW || !kind.accepts_duration(duration_ms) {
                continue;
            }
            let Some(at) = now.checked_sub(age) else {
                continue;
            };
            if recording.live.is_some() {
                recording.live_ui.observe(kind, duration_ms);
            }
            if recording.ui_observations.len() >= MAX_UI_OBSERVATIONS {
                recording.ui_observations.pop_front();
            }
            recording.ui_observations.push_back((
                at,
                UiObservation {
                    unix_ms: unix_ms.saturating_sub(i64::from(age_ms)),
                    kind,
                    duration_ms,
                },
            ));
        }
    }

    fn report(&self) -> Result<Report, PerformanceError> {
        let mut recording = self.recording();
        if recording.active {
            recording.trim(Instant::now());
        }
        if !recording.status().has_data {
            return Err(PerformanceError::Empty);
        }
        let mut ui_observations: Vec<_> = recording
            .ui_observations
            .iter()
            .map(|(_, observation)| observation.clone())
            .collect();
        ui_observations.sort_by_key(|observation| observation.unix_ms);
        Ok(Report {
            generation: recording.generation,
            was_active: recording.active,
            schema_version: 2,
            lynx_version: env!("CARGO_PKG_VERSION"),
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
            exported_unix_ms: Utc::now().timestamp_millis(),
            samples: recording
                .samples
                .iter()
                .map(|(_, sample)| sample.clone())
                .collect(),
            ui_delays: recording
                .ui_delays
                .iter()
                .map(|(_, sample)| sample.clone())
                .collect(),
            ui_observations,
        })
    }
}

fn write_report(path: &Path, report: &Report) -> io::Result<()> {
    let directory = path
        .parent()
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
    serde_json::to_writer_pretty(&mut temporary, report)?;
    temporary.as_file().sync_all()?;
    temporary.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn performance_status(capture: State<'_, PerformanceCapture>) -> PerformanceStatus {
    capture.recording().status()
}

#[tauri::command]
#[specta::specta]
pub fn performance_set_active(
    capture: State<'_, PerformanceCapture>,
    terminals: State<'_, TerminalManager>,
    config: State<'_, Arc<ConfigStore>>,
    active: bool,
) -> Result<PerformanceStatus, String> {
    capture
        .set_active(active, active.then(|| terminals.inner().clone()), || {
            config.performance_enabled()
        })
        .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub fn performance_live_connection(
    capture: State<'_, PerformanceCapture>,
    config: State<'_, Arc<ConfigStore>>,
) -> Option<LiveCredentials> {
    capture.live_credentials(|| config.performance_enabled())
}

/// Copy only the active recording's connection, without WebKit's clipboard
/// activation or ever taking arbitrary text from the renderer.
#[tauri::command]
#[specta::specta]
pub async fn performance_copy_live_connection(
    app: tauri::AppHandle,
    capture: State<'_, PerformanceCapture>,
    config: State<'_, Arc<ConfigStore>>,
    generation: u32,
) -> Result<bool, String> {
    #[cfg(target_os = "linux")]
    {
        let (send, result) = tokio::sync::oneshot::channel();
        let capture = capture.inner().clone();
        let config = Arc::clone(config.inner());
        app.run_on_main_thread(move || {
            let copied = capture.copy_live_command(
                generation,
                || config.performance_enabled(),
                |command| {
                    let clipboard = gtk::gdk::Display::default()
                        .and_then(|display| gtk::Clipboard::default(&display))
                        .ok_or_else(|| "The desktop clipboard is unavailable".to_owned())?;
                    clipboard.set_text(command);
                    Ok(())
                },
            );
            let _ = send.send(copied);
        })
        .map_err(|_| "Could not reach the desktop clipboard".to_owned())?;
        result
            .await
            .map_err(|_| "The clipboard request did not finish".to_owned())?
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (app, capture, config, generation);
        Err("The native performance clipboard is not available on this platform".to_owned())
    }
}

#[tauri::command]
#[specta::specta]
pub fn performance_ui_delay(
    capture: State<'_, PerformanceCapture>,
    generation: u32,
    delay_ms: u32,
) {
    capture.record_ui_delay(generation, delay_ms);
}

#[tauri::command]
#[specta::specta]
pub fn performance_ui_observations(
    capture: State<'_, PerformanceCapture>,
    generation: u32,
    observations: Vec<UiObservationInput>,
) {
    capture.record_ui_observations(generation, observations);
}

#[tauri::command]
#[specta::specta]
pub async fn performance_export(
    app: tauri::AppHandle,
    capture: State<'_, PerformanceCapture>,
) -> Result<bool, String> {
    let capture = capture.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = match capture.exporting.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(error)) => error.into_inner(),
            Err(TryLockError::WouldBlock) => return Err(PerformanceError::ExportInProgress),
        };
        let report = capture.report()?;
        let name = format!(
            "lynx-performance-{}.json",
            Utc::now().format("%Y%m%dT%H%M%SZ")
        );
        let Some(file) = app
            .dialog()
            .file()
            .add_filter("JSON", &["json"])
            .set_file_name(name)
            .blocking_save_file()
        else {
            return Ok(false);
        };
        let path = file
            .into_path()
            .map_err(|error| PerformanceError::Save(io::Error::other(error)))?;
        write_report(&path, &report).map_err(PerformanceError::Save)?;
        // Do not remove a capture that was still recording when the report was copied.
        // If a new generation started during the dialog, leave its data untouched.
        if !report.was_active {
            let _ = capture.discard(report.generation);
        }
        Ok(true)
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub fn performance_discard(
    capture: State<'_, PerformanceCapture>,
    generation: u32,
) -> Result<PerformanceStatus, String> {
    capture
        .discard(generation)
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enabling_is_explicit_and_config_disable_revokes_a_live_capture() {
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path().to_owned();
        let config = ConfigStore::open(home.join("config.json"), home);
        let capture = PerformanceCapture::default();
        assert!(matches!(
            capture.set_active(true, None, || config.performance_enabled()),
            Err(PerformanceError::Disabled)
        ));
        assert!(
            capture
                .live_credentials(|| config.performance_enabled())
                .is_none()
        );
        assert!(!capture.recording().status().active);

        let mut enabled = config.config();
        enabled.performance.enabled = true;
        config.update(enabled).unwrap();
        let generation = capture
            .set_active(true, None, || config.performance_enabled())
            .unwrap()
            .generation;
        let credentials = capture
            .live_credentials(|| config.performance_enabled())
            .expect("active local listener");
        let address = credentials
            .url
            .strip_prefix("http://")
            .unwrap()
            .split('/')
            .next()
            .unwrap();
        assert!(std::net::TcpStream::connect(address).is_ok());
        capture.record_ui_delay(generation, 160);

        let mut disabled = config.config();
        disabled.performance.enabled = false;
        config.update(disabled).unwrap();
        capture.stop_if_disabled(&config);
        assert!(
            capture
                .live_credentials(|| config.performance_enabled())
                .is_none()
        );
        assert!(std::net::TcpStream::connect(address).is_err());
        let status = capture.recording().status();
        assert!(!status.active && status.has_data);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn native_copy_accepts_only_the_enabled_active_recording_and_does_not_change_it() {
        let capture = PerformanceCapture::default();
        let generation = capture.set_active(true, None, || true).unwrap().generation;
        let credentials = capture.live_credentials(|| true).unwrap();
        let unexpected_copy =
            |_: &str| -> Result<(), String> { panic!("clipboard touched without active consent") };
        assert!(
            !capture
                .copy_live_command(generation + 1, || true, unexpected_copy)
                .unwrap()
        );
        assert!(
            !capture
                .copy_live_command(generation, || false, unexpected_copy)
                .unwrap()
        );
        assert!(
            capture
                .copy_live_command(
                    generation,
                    || true,
                    |command| {
                        let (input, curl) = command.split_once(" | curl ").unwrap();
                        assert!(input.contains(&credentials.token));
                        assert!(!curl.contains(&credentials.token));
                        assert!(curl.contains("--noproxy 127.0.0.1"));
                        assert!(curl.ends_with(&format!("\"{}\"", credentials.url)));
                        Ok(())
                    }
                )
                .unwrap()
        );
        assert!(capture.recording().status().active);
        capture.set_active(false, None, || true).unwrap();
        assert!(
            !capture
                .copy_live_command(generation, || true, unexpected_copy)
                .unwrap()
        );
    }

    #[test]
    fn live_ui_summary_only_keeps_maxima_and_fixed_activity_flags() {
        let mut window = LiveUiWindow::default();
        window.observe(UiObservationKind::InputToFrame, 120);
        window.observe(UiObservationKind::InputToFrame, 44);
        window.observe(UiObservationKind::FrameGap, 68);
        window.observe(UiObservationKind::TeamNodeExpand, 0);
        assert_eq!(
            serde_json::to_value(window).unwrap(),
            serde_json::json!({
                "max_heartbeat_delay_ms": null,
                "max_frame_gap_ms": 68,
                "max_input_to_frame_ms": 120,
                "team_node_expanded": true,
                "team_panned": false,
                "bot_stream_seen": false,
            })
        );
    }

    #[test]
    fn discard_only_clears_the_matching_stopped_capture() {
        let capture = PerformanceCapture::default();
        let generation = capture.set_active(true, None, || true).unwrap().generation;
        capture.record_ui_delay(generation, 160);
        assert!(matches!(
            capture.discard(generation),
            Err(PerformanceError::CaptureChanged)
        ));
        capture.set_active(false, None, || false).unwrap();
        assert!(matches!(
            capture.discard(generation.wrapping_add(1)),
            Err(PerformanceError::CaptureChanged)
        ));
        assert!(capture.report().is_ok());
        let status = capture.discard(generation).unwrap();
        assert_eq!(status.generation, generation);
        assert!(!status.active && !status.has_data);
        assert!(matches!(capture.report(), Err(PerformanceError::Empty)));
    }

    #[test]
    fn export_requires_a_sample_and_reports_only_the_active_generation() {
        let capture = PerformanceCapture::default();
        assert!(matches!(capture.report(), Err(PerformanceError::Empty)));
        let first = capture.set_active(true, None, || true).unwrap().generation;
        capture.record_ui_delay(first, 160);
        capture.set_active(false, None, || false).unwrap();
        capture.record_ui_delay(first, 900);
        assert_eq!(capture.report().unwrap().ui_delays[0].delay_ms, 160);
        let second = capture.set_active(true, None, || true).unwrap().generation;
        assert_ne!(first, second);
        capture.record_ui_delay(first, 800);
        capture.record_ui_delay(second, 49);
        capture.record_ui_delay(second, 200);
        assert_eq!(capture.report().unwrap().ui_delays[0].delay_ms, 200);
        capture.set_active(false, None, || false).unwrap();
    }

    #[test]
    fn ui_observations_are_typed_time_only_and_scoped_to_the_live_capture() {
        use serde_json::json;

        let capture = PerformanceCapture::default();
        {
            let mut recording = capture.recording();
            recording.active = true;
            recording.generation = 2;
        }

        let input = |kind, duration_ms, age_ms| UiObservationInput {
            kind,
            duration_ms,
            age_ms,
        };
        capture.record_ui_observations(1, vec![input(UiObservationKind::InputToFrame, 120, 0)]);
        capture.record_ui_observations(
            2,
            vec![
                input(UiObservationKind::FrameGap, 40, 200),
                input(UiObservationKind::InputToFrame, 80, 50),
                input(UiObservationKind::TeamPan, 0, 10),
                input(UiObservationKind::BotStream, 100, 0),
                input(UiObservationKind::TeamNodeExpand, 0, 300_000),
            ],
        );
        capture.set_active(false, None, || false).unwrap();
        capture.record_ui_observations(2, vec![input(UiObservationKind::InputToFrame, 150, 0)]);

        let json = serde_json::to_value(capture.report().unwrap()).unwrap();
        let observations = json["ui_observations"].as_array().unwrap();
        assert_eq!(observations.len(), 3);
        for (row, (kind, duration)) in
            observations
                .iter()
                .zip([("frameGap", 40), ("inputToFrame", 80), ("teamPan", 0)])
        {
            assert_eq!(row["kind"], kind);
            assert_eq!(row["duration_ms"], duration);
            assert!(row["unix_ms"].is_i64());
            assert_eq!(row.as_object().unwrap().len(), 3);
        }
        assert!(
            serde_json::from_value::<UiObservationInput>(json!({
                "kind": "inputToFrame", "durationMs": 60, "ageMs": 0, "text": "not collected"
            }))
            .is_err()
        );
    }

    #[test]
    fn recording_evicts_expired_data_and_exports_valid_json() {
        let capture = PerformanceCapture::default();
        let now = Instant::now();
        {
            let mut recording = capture.recording();
            recording.active = true;
            for (instant, delay_ms) in [(now - WINDOW, 999), (now, 80)] {
                recording.ui_delays.push_back((
                    instant,
                    UiDelay {
                        unix_ms: Utc::now().timestamp_millis(),
                        delay_ms,
                    },
                ));
            }
        }
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("performance.json");
        write_report(&path, &capture.report().unwrap()).unwrap();
        let json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(json["ui_delays"].as_array().unwrap().len(), 1);
        assert_eq!(json["ui_delays"][0]["delay_ms"], 80);
        assert_eq!(json["schema_version"], 2);
    }
}

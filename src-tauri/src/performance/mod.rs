#[cfg(target_os = "linux")]
mod linux;

use std::collections::VecDeque;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

use chrono::Utc;
use serde::Serialize;
use specta::Type;
use tauri::State;
use tauri_plugin_dialog::DialogExt;

use crate::terminal::terminal_manager::TerminalManager;

const WINDOW: Duration = Duration::from_secs(300);
const SAMPLE_INTERVAL: Duration = Duration::from_secs(2);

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
}

impl Recording {
    fn trim(&mut self, now: Instant) {
        self.samples
            .retain(|(at, _)| now.saturating_duration_since(*at) < WINDOW);
        self.ui_delays
            .retain(|(at, _)| now.saturating_duration_since(*at) < WINDOW);
    }

    fn status(&self) -> PerformanceStatus {
        PerformanceStatus {
            active: self.active,
            generation: self.generation,
            has_data: !self.samples.is_empty() || !self.ui_delays.is_empty(),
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
    daemon_session_rss_mib: Option<u32>,
}

#[derive(Clone, Serialize)]
struct UiDelay {
    unix_ms: i64,
    delay_ms: u32,
}

#[derive(Serialize)]
struct Report {
    schema_version: u32,
    lynx_version: &'static str,
    os: &'static str,
    arch: &'static str,
    exported_unix_ms: i64,
    samples: Vec<NativeSample>,
    ui_delays: Vec<UiDelay>,
}

#[derive(Debug, thiserror::Error)]
pub enum PerformanceError {
    #[error("Could not start performance capture")]
    Start(#[source] io::Error),
    #[error("Collect a performance sample before exporting")]
    Empty,
    #[error("A performance report is already being exported")]
    ExportInProgress,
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
    ) -> Result<PerformanceStatus, PerformanceError> {
        let mut recording = self.recording();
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
                ..Recording::default()
            };
        } else {
            recording.active = false;
        }
        Ok(recording.status())
    }

    fn collect(&self, generation: u32, terminals: Option<TerminalManager>) {
        let mut iteration = 0u32;
        loop {
            {
                let recording = self.recording();
                if !recording.active || recording.generation != generation {
                    return;
                }
            }
            let at = Instant::now();
            let deeper_sample = iteration.is_multiple_of(8);
            let sample = NativeSample {
                unix_ms: Utc::now().timestamp_millis(),
                #[cfg(target_os = "linux")]
                linux: linux::sample(deeper_sample),
                daemon_session_rss_mib: terminals
                    .as_ref()
                    .filter(|_| deeper_sample)
                    .and_then(TerminalManager::daemon_memory_mib),
            };
            {
                let mut recording = self.recording();
                if !recording.active || recording.generation != generation {
                    return;
                }
                recording.trim(at);
                recording.samples.push_back((at, sample));
            }
            iteration = iteration.wrapping_add(1);
            std::thread::sleep(SAMPLE_INTERVAL);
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

    fn report(&self) -> Result<Report, PerformanceError> {
        let mut recording = self.recording();
        if recording.active {
            recording.trim(Instant::now());
        }
        if !recording.status().has_data {
            return Err(PerformanceError::Empty);
        }
        Ok(Report {
            schema_version: 1,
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
    active: bool,
) -> Result<PerformanceStatus, String> {
    capture
        .set_active(active, active.then(|| terminals.inner().clone()))
        .map_err(|error| error.to_string())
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
        Ok(true)
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_requires_a_sample_and_reports_only_the_active_generation() {
        let capture = PerformanceCapture::default();
        assert!(matches!(capture.report(), Err(PerformanceError::Empty)));
        let first = capture.set_active(true, None).unwrap().generation;
        capture.record_ui_delay(first, 160);
        capture.set_active(false, None).unwrap();
        capture.record_ui_delay(first, 900);
        assert_eq!(capture.report().unwrap().ui_delays[0].delay_ms, 160);
        let second = capture.set_active(true, None).unwrap().generation;
        assert_ne!(first, second);
        capture.record_ui_delay(first, 800);
        capture.record_ui_delay(second, 49);
        capture.record_ui_delay(second, 200);
        assert_eq!(capture.report().unwrap().ui_delays[0].delay_ms, 200);
        capture.set_active(false, None).unwrap();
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
        assert_eq!(json["schema_version"], 1);
    }
}

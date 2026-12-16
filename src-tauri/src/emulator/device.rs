//! adb device census, AVD launch and the boot wait that identifies the new emulator serial.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::emulator::discovery::AndroidSdkPaths;
use crate::emulator::error::EmulatorError;
use crate::emulator::process::{
    TIMEOUT_BOOT_COMMAND, TIMEOUT_QUERY, base_command, ensure_adb_ok, output_text, run_adb,
};
use crate::emulator::validation::validate_serial;

const AVD_NAME_TIMEOUT: Duration = Duration::from_secs(5);
const TAIL_BYTES: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AdbDeviceRow {
    pub serial: String,
    pub state: String,
    pub is_emulator: bool,
    pub model: Option<String>,
}

pub(crate) struct ManagedProcess {
    pub avd_name: String,
    pub owner_worktree: String,
    pub serial: Option<String>,
    pub child: Option<Child>,
    pub tail: Arc<Mutex<String>>,
    pub exit_failure: Option<String>,
    /// False while the boot wait is still in progress.
    pub booted: bool,
}

impl ManagedProcess {
    /// Reaps an exited launcher and reports whether our own process handle is still alive.
    pub(crate) fn is_alive(&mut self) -> bool {
        match self.child.as_mut() {
            None => false,
            Some(child) => match child.try_wait() {
                Ok(None) => true,
                Ok(Some(status)) => {
                    self.child = None;
                    if !status.success() && self.exit_failure.is_none() {
                        self.exit_failure = Some(format!("emulator exited: {status}"));
                    }
                    false
                }
                Err(error) => {
                    self.child = None;
                    if self.exit_failure.is_none() {
                        self.exit_failure = Some(error.to_string());
                    }
                    false
                }
            },
        }
    }
}

pub(crate) fn lock_process(process: &Arc<Mutex<ManagedProcess>>) -> MutexGuard<'_, ManagedProcess> {
    process.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) struct AvdLauncher {
    pub child: Child,
    pub tail: Arc<Mutex<String>>,
}

pub(crate) fn parse_adb_devices(stdout: &str) -> Vec<AdbDeviceRow> {
    let mut devices = Vec::new();
    for raw in stdout.lines() {
        let line = raw.trim();
        if line.is_empty() || line == "List of devices attached" || line.starts_with('*') {
            continue;
        }
        let tokens: Vec<&str> = line.split_whitespace().collect();
        let Some(serial) = tokens.first().copied() else {
            continue;
        };
        let mut index = 1;
        let state = match (tokens.get(1), tokens.get(2)) {
            (Some(first), Some(second)) if *first == "no" && *second == "permissions" => {
                index = 3;
                "no permissions".to_owned()
            }
            (Some(first), _) => {
                index = 2;
                (*first).to_owned()
            }
            (None, _) => "unknown".to_owned(),
        };
        let mut model = None;
        for token in tokens.iter().skip(index) {
            if let Some((key, value)) = token.split_once(':')
                && key == "model"
            {
                model = Some(value.to_owned());
            }
        }
        devices.push(AdbDeviceRow {
            serial: serial.to_owned(),
            state,
            is_emulator: serial.starts_with("emulator-"),
            model,
        });
    }
    devices
}

pub(crate) fn list_adb_devices(sdk: &AndroidSdkPaths) -> Result<Vec<AdbDeviceRow>, EmulatorError> {
    let output = run_adb(&sdk.adb, &["devices", "-l"], TIMEOUT_QUERY, "adb devices")?;
    ensure_adb_ok(&output, "adb devices")?;
    Ok(parse_adb_devices(&String::from_utf8_lossy(&output.stdout)))
}

pub(crate) fn parse_emu_avd_name(stdout: &str) -> Option<String> {
    for raw in stdout.lines() {
        let line = raw.trim();
        if line.is_empty() || line == "OK" {
            continue;
        }
        if line.to_ascii_lowercase().starts_with("error") {
            return None;
        }
        return Some(line.to_owned());
    }
    None
}

pub(crate) fn running_avd_name_with_adb(adb: &Path, serial: &str) -> Option<String> {
    if validate_serial(serial).is_err() {
        return None;
    }
    let output = run_adb(
        adb,
        &["-s", serial, "emu", "avd", "name"],
        AVD_NAME_TIMEOUT,
        "adb emu avd name",
    )
    .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_emu_avd_name(&String::from_utf8_lossy(&output.stdout))
}

pub(crate) fn running_avd_name(sdk: &AndroidSdkPaths, serial: &str) -> Option<String> {
    running_avd_name_with_adb(&sdk.adb, serial)
}

pub(crate) fn running_avd_names(
    sdk: &AndroidSdkPaths,
    devices: &[AdbDeviceRow],
) -> HashMap<String, String> {
    let mut names = HashMap::new();
    for device in devices
        .iter()
        .filter(|device| device.is_emulator && device.state == "device")
    {
        if let Some(name) = running_avd_name(sdk, &device.serial) {
            names.insert(device.serial.clone(), name);
        }
    }
    names
}

pub(crate) fn find_running_avd(
    sdk: &AndroidSdkPaths,
    devices: &[AdbDeviceRow],
    avd: &str,
) -> Option<String> {
    running_avd_names(sdk, devices)
        .into_iter()
        .find_map(|(serial, name)| (name == avd).then_some(serial))
}

pub(crate) fn boot_completed(sdk: &AndroidSdkPaths, serial: &str) -> bool {
    validate_serial(serial).is_ok()
        && run_adb(
            &sdk.adb,
            &["-s", serial, "shell", "getprop", "sys.boot_completed"],
            TIMEOUT_BOOT_COMMAND,
            "adb getprop sys.boot_completed",
        )
        .ok()
        .filter(|output| output.status.success())
        .is_some_and(|output| output_text(&output.stdout) == "1")
}

pub(crate) fn launch_avd(sdk: &AndroidSdkPaths, avd: &str) -> Result<AvdLauncher, EmulatorError> {
    let emulator = sdk
        .emulator
        .as_ref()
        .ok_or(EmulatorError::EmulatorMissing)?;
    let mut command = base_command(emulator);
    if let Some(root) = sdk.sdk_root.as_ref() {
        command
            .env("ANDROID_HOME", root.as_os_str())
            .env("ANDROID_SDK_ROOT", root.as_os_str());
    }
    command
        .arg("-avd")
        .arg(avd)
        .arg("-no-window")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|error| {
        EmulatorError::Process(format!("could not start emulator for {avd}: {error}"))
    })?;
    let tail = Arc::new(Mutex::new(String::new()));
    if let Some(stdout) = child.stdout.take() {
        drain_output(stdout, Arc::clone(&tail));
    }
    if let Some(stderr) = child.stderr.take() {
        drain_output(stderr, Arc::clone(&tail));
    }
    Ok(AvdLauncher { child, tail })
}

fn drain_output<R: Read + Send + 'static>(mut pipe: R, tail: Arc<Mutex<String>>) {
    thread::spawn(move || {
        let mut buffer = [0u8; 2048];
        loop {
            match pipe.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(count) => {
                    let chunk = String::from_utf8_lossy(&buffer[..count]);
                    let mut guard = tail.lock().unwrap_or_else(PoisonError::into_inner);
                    guard.push_str(&chunk);
                    if guard.len() > TAIL_BYTES {
                        let excess = guard.len() - TAIL_BYTES;
                        let boundary = guard
                            .char_indices()
                            .map(|(index, _)| index)
                            .find(|index| *index >= excess)
                            .unwrap_or(0);
                        guard.drain(..boundary);
                    }
                }
            }
        }
    });
}

fn managed_failure_detail(process: &Arc<Mutex<ManagedProcess>>) -> String {
    let (failure, tail) = {
        let guard = lock_process(process);
        let tail = guard
            .tail
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        (guard.exit_failure.clone(), tail)
    };
    let lines: Vec<String> = tail
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty())
        .collect();
    let tail_detail = lines
        .iter()
        .rev()
        .take(3)
        .rev()
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    match (failure, tail_detail) {
        (Some(failure), detail) if !detail.is_empty() => format!("{detail}\n{failure}"),
        (Some(failure), _) => failure,
        (None, detail) if !detail.is_empty() => detail,
        (None, _) => "emulator exited with an error".to_owned(),
    }
}

pub(crate) fn wait_for_booted_serial(
    sdk: &AndroidSdkPaths,
    avd: &str,
    known: &HashSet<String>,
    process: &Arc<Mutex<ManagedProcess>>,
    timeout: Duration,
    poll_interval: Duration,
    cancelled: &AtomicBool,
) -> Result<String, EmulatorError> {
    let started = Instant::now();
    let mut failed_polls = 0u32;
    loop {
        if cancelled.load(Ordering::SeqCst) {
            return Err(EmulatorError::NotAllowed("Lynx is closing".to_owned()));
        }
        if started.elapsed() >= timeout {
            return Err(EmulatorError::BootTimedOut {
                avd: avd.to_owned(),
            });
        }
        let failure = {
            let mut guard = lock_process(process);
            let _ = guard.is_alive();
            guard.exit_failure.clone()
        };
        let devices = list_adb_devices(sdk);
        if let Ok(rows) = &devices {
            let mut matched_serial = None;
            for row in rows.iter().filter(|row| {
                row.is_emulator && row.state == "device" && !known.contains(&row.serial)
            }) {
                if running_avd_name(sdk, &row.serial).as_deref() == Some(avd) {
                    matched_serial = Some(row.serial.clone());
                    break;
                }
            }
            if let Some(serial) = matched_serial
                && boot_completed(sdk, &serial)
            {
                let mut guard = lock_process(process);
                guard.serial = Some(serial.clone());
                guard.booted = true;
                return Ok(serial);
            }
            if failure.is_some() {
                failed_polls += 1;
                if failed_polls >= 2 {
                    return Err(EmulatorError::BootFailed {
                        avd: avd.to_owned(),
                        detail: managed_failure_detail(process),
                    });
                }
            }
        }
        let remaining = timeout.saturating_sub(started.elapsed());
        let mut slept = Duration::ZERO;
        let step = poll_interval
            .min(remaining.max(Duration::from_millis(1)))
            .min(Duration::from_millis(100));
        while slept < step {
            if cancelled.load(Ordering::SeqCst) {
                return Err(EmulatorError::NotAllowed("Lynx is closing".to_owned()));
            }
            let slice = (step - slept).min(Duration::from_millis(50));
            thread::sleep(slice);
            slept = slept.saturating_add(slice);
        }
    }
}

/// Shuts down only the emulator instance Lynx started. `adb emu kill` runs only while our own
/// launcher is alive and the serial still reports the same AVD; otherwise (or on any doubt) only
/// the child process we own is killed, never a device that reused the serial.
pub(crate) fn terminate_managed(adb: Option<&Path>, process: &Arc<Mutex<ManagedProcess>>) {
    let mut guard = lock_process(process);
    let alive = guard.is_alive();
    if alive {
        let serial = guard.serial.clone();
        if let (Some(adb), Some(serial)) = (adb, serial.as_deref()) {
            let same_avd =
                running_avd_name_with_adb(adb, serial).as_deref() == Some(guard.avd_name.as_str());
            if same_avd && guard.is_alive() {
                let _ = crate::emulator::process::emu_kill(adb, serial);
            }
        }
    }
    if let Some(mut child) = guard.child.take() {
        let _ = child.kill();
        let _ = child.wait();
    }
}

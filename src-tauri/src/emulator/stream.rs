//! Streaming display of an Android device: scrcpy H.264 decoded to JPEG when local tools
//! allow it, otherwise throttled ADB `screencap -p` PNG fallback.

use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

mod control;
mod ffmpeg;
mod jpeg;
mod process;
mod screencap;

const H264_RECONNECT_BACKOFF: Duration = Duration::from_millis(300);

struct Frame {
    seq: u32,
    bytes: Arc<[u8]>,
}

struct State {
    visible: bool,
    shutdown: bool,
    seq: u32,
    frame: Option<Frame>,
    error: Option<String>,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    control: control::Control,
}

pub struct Stream {
    shared: Arc<Shared>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl Stream {
    pub fn start(adb: PathBuf, serial: String) -> Result<Self, String> {
        validate_serial(&serial)?;
        if adb.as_os_str().is_empty() {
            return Err("adb path is empty".to_string());
        }
        let adb = process::resolve_program(&adb)
            .ok_or_else(|| format!("adb not found: {}", adb.display()))?;
        let shared = Arc::new(Shared::new());
        let worker_shared = Arc::clone(&shared);
        let worker_serial = serial.clone();
        let worker_adb = adb.clone();
        let worker = thread::Builder::new()
            .name("lynx-emulator-stream".to_string())
            .spawn(move || worker_loop(worker_shared, worker_adb, worker_serial))
            .map_err(|error| format!("could not start emulator stream thread: {error}"))?;
        Ok(Self {
            shared,
            worker: Mutex::new(Some(worker)),
        })
    }

    pub fn frame(&self, after: u32) -> Result<Vec<u8>, String> {
        self.shared.frame(after)
    }

    pub fn set_visible(&self, visible: bool) {
        self.shared.set_visible(visible);
    }

    pub fn send_touch(
        &self,
        points: &[crate::emulator::types::EmulatorTouchPoint],
    ) -> Result<bool, String> {
        self.shared.send_touch(points)
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.shared.shutdown();
        let worker = {
            let mut guard = self
                .worker
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            guard.take()
        };
        if let Some(worker) = worker {
            let _ = worker.join();
        }
    }
}

fn validate_serial(serial: &str) -> Result<(), String> {
    if serial.is_empty() {
        return Err("device serial is empty".to_string());
    }
    if serial.len() > 256 || serial.chars().any(char::is_control) {
        return Err("device serial contains invalid characters".to_string());
    }
    Ok(())
}

fn worker_loop(shared: Arc<Shared>, adb: PathBuf, serial: String) {
    let mut tools = ffmpeg::discover();
    loop {
        if !shared.wait_for_active() {
            return;
        }
        let outcome = match tools.as_ref() {
            Some(active_tools) => Some(ffmpeg::run(
                Arc::clone(&shared),
                &adb,
                &serial,
                active_tools,
            )),
            None => None,
        };
        if let Some(outcome) = outcome {
            match outcome {
                ffmpeg::PipelineOutcome::Stopped => {
                    if shared.is_shutdown() {
                        return;
                    }
                    continue;
                }
                ffmpeg::PipelineOutcome::Failed { frames: 0, reason } => {
                    log::debug!("emulator stream: H.264 unavailable, using screencap: {reason}");
                    tools = None;
                }
                ffmpeg::PipelineOutcome::Failed { reason, .. } => {
                    shared.report_error(format!("emulator stream disconnected: {reason}"));
                    if !shared.sleep_while_active(H264_RECONNECT_BACKOFF) {
                        if shared.is_shutdown() {
                            return;
                        }
                        continue;
                    }
                    continue;
                }
            }
        }
        screencap::run(shared.as_ref(), &adb, &serial);
        if shared.is_shutdown() {
            return;
        }
    }
}

impl Shared {
    fn new() -> Self {
        Self {
            state: Mutex::new(State {
                visible: true,
                shutdown: false,
                seq: 0,
                frame: None,
                error: None,
            }),
            changed: Condvar::new(),
            control: control::Control::default(),
        }
    }

    fn lock_state(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    fn frame(&self, after: u32) -> Result<Vec<u8>, String> {
        let state = self.lock_state();
        if state.shutdown || !state.visible {
            return Ok(Vec::new());
        }
        if let Some(error) = &state.error {
            return Err(error.clone());
        }
        if let Some(frame) = &state.frame {
            if frame.seq == after {
                return Ok(Vec::new());
            }
            let sequence = frame.seq;
            let bytes = Arc::clone(&frame.bytes);
            drop(state);
            let mut output = Vec::with_capacity(4 + bytes.len());
            output.extend_from_slice(&sequence.to_le_bytes());
            output.extend_from_slice(&bytes[..]);
            return Ok(output);
        }
        Ok(Vec::new())
    }

    fn set_visible(&self, visible: bool) {
        let mut state = self.lock_state();
        if state.shutdown || state.visible == visible {
            return;
        }
        state.visible = visible;
        if !visible {
            state.frame = None;
        }
        drop(state);
        self.changed.notify_all();
    }

    fn shutdown(&self) {
        let mut state = self.lock_state();
        state.shutdown = true;
        state.visible = false;
        drop(state);
        self.changed.notify_all();
    }

    fn is_active(&self) -> bool {
        let state = self.lock_state();
        state.visible && !state.shutdown
    }

    fn is_shutdown(&self) -> bool {
        self.lock_state().shutdown
    }

    fn wait_for_active(&self) -> bool {
        let mut state = self.lock_state();
        loop {
            if state.shutdown {
                return false;
            }
            if state.visible {
                return true;
            }
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(|poison| poison.into_inner());
        }
    }

    fn sleep_while_active(&self, duration: Duration) -> bool {
        let deadline = Instant::now() + duration;
        let mut state = self.lock_state();
        loop {
            if state.shutdown || !state.visible {
                return false;
            }
            let now = Instant::now();
            if now >= deadline {
                return true;
            }
            let step = (deadline - now).min(Duration::from_millis(100));
            let (next, _) = self
                .changed
                .wait_timeout(state, step)
                .unwrap_or_else(|poison| poison.into_inner());
            state = next;
        }
    }

    fn wait_for_change(&self, timeout: Duration) {
        let state = self.lock_state();
        drop(
            self.changed
                .wait_timeout(state, timeout)
                .unwrap_or_else(|poison| poison.into_inner()),
        );
    }

    fn publish(&self, bytes: Vec<u8>) {
        let mut state = self.lock_state();
        if state.shutdown || !state.visible {
            return;
        }
        let seq = next_sequence(state.seq);
        state.seq = seq;
        state.frame = Some(Frame {
            seq,
            bytes: Arc::from(bytes.into_boxed_slice()),
        });
        state.error = None;
    }

    fn report_error(&self, error: String) {
        let mut state = self.lock_state();
        if state.shutdown || !state.visible {
            return;
        }
        state.frame = None;
        state.error = Some(error);
    }

    pub(super) fn attach_control(&self, socket: TcpStream) {
        self.control.attach(socket);
    }

    pub(super) fn detach_control(&self) {
        self.control.detach();
    }

    pub(super) fn set_control_size(&self, width: u32, height: u32) {
        self.control.set_size(width, height);
    }

    pub(super) fn send_touch(
        &self,
        points: &[crate::emulator::types::EmulatorTouchPoint],
    ) -> Result<bool, String> {
        self.control.send_touch(points)
    }
}

fn next_sequence(sequence: u32) -> u32 {
    let next = sequence.wrapping_add(1);
    if next == 0 { 1 } else { next }
}

#[cfg(test)]
mod tests;

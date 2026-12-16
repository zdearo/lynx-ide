//! Reliable fallback: bounded ADB `exec-out screencap -p` captures, throttled and interrupted
//! promptly when the stream pauses or stops. Every request has a hard timeout and the loop
//! reconnects with backoff after failures.

use std::path::Path;
use std::process::Stdio;
use std::thread;
use std::time::{Duration, Instant};

use super::Shared;
use super::process::{LogTail, OutputCollector, prepare_command, terminate_child};

const SCREENCAP_INTERVAL: Duration = Duration::from_millis(400);
const SCREENCAP_TIMEOUT: Duration = Duration::from_secs(8);
const MIN_ERROR_BACKOFF: Duration = Duration::from_millis(250);
const MAX_ERROR_BACKOFF: Duration = Duration::from_secs(3);
const MAX_CAPTURE_BYTES: usize = 16 * 1024 * 1024;
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
const PNG_IEND: [u8; 8] = [b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82];

enum CaptureOutcome {
    Frame(Vec<u8>),
    Failed(String),
    TimedOut,
    Stopped,
}

pub(super) fn run(shared: &Shared, adb: &Path, serial: &str) {
    let mut backoff = MIN_ERROR_BACKOFF;
    loop {
        if !shared.is_active() {
            return;
        }
        let started = Instant::now();
        match capture_once(shared, adb, serial) {
            CaptureOutcome::Frame(bytes) => {
                shared.publish(bytes);
                backoff = MIN_ERROR_BACKOFF;
                let remaining = SCREENCAP_INTERVAL.saturating_sub(started.elapsed());
                if !remaining.is_zero() && !shared.sleep_while_active(remaining) {
                    return;
                }
            }
            CaptureOutcome::Stopped => return,
            CaptureOutcome::TimedOut => {
                shared.report_error("adb screencap timed out".to_string());
                if !shared.sleep_while_active(backoff) {
                    return;
                }
                backoff = backoff.saturating_mul(2).min(MAX_ERROR_BACKOFF);
            }
            CaptureOutcome::Failed(message) => {
                shared.report_error(message);
                if !shared.sleep_while_active(backoff) {
                    return;
                }
                backoff = backoff.saturating_mul(2).min(MAX_ERROR_BACKOFF);
            }
        }
    }
}

fn capture_once(shared: &Shared, adb: &Path, serial: &str) -> CaptureOutcome {
    let mut command = prepare_command(adb);
    command
        .arg("-s")
        .arg(serial)
        .arg("exec-out")
        .arg("screencap")
        .arg("-p")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            return CaptureOutcome::Failed(format!("failed to start adb screencap: {error}"));
        }
    };
    let (stdout_pipe, stderr_pipe) = (child.stdout.take(), child.stderr.take());
    let (Some(stdout), Some(stderr)) = (stdout_pipe, stderr_pipe) else {
        terminate_child(&mut child);
        return CaptureOutcome::Failed("could not read adb screencap pipes".to_string());
    };
    let stdout_collector = OutputCollector::spawn(stdout, MAX_CAPTURE_BYTES);
    let mut stderr_log = LogTail::spawn(stderr);
    let deadline = Instant::now() + SCREENCAP_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if !shared.is_active() {
                    terminate_child(&mut child);
                    let _ = stdout_collector.finish();
                    stderr_log.join();
                    return CaptureOutcome::Stopped;
                }
                if Instant::now() >= deadline {
                    terminate_child(&mut child);
                    let _ = stdout_collector.finish();
                    stderr_log.join();
                    return CaptureOutcome::TimedOut;
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(_) => {
                terminate_child(&mut child);
                let _ = stdout_collector.finish();
                stderr_log.join();
                return CaptureOutcome::Failed("could not wait for adb screencap".to_string());
            }
        }
    };
    let (stdout_bytes, overflow) = stdout_collector.finish();
    let error_text = stderr_log.snapshot();
    stderr_log.join();
    if !status.success() {
        let mut message = format!("adb screencap failed ({status})");
        if !error_text.is_empty() {
            message.push_str(": ");
            message.push_str(&error_text);
        }
        return CaptureOutcome::Failed(message);
    }
    if overflow {
        return CaptureOutcome::Failed("adb screencap output exceeded the size limit".to_string());
    }
    if !valid_png(&stdout_bytes) {
        let mut message = "adb screencap returned invalid PNG data".to_string();
        if !error_text.is_empty() {
            message.push_str(": ");
            message.push_str(&error_text);
        }
        return CaptureOutcome::Failed(message);
    }
    CaptureOutcome::Frame(stdout_bytes)
}

fn valid_png(bytes: &[u8]) -> bool {
    bytes.len() >= 8 + 25 + 12 && bytes.starts_with(&PNG_SIGNATURE) && bytes.ends_with(&PNG_IEND)
}

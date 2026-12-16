//! Process helpers for the stream workers: clean environment, PATH lookup, bounded capture,
//! and reliable termination (graceful SIGTERM first on Unix, kill on Windows).

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::process::app_image_environment::clean_command;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const MAX_LOG_BYTES: usize = 8 * 1024;

pub(super) fn prepare_command(program: &Path) -> std::process::Command {
    let mut command = std::process::Command::new(program);
    clean_command(&mut command);
    hide_console_window(&mut command);
    isolate_process_group(&mut command);
    command
}

#[cfg(unix)]
fn isolate_process_group(command: &mut std::process::Command) {
    use std::os::unix::process::CommandExt;
    command.process_group(0);
}

#[cfg(not(unix))]
fn isolate_process_group(_command: &mut std::process::Command) {}

#[cfg(windows)]
fn hide_console_window(command: &mut std::process::Command) {
    use std::os::windows::process::CommandExt;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn hide_console_window(_command: &mut std::process::Command) {}

pub(super) fn resolve_program(program: &Path) -> Option<PathBuf> {
    if program.as_os_str().is_empty() {
        return None;
    }
    let has_parent = program
        .parent()
        .is_some_and(|parent| !parent.as_os_str().is_empty());
    if has_parent {
        let parent = program.parent()?;
        let name = program.file_name()?.to_string_lossy();
        for candidate in candidate_names(&name) {
            let path = parent.join(candidate.as_str());
            if path.is_file() {
                return Some(path);
            }
        }
        if program.is_file() {
            return Some(program.to_path_buf());
        }
        return None;
    }
    let name = program.to_string_lossy();
    if let Some(found) = find_on_path(&name) {
        return Some(found);
    }
    if program.is_file() {
        return Some(program.to_path_buf());
    }
    None
}

fn find_on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let candidates = candidate_names(name);
    for directory in std::env::split_paths(&path) {
        if directory.as_os_str().is_empty() {
            continue;
        }
        for candidate in &candidates {
            let full = directory.join(candidate.as_str());
            if full.is_file() {
                return Some(full);
            }
        }
    }
    None
}

#[cfg(not(windows))]
fn candidate_names(name: &str) -> Vec<String> {
    vec![name.to_string()]
}

#[cfg(windows)]
fn candidate_names(name: &str) -> Vec<String> {
    let mut names = vec![name.to_string()];
    if Path::new(name).extension().is_some() {
        return names;
    }
    let extensions = std::env::var_os("PATHEXT")
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD".to_string());
    for item in extensions.split(';') {
        let suffix = item.trim();
        if suffix.is_empty() {
            continue;
        }
        let candidate = format!("{name}{suffix}");
        if !names
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&candidate))
        {
            names.push(candidate);
        }
    }
    names
}

pub(super) fn terminate_child(child: &mut Child) {
    if matches!(child.try_wait(), Ok(Some(_))) {
        return;
    }
    #[cfg(unix)]
    {
        if let Ok(pid) = i32::try_from(child.id()) {
            let _ = nix::sys::signal::kill(
                nix::unistd::Pid::from_raw(pid),
                nix::sys::signal::Signal::SIGTERM,
            );
        }
    }
    #[cfg(not(unix))]
    {
        let _ = child.kill();
    }
    let deadline = Instant::now() + Duration::from_millis(150);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) => {
                if Instant::now() >= deadline {
                    break;
                }
                thread::sleep(Duration::from_millis(5));
            }
            Err(_) => break,
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

pub(super) struct ChildHandle {
    child: Mutex<Option<Child>>,
}

impl ChildHandle {
    pub(super) fn try_wait(&self) -> Option<ExitStatus> {
        let mut guard = self
            .child
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let child = guard.as_mut()?;
        match child.try_wait() {
            Ok(status) => status,
            Err(_) => None,
        }
    }

    fn terminate(&self) {
        let mut guard = self
            .child
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if let Some(child) = guard.as_mut() {
            terminate_child(child);
        }
    }
}

pub(super) struct ProcessSet {
    slots: Mutex<Vec<Arc<ChildHandle>>>,
}

impl ProcessSet {
    pub(super) fn new() -> Self {
        Self {
            slots: Mutex::new(Vec::new()),
        }
    }

    pub(super) fn add(&self, child: Child) -> Arc<ChildHandle> {
        let handle = Arc::new(ChildHandle {
            child: Mutex::new(Some(child)),
        });
        self.slots
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .push(Arc::clone(&handle));
        handle
    }

    pub(super) fn terminate_all(&self) {
        let handles = self
            .slots
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone();
        for handle in handles {
            handle.terminate();
        }
    }
}

impl Drop for ProcessSet {
    fn drop(&mut self) {
        self.terminate_all();
    }
}

pub(super) struct OutputCollector {
    bytes: Arc<Mutex<Vec<u8>>>,
    overflow: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl OutputCollector {
    pub(super) fn spawn(mut reader: impl Read + Send + 'static, limit: usize) -> Self {
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let overflow = Arc::new(AtomicBool::new(false));
        let sink = Arc::clone(&bytes);
        let overflow_flag = Arc::clone(&overflow);
        let handle = thread::Builder::new()
            .name("lynx-emulator-output".to_string())
            .spawn(move || {
                let mut chunk = [0u8; 16 * 1024];
                loop {
                    match reader.read(&mut chunk) {
                        Ok(0) => break,
                        Ok(count) => {
                            if overflow_flag.load(Ordering::Relaxed) {
                                continue;
                            }
                            let mut guard =
                                sink.lock().unwrap_or_else(|poison| poison.into_inner());
                            let remaining = limit.saturating_sub(guard.len());
                            if count > remaining {
                                guard.extend_from_slice(&chunk[..remaining]);
                                overflow_flag.store(true, Ordering::Relaxed);
                            } else {
                                guard.extend_from_slice(&chunk[..count]);
                            }
                        }
                        Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                        Err(_) => break,
                    }
                }
            })
            .ok();
        Self {
            bytes,
            overflow,
            handle,
        }
    }

    pub(super) fn finish(mut self) -> (Vec<u8>, bool) {
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        let bytes = self
            .bytes
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone();
        let overflow = self.overflow.load(Ordering::Relaxed);
        (bytes, overflow)
    }
}

pub(super) struct LogTail {
    bytes: Arc<Mutex<Vec<u8>>>,
    handle: Option<JoinHandle<()>>,
}

impl LogTail {
    pub(super) fn spawn(mut reader: impl Read + Send + 'static) -> Self {
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&bytes);
        let handle = thread::Builder::new()
            .name("lynx-emulator-log".to_string())
            .spawn(move || {
                let mut chunk = [0u8; 2048];
                loop {
                    match reader.read(&mut chunk) {
                        Ok(0) => break,
                        Ok(count) => {
                            let mut guard =
                                sink.lock().unwrap_or_else(|poison| poison.into_inner());
                            guard.extend_from_slice(&chunk[..count]);
                            if guard.len() > MAX_LOG_BYTES {
                                let excess = guard.len() - MAX_LOG_BYTES;
                                guard.drain(..excess);
                            }
                        }
                        Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                        Err(_) => break,
                    }
                }
            })
            .ok();
        Self { bytes, handle }
    }

    pub(super) fn snapshot(&self) -> String {
        let guard = self
            .bytes
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let text = String::from_utf8_lossy(&guard);
        truncate_text(text.trim(), 400)
    }

    pub(super) fn join(&mut self) {
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

pub(super) fn run_capture(
    program: &Path,
    args: &[&str],
    timeout: Duration,
    max_bytes: usize,
) -> Result<(Vec<u8>, String), String> {
    let mut command = prepare_command(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|error| format!("failed to start {}: {error}", program.display()))?;
    let (stdout_pipe, stderr_pipe) = (child.stdout.take(), child.stderr.take());
    let (Some(stdout), Some(stderr)) = (stdout_pipe, stderr_pipe) else {
        terminate_child(&mut child);
        return Err(format!(
            "could not capture output from {}",
            program.display()
        ));
    };
    let stdout_collector = OutputCollector::spawn(stdout, max_bytes);
    let stderr_collector = OutputCollector::spawn(stderr, max_bytes);
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    terminate_child(&mut child);
                    let _ = stdout_collector.finish();
                    let _ = stderr_collector.finish();
                    return Err(format!("{} timed out", program.display()));
                }
                thread::sleep(Duration::from_millis(15));
            }
            Err(error) => {
                terminate_child(&mut child);
                let _ = stdout_collector.finish();
                let _ = stderr_collector.finish();
                return Err(format!("could not wait for {}: {error}", program.display()));
            }
        }
    };
    let (stdout_bytes, _) = stdout_collector.finish();
    let (stderr_bytes, _) = stderr_collector.finish();
    let stderr_text = truncate_text(String::from_utf8_lossy(&stderr_bytes).trim(), 500);
    if !status.success() {
        return Err(format!(
            "{} exited with {status}: {stderr_text}",
            program.display()
        ));
    }
    Ok((stdout_bytes, stderr_text))
}

pub(super) fn truncate_text(text: &str, max_chars: usize) -> String {
    let mut output = String::new();
    for (index, character) in text.chars().enumerate() {
        if index >= max_chars {
            output.push_str("...");
            break;
        }
        output.push(character);
    }
    output
}

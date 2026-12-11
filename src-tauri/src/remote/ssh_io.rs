//! Bounded SSH I/O for installation and the host setup probe.

use std::io::{Read, Write};
use std::process::{Command, Output, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

const WIRE_LIMIT: usize = 16 * 1024 * 1024;
const ERROR_LIMIT: usize = 16 * 1024;

/// Command spec for a local PTY running one SSH command on the approved host.
pub struct RemoteTerminalInvocation {
    pub executable: String,
    pub args: Vec<String>,
}

/// Drains stdin/stdout concurrently without an unbounded buffer and gives closing inherited pipes
/// the same deadline as process exit (e.g. a local SSH ProxyCommand that keeps a pipe open).
pub(super) fn run_capped(
    command: &mut Command,
    input: Vec<u8>,
    timeout: Duration,
) -> Result<Output, String> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("Could not start the remote workspace command: {error}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        thread::spawn(move || {
            let _ = stdin.write_all(&input);
        });
    }
    let (sender, receiver) = mpsc::channel();
    let stdout = child.stdout.take().ok_or("No remote stdout pipe.")?;
    let stderr = child.stderr.take().ok_or("No remote stderr pipe.")?;
    let stdout_sender = sender.clone();
    thread::spawn(move || {
        let _ = stdout_sender.send((true, collect_capped(stdout, WIRE_LIMIT)));
    });
    thread::spawn(move || {
        let _ = sender.send((false, collect_capped(stderr, ERROR_LIMIT)));
    });

    let started = Instant::now();
    let result = (|| {
        let mut stdout = None;
        let mut stderr = None;
        loop {
            match receiver.recv_timeout(Duration::from_millis(15)) {
                Ok((true, bytes)) => stdout = Some(bytes?),
                Ok((false, bytes)) => stderr = Some(bytes?),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    thread::sleep(Duration::from_millis(15))
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            if stdout.is_some()
                && stderr.is_some()
                && let Some(status) = child.try_wait().map_err(|error| error.to_string())?
            {
                return Ok(Output {
                    status,
                    stdout: stdout.unwrap_or_default(),
                    stderr: stderr.unwrap_or_default(),
                });
            }
            if started.elapsed() >= timeout {
                return Err("The remote workspace command timed out.".to_owned());
            }
        }
    })();
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

fn collect_capped(pipe: impl Read, limit: usize) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    pipe.take((limit + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("Could not read remote workspace output: {error}"))?;
    if bytes.len() > limit {
        return Err("The remote workspace response exceeded its size limit.".to_owned());
    }
    Ok(bytes)
}

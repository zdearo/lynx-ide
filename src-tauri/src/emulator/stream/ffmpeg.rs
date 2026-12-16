//! Preferred Android video path: run the local scrcpy server directly through adb (no scrcpy
//! client, no SDL window), over a private reverse tunnel with raw H.264 video and a control
//! socket. Local ffmpeg decodes the raw stream and emits JPEG frames. Falls back when tools or
//! the server are missing, or when the first frame does not arrive.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, ChildStdout, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::Shared;
use super::jpeg::{JpegSplitter, dimensions};
#[cfg(unix)]
use super::process::resolve_program;
use super::process::{
    ChildHandle, LogTail, OutputCollector, ProcessSet, prepare_command, run_capture,
    terminate_child, truncate_text,
};

const SCRCPY_SERVER_VERSION: &str = "5.0.1";
#[cfg(unix)]
const SCRCPY_SERVER_PATH: &str = "/usr/share/scrcpy/scrcpy-server";
const H264_START_TIMEOUT: Duration = Duration::from_secs(15);
const ADB_SETUP_TIMEOUT: Duration = Duration::from_secs(15);
const VIDEO_MAX_SIZE: u16 = 1920;
const VIDEO_MAX_FPS: u32 = 30;
const VIDEO_BIT_RATE: u32 = 12_000_000;

pub(super) enum PipelineOutcome {
    Stopped,
    Failed { frames: u64, reason: String },
}

enum SetupError {
    Stopped,
    Failed(String),
}

pub(super) struct H264Tools {
    ffmpeg: PathBuf,
    server: PathBuf,
}

pub(super) fn discover() -> Option<H264Tools> {
    #[cfg(not(unix))]
    {
        None
    }
    #[cfg(unix)]
    {
        let ffmpeg = resolve_program(Path::new("ffmpeg"))?;
        let server = PathBuf::from(SCRCPY_SERVER_PATH);
        if !server.is_file() {
            return None;
        }
        Some(H264Tools { ffmpeg, server })
    }
}

struct Progress {
    frames: u64,
}

struct Pipeline {
    shared: Arc<Shared>,
    stop: Arc<AtomicBool>,
    processes: Arc<ProcessSet>,
    relay: Option<JoinHandle<()>>,
    frames: Option<JoinHandle<()>>,
    logs: Vec<LogTail>,
    adb: PathBuf,
    serial: String,
    socket_name: String,
    remote_jar: String,
    reverse_installed: bool,
    remote_pushed: bool,
}

impl Pipeline {
    fn cleanup(&mut self) {
        self.shared.detach_control();
        self.stop.store(true, Ordering::Release);
        self.processes.terminate_all();
        if let Some(handle) = self.relay.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.frames.take() {
            let _ = handle.join();
        }
        for log in &mut self.logs {
            log.join();
        }
        cleanup_adb(
            &self.adb,
            &self.serial,
            &self.socket_name,
            &self.remote_jar,
            self.reverse_installed,
            self.remote_pushed,
        );
        self.reverse_installed = false;
        self.remote_pushed = false;
    }

    fn reason(&self, prefix: &str) -> String {
        let mut message = prefix.to_string();
        for log in &self.logs {
            let tail = log.snapshot();
            if !tail.is_empty() {
                message.push_str(" | ");
                message.push_str(&tail);
            }
        }
        truncate_text(&message, 700)
    }
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        self.cleanup();
    }
}

pub(super) fn run(
    shared: Arc<Shared>,
    adb: &Path,
    serial: &str,
    tools: &H264Tools,
) -> PipelineOutcome {
    let mut random = uuid::Uuid::new_v4().as_u128() as u32;
    random &= 0x7fff_ffff;
    let scid = if random == 0 { 1 } else { random };
    let socket_name = format!("scrcpy_{scid:08x}");
    let remote_jar = format!("/data/local/tmp/lynx-scrcpy-{scid:08x}.jar");

    let listener = match TcpListener::bind((Ipv4Addr::LOCALHOST, 0)) {
        Ok(listener) => listener,
        Err(error) => {
            return PipelineOutcome::Failed {
                frames: 0,
                reason: format!("could not open local video tunnel: {error}"),
            };
        }
    };
    let port = match listener.local_addr() {
        Ok(address) => address.port(),
        Err(error) => {
            return PipelineOutcome::Failed {
                frames: 0,
                reason: format!("could not read local video tunnel port: {error}"),
            };
        }
    };
    if let Err(error) = listener.set_nonblocking(true) {
        return PipelineOutcome::Failed {
            frames: 0,
            reason: format!("could not configure local video tunnel: {error}"),
        };
    }

    let stop = Arc::new(AtomicBool::new(false));
    let processes = Arc::new(ProcessSet::new());
    let mut pipeline = Pipeline {
        shared: Arc::clone(&shared),
        stop: Arc::clone(&stop),
        processes,
        relay: None,
        frames: None,
        logs: Vec::new(),
        adb: adb.to_path_buf(),
        serial: serial.to_string(),
        socket_name: socket_name.clone(),
        remote_jar: remote_jar.clone(),
        reverse_installed: false,
        remote_pushed: false,
    };

    macro_rules! step {
        ($result:expr) => {
            match $result {
                Ok(value) => value,
                Err(SetupError::Stopped) => return PipelineOutcome::Stopped,
                Err(SetupError::Failed(reason)) => {
                    return PipelineOutcome::Failed { frames: 0, reason };
                }
            }
        };
    }

    pipeline.remote_pushed = true;
    let push_args = vec![
        "push".to_string(),
        tools.server.to_string_lossy().into_owned(),
        remote_jar.clone(),
    ];
    step!(run_adb_step(
        shared.as_ref(),
        adb,
        serial,
        &push_args,
        "push scrcpy server",
        ADB_SETUP_TIMEOUT,
    ));

    let reverse_remote = format!("localabstract:{socket_name}");
    let reverse_local = format!("tcp:{port}");
    pipeline.reverse_installed = true;
    let reverse_args = vec!["reverse".to_string(), reverse_remote.clone(), reverse_local];
    step!(run_adb_step(
        shared.as_ref(),
        adb,
        serial,
        &reverse_args,
        "create reverse tunnel",
        ADB_SETUP_TIMEOUT,
    ));

    let mut ffmpeg_command = prepare_command(&tools.ffmpeg);
    ffmpeg_command
        .arg("-hide_banner")
        .arg("-loglevel")
        .arg("error")
        .arg("-flags")
        .arg("low_delay")
        .arg("-probesize")
        .arg("32")
        .arg("-analyzeduration")
        .arg("1")
        .arg("-threads")
        .arg("1")
        .arg("-f")
        .arg("h264")
        .arg("-i")
        .arg("pipe:0")
        .arg("-an")
        .arg("-fps_mode")
        .arg("passthrough")
        .arg("-c:v")
        .arg("mjpeg")
        .arg("-q:v")
        .arg("2")
        .arg("-f")
        .arg("image2pipe")
        .arg("pipe:1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut ffmpeg = match ffmpeg_command.spawn() {
        Ok(child) => child,
        Err(error) => {
            return PipelineOutcome::Failed {
                frames: 0,
                reason: format!("could not start ffmpeg: {error}"),
            };
        }
    };
    let ffmpeg_stdin = ffmpeg.stdin.take();
    let ffmpeg_stdout = ffmpeg.stdout.take();
    let ffmpeg_stderr = ffmpeg.stderr.take();
    let ffmpeg_slot: Arc<ChildHandle> = pipeline.processes.add(ffmpeg);
    let (Some(ffmpeg_stdin), Some(ffmpeg_stdout), Some(ffmpeg_stderr)) =
        (ffmpeg_stdin, ffmpeg_stdout, ffmpeg_stderr)
    else {
        return PipelineOutcome::Failed {
            frames: 0,
            reason: "could not capture ffmpeg pipes".to_string(),
        };
    };
    pipeline.logs.push(LogTail::spawn(ffmpeg_stderr));

    let progress = Arc::new(Mutex::new(Progress { frames: 0 }));
    let frame_shared = Arc::clone(&shared);
    let frame_progress = Arc::clone(&progress);
    let frame_stop = Arc::clone(&stop);
    let frame_handle = match thread::Builder::new()
        .name("lynx-emulator-decode".to_string())
        .spawn(move || read_jpeg_frames(ffmpeg_stdout, frame_shared, frame_progress, frame_stop))
    {
        Ok(handle) => handle,
        Err(error) => {
            return PipelineOutcome::Failed {
                frames: 0,
                reason: format!("could not start frame reader: {error}"),
            };
        }
    };
    pipeline.frames = Some(frame_handle);

    let server_args = vec![
        "-s".to_string(),
        serial.to_string(),
        "shell".to_string(),
        format!("CLASSPATH={remote_jar}"),
        "app_process".to_string(),
        "/".to_string(),
        "com.genymobile.scrcpy.Server".to_string(),
        SCRCPY_SERVER_VERSION.to_string(),
        format!("scid={scid:08x}"),
        "log_level=error".to_string(),
        "tunnel_forward=false".to_string(),
        "audio=false".to_string(),
        "control=true".to_string(),
        "video_codec=h264".to_string(),
        format!("max_size={VIDEO_MAX_SIZE}"),
        format!("max_fps={VIDEO_MAX_FPS}"),
        format!("video_bit_rate={VIDEO_BIT_RATE}"),
        "video_codec_options=i-frame-interval:int=0,repeat-previous-frame-after:long=250000"
            .to_string(),
        "raw_stream=true".to_string(),
        "clipboard_autosync=false".to_string(),
    ];
    let started = Instant::now();
    let connect_deadline = started + H264_START_TIMEOUT;
    let mut server_command = prepare_command(adb);
    server_command
        .args(server_args.iter().map(|arg| arg.as_str()))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut server = match server_command.spawn() {
        Ok(child) => child,
        Err(error) => {
            return PipelineOutcome::Failed {
                frames: 0,
                reason: format!("could not start scrcpy server: {error}"),
            };
        }
    };
    let server_stdout = server.stdout.take();
    let server_stderr = server.stderr.take();
    let server_slot: Arc<ChildHandle> = pipeline.processes.add(server);
    let (Some(server_stdout), Some(server_stderr)) = (server_stdout, server_stderr) else {
        return PipelineOutcome::Failed {
            frames: 0,
            reason: "could not capture scrcpy server output".to_string(),
        };
    };
    pipeline.logs.push(LogTail::spawn(server_stdout));
    pipeline.logs.push(LogTail::spawn(server_stderr));

    let video_stream = match accept_connection(
        shared.as_ref(),
        &listener,
        server_slot.as_ref(),
        ffmpeg_slot.as_ref(),
        connect_deadline,
        "video",
    ) {
        Ok(stream) => stream,
        Err(SetupError::Stopped) => return PipelineOutcome::Stopped,
        Err(SetupError::Failed(reason)) => {
            let reason = pipeline.reason(&reason);
            return PipelineOutcome::Failed { frames: 0, reason };
        }
    };
    let relay_stop = Arc::clone(&stop);
    let relay_handle = match thread::Builder::new()
        .name("lynx-emulator-relay".to_string())
        .spawn(move || relay_video(video_stream, ffmpeg_stdin, relay_stop))
    {
        Ok(handle) => handle,
        Err(error) => {
            return PipelineOutcome::Failed {
                frames: 0,
                reason: format!("could not start video relay: {error}"),
            };
        }
    };
    pipeline.relay = Some(relay_handle);

    let control_stream = match accept_connection(
        shared.as_ref(),
        &listener,
        server_slot.as_ref(),
        ffmpeg_slot.as_ref(),
        connect_deadline,
        "control",
    ) {
        Ok(stream) => stream,
        Err(SetupError::Stopped) => return PipelineOutcome::Stopped,
        Err(SetupError::Failed(reason)) => {
            let reason = pipeline.reason(&reason);
            return PipelineOutcome::Failed { frames: 0, reason };
        }
    };
    drop(listener);
    shared.attach_control(control_stream);

    let remove_args = vec![
        "reverse".to_string(),
        "--remove".to_string(),
        reverse_remote,
    ];
    match run_adb_step(
        shared.as_ref(),
        adb,
        serial,
        &remove_args,
        "remove reverse tunnel",
        Duration::from_secs(3),
    ) {
        Ok(()) => pipeline.reverse_installed = false,
        Err(SetupError::Stopped) => return PipelineOutcome::Stopped,
        Err(SetupError::Failed(_)) => {}
    }

    loop {
        if !shared.is_active() {
            return PipelineOutcome::Stopped;
        }
        if let Some(status) = ffmpeg_slot.try_wait() {
            let reason = pipeline.reason(&format!("ffmpeg exited with {status}"));
            let frames = progress_frames(&progress);
            return PipelineOutcome::Failed { frames, reason };
        }
        if let Some(status) = server_slot.try_wait() {
            let reason = pipeline.reason(&format!("scrcpy server exited with {status}"));
            let frames = progress_frames(&progress);
            return PipelineOutcome::Failed { frames, reason };
        }
        if progress_frames(&progress) == 0 && started.elapsed() >= H264_START_TIMEOUT {
            let reason = pipeline.reason("scrcpy video stream produced no frame in time");
            return PipelineOutcome::Failed { frames: 0, reason };
        }
        shared.wait_for_change(Duration::from_millis(50));
    }
}

fn progress_frames(progress: &Arc<Mutex<Progress>>) -> u64 {
    progress
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .frames
}

fn read_jpeg_frames(
    mut stdout: ChildStdout,
    shared: Arc<Shared>,
    progress: Arc<Mutex<Progress>>,
    stop: Arc<AtomicBool>,
) {
    let mut splitter = JpegSplitter::new();
    let mut chunk = [0u8; 64 * 1024];
    loop {
        if stop.load(Ordering::Acquire) {
            break;
        }
        match stdout.read(&mut chunk) {
            Ok(0) => break,
            Ok(count) => {
                if stop.load(Ordering::Acquire) {
                    break;
                }
                splitter.push(&chunk[..count]);
                while let Some(frame) = splitter.next_frame() {
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    if let Some((width, height)) = dimensions(&frame) {
                        shared.set_control_size(width, height);
                    }
                    shared.publish(frame);
                    let mut progress = progress.lock().unwrap_or_else(|poison| poison.into_inner());
                    progress.frames = progress.frames.saturating_add(1);
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
}

fn relay_video(mut stream: TcpStream, mut sink: ChildStdin, stop: Arc<AtomicBool>) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_nonblocking(false);
    if stream
        .set_read_timeout(Some(Duration::from_millis(50)))
        .is_err()
    {
        return;
    }
    let mut buffer = [0u8; 64 * 1024];
    loop {
        if stop.load(Ordering::Acquire) {
            break;
        }
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => {
                if stop.load(Ordering::Acquire) {
                    break;
                }
                if sink.write_all(&buffer[..count]).is_err() {
                    break;
                }
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) =>
            {
                continue;
            }
            Err(_) => break,
        }
    }
}

fn accept_connection(
    shared: &Shared,
    listener: &TcpListener,
    server_slot: &ChildHandle,
    ffmpeg_slot: &ChildHandle,
    deadline: Instant,
    kind: &str,
) -> Result<TcpStream, SetupError> {
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                let _ = stream.set_nodelay(true);
                let _ = stream.set_nonblocking(false);
                return Ok(stream);
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                if !shared.is_active() {
                    return Err(SetupError::Stopped);
                }
                if let Some(status) = server_slot.try_wait() {
                    return Err(SetupError::Failed(format!(
                        "scrcpy server exited before the {kind} connection ({status})"
                    )));
                }
                if let Some(status) = ffmpeg_slot.try_wait() {
                    return Err(SetupError::Failed(format!(
                        "ffmpeg exited before the {kind} connection ({status})"
                    )));
                }
                if Instant::now() >= deadline {
                    return Err(SetupError::Failed(format!(
                        "timed out waiting for the scrcpy {kind} connection"
                    )));
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => {
                return Err(SetupError::Failed(format!(
                    "could not accept the scrcpy {kind} connection: {error}"
                )));
            }
        }
    }
}

fn run_adb_step(
    shared: &Shared,
    adb: &Path,
    serial: &str,
    args: &[String],
    context: &str,
    timeout: Duration,
) -> Result<(), SetupError> {
    let mut command = prepare_command(adb);
    command
        .arg("-s")
        .arg(serial)
        .args(args.iter().map(|arg| arg.as_str()))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|error| SetupError::Failed(format!("{context}: could not start adb: {error}")))?;
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let (Some(stdout), Some(stderr)) = (stdout_pipe, stderr_pipe) else {
        terminate_child(&mut child);
        return Err(SetupError::Failed(format!(
            "{context}: could not capture adb output"
        )));
    };
    let stdout_collector = OutputCollector::spawn(stdout, 512 * 1024);
    let stderr_collector = OutputCollector::spawn(stderr, 512 * 1024);
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if !shared.is_active() {
                    terminate_child(&mut child);
                    let _ = stdout_collector.finish();
                    let _ = stderr_collector.finish();
                    return Err(SetupError::Stopped);
                }
                if Instant::now() >= deadline {
                    terminate_child(&mut child);
                    let _ = stdout_collector.finish();
                    let _ = stderr_collector.finish();
                    return Err(SetupError::Failed(format!("{context}: adb timed out")));
                }
                thread::sleep(Duration::from_millis(15));
            }
            Err(error) => {
                terminate_child(&mut child);
                let _ = stdout_collector.finish();
                let _ = stderr_collector.finish();
                return Err(SetupError::Failed(format!(
                    "{context}: could not wait for adb: {error}"
                )));
            }
        }
    };
    let (stdout_bytes, _) = stdout_collector.finish();
    let (stderr_bytes, _) = stderr_collector.finish();
    if status.success() {
        return Ok(());
    }
    let mut message = format!("{context}: adb failed ({status})");
    let stderr_text = truncate_text(String::from_utf8_lossy(&stderr_bytes).trim(), 300);
    if !stderr_text.is_empty() {
        message.push_str(": ");
        message.push_str(&stderr_text);
    }
    let stdout_text = truncate_text(String::from_utf8_lossy(&stdout_bytes).trim(), 200);
    if !stdout_text.is_empty() {
        message.push_str(" | ");
        message.push_str(&stdout_text);
    }
    Err(SetupError::Failed(message))
}

fn cleanup_adb(
    adb: &Path,
    serial: &str,
    socket_name: &str,
    remote_jar: &str,
    remove_reverse: bool,
    remove_remote: bool,
) {
    if remove_reverse {
        let remote = format!("localabstract:{socket_name}");
        let _ = run_capture(
            adb,
            &["-s", serial, "reverse", "--remove", remote.as_str()],
            Duration::from_secs(2),
            64 * 1024,
        );
    }
    if remove_remote {
        let _ = run_capture(
            adb,
            &["-s", serial, "shell", "rm", "-f", remote_jar],
            Duration::from_secs(2),
            64 * 1024,
        );
    }
}

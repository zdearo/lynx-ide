//! Runs adb and emulator programs with the app's clean environment, hidden Windows console
//! windows and bounded time.

use std::ffi::OsString;
use std::path::Path;
use std::process::{Command, Output};
use std::time::Duration;

use crate::emulator::error::EmulatorError;
use crate::process::app_image_environment::clean_command;
use crate::process::bounded_command::{BoundedError, run_bounded};

pub(crate) const TIMEOUT_QUERY: Duration = Duration::from_secs(10);
pub(crate) const TIMEOUT_BOOT_COMMAND: Duration = Duration::from_secs(10);
pub(crate) const TIMEOUT_INPUT: Duration = Duration::from_secs(10);
pub(crate) const TIMEOUT_SCREENSHOT: Duration = Duration::from_secs(20);
pub(crate) const TIMEOUT_UI_DUMP: Duration = Duration::from_secs(30);
pub(crate) const TIMEOUT_INSTALL: Duration = Duration::from_secs(180);
pub(crate) const TIMEOUT_LAUNCH: Duration = Duration::from_secs(15);
pub(crate) const TIMEOUT_LOGCAT: Duration = Duration::from_secs(20);
pub(crate) const TIMEOUT_EMU_KILL: Duration = Duration::from_secs(8);

pub(crate) fn base_command(program: &Path) -> Command {
    let mut command = Command::new(program);
    hide_console_window(&mut command);
    clean_command(&mut command);
    command
}

pub(crate) fn hide_console_window(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = command;
}

pub(crate) fn run_program(
    program: &Path,
    args: &[OsString],
    timeout: Duration,
    operation: &str,
) -> Result<Output, EmulatorError> {
    let mut command = base_command(program);
    command.args(args);
    match run_bounded(&mut command, &[], timeout) {
        Ok(output) => Ok(output),
        Err(BoundedError::TimedOut) => Err(EmulatorError::TimedOut(operation.to_owned())),
        Err(BoundedError::Spawn(error)) => Err(EmulatorError::Process(format!(
            "could not run {}: {error}",
            program.display()
        ))),
    }
}

pub(crate) fn run_adb(
    adb: &Path,
    args: &[&str],
    timeout: Duration,
    operation: &str,
) -> Result<Output, EmulatorError> {
    let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
    run_program(adb, &owned, timeout, operation)
}

pub(crate) fn run_adb_os(
    adb: &Path,
    args: &[OsString],
    timeout: Duration,
    operation: &str,
) -> Result<Output, EmulatorError> {
    run_program(adb, args, timeout, operation)
}

pub(crate) fn output_text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).trim().to_owned()
}

pub(crate) fn failure_detail(output: &Output) -> String {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let combined = match (stderr.trim(), stdout.trim()) {
        ("", "") => String::new(),
        ("", stdout) => stdout.to_owned(),
        (stderr, "") => stderr.to_owned(),
        (stderr, stdout) => format!("{stderr}\n{stdout}"),
    };
    if combined.is_empty() {
        return "adb exited with an error".to_owned();
    }
    combined.chars().take(2000).collect()
}

pub(crate) fn ensure_adb_ok(output: &Output, operation: &str) -> Result<(), EmulatorError> {
    if output.status.success() {
        return Ok(());
    }
    Err(EmulatorError::AdbFailed {
        operation: operation.to_owned(),
        detail: failure_detail(output),
    })
}

/// adb shell exits 0 for some command-level failures; inspect the text too when asked.
pub(crate) fn ensure_adb_ok_checked(
    output: &Output,
    operation: &str,
    check_error_output: bool,
) -> Result<(), EmulatorError> {
    ensure_adb_ok(output, operation)?;
    if check_error_output {
        let text = format!(
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
        .to_ascii_lowercase();
        if text.contains("error:") || text.contains("exception") || text.contains("failure") {
            return Err(EmulatorError::AdbFailed {
                operation: operation.to_owned(),
                detail: failure_detail(output),
            });
        }
    }
    Ok(())
}

pub(crate) fn emu_kill(adb: &Path, serial: &str) -> Result<(), EmulatorError> {
    crate::emulator::validation::validate_serial(serial)?;
    let output = run_adb(
        adb,
        &["-s", serial, "emu", "kill"],
        TIMEOUT_EMU_KILL,
        "adb emulator kill",
    )?;
    ensure_adb_ok(&output, "adb emulator kill")
}

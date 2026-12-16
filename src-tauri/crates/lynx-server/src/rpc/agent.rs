use std::fs::OpenOptions;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

use lynx_core::agents::{
    agent_prompt_file,
    harness::{HarnessId, executable_name, supported},
    hook_install::HookInstallState,
    hook_targets::HookTargets,
};
use lynx_core::process::executable_path;

fn home() -> Result<PathBuf, String> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| "The host did not set HOME.".to_owned())
}

pub(super) fn available() -> Vec<HarnessId> {
    supported()
        .filter(|harness| executable_path::on_path(executable_name(*harness)))
        .collect()
}

pub(super) fn has_startup_hook(harness: HarnessId) -> bool {
    let Ok(executable) = std::env::current_exe() else {
        return false;
    };
    home().is_ok_and(|home| {
        HookTargets::from_environment(
            &home,
            &crate::terminal_daemon::state_home(),
            Some(&executable),
        )
        .has_startup_hook(harness)
    })
}

pub(super) fn has_lynx_skill(harness: HarnessId) -> bool {
    home().is_ok_and(|home| {
        HookTargets::from_environment(&home, &crate::terminal_daemon::state_home(), None)
            .has_lynx_skill(harness)
    })
}

pub(super) fn ensure(harness: HarnessId) -> Result<(), String> {
    let program = executable_name(harness);
    if !executable_path::on_path(program) {
        return Err(format!(
            "{program} is not installed on the selected SSH host."
        ));
    }
    let home = home()?;
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let state = crate::terminal_daemon::state_home();
    crate::stdio::private_directory(&state).map_err(|error| error.to_string())?;
    let targets =
        HookTargets::from_environment(&home, &state, Some(&executable)).with_remote_skill();
    // Several desktop connections may install into the same account's settings and ownership book.
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(state.join("hook-ownership.lock"))
        .map_err(|error| error.to_string())?;
    rustix::fs::flock(&lock, rustix::fs::FlockOperation::LockExclusive)
        .map_err(|error| error.to_string())?;
    let status = targets
        .install(harness)
        .map_err(|error| error.to_string())?;
    if status.state != HookInstallState::Installed || status.detail.is_some() {
        return Err(status
            .detail
            .unwrap_or_else(|| format!("Could not install {program} hooks.")));
    }
    Ok(())
}

pub(super) fn write_prompt(text: &str) -> Result<String, String> {
    let dir = crate::terminal_daemon::dir().join("prompts");
    crate::stdio::private_directory(&dir).map_err(|error| error.to_string())?;
    agent_prompt_file::write_in(&dir, text)
        .map(|path| path.to_string_lossy().into_owned())
        .map_err(|error| error.to_string())
}

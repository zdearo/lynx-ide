//! Android SDK discovery (including `~/Android/Sdk`), AVD listing and tool paths.

use std::collections::HashSet;
use std::env;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::emulator::error::EmulatorError;
use crate::emulator::process::{TIMEOUT_QUERY, output_text, run_program};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AndroidSdkPaths {
    /// `None` when only a standalone adb (for example a distro package) was found.
    pub sdk_root: Option<PathBuf>,
    pub adb: PathBuf,
    /// `None` when the emulator package is absent: physical devices still work.
    pub emulator: Option<PathBuf>,
}

pub fn discover_sdk() -> Option<AndroidSdkPaths> {
    let candidates: Vec<AndroidSdkPaths> = candidate_sdk_roots()
        .into_iter()
        .map(|root| resolve_tool_paths(&root))
        .filter(|paths| paths.adb.is_file())
        .collect();
    if let Some(full) = candidates
        .iter()
        .find(|paths| {
            paths
                .emulator
                .as_ref()
                .is_some_and(|emulator| emulator.is_file())
        })
        .cloned()
    {
        return Some(full);
    }
    if let Some(first) = candidates.into_iter().next() {
        return Some(AndroidSdkPaths {
            sdk_root: first.sdk_root,
            adb: first.adb,
            emulator: None,
        });
    }
    find_adb_on_path().map(|adb| AndroidSdkPaths {
        sdk_root: None,
        adb,
        emulator: None,
    })
}

fn candidate_sdk_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for key in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Some(value) = env::var_os(key)
            && !value.is_empty()
        {
            roots.push(PathBuf::from(value));
        }
    }
    if let Some(home) = home_dir() {
        #[cfg(windows)]
        {
            let local = env::var_os("LOCALAPPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join("AppData").join("Local"));
            roots.push(local.join("Android").join("Sdk"));
        }
        #[cfg(not(windows))]
        {
            roots.push(home.join("Android").join("Sdk"));
        }
    }
    let mut seen = HashSet::new();
    roots
        .into_iter()
        .filter(|root| seen.insert(root.clone()))
        .collect()
}

fn home_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        env::var_os("USERPROFILE")
            .or_else(|| env::var_os("HOME"))
            .map(PathBuf::from)
    }
    #[cfg(not(windows))]
    {
        env::var_os("HOME").map(PathBuf::from)
    }
}

fn binary_name(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    }
}

fn resolve_tool_paths(root: &Path) -> AndroidSdkPaths {
    AndroidSdkPaths {
        sdk_root: Some(root.to_path_buf()),
        adb: root.join("platform-tools").join(binary_name("adb")),
        emulator: Some(root.join("emulator").join(binary_name("emulator"))),
    }
}

fn find_adb_on_path() -> Option<PathBuf> {
    let path = env::var_os("PATH")?;
    let name = binary_name("adb");
    env::split_paths(&path)
        .map(|directory| directory.join(&name))
        .find(|candidate| candidate.is_file())
}

pub fn list_avds(sdk: &AndroidSdkPaths) -> Result<Vec<String>, EmulatorError> {
    let Some(emulator) = sdk.emulator.as_ref() else {
        return Ok(Vec::new());
    };
    let output = run_program(
        emulator,
        &[OsString::from("-list-avds")],
        TIMEOUT_QUERY,
        "emulator -list-avds",
    )?;
    if !output.status.success() {
        let detail = output_text(&output.stderr);
        let detail = if detail.is_empty() {
            output_text(&output.stdout)
        } else {
            detail
        };
        return Err(EmulatorError::AdbFailed {
            operation: "emulator -list-avds".to_owned(),
            detail,
        });
    }
    Ok(parse_avd_list(&String::from_utf8_lossy(&output.stdout)))
}

pub(crate) fn parse_avd_list(stdout: &str) -> Vec<String> {
    const LOG_PREFIXES: [&str; 6] = ["INFO", "WARNING", "ERROR", "DEBUG", "VERBOSE", "PANIC"];
    let mut avds: Vec<String> = Vec::new();
    let mut seen = HashSet::new();
    for raw in stdout.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("No AVD") {
            continue;
        }
        if let Some((first, _)) = line.split_once(char::is_whitespace)
            && LOG_PREFIXES.contains(&first)
        {
            continue;
        }
        if LOG_PREFIXES.contains(&line) {
            continue;
        }
        if seen.insert(line.to_owned()) {
            avds.push(line.to_owned());
        }
    }
    avds
}

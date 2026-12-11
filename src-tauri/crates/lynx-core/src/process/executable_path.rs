use std::env;
use std::fs;
use std::path::{Path, PathBuf};

/// Whether an executable with this name is on the PATH.
pub fn on_path(program: &str) -> bool {
    env::var_os("PATH").is_some_and(|path| found_in(env::split_paths(&path), program))
}

/// Whether one of the directories holds an executable with this name. A Windows CLI is usually an
/// `.exe` or a `.cmd` shim, so both count there.
pub fn found_in(mut directories: impl Iterator<Item = PathBuf>, program: &str) -> bool {
    directories.any(|directory| {
        let candidates = if cfg!(windows) {
            vec![
                directory.join(format!("{program}.exe")),
                directory.join(format!("{program}.cmd")),
            ]
        } else {
            vec![directory.join(program)]
        };
        candidates.iter().any(|candidate| is_executable(candidate))
    })
}

fn is_executable(path: &Path) -> bool {
    // `metadata` follows symlinks, so a link to the CLI counts.
    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };
    metadata.is_file() && has_execute_bit(&metadata)
}

#[cfg(unix)]
fn has_execute_bit(metadata: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o111 != 0
}

// Windows has no execute bit: a file that is there is runnable.
#[cfg(not(unix))]
fn has_execute_bit(_metadata: &fs::Metadata) -> bool {
    true
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn an_executable_on_the_path_is_found_and_a_plain_file_is_not() {
        let dir = tempfile::tempdir().expect("temp dir");
        let cli = dir.path().join("fakecli");
        fs::write(&cli, "#!/bin/sh\n").expect("write");
        fs::set_permissions(&cli, fs::Permissions::from_mode(0o755)).expect("chmod");
        let plain = dir.path().join("notes");
        fs::write(&plain, "text").expect("write");
        fs::set_permissions(&plain, fs::Permissions::from_mode(0o644)).expect("chmod");

        assert!(found_in([dir.path().to_path_buf()].into_iter(), "fakecli"));
        assert!(!found_in([dir.path().to_path_buf()].into_iter(), "notes"));
        assert!(!found_in([dir.path().to_path_buf()].into_iter(), "missing"));
    }
}

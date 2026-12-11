use std::env;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use portable_pty::CommandBuilder;

pub use lynx_core::process::app_image_environment::{EnvironmentCleanup, clean_command, current};

/// For shells in terminals, before the variables a session asks for are set.
pub fn clean_terminal(command: &mut CommandBuilder) {
    apply_to_terminal(current(), command);
}

fn apply_to_terminal(cleanup: &EnvironmentCleanup, command: &mut CommandBuilder) {
    for (key, value) in cleanup.overrides() {
        match value {
            Some(value) => command.env(key, value),
            None => command.env_remove(key),
        }
    }
}

/// The file hooks and restarts run: the AppImage this process was started from, else the running executable. The
/// AppImage file survives the mount's end, so it runs without the mount's environment.
pub fn launch_executable(current: Option<PathBuf>) -> Option<PathBuf> {
    launch_executable_from(env::var_os("APPIMAGE"), env::var_os("APPDIR"), current)
}

/// The runtime sets `APPIMAGE` and `APPDIR` for its own process only, so they count while the running executable is
/// inside that mount; another app's variables are ignored.
fn launch_executable_from(
    app_image: Option<OsString>,
    app_dir: Option<OsString>,
    current: Option<PathBuf>,
) -> Option<PathBuf> {
    let inside_mount = match (app_dir.as_deref(), current.as_deref()) {
        (Some(dir), Some(exe)) => !dir.is_empty() && exe.starts_with(Path::new(dir)),
        _ => false,
    };
    app_image
        .filter(|path| inside_mount && !path.is_empty() && Path::new(path).is_file())
        .map(PathBuf::from)
        .or(current)
}

#[cfg(all(test, unix))]
mod tests {
    use std::ffi::OsStr;

    use super::*;

    fn variables(pairs: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
        pairs
            .iter()
            .map(|(key, value)| (OsString::from(key), OsString::from(value)))
            .collect()
    }

    #[test]
    fn applies_to_a_terminal() {
        let cleanup = EnvironmentCleanup::from_variables(variables(&[
            ("APPDIR", "/tmp/.mount_lynx.aPdmAME"),
            ("APPIMAGE", "/home/me/AppImages/lynx.appimage"),
            ("PYTHONHOME", "/tmp/.mount_lynx.aPdmAME/usr/"),
            (
                "LD_LIBRARY_PATH",
                "/tmp/.mount_lynx.aPdmAME/usr/lib/:/opt/mine/lib",
            ),
        ]));
        let mut command = CommandBuilder::new("sh");
        command.env("PYTHONHOME", "/tmp/.mount_lynx.aPdmAME/usr/");
        command.env(
            "LD_LIBRARY_PATH",
            "/tmp/.mount_lynx.aPdmAME/usr/lib/:/opt/mine/lib",
        );
        apply_to_terminal(&cleanup, &mut command);
        assert_eq!(command.get_env("PYTHONHOME"), None);
        assert_eq!(
            command.get_env("LD_LIBRARY_PATH"),
            Some(OsStr::new("/opt/mine/lib"))
        );
    }

    #[test]
    fn the_app_image_is_launched_only_from_its_own_mount() {
        let folder = tempfile::tempdir().unwrap();
        let app_image = folder.path().join("lynx.appimage");
        std::fs::write(&app_image, b"").unwrap();
        let mount = folder.path().join(".mount_lynx");
        let inside = Some(mount.join("usr/bin/lynx-ide"));
        let image = Some(app_image.clone().into_os_string());
        let own_mount = Some(mount.into_os_string());

        // Lynx runs from its own mount, so its AppImage is the file to start.
        assert_eq!(
            launch_executable_from(image.clone(), own_mount.clone(), inside.clone()),
            Some(app_image.clone())
        );
        // Another app's mount variables do not apply to this process.
        let other_mount = Some(folder.path().join(".mount_maestri").into_os_string());
        assert_eq!(
            launch_executable_from(image.clone(), other_mount, inside.clone()),
            inside
        );
        // A dev build runs from target/debug, outside any mount: the running executable.
        let dev = Some(PathBuf::from(
            "/home/me/Projects/lynx-ide/target/debug/lynx-ide",
        ));
        assert_eq!(
            launch_executable_from(image.clone(), own_mount.clone(), dev.clone()),
            dev
        );
        assert_eq!(launch_executable_from(None, None, dev.clone()), dev);
        // A file that is gone, or a mount without its AppImage variable: the running executable.
        let gone = Some(folder.path().join("gone").into_os_string());
        assert_eq!(
            launch_executable_from(gone, own_mount.clone(), inside.clone()),
            inside
        );
        assert_eq!(
            launch_executable_from(None, own_mount, inside.clone()),
            inside
        );
    }
}

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use sha2::{Digest, Sha256};

use super::{ssh, ssh_io::run_capped};

const SCRIPT: &str = include_str!("server_install.sh");
const INSTALL_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, thiserror::Error)]
pub(crate) enum InstallError {
    #[error("{0}")]
    Offline(String),
    #[error("{0}")]
    Unsupported(String),
}

pub(super) fn server_command(
    alias: &str,
    remote_command: &str,
    compress: bool,
) -> Result<Command, String> {
    let mut command = ssh::command(alias)?;
    if compress {
        command.args(["-o", "Compression=yes"]);
    }
    command.args([
        "-T",
        "-o",
        "ClearAllForwardings=yes",
        "--",
        alias,
        remote_command,
    ]);
    Ok(command)
}

fn asset(target: &str, resources: Option<&Path>) -> Result<PathBuf, InstallError> {
    let target_dir = cfg!(any(debug_assertions, test)).then(|| {
        std::env::var_os("CARGO_TARGET_DIR").map_or_else(
            || Path::new(env!("CARGO_MANIFEST_DIR")).join("target"),
            PathBuf::from,
        )
    });
    locate_asset(target, resources, target_dir.as_deref())
}

fn locate_asset(
    target: &str,
    resources: Option<&Path>,
    target_dir: Option<&Path>,
) -> Result<PathBuf, InstallError> {
    if let Some(bundled) = resources.map(|root| root.join("remote-server").join(target))
        && bundled.is_file()
    {
        return Ok(bundled);
    }
    if let Some(dev) = target_dir.map(|root| root.join(target).join("release").join("lynx-server"))
        && dev.is_file()
    {
        return Ok(dev);
    }
    Err(InstallError::Offline(format!(
        "Lynx Server for {target} is missing from this build."
    )))
}

pub(super) fn install(
    alias: &str,
    directory: Option<&str>,
    resources: Option<&Path>,
) -> Result<String, InstallError> {
    let output = run_capped(
        &mut server_command(alias, "uname -s -m", false).map_err(InstallError::Offline)?,
        Vec::new(),
        Duration::from_secs(12),
    )
    .map_err(InstallError::Offline)?;
    if !output.status.success() {
        return Err(InstallError::Offline(
            ssh::probe(alias)
                .err()
                .unwrap_or_else(|| "Could not identify the SSH host.".into()),
        ));
    }
    let output = String::from_utf8_lossy(&output.stdout);
    let target = match output.trim() {
        "Linux x86_64" => "x86_64-unknown-linux-musl",
        "Linux aarch64" | "Linux arm64" => "aarch64-unknown-linux-musl",
        _ => return Err(InstallError::Unsupported("Lynx Server requires Linux on x86-64 or ARM64. Check that the SSH login shell is quiet.".into())),
    };
    let bytes = fs::read(asset(target, resources)?).map_err(|error| {
        InstallError::Offline(format!("Could not read the Lynx Server bundle: {error}"))
    })?;
    let digest = format!("{:x}", Sha256::digest(&bytes));
    let release = format!("{}-{digest}", lynx_server::RELEASE);
    let configured = directory.unwrap_or_default();
    for location in ["home", "runtime", "configured"] {
        if location == "configured" && configured.is_empty() {
            continue;
        }
        for mode in ["probe", "upload"] {
            let remote = format!(
                "exec sh -c {} lynx-install {location} {release} {digest} {} {mode} {}",
                ssh::shell_word(SCRIPT),
                ssh::shell_word(configured),
                ssh::shell_word(lynx_server::RELEASE),
            );
            let result = run_capped(
                &mut server_command(alias, &remote, false).map_err(InstallError::Offline)?,
                if mode == "upload" {
                    bytes.clone()
                } else {
                    Vec::new()
                },
                INSTALL_TIMEOUT,
            )
            .map_err(InstallError::Offline)?;
            match result.status.code() {
                Some(0) => {
                    let path = String::from_utf8(result.stdout).map_err(|_| {
                        InstallError::Offline("Lynx Server returned an invalid path.".into())
                    })?;
                    let path = path.trim_end_matches('\n');
                    if path.starts_with('/')
                        && path.ends_with("/lynx-server")
                        && !path.chars().any(char::is_control)
                    {
                        return Ok(path.to_owned());
                    }
                    return Err(InstallError::Offline("Lynx Server returned an invalid path. Check that the SSH login shell is quiet.".into()));
                }
                Some(21) if mode == "probe" => {}
                Some(20) => break,
                Some(22) => {
                    return Err(InstallError::Offline(
                        "The uploaded Lynx Server did not match its SHA-256.".into(),
                    ));
                }
                _ => {
                    return Err(InstallError::Offline(
                        "SSH disconnected while preparing Lynx Server.".into(),
                    ));
                }
            }
        }
    }
    Err(InstallError::Unsupported("Lynx Server could not run from the home directory, runtime directory or configured directory. Set Server directory to an absolute path where your SSH account can write and execute files.".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_assets_are_selected_without_a_bundle_root() {
        let root = tempfile::tempdir().unwrap();
        let target = "x86_64-unknown-linux-musl";
        let packaged = root.path().join("fixture-resources");
        let bundled_binary = packaged.join("remote-server").join(target);
        let build_binary = root.path().join(target).join("release").join("lynx-server");
        for binary in [&bundled_binary, &build_binary] {
            fs::create_dir_all(binary.parent().unwrap()).unwrap();
            fs::write(binary, []).unwrap();
        }

        assert_eq!(
            locate_asset(target, Some(&packaged), Some(root.path())).unwrap(),
            bundled_binary
        );
        assert_eq!(
            locate_asset(target, None, Some(root.path())).unwrap(),
            build_binary
        );
    }
}

//! Reads the same model catalog as Claude Agent SDK's `supportedModels()`, without sending a prompt.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;

use super::model_catalog::ModelOption;
use crate::git::git_command::hide_console_window;
use crate::process::app_image_environment::clean_command;
use crate::process::bounded_command::{BoundedError, run_bounded};

const AUTH_TIMEOUT: Duration = Duration::from_secs(5);
const CATALOG_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_ID: &str = "lynx-models";
// The Agent SDK initialize response contains ModelInfo[] before the first prompt.
const INITIALIZE: &[u8] = br#"{"type":"control_request","request_id":"lynx-models","request":{"subtype":"initialize","hooks":null}}
"#;

#[derive(Debug, thiserror::Error)]
pub enum ClaudeModelsError {
    #[error("Install or update the native Claude Code CLI and put it on the app's PATH.")]
    NotInstalled,
    #[error("Sign in to Claude Code to load its model catalog.")]
    SignedOut,
    #[error("Claude Code did not provide a model catalog. Update the CLI or try again.")]
    CatalogUnavailable,
    #[error("Claude Code did not respond in time.")]
    TimedOut,
    #[error("Claude Code could not be started for model discovery.")]
    Transport(#[source] io::Error),
}

impl From<BoundedError> for ClaudeModelsError {
    fn from(error: BoundedError) -> Self {
        match error {
            BoundedError::TimedOut => Self::TimedOut,
            BoundedError::Spawn(source) if source.kind() == io::ErrorKind::NotFound => {
                Self::NotInstalled
            }
            BoundedError::Spawn(source) => Self::Transport(source),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AuthStatus {
    logged_in: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClaudeModel {
    value: String,
    display_name: Option<String>,
    description: Option<String>,
    resolved_model: Option<String>,
    #[serde(default)]
    supported_effort_levels: Vec<String>,
}

pub fn list() -> Result<Vec<ModelOption>, ClaudeModelsError> {
    // Do not discover settings, instructions or MCP servers from a user's open worktree.
    let dir = tempfile::tempdir().map_err(ClaudeModelsError::Transport)?;
    list_with(&executable()?, dir.path())
}

#[cfg(not(windows))]
pub(crate) fn executable() -> Result<OsString, ClaudeModelsError> {
    Ok(OsString::from("claude"))
}

#[cfg(windows)]
pub(crate) fn executable() -> Result<OsString, ClaudeModelsError> {
    std::env::var_os("PATH")
        .and_then(|path| windows_cli_on_path(std::env::split_paths(&path)))
        .map(std::path::PathBuf::into_os_string)
        .ok_or(ClaudeModelsError::NotInstalled)
}

#[cfg(any(windows, test))]
fn windows_cli_on_path(
    mut directories: impl Iterator<Item = std::path::PathBuf>,
) -> Option<std::path::PathBuf> {
    directories.find_map(|directory| {
        if !directory.is_absolute() {
            return None;
        }
        let exe = directory.join("claude.exe");
        if exe.is_file() {
            return Some(exe);
        }
        // The current official npm package exposes a .cmd shim around a native executable. Start
        // that executable directly so the CLI receives the arguments without batch parsing.
        if !directory.join("claude.cmd").is_file() {
            return None;
        }
        [directory.join("node_modules"), directory.join("..")]
            .into_iter()
            .map(|modules| modules.join("@anthropic-ai/claude-code/bin/claude.exe"))
            .find(|candidate| candidate.is_file())
    })
}

fn command(executable: &OsStr, dir: &Path) -> Command {
    let mut command = Command::new(executable);
    clean_command(&mut command);
    hide_console_window(&mut command);
    command.current_dir(dir).env_remove("CLAUDECODE");
    command
}

fn list_with(executable: &OsStr, dir: &Path) -> Result<Vec<ModelOption>, ClaudeModelsError> {
    // An unauthenticated CLI may still send its built-in model defaults on initialize.
    let auth = run_bounded(
        command(executable, dir).args(["--setting-sources", "", "auth", "status"]),
        b"",
        AUTH_TIMEOUT,
    )?;
    let status: AuthStatus =
        serde_json::from_slice(&auth.stdout).map_err(|_| ClaudeModelsError::CatalogUnavailable)?;
    if !status.logged_in {
        return Err(ClaudeModelsError::SignedOut);
    }
    if !auth.status.success() {
        return Err(ClaudeModelsError::CatalogUnavailable);
    }

    let output = run_bounded(
        command(executable, dir).args([
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--tools",
            "",
            "--setting-sources",
            "",
            "--settings",
            r#"{"disableAllHooks":true,"disableBundledSkills":true}"#,
            "--strict-mcp-config",
            "--mcp-config",
            r#"{"mcpServers":{}}"#,
            "--disable-slash-commands",
            "--no-session-persistence",
            "--no-chrome",
        ]),
        INITIALIZE,
        CATALOG_TIMEOUT,
    )?;
    if !output.status.success() {
        return Err(ClaudeModelsError::CatalogUnavailable);
    }
    decode_catalog(&output.stdout)
}

fn decode_catalog(output: &[u8]) -> Result<Vec<ModelOption>, ClaudeModelsError> {
    let response = output
        .split(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
        .find(|frame| {
            frame["type"] == "control_response" && frame["response"]["request_id"] == REQUEST_ID
        })
        .ok_or(ClaudeModelsError::CatalogUnavailable)?;
    let response = &response["response"];
    if response["subtype"] != "success" {
        return Err(ClaudeModelsError::CatalogUnavailable);
    }
    let models = response["response"]["models"]
        .as_array()
        .ok_or(ClaudeModelsError::CatalogUnavailable)?;

    let mut seen = HashSet::new();
    let models = models
        .iter()
        .filter_map(|value| serde_json::from_value::<ClaudeModel>(value.clone()).ok())
        .filter_map(ClaudeModel::option)
        .filter(|model| seen.insert(model.id.clone()))
        .collect();
    Ok(models)
}

impl ClaudeModel {
    fn option(self) -> Option<ModelOption> {
        let id = identifier(&self.value)?;
        // The Lynx selector supplies this choice itself as the absence of a model override.
        if id == "default" {
            return None;
        }
        let resolved = self
            .resolved_model
            .as_deref()
            .and_then(identifier)
            .filter(|resolved| *resolved != id);
        let description = self.description.as_deref().and_then(display_text);
        let description = match (resolved, description) {
            (Some(resolved), Some(text)) if !text.contains(resolved) => {
                Some(format!("{resolved} · {text}"))
            }
            (Some(resolved), None) => Some(resolved.to_owned()),
            (_, description) => description,
        };
        Some(ModelOption {
            id: id.to_owned(),
            name: self
                .display_name
                .as_deref()
                .and_then(display_text)
                .unwrap_or_else(|| id.to_owned()),
            description,
            efforts: self.supported_effort_levels,
        })
    }
}

fn identifier(value: &str) -> Option<&str> {
    let value = value.trim();
    (!value.is_empty()
        && value.len() <= 256
        && !value.starts_with('-')
        && !value.chars().any(|c| c.is_control() || c.is_whitespace()))
    .then_some(value)
}

fn display_text(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty() && !value.chars().any(char::is_control))
        .then(|| value.chars().take(512).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUCCESS: &str = concat!(
        r#"{"type":"system","subtype":"ui_invalidate"}"#,
        "\n",
        r#"{"type":"control_response","response":{"subtype":"success","request_id":"other","response":{"models":[{"value":"not-ours"}]}}}"#,
        "\n",
        r#"{"type":"control_response","response":{"subtype":"success","request_id":"lynx-models","response":{"models":["#,
        r#"{"value":"default","displayName":"Default (recommended)"},"#,
        r#"{"value":"sonnet","displayName":"Sonnet","description":"For routine work.","resolvedModel":"claude-sonnet-release"},"#,
        r#"{"value":"sonnet","displayName":"duplicate"},"#,
        r#"{"value":"arn:aws:bedrock:us-east-1::foundation-model/claude-test","displayName":"Bedrock model"},"#,
        r#"{"value":"full-model[1m]"},"#,
        r#"{"value":"--help","displayName":"Not a model"},"#,
        r#"{"value":null},"#,
        r#"{"displayName":"No model ID"}]}}}"#,
        "\n",
    );

    #[test]
    fn only_this_requests_rows_become_choices_in_provider_order() {
        let models = decode_catalog(SUCCESS.as_bytes()).expect("decode Claude choices");
        assert_eq!(models.len(), 3);
        assert_eq!(models[0].id, "sonnet");
        assert_eq!(models[0].name, "Sonnet");
        assert_eq!(
            models[0].description.as_deref(),
            Some("claude-sonnet-release · For routine work.")
        );
        assert_eq!(models[1].name, "Bedrock model");
        assert_eq!(models[2].id, "full-model[1m]");
        assert_eq!(models[2].name, models[2].id);
    }

    #[test]
    fn missing_error_and_empty_catalogs_are_distinct() {
        assert!(matches!(
            decode_catalog(br#"{"type":"system","subtype":"init"}"#),
            Err(ClaudeModelsError::CatalogUnavailable)
        ));
        assert!(matches!(
            decode_catalog(br#"{"type":"control_response","response":{"subtype":"error","request_id":"lynx-models"}}"#),
            Err(ClaudeModelsError::CatalogUnavailable)
        ));
        assert!(
            decode_catalog(br#"{"type":"control_response","response":{"subtype":"success","request_id":"lynx-models","response":{"models":[]}}}"#)
                .expect("empty provider catalog")
                .is_empty()
        );
    }

    #[test]
    fn windows_discovers_native_and_official_npm_installations_without_using_batch() {
        use std::fs;

        let dir = tempfile::tempdir().expect("fixture folder");
        let native_dir = dir.path().join("native with spaces");
        let npm_dir = dir.path().join("npm prefix");
        let custom_dir = dir.path().join("batch only");
        for folder in [&native_dir, &npm_dir, &custom_dir] {
            fs::create_dir(folder).expect("fixture PATH folder");
        }
        let native = native_dir.join("claude.exe");
        fs::write(&native, b"").expect("fixture native CLI");
        fs::write(custom_dir.join("claude.cmd"), b"").expect("fixture custom shim");
        assert_eq!(windows_cli_on_path([custom_dir.clone()].into_iter()), None);

        let npm = npm_dir.join("node_modules/@anthropic-ai/claude-code/bin/claude.exe");
        fs::create_dir_all(npm.parent().expect("npm package folder")).expect("fixture package");
        fs::write(&npm, b"").expect("fixture npm CLI");
        fs::write(npm_dir.join("claude.cmd"), b"").expect("fixture npm shim");
        assert_eq!(
            windows_cli_on_path([custom_dir, npm_dir.clone(), native_dir.clone()].into_iter()),
            Some(npm)
        );
        assert_eq!(
            windows_cli_on_path([native_dir, npm_dir].into_iter()),
            Some(native)
        );
    }

    #[cfg(unix)]
    #[test]
    fn signed_out_cli_is_not_used_to_list_unauthenticated_defaults() {
        let dir = tempfile::tempdir().expect("fixture folder");
        let cli = fixture(
            dir.path(),
            r#"#!/bin/sh
if [ "$3 $4" = 'auth status' ]; then
  printf '%s\n' '{"loggedIn":false,"authMethod":"none"}'
  exit 1
fi
: > called-catalog
"#,
        );
        assert!(matches!(
            list_with(cli.as_os_str(), dir.path()),
            Err(ClaudeModelsError::SignedOut)
        ));
        assert!(!dir.path().join("called-catalog").exists());
    }

    #[cfg(unix)]
    #[test]
    fn catalog_starts_with_one_initialize_frame_and_never_sends_a_prompt() {
        let dir = tempfile::tempdir().expect("fixture folder");
        let cli = fixture(
            dir.path(),
            r#"#!/bin/sh
if [ "$3 $4" = 'auth status' ]; then
  printf '%s\n' '{"loggedIn":true}'
  exit 0
fi
IFS= read -r request || exit 2
case "$request" in
  *'"type":"control_request"'*'"subtype":"initialize"'*) ;;
  *) exit 3 ;;
esac
if IFS= read -r extra; then exit 4; fi
printf '%s\n' '{"type":"control_response","response":{"subtype":"success","request_id":"lynx-models","response":{"models":[{"value":"model-from-cli","displayName":"Configured model"}]}}}'
"#,
        );
        let models = list_with(cli.as_os_str(), dir.path()).expect("read fixture catalog");
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].id, "model-from-cli");
        assert_eq!(models[0].name, "Configured model");
    }

    #[cfg(unix)]
    fn fixture(dir: &Path, text: &str) -> std::path::PathBuf {
        use std::fs;
        use std::os::unix::fs::PermissionsExt;

        let cli = dir.join("claude");
        fs::write(&cli, text).expect("fixture CLI");
        fs::set_permissions(&cli, fs::Permissions::from_mode(0o700))
            .expect("fixture is executable");
        cli
    }
}

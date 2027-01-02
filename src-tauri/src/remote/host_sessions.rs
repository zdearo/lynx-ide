//! The terminals running on a host, with what they cost, and the host's folders for the project
//! picker. Conversations are not found here: the chat commands list and stop them.

use std::time::Duration;

use serde::Serialize;
use specta::Type;

use super::{host_script, ssh};

const TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HostSession {
    /// The terminal session id the desktop knows it by.
    pub id: String,
    pub cwd: String,
    pub pid: u32,
    /// Of the session's process and all it started.
    pub memory_mib: u32,
    pub cpu_percent: f32,
}

/// Terminals are the PTY daemon's children.
const LIST: &str = r#"
ps -u "$(id -u)" -o pid=,ppid=,rss=,pcpu=,args= | while read -r pid ppid rss cpu args; do
    printf 'LYNX_PS %s %s %s %s\n' "$pid" "$ppid" "$rss" "$cpu"
    case $args in
        *lynx-server\ --pty-daemon\ *) printf 'LYNX_DAEMON %s\n' "$pid" ;;
    esac
    if [ -r "/proc/$pid/environ" ]; then
        id=$(tr '\0' '\n' 2>/dev/null < "/proc/$pid/environ" | sed -n 's/^LYNX_SESSION_ID=//p' | head -n 1)
        [ -n "$id" ] && printf 'LYNX_ENV %s %s %s\n' "$pid" "$id" "$(readlink "/proc/$pid/cwd")"
    fi
done
true
"#;

pub(super) fn list(alias: &str) -> Result<Vec<HostSession>, String> {
    let output = host_script::run(alias, LIST, Vec::new(), TIMEOUT)?;
    Ok(parse(&String::from_utf8_lossy(&output)))
}

fn parse(output: &str) -> Vec<HostSession> {
    let mut processes = Vec::new();
    let (mut daemons, mut named) = (Vec::new(), Vec::new());
    for line in output.lines() {
        let mut words = line.splitn(2, ' ');
        let (Some(tag), Some(rest)) = (words.next(), words.next()) else {
            continue;
        };
        match tag {
            "LYNX_PS" => {
                let mut fields = rest.split_whitespace();
                let mut number = || fields.next().and_then(|value| value.parse::<u32>().ok());
                if let (Some(pid), Some(ppid), Some(rss)) = (number(), number(), number()) {
                    let cpu = rest
                        .split_whitespace()
                        .nth(3)
                        .and_then(|value| value.parse::<f32>().ok())
                        .unwrap_or_default();
                    processes.push((pid, ppid, rss, cpu));
                }
            }
            "LYNX_DAEMON" => daemons.extend(rest.parse::<u32>().ok()),
            "LYNX_ENV" => {
                let mut fields = rest.splitn(3, ' ');
                if let (Some(pid), Some(id)) = (
                    fields.next().and_then(|pid| pid.parse::<u32>().ok()),
                    fields.next(),
                ) {
                    named.push((pid, id.to_owned(), fields.next().unwrap_or("").to_owned()));
                }
            }
            _ => {}
        }
    }
    let usage = |root: u32| {
        let mut tree = vec![root];
        let mut next = 0;
        while let Some(&parent) = tree.get(next) {
            next += 1;
            tree.extend(
                processes
                    .iter()
                    .filter(|(pid, ppid, ..)| *ppid == parent && !tree.contains(pid))
                    .map(|(pid, ..)| *pid)
                    .collect::<Vec<_>>(),
            );
        }
        processes
            .iter()
            .filter(|(pid, ..)| tree.contains(pid))
            .fold((0, 0.0), |(rss, cpu), process| {
                (rss + process.2, cpu + process.3)
            })
    };
    named
        .iter()
        .filter(|(pid, ..)| {
            processes
                .iter()
                .any(|(child, parent, ..)| child == pid && daemons.contains(parent))
        })
        .map(|(pid, id, cwd)| {
            let (rss, cpu_percent) = usage(*pid);
            HostSession {
                id: id.clone(),
                cwd: cwd.clone(),
                pid: *pid,
                memory_mib: rss / 1024,
                cpu_percent,
            }
        })
        .collect()
}

/// Ends one session's process group, only while the pid still is that session.
pub(super) fn stop(alias: &str, id: &str) -> Result<(), String> {
    let Some(found) = list(alias)?.into_iter().find(|session| session.id == id) else {
        return Ok(());
    };
    // HUP, because an interactive shell ignores TERM and passes HUP on to its jobs. No `--`: the
    // `kill` of dash does not take it.
    let script = format!(
        "kill -HUP -{pid} 2>/dev/null || kill -HUP {pid}; sleep 1; kill -KILL -{pid} 2>/dev/null; kill -KILL {pid} 2>/dev/null; true",
        pid = found.pid
    );
    host_script::run(alias, &script, Vec::new(), TIMEOUT).map(|_| ())
}

pub(super) fn stop_all(alias: &str) -> Result<(), String> {
    for session in list(alias)? {
        stop(alias, &session.id)?;
    }
    Ok(())
}

#[derive(Debug, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HostFolder {
    pub name: String,
    pub git: bool,
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HostFolders {
    pub path: String,
    pub git: bool,
    pub folders: Vec<HostFolder>,
}

/// The visible folders inside `path`; empty means the account's home.
/// shortcut: a folder name with a newline is cut; hidden folders are left out.
pub(super) fn folders(alias: &str, path: &str) -> Result<HostFolders, String> {
    if !(path.is_empty() || path.starts_with('/')) || path.chars().any(char::is_control) {
        return Err("Choose an absolute folder on the host.".to_owned());
    }
    let target = if path.is_empty() {
        "\"$HOME\"".to_owned()
    } else {
        ssh::shell_word(path)
    };
    let script = format!(
        r#"cd -- {target} || exit 3
self=-; [ -e .git ] && self=git
printf 'LYNX_DIR %s %s\n' "$self" "$(pwd -P)"
for d in */; do
    d=${{d%/}}; [ -d "$d" ] || continue
    g=-; [ -e "$d/.git" ] && g=git
    printf 'LYNX_FOLDER %s %s\n' "$g" "$d"
done"#
    );
    let output = host_script::run(alias, &script, Vec::new(), TIMEOUT)?;
    parse_folders(&String::from_utf8_lossy(&output))
        .ok_or_else(|| "That folder could not be read on the host.".to_owned())
}

fn parse_folders(output: &str) -> Option<HostFolders> {
    let entry = |line: &str| {
        let (git, name) = line.split_once(' ')?;
        Some((git == "git", name.to_owned()))
    };
    let (git, path) = output
        .lines()
        .find_map(|line| line.strip_prefix("LYNX_DIR "))
        .and_then(entry)?;
    let folders = output
        .lines()
        .filter_map(|line| line.strip_prefix("LYNX_FOLDER "))
        .filter_map(entry)
        .map(|(git, name)| HostFolder { name, git })
        .take(2000)
        .collect();
    Some(HostFolders { path, git, folders })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_each_session_with_everything_it_started() {
        let sessions = parse(
            "banner\nLYNX_PS 10 1 1024 0.0\nLYNX_DAEMON 10\nLYNX_PS 11 10 2048 1.5\nLYNX_ENV 11 term-1 /home/a/web app\nLYNX_PS 12 11 4096 2.0\nLYNX_ENV 12 term-1 /home/a/web app\nLYNX_PS 20 1 1024 0.5\nLYNX_ENV 20 stray /tmp\n",
        );
        assert_eq!(sessions.len(), 1);
        assert_eq!(
            (sessions[0].id.as_str(), sessions[0].cwd.as_str()),
            ("term-1", "/home/a/web app")
        );
        assert_eq!((sessions[0].memory_mib, sessions[0].cpu_percent), (6, 3.5));
    }

    #[test]
    fn reads_folders_and_which_are_repositories() {
        let listed =
            parse_folders("LYNX_DIR - /home/a\nLYNX_FOLDER git web\nLYNX_FOLDER - my docs\n")
                .unwrap();
        assert_eq!(listed.path, "/home/a");
        assert!(listed.folders[0].git);
        assert_eq!(listed.folders[1].name, "my docs");
    }
}

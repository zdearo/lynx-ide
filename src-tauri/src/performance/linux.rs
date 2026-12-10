use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs;
use std::path::Path;
use std::process;

use lynx_pty_daemon::client::LinuxDaemonPeer;
use serde::Serialize;

const MAX_PROCESSES: usize = 256;

#[derive(Clone, Serialize)]
pub(super) struct SystemSample {
    memory_kib: BTreeMap<&'static str, u64>,
    pressure_total_us: BTreeMap<&'static str, u64>,
    cpu_total_ticks: Option<u64>,
    cpu_idle_ticks: Option<u64>,
    cpu_iowait_ticks: Option<u64>,
    /// A known daemon branch was left out of the desktop tree to avoid counting it twice.
    daemon_subtree_excluded: bool,
    processes_truncated: bool,
    processes: Vec<Process>,
}

/// Aggregates safe for the live endpoint. Individual process identities stay
/// in the user-exported report, not on the socket.
#[derive(Serialize)]
pub(super) struct LiveUsage {
    host_cpu_total_ticks: Option<u64>,
    host_cpu_idle_ticks: Option<u64>,
    host_cpu_iowait_ticks: Option<u64>,
    host_mem_available_kib: Option<u64>,
    desktop_processes: usize,
    desktop_cpu_ticks: u64,
    desktop_rss_kib: u64,
    webview_cpu_ticks: u64,
    webview_rss_kib: u64,
    processes_truncated: bool,
}

impl SystemSample {
    pub(super) fn live_usage(&self) -> LiveUsage {
        let mut live = LiveUsage {
            host_cpu_total_ticks: self.cpu_total_ticks,
            host_cpu_idle_ticks: self.cpu_idle_ticks,
            host_cpu_iowait_ticks: self.cpu_iowait_ticks,
            host_mem_available_kib: self.memory_kib.get("MemAvailable").copied(),
            desktop_processes: self.processes.len(),
            desktop_cpu_ticks: 0,
            desktop_rss_kib: 0,
            webview_cpu_ticks: 0,
            webview_rss_kib: 0,
            processes_truncated: self.processes_truncated,
        };
        for process in &self.processes {
            let rss = process.rss_kib.unwrap_or(0);
            live.desktop_cpu_ticks = live.desktop_cpu_ticks.saturating_add(process.cpu_ticks);
            live.desktop_rss_kib = live.desktop_rss_kib.saturating_add(rss);
            if matches!(process.kind, "webview" | "webview_network") {
                live.webview_cpu_ticks = live.webview_cpu_ticks.saturating_add(process.cpu_ticks);
                live.webview_rss_kib = live.webview_rss_kib.saturating_add(rss);
            }
        }
        live
    }
}

#[derive(Clone, Serialize)]
struct Process {
    pid: u32,
    parent_pid: u32,
    kind: &'static str,
    start_ticks: u64,
    cpu_ticks: u64,
    rss_kib: Option<u64>,
    pss_kib: Option<u64>,
}

fn numeric_lines(path: &Path, keys: &[&'static str]) -> BTreeMap<&'static str, u64> {
    let text = fs::read_to_string(path).unwrap_or_default();
    text.lines()
        .filter_map(|line| {
            let (name, value) = line.split_once(':')?;
            let key = *keys.iter().find(|key| **key == name)?;
            Some((key, value.split_whitespace().next()?.parse().ok()?))
        })
        .collect()
}

fn read_stat(pid: u32, raw: &str) -> Option<Process> {
    let (header, fields) = raw.rsplit_once(')')?;
    let name = header.split_once('(')?.1;
    let fields: Vec<_> = fields.split_whitespace().collect();
    let number = |index: usize| fields.get(index)?.parse::<u64>().ok();
    let kind = match name {
        "WebKitWebProces" | "WebKitWebProcess" => "webview",
        "WebKitNetworkPr" | "WebKitNetworkProcess" => "webview_network",
        "lynx-browser-ho" | "lynx-browser-host" => "browser_host",
        "lynx-ide" => "lynx",
        "lynx-pty-daemon" => "terminal_daemon",
        "claude" => "claude",
        "codex" => "codex",
        "opencode" | "opencode.exe" => "opencode",
        _ => "other",
    };
    Some(Process {
        pid,
        parent_pid: u32::try_from(number(1)?).ok()?,
        kind,
        start_ticks: number(19)?,
        cpu_ticks: number(11)?.checked_add(number(12)?)?,
        rss_kib: None,
        pss_kib: None,
    })
}

pub(super) fn sample(with_pss: bool, daemon: Option<LinuxDaemonPeer>) -> SystemSample {
    sample_in(Path::new("/proc"), process::id(), with_pss, daemon)
}

fn sample_in(
    proc: &Path,
    self_pid: u32,
    with_pss: bool,
    daemon: Option<LinuxDaemonPeer>,
) -> SystemSample {
    let mut children: HashMap<u32, Vec<Process>> = HashMap::new();
    let mut root = None;
    for entry in fs::read_dir(proc).into_iter().flatten().flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse().ok())
        else {
            continue;
        };
        let Some(process) = fs::read_to_string(entry.path().join("stat"))
            .ok()
            .and_then(|raw| read_stat(pid, &raw))
        else {
            continue;
        };
        if pid == self_pid {
            root = Some(process);
        } else {
            children
                .entry(process.parent_pid)
                .or_default()
                .push(process);
        }
    }

    let mut processes = Vec::new();
    let mut pending: VecDeque<_> = root.into_iter().collect();
    let mut daemon_subtree_excluded = false;
    while processes.len() < MAX_PROCESSES {
        let Some(mut row) = pending.pop_front() else {
            break;
        };
        // Verify the start tick, not just the PID, in case the daemon exited and Linux reused it.
        if row.pid != self_pid
            && daemon.is_some_and(|peer| peer.pid == row.pid && peer.start_ticks == row.start_ticks)
        {
            daemon_subtree_excluded = true;
            continue;
        }
        let path = proc.join(row.pid.to_string());
        row.rss_kib = numeric_lines(&path.join("status"), &["VmRSS"]).remove("VmRSS");
        if with_pss {
            row.pss_kib = numeric_lines(&path.join("smaps_rollup"), &["Pss"]).remove("Pss");
        }
        if let Some(branch) = children.remove(&row.pid) {
            pending.extend(branch);
        }
        processes.push(row);
    }

    let pressure_total_us = ["cpu", "memory", "io"]
        .into_iter()
        .filter_map(|resource| {
            let text = fs::read_to_string(proc.join("pressure").join(resource)).ok()?;
            let some = text.lines().find_map(|line| line.strip_prefix("some "))?;
            let total = some
                .split_whitespace()
                .find_map(|value| value.strip_prefix("total="))?;
            Some((resource, total.parse().ok()?))
        })
        .collect();
    let (cpu_total_ticks, cpu_idle_ticks, cpu_iowait_ticks) = fs::read_to_string(proc.join("stat"))
        .ok()
        .and_then(|text| read_cpu_ticks(&text))
        .map_or((None, None, None), |(total, idle, iowait)| {
            (Some(total), Some(idle), iowait)
        });
    SystemSample {
        memory_kib: numeric_lines(
            &proc.join("meminfo"),
            &["MemAvailable", "MemTotal", "SwapTotal", "SwapFree"],
        ),
        pressure_total_us,
        cpu_total_ticks,
        cpu_idle_ticks,
        cpu_iowait_ticks,
        daemon_subtree_excluded,
        processes_truncated: !pending.is_empty(),
        processes,
    }
}

/// Skip guest counters: the kernel already includes those in the user and nice fields.
fn read_cpu_ticks(text: &str) -> Option<(u64, u64, Option<u64>)> {
    let values: Vec<u64> = text
        .lines()
        .next()?
        .strip_prefix("cpu ")?
        .split_whitespace()
        .take(8)
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    let total = values
        .iter()
        .try_fold(0u64, |total, value| total.checked_add(*value))?;
    Some((total, *values.get(3)?, values.get(4).copied()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stat_parsing_handles_parentheses_and_reports_only_allowed_labels() {
        let stat = "42 (private ) name) S 4 0 0 0 0 0 0 0 0 0 13 17 0 0 0 0 1 0 99";
        let process = read_stat(42, stat).unwrap();
        assert_eq!(
            (process.parent_pid, process.cpu_ticks, process.start_ticks),
            (4, 30, 99)
        );
        assert_eq!(process.kind, "other");
    }

    #[test]
    fn reads_metrics_from_the_current_linux_process() {
        let sample = sample(true, None);
        let root = &sample.processes[0];
        assert_eq!(root.pid, process::id());
        assert!(root.rss_kib.is_some_and(|rss| rss > 0));
        assert!(sample.cpu_total_ticks.is_some_and(|ticks| ticks > 0));
        assert!(sample.cpu_idle_ticks.is_some());
    }

    #[test]
    fn host_cpu_has_separate_idle_and_io_wait_and_does_not_double_count_guest_time() {
        assert_eq!(
            read_cpu_ticks("cpu 1 2 3 40 5 6 7 8 100 200\ncpu0 1 2 3 40 5 6 7 8"),
            Some((72, 40, Some(5)))
        );
        assert_eq!(read_cpu_ticks("cpu 1 2 3 4"), Some((10, 4, None)));
        assert_eq!(read_cpu_ticks("cpu 1 2 3"), None);
    }

    #[test]
    fn known_daemon_subtree_is_separate_but_a_reused_pid_is_not_excluded() {
        let fixture = tempfile::tempdir().unwrap();
        let proc = fixture.path();
        for (pid, parent, start) in [(41, 1, 100), (42, 41, 200), (43, 42, 300), (44, 41, 400)] {
            let folder = proc.join(pid.to_string());
            fs::create_dir(&folder).unwrap();
            fs::write(
                folder.join("stat"),
                format!("{pid} (lynx-ide) S {parent} 0 0 0 0 0 0 0 0 0 13 17 0 0 0 0 1 0 {start}"),
            )
            .unwrap();
        }
        let known = LinuxDaemonPeer {
            pid: 42,
            start_ticks: 200,
        };
        let sample = sample_in(proc, 41, false, Some(known));
        assert!(sample.daemon_subtree_excluded);
        assert_eq!(
            sample
                .processes
                .iter()
                .map(|row| row.pid)
                .collect::<Vec<_>>(),
            [41, 44]
        );

        let stale = LinuxDaemonPeer {
            start_ticks: 201,
            ..known
        };
        let sample = sample_in(proc, 41, false, Some(stale));
        assert!(!sample.daemon_subtree_excluded);
        assert_eq!(sample.processes.len(), 4);

        // When the daemon was launched by a previous app, the desktop tree is already disjoint.
        let sample = sample_in(proc, 44, false, Some(known));
        assert!(!sample.daemon_subtree_excluded);
        assert_eq!(sample.processes.len(), 1);
    }
}

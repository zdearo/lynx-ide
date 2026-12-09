use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs;
use std::path::Path;
use std::process;

use serde::Serialize;

const MAX_PROCESSES: usize = 256;

#[derive(Clone, Serialize)]
pub(super) struct SystemSample {
    memory_kib: BTreeMap<&'static str, u64>,
    pressure_total_us: BTreeMap<&'static str, u64>,
    cpu_total_ticks: Option<u64>,
    processes_truncated: bool,
    processes: Vec<Process>,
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

pub(super) fn sample(with_pss: bool) -> SystemSample {
    let proc = Path::new("/proc");
    let mut children: HashMap<u32, Vec<Process>> = HashMap::new();
    let mut root = None;
    let self_pid = process::id();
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
    while processes.len() < MAX_PROCESSES {
        let Some(mut row) = pending.pop_front() else {
            break;
        };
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
    let cpu_total_ticks = fs::read_to_string(proc.join("stat")).ok().and_then(|text| {
        let values = text.lines().next()?.strip_prefix("cpu ")?;
        values
            .split_whitespace()
            .take(8)
            .try_fold(0u64, |total, value| total.checked_add(value.parse().ok()?))
    });
    SystemSample {
        memory_kib: numeric_lines(
            &proc.join("meminfo"),
            &["MemAvailable", "MemTotal", "SwapTotal", "SwapFree"],
        ),
        pressure_total_us,
        cpu_total_ticks,
        processes_truncated: !pending.is_empty(),
        processes,
    }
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
        let sample = sample(true);
        let root = &sample.processes[0];
        assert_eq!(root.pid, process::id());
        assert!(root.rss_kib.is_some_and(|rss| rss > 0));
        assert!(sample.cpu_total_ticks.is_some_and(|ticks| ticks > 0));
    }
}

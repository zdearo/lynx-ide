//! The loopback ports a worktree's processes hold open, read from /proc: listening
//! sockets from `/proc/net/tcp{,6}`, their owner process through its socket inodes,
//! and whether that process works inside this worktree (its own cwd, or an ancestor's).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

/// Ports listening on processes whose cwd sits inside `root`.
pub fn listening_in_worktree(root: &Path) -> Vec<u16> {
    let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let mut inodes: HashMap<u64, u16> = HashMap::new();
    for file in ["/proc/net/tcp", "/proc/net/tcp6"] {
        let Ok(text) = std::fs::read_to_string(file) else {
            continue;
        };
        for (port, inode) in parse_listening(&text) {
            inodes.insert(inode, port);
        }
    }
    if inodes.is_empty() {
        return Vec::new();
    }
    let processes = process_table();
    let mut ports = BTreeSet::new();
    for (pid, port) in socket_owners(&inodes) {
        if works_inside(pid, &processes, &root) {
            ports.insert(port);
        }
    }
    ports.into_iter().collect()
}

struct ProcessInfo {
    ppid: u32,
    cwd: Option<PathBuf>,
}

/// Every process's parent and cwd, from one /proc sweep.
fn process_table() -> BTreeMap<u32, ProcessInfo> {
    let mut table = BTreeMap::new();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return table;
    };
    for entry in entries.flatten() {
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        let ppid = std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .ok()
            .and_then(|stat| stat.rsplit_once(')').map(|(_, rest)| rest.to_owned()))
            .and_then(|rest| {
                let mut fields = rest.split_whitespace();
                let _state = fields.next()?;
                fields.next()?.parse::<u32>().ok()
            })
            .unwrap_or(0);
        let cwd = std::fs::read_link(format!("/proc/{pid}/cwd"))
            .ok()
            .map(|target| std::fs::canonicalize(&target).unwrap_or(target));
        table.insert(pid, ProcessInfo { ppid, cwd });
    }
    table
}

/// Each listening socket's owner process: pid to the first port it holds.
fn socket_owners(wanted: &HashMap<u64, u16>) -> BTreeMap<u32, u16> {
    let mut owners = BTreeMap::new();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return owners;
    };
    for entry in entries.flatten() {
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        let Ok(fds) = std::fs::read_dir(format!("/proc/{pid}/fd")) else {
            continue;
        };
        for fd in fds.flatten() {
            let Ok(target) = std::fs::read_link(fd.path()) else {
                continue;
            };
            let target = target.to_string_lossy();
            if let Some(inode) = target
                .strip_prefix("socket:[")
                .and_then(|rest| rest.strip_suffix(']'))
                .and_then(|digits| digits.parse::<u64>().ok())
                && let Some(&port) = wanted.get(&inode)
            {
                owners.entry(pid).or_insert(port);
                break;
            }
        }
    }
    owners
}

/// The process, or an ancestor it was started from, has its cwd inside the worktree.
fn works_inside(pid: u32, table: &BTreeMap<u32, ProcessInfo>, root: &Path) -> bool {
    let mut current = pid;
    loop {
        let Some(info) = table.get(&current) else {
            return false;
        };
        if info
            .cwd
            .as_ref()
            .is_some_and(|cwd| cwd.starts_with(root))
        {
            return true;
        }
        if info.ppid == 0 || info.ppid == current {
            return false;
        }
        current = info.ppid;
    }
}

/// Listening sockets of one `/proc/net/tcp{,6}` dump: (port, inode) per line.
fn parse_listening(text: &str) -> Vec<(u16, u64)> {
    let mut found = Vec::new();
    for line in text.lines().skip(1) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        // sl local_address rem_address st tx_queue rx_queue tr tm->when retrnsmt uid timeout inode
        if fields.len() < 10 || fields[3] != "0A" {
            continue;
        }
        let Some((_, port)) = fields[1].rsplit_once(':') else {
            continue;
        };
        let Ok(port) = u16::from_str_radix(port, 16) else {
            continue;
        };
        let Ok(inode) = fields[9].parse::<u64>() else {
            continue;
        };
        if inode > 0 {
            found.push((port, inode));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::parse_listening;

    #[test]
    fn parses_only_listening_sockets() {
        let text = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 424242 1 0000000000000000 100 0 0 4 0 0\n   1: 0100007F:0050 0100007F:1F90 01 00000000:00000000 00:00000000 00000000  1000        0 777 1 0000000000000000 100 0 0 4 0 0\n";
        assert_eq!(parse_listening(text), vec![(8080, 424242)]);
    }
}

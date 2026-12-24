//! Makes sure nothing a server started outlives the program.
//!
//! Disconnecting ends the process of a stdio server, but not what that process started itself (a
//! launcher such as a shell script or `npx` starts the real server). The descendants of this program
//! are noted while they can still be found through their parents, and the ones that are left are
//! killed at the end. Only Unix: on Windows the servers are disconnected and nothing more.

use std::{collections::BTreeSet, sync::Mutex};

/// A process, with its start time so that a reused process id is not taken for it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Process {
    pid: u32,
    parent: u32,
    started: String,
}

/// The descendants of this program that were seen so far.
#[derive(Default)]
pub struct Descendants {
    seen: Mutex<BTreeSet<(u32, String)>>,
}

impl Descendants {
    /// Remembers the descendants that exist now.
    pub fn note(&self) {
        let all = processes();
        let mut family = BTreeSet::from([std::process::id()]);
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            let before = family.len();
            for process in &all {
                if family.contains(&process.parent) && family.insert(process.pid) {
                    seen.insert((process.pid, process.started.clone()));
                }
            }
            if family.len() == before {
                break;
            }
        }
    }

    /// Kills every descendant that was noted, or exists now, and is still running.
    pub fn kill(&self) {
        self.note();
        let all = processes();
        let seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        for process in all {
            if seen.contains(&(process.pid, process.started)) {
                kill(process.pid);
            }
        }
    }
}

#[cfg(unix)]
fn kill(pid: u32) {
    if let Ok(pid) = libc::pid_t::try_from(pid) {
        // SAFETY: `kill` takes two integers and touches no memory of this program.
        unsafe {
            libc::kill(pid, libc::SIGKILL);
        }
    }
}

#[cfg(not(unix))]
fn kill(_pid: u32) {}

/// Read from `/proc`, which is there where `ps` may not be (slim containers).
#[cfg(target_os = "linux")]
fn processes() -> Vec<Process> {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| {
            let pid: u32 = entry.ok()?.file_name().to_str()?.parse().ok()?;
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
            // The name in parentheses may contain spaces; the fields are counted after it.
            let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
            Some(Process {
                pid,
                parent: fields.get(1)?.parse().ok()?,
                started: (*fields.get(19)?).to_owned(),
            })
        })
        .collect()
}

#[cfg(all(unix, not(target_os = "linux")))]
fn processes() -> Vec<Process> {
    let Ok(output) = std::process::Command::new("/bin/ps")
        .args(["-A", "-o", "pid=,ppid=,lstart="])
        .stderr(std::process::Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            Some(Process {
                pid: fields.next()?.parse().ok()?,
                parent: fields.next()?.parse().ok()?,
                started: fields.collect::<Vec<_>>().join(" "),
            })
        })
        .collect()
}

#[cfg(not(unix))]
fn processes() -> Vec<Process> {
    Vec::new()
}

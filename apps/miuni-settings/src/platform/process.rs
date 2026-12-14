//! Process discovery for the standalone daemon.
//!
//! Linux only (`/proc`). No signals are sent and nothing is spawned, so this is
//! safe under niri's Wayland-only policy.

use std::fs;

const DAEMON: &str = "miuni-daemon";

/// PID of a running `miuni-daemon`, if any.
pub fn daemon_pid() -> Option<u32> {
    let entries = fs::read_dir("/proc").ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid) = name.to_str().and_then(|name| name.parse::<u32>().ok()) else {
            continue;
        };
        let Ok(bytes) = fs::read(entry.path().join("cmdline")) else {
            continue;
        };
        if bytes.is_empty() {
            continue;
        }
        let first = bytes.split(|byte| *byte == 0).next().unwrap_or(&[]);
        let first = String::from_utf8_lossy(first).into_owned();
        let executable = std::path::Path::new(&first)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if executable == DAEMON {
            return Some(pid);
        }
    }
    None
}

/// Command line offered by the overview page when the daemon is not running.
pub fn daemon_command() -> &'static str {
    "miuni-daemon"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daemon_command_is_stable() {
        assert_eq!(daemon_command(), "miuni-daemon");
    }

    #[test]
    fn scanning_proc_does_not_panic() {
        let _ = daemon_pid();
    }
}

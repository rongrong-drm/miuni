//! Process discovery and daemon lifecycle helpers.
//!
//! Linux only (`/proc`). The settings window can start/stop `miuni-daemon`
//! from its graphical power switch. When the packaged systemd user unit is
//! installed, enabling also persists across sessions; otherwise the daemon is
//! spawned detached and an XDG autostart entry is written.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use gettextrs::gettext;

const DAEMON: &str = "miuni-daemon";
const SERVICE: &str = "miuni-daemon.service";
const AUTOSTART_FILE: &str = "io.github.miuni.Daemon.desktop";
const COMMAND_TIMEOUT: Duration = Duration::from_secs(3);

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
    DAEMON
}

/// Locate the installed daemon executable.
pub fn daemon_binary() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("MIUNI_DAEMON_BIN").filter(|path| !path.is_empty()) {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Some(path);
        }
    }
    if let Ok(executable) = std::env::current_exe() {
        if let Some(directory) = executable.parent() {
            let sibling = directory.join(DAEMON);
            if sibling.is_file() {
                return Some(sibling);
            }
        }
    }
    let path = std::env::var_os("PATH")?;
    for directory in std::env::split_paths(&path) {
        let candidate = directory.join(DAEMON);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Start or stop the daemon and persist the choice where possible.
///
/// Returns the new daemon PID (`Some` when enabled, `None` when disabled).
pub fn set_daemon_enabled(enabled: bool) -> Result<Option<u32>, String> {
    if enabled {
        enable_daemon()
    } else {
        disable_daemon()?;
        Ok(None)
    }
}

fn enable_daemon() -> Result<Option<u32>, String> {
    let existing = daemon_pid();
    if use_systemd() {
        import_systemd_environment();
        let _ = run_command("systemctl", &["--user", "daemon-reload"], COMMAND_TIMEOUT);
        if existing.is_some() {
            // The daemon was started outside systemd: keep it running now, but
            // enable the unit so it starts on the next login too.
            let output = run_command("systemctl", &["--user", "enable", SERVICE], COMMAND_TIMEOUT);
            if !output.is_some_and(|output| output.success) {
                return Err(gettext("无法启用 systemd 用户服务"));
            }
            return Ok(existing);
        }
        let output = run_command(
            "systemctl",
            &["--user", "enable", "--now", SERVICE],
            COMMAND_TIMEOUT,
        );
        if !output.is_some_and(|output| output.success) {
            return Err(gettext("无法启动 systemd 用户服务"));
        }
        if let Some(pid) = wait_for_pid(Duration::from_secs(8)) {
            return Ok(Some(pid));
        }
        if let Some(pid) = daemon_pid() {
            return Ok(Some(pid));
        }
        return Err(gettext(
            "systemd 用户服务已启动，但未检测到 miuni-daemon 进程",
        ));
    }

    let binary = daemon_binary().ok_or_else(|| gettext("找不到 miuni-daemon 可执行文件"))?;
    if existing.is_none() {
        spawn_detached(&binary)?;
        if wait_for_pid(Duration::from_secs(2)).is_none() && daemon_pid().is_none() {
            return Err(gettext("miuni-daemon 启动后很快退出"));
        }
    }
    if !is_appimage() {
        write_autostart(&binary)?;
    }
    Ok(daemon_pid())
}

fn disable_daemon() -> Result<(), String> {
    if use_systemd() {
        let _ = run_command(
            "systemctl",
            &["--user", "disable", "--now", SERVICE],
            COMMAND_TIMEOUT,
        );
    }
    remove_autostart();
    if let Some(pid) = daemon_pid() {
        terminate(pid)?;
    }
    Ok(())
}

fn spawn_detached(binary: &Path) -> Result<(), String> {
    use std::os::unix::process::CommandExt as _;

    let mut command = Command::new(binary);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    command
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("{}: {error}", gettext("无法启动 miuni-daemon")))
}

fn terminate(pid: u32) -> Result<(), String> {
    let _ = Command::new("kill")
        .arg("-TERM")
        .arg(pid.to_string())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if daemon_pid() != Some(pid) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    let _ = Command::new("kill")
        .arg("-KILL")
        .arg(pid.to_string())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let deadline = Instant::now() + Duration::from_secs(1);
    while Instant::now() < deadline {
        if daemon_pid() != Some(pid) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    Err(format!("{} {pid}", gettext("无法停止 miuni-daemon，PID")))
}

fn wait_for_pid(timeout: Duration) -> Option<u32> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Some(pid) = daemon_pid() {
            return Some(pid);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    None
}

fn is_appimage() -> bool {
    std::env::var_os("APPIMAGE").is_some() || std::env::var_os("APPDIR").is_some()
}

fn systemd_unit_installed() -> bool {
    let system_dirs = [
        "/usr/lib/systemd/user",
        "/usr/local/lib/systemd/user",
        "/etc/systemd/user",
    ];
    if system_dirs
        .iter()
        .any(|directory| Path::new(directory).join(SERVICE).is_file())
    {
        return true;
    }
    let config_home = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")));
    config_home.is_some_and(|home| home.join("systemd/user").join(SERVICE).is_file())
}

fn use_systemd() -> bool {
    if std::env::var_os("FLATPAK_ID").is_some() || !systemd_unit_installed() {
        return false;
    }
    run_command(
        "systemctl",
        &["--user", "show-environment"],
        COMMAND_TIMEOUT,
    )
    .is_some_and(|output| output.success)
}

fn import_systemd_environment() {
    for key in [
        "WAYLAND_DISPLAY",
        "XDG_RUNTIME_DIR",
        "XDG_CURRENT_DESKTOP",
        "XDG_SESSION_TYPE",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
    ] {
        if let Some(value) = std::env::var_os(key) {
            let value = value.to_string_lossy();
            let _ = run_command(
                "systemctl",
                &["--user", "set-environment", &format!("{key}={value}")],
                COMMAND_TIMEOUT,
            );
        }
    }
}

fn autostart_path() -> Option<PathBuf> {
    let config_home = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|value| !value.is_empty())
                .map(|home| PathBuf::from(home).join(".config"))
        })?;
    Some(config_home.join("autostart").join(AUTOSTART_FILE))
}

fn write_autostart(binary: &Path) -> Result<(), String> {
    let Some(path) = autostart_path() else {
        return Ok(());
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| format!("{}: {error}", parent.display()))?;
    }
    fs::write(&path, autostart_contents(binary))
        .map_err(|error| format!("{}: {error}", path.display()))
}

fn remove_autostart() {
    if let Some(path) = autostart_path() {
        let _ = fs::remove_file(path);
    }
}

fn autostart_contents(binary: &Path) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Miuni Input Method\n\
         Name[zh]=Miuni 输入法\n\
         Comment=Miuni input method daemon\n\
         Exec={}\n\
         Terminal=false\n\
         NoDisplay=true\n\
         X-GNOME-Autostart-enabled=true\n",
        quote_desktop_exec(&binary.to_string_lossy())
    )
}

fn quote_desktop_exec(value: &str) -> String {
    let escaped = value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('`', "\\`")
        .replace('$', "\\$");
    format!("\"{escaped}\"")
}

struct CommandOutput {
    success: bool,
}

fn run_command(program: &str, args: &[&str], timeout: Duration) -> Option<CommandOutput> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    let started = Instant::now();
    loop {
        match child.try_wait().ok()? {
            Some(status) => {
                let mut stdout = Vec::new();
                let mut stderr = Vec::new();
                if let Some(mut pipe) = child.stdout.take() {
                    let _ = pipe.read_to_end(&mut stdout);
                }
                if let Some(mut pipe) = child.stderr.take() {
                    let _ = pipe.read_to_end(&mut stderr);
                }
                let _ = stdout;
                let _ = stderr;
                return Some(CommandOutput {
                    success: status.success(),
                });
            }
            None if started.elapsed() > timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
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

    #[test]
    fn autostart_entry_executes_the_daemon() {
        let entry = autostart_contents(Path::new("/usr/bin/miuni-daemon"));
        assert!(entry.contains("Exec=\"/usr/bin/miuni-daemon\""));
        assert!(entry.contains("NoDisplay=true"));
        assert!(entry.contains("X-GNOME-Autostart-enabled=true"));
    }

    #[test]
    fn autostart_quoting_handles_spaces_and_dollars() {
        assert_eq!(
            quote_desktop_exec("/opt/Miuni IME/$bin"),
            "\"/opt/Miuni IME/\\$bin\""
        );
    }
}

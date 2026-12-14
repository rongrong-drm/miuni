//! Human-readable diagnostics for the overview page.
//!
//! Environment and filesystem reads only; no GTK.

use std::path::Path;
use std::time::SystemTime;

use chrono::format::Locale;
use chrono::{DateTime, Local};

/// Session facts collected from the environment.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionInfo {
    pub session_type: String,
    pub wayland: bool,
    /// niri exports `NIRI_SOCKET` for its IPC socket.
    pub niri: bool,
    pub wayland_display: String,
}

pub fn session_info() -> SessionInfo {
    let session_type = std::env::var("XDG_SESSION_TYPE").unwrap_or_default();
    let wayland_display = std::env::var("WAYLAND_DISPLAY").unwrap_or_default();
    let niri = std::env::var_os("NIRI_SOCKET").is_some_and(|value| !value.is_empty());
    SessionInfo {
        wayland: session_type.eq_ignore_ascii_case("wayland") || !wayland_display.is_empty(),
        session_type,
        niri,
        wayland_display,
    }
}

/// Compositor protocol support, filled in by `platform::wayland`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProtocolSupport {
    pub input_method_v2: bool,
    pub text_input_v3: bool,
    pub virtual_keyboard_v1: bool,
    pub layer_shell: bool,
    pub error: Option<String>,
}

/// Configuration file modification time, localized with the user's locale.
pub fn config_timestamp(path: &Path) -> Option<String> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(format_timestamp(modified))
}

pub fn format_timestamp(time: SystemTime) -> String {
    let datetime: DateTime<Local> = time.into();
    datetime
        .format_localized("%c", current_locale())
        .to_string()
}

fn current_locale() -> Locale {
    let value = std::env::var("LC_TIME")
        .or_else(|_| std::env::var("LC_ALL"))
        .or_else(|_| std::env::var("LANG"))
        .unwrap_or_default()
        .to_ascii_lowercase();
    if value.starts_with("zh") {
        Locale::zh_CN
    } else if value.starts_with("ja") {
        Locale::ja_JP
    } else if value.starts_with("de") {
        Locale::de_DE
    } else if value.starts_with("fr") {
        Locale::fr_FR
    } else {
        Locale::en_US
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_a_timestamp_without_panicking() {
        let text = format_timestamp(SystemTime::UNIX_EPOCH);
        assert!(!text.is_empty());
    }

    #[test]
    fn session_info_reads_environment_without_display() {
        let info = session_info();
        assert!(
            !info.wayland || !info.wayland_display.is_empty() || info.session_type == "wayland"
        );
    }
}

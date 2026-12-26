//! Automatic Steam launch-option setup for XIM games.
//!
//! Wine/Proton games keep one focused XIM input context for the whole game
//! window, so inheriting `XMODIFIERS=@im=miuni` makes every key press open the
//! candidate popup outside text fields.  For newly installed Steam games we
//! prepend `XMODIFIERS=@im=none` to the game's launch options, while keeping
//! every other launch option intact.  Games already present when Miuni is
//! first installed/started are configured once as well.
//!
//! Steam owns `localconfig.vdf` while it is running and rewrites it on exit,
//! so files are only edited when the Steam process for that root is not
//! running.  A small state file records which `(library root, account, app)`
//! entries were already handled; removing the generated launch option by hand
//! is therefore respected and not undone on the next scan.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

const XIM_DISABLED_ENV: &str = "XMODIFIERS=@im=none";
const STATE_FILE_NAME: &str = "steam-auto-config.state";
const SYNC_INTERVAL: Duration = Duration::from_secs(30);
const POLL_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Clone, Debug)]
struct InstalledApp {
    appid: String,
}

#[derive(Debug, Default)]
struct SyncSummary {
    configured_apps: usize,
    changed_files: usize,
}

/// Start the background watcher used by the daemon.
pub fn spawn_watcher(verbose: bool) {
    let _ = thread::Builder::new()
        .name("miuni-steam-auto".to_owned())
        .spawn(move || run_watcher(verbose));
}

fn run_watcher(verbose: bool) {
    let state_path = default_state_path();
    let mut was_running = false;
    let mut last_sync: Option<Instant> = None;
    loop {
        let roots = steam_roots();
        let running = roots.iter().any(|root| steam_running(root));
        let now = Instant::now();
        let due = last_sync.is_none_or(|time| now.duration_since(time) >= SYNC_INTERVAL);
        if !running && (!was_running || due) {
            match sync_all_roots(&roots, &state_path) {
                Ok(summary) => {
                    if summary.configured_apps > 0 || verbose {
                        if summary.configured_apps > 0 {
                            println!(
                                "steam: disabled XIM launch option for {} new game(s) ({} config file(s) updated)",
                                summary.configured_apps, summary.changed_files
                            );
                        } else if verbose {
                            println!("steam: no new games to configure");
                        }
                    }
                }
                Err(error) if verbose => eprintln!("steam: auto-config scan failed: {error}"),
                Err(_) => {}
            }
            last_sync = Some(now);
        }
        was_running = running;
        thread::sleep(POLL_INTERVAL);
    }
}

fn sync_all_roots(roots: &[PathBuf], state_path: &Path) -> Result<SyncSummary, io::Error> {
    let mut state = load_state(state_path);
    let original_state = state.clone();
    let mut summary = SyncSummary::default();

    for root in roots {
        if steam_running(root) {
            continue;
        }
        if !root.join("steamapps").is_dir() {
            // Keep state untouched when Steam has not created its library yet.
            continue;
        }
        let installed = installed_apps(root);
        let installed_ids: HashSet<String> =
            installed.iter().map(|app| app.appid.clone()).collect();
        let root_key = root.to_string_lossy().into_owned();
        let userdata = root.join("userdata");
        let Ok(entries) = fs::read_dir(&userdata) else {
            continue;
        };
        for entry in entries.flatten() {
            let Some(account) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let config_path = entry.path().join("config/localconfig.vdf");
            if !config_path.is_file() {
                continue;
            }
            let previous: HashSet<String> = state
                .iter()
                .filter(|(r, a, _)| r == &root_key && a == &account)
                .map(|(_, _, id)| id.clone())
                .collect();
            let candidates: Vec<&InstalledApp> = installed
                .iter()
                .filter(|app| !previous.contains(&app.appid))
                .collect();
            if !candidates.is_empty() {
                match fs::read_to_string(&config_path) {
                    Ok(text) => {
                        let appids: Vec<String> =
                            candidates.iter().map(|app| app.appid.clone()).collect();
                        match configure_localconfig(&text, &appids) {
                            Ok((updated, configured)) => {
                                summary.configured_apps += configured;
                                if updated != text {
                                    if let Err(error) = write_atomic(&config_path, &updated) {
                                        eprintln!(
                                            "steam: cannot update {}: {error}",
                                            config_path.display()
                                        );
                                        continue;
                                    }
                                    summary.changed_files += 1;
                                }
                            }
                            Err(error) => {
                                eprintln!("steam: cannot parse {}: {error}", config_path.display());
                                continue;
                            }
                        }
                    }
                    Err(error) => {
                        eprintln!("steam: cannot read {}: {error}", config_path.display());
                        continue;
                    }
                }
            }
            // Track the current installed set for this account.  Removed
            // games leave the state so a later reinstall is configured again.
            state.retain(|(r, a, id)| {
                !(r == &root_key && a == &account)
                    || (installed_ids.contains(id) && previous.contains(id))
            });
            for appid in &installed_ids {
                state.insert((root_key.clone(), account.clone(), appid.clone()));
            }
        }
    }

    if state != original_state {
        if let Err(error) = save_state(state_path, &state) {
            eprintln!("steam: cannot save {}: {error}", state_path.display());
        }
    }
    Ok(summary)
}

fn configure_localconfig(text: &str, appids: &[String]) -> Result<(String, usize), String> {
    if appids.is_empty() {
        return Ok((text.to_owned(), 0));
    }
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut pos = 0;
    let nodes = parse_vdf_nodes(&lines, &mut pos)?;
    let root = nodes
        .iter()
        .find(|node| node.key == "UserLocalConfigStore")
        .ok_or_else(|| "missing UserLocalConfigStore".to_owned())?;
    let software = find_child(root, "Software").ok_or("missing Software")?;
    let valve = find_child(software, "Valve").ok_or("missing Valve")?;
    let steam = find_child(valve, "Steam").ok_or("missing Steam")?;
    let apps = find_child(steam, "apps").ok_or("missing Steam apps")?;

    let mut replace: HashMap<usize, String> = HashMap::new();
    let mut insert_before: HashMap<usize, Vec<String>> = HashMap::new();
    let mut configured = 0usize;

    for appid in appids {
        let Some(app_node) = find_child(apps, appid) else {
            // Add a complete new app block before the closing brace of apps.
            let eol = line_ending(lines[apps.end_line]);
            let child_indent = "\t".repeat(apps.indent + 1);
            let value_indent = "\t".repeat(apps.indent + 2);
            let block = format!(
                "{child_indent}\"{appid}\"{eol}\
                 {child_indent}{{{eol}\
                 {value_indent}\"LaunchOptions\"\t\t\"{XIM_DISABLED_ENV} %command%\"{eol}\
                 {child_indent}}}{eol}"
            );
            insert_before.entry(apps.end_line).or_default().push(block);
            configured += 1;
            continue;
        };

        if let Some(options) = find_child(app_node, "LaunchOptions") {
            let Some(old_value) = options.value.as_deref() else {
                continue;
            };
            if old_value.contains("XMODIFIERS=") {
                // Existing user override (for example @im=fcitx or a manual
                // @im=none) is respected.
                continue;
            }
            let new_value = merge_launch_options(old_value);
            let old_line = lines[options.line];
            let indent_len = old_line.len() - old_line.trim_start_matches([' ', '\t']).len();
            let indent = &old_line[..indent_len];
            let eol = line_ending(old_line);
            replace.insert(
                options.line,
                format!(
                    "{indent}\"LaunchOptions\"\t\t\"{}\"{eol}",
                    escape_vdf(&new_value)
                ),
            );
            configured += 1;
        } else {
            let eol = line_ending(lines[app_node.end_line]);
            let indent = "\t".repeat(app_node.indent + 1);
            insert_before
                .entry(app_node.end_line)
                .or_default()
                .push(format!(
                    "{indent}\"LaunchOptions\"\t\t\"{XIM_DISABLED_ENV} %command%\"{eol}"
                ));
            configured += 1;
        }
    }

    if configured == 0 {
        return Ok((text.to_owned(), 0));
    }
    let mut out = String::with_capacity(text.len() + 256);
    for (index, line) in lines.iter().enumerate() {
        if let Some(extra) = insert_before.get(&index) {
            for inserted in extra {
                out.push_str(inserted);
            }
        }
        if let Some(replacement) = replace.get(&index) {
            out.push_str(replacement);
        } else {
            out.push_str(line);
        }
    }
    Ok((out, configured))
}

fn merge_launch_options(existing: &str) -> String {
    if existing.trim().is_empty() {
        format!("{XIM_DISABLED_ENV} %command%")
    } else if existing.contains("%command%") {
        format!("{XIM_DISABLED_ENV} {existing}")
    } else {
        format!("{XIM_DISABLED_ENV} %command% {existing}")
    }
}

fn line_ending(line: &str) -> &'static str {
    if line.ends_with("\r\n") { "\r\n" } else { "\n" }
}

#[derive(Debug)]
struct VdfNode {
    key: String,
    value: Option<String>,
    line: usize,
    end_line: usize,
    indent: usize,
    children: Vec<VdfNode>,
}

fn parse_vdf_nodes(lines: &[&str], pos: &mut usize) -> Result<Vec<VdfNode>, String> {
    let mut nodes = Vec::new();
    while *pos < lines.len() {
        let raw = strip_eol(lines[*pos]);
        let trimmed = raw.trim_start_matches([' ', '\t']);
        if trimmed.is_empty() || trimmed.starts_with("//") {
            *pos += 1;
            continue;
        }
        if trimmed.starts_with('}') {
            return Ok(nodes);
        }
        let indent = raw.len() - trimmed.len();
        let (key, rest) = parse_quoted(trimmed)?;
        let rest_trimmed = rest.trim_start();
        if rest_trimmed.starts_with('{') {
            let key_line = *pos;
            *pos += 1;
            let children = parse_vdf_nodes(lines, pos)?;
            if *pos >= lines.len() || !strip_eol(lines[*pos]).trim_start().starts_with('}') {
                return Err(format!("unclosed block {key:?}"));
            }
            let end_line = *pos;
            *pos += 1;
            nodes.push(VdfNode {
                key,
                value: None,
                line: key_line,
                end_line,
                indent,
                children,
            });
            continue;
        }
        if rest_trimmed.is_empty() {
            let next = *pos + 1;
            if next < lines.len() && strip_eol(lines[next]).trim_start().starts_with('{') {
                let key_line = *pos;
                *pos = next + 1;
                let children = parse_vdf_nodes(lines, pos)?;
                if *pos >= lines.len() || !strip_eol(lines[*pos]).trim_start().starts_with('}') {
                    return Err(format!("unclosed block {key:?}"));
                }
                let end_line = *pos;
                *pos += 1;
                nodes.push(VdfNode {
                    key,
                    value: None,
                    line: key_line,
                    end_line,
                    indent,
                    children,
                });
                continue;
            }
            return Err(format!("key {key:?} has no value"));
        }
        if rest_trimmed.starts_with('"') {
            let (value, _) = parse_quoted(rest_trimmed)?;
            let line = *pos;
            *pos += 1;
            nodes.push(VdfNode {
                key,
                value: Some(value),
                line,
                end_line: line,
                indent,
                children: Vec::new(),
            });
            continue;
        }
        return Err(format!("unexpected token near {key:?}"));
    }
    Ok(nodes)
}

fn parse_quoted(input: &str) -> Result<(String, &str), String> {
    let mut chars = input.char_indices();
    match chars.next() {
        Some((_, '"')) => {}
        _ => return Err("expected quoted string".to_owned()),
    }
    let mut out = String::new();
    let mut escaped = false;
    for (index, ch) in chars {
        if escaped {
            out.push(match ch {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                '\\' => '\\',
                '"' => '"',
                other => other,
            });
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            let rest_start = index + ch.len_utf8();
            return Ok((out, &input[rest_start..]));
        } else {
            out.push(ch);
        }
    }
    Err("unterminated quoted string".to_owned())
}

fn escape_vdf(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            other => out.push(other),
        }
    }
    out
}

fn strip_eol(line: &str) -> &str {
    line.trim_end_matches(['\r', '\n'])
}

fn find_child<'a>(node: &'a VdfNode, key: &str) -> Option<&'a VdfNode> {
    node.children.iter().find(|child| child.key == key)
}

fn find_value_in_tree(nodes: &[VdfNode], key: &str) -> Vec<String> {
    let mut out = Vec::new();
    for node in nodes {
        if node.key == key {
            if let Some(value) = &node.value {
                out.push(value.clone());
            }
        }
        out.extend(find_value_in_tree(&node.children, key));
    }
    out
}

fn parse_vdf_text(text: &str) -> Result<Vec<VdfNode>, String> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut pos = 0;
    parse_vdf_nodes(&lines, &mut pos)
}

fn installed_apps(root: &Path) -> Vec<InstalledApp> {
    let mut libraries = vec![root.join("steamapps")];
    if let Ok(text) = std::fs::read_to_string(root.join("steamapps/libraryfolders.vdf")) {
        if let Ok(nodes) = parse_vdf_text(&text) {
            for node in nodes {
                for path in find_value_in_tree(&node.children, "path") {
                    libraries.push(PathBuf::from(path).join("steamapps"));
                }
            }
        }
    }
    libraries.sort();
    libraries.dedup();
    let mut apps = Vec::new();
    for steamapps in &libraries {
        collect_apps_in_dir(steamapps, &mut apps);
    }
    apps
}

fn collect_apps_in_dir(steamapps: &Path, apps: &mut Vec<InstalledApp>) {
    let Ok(entries) = fs::read_dir(steamapps) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !name.starts_with("appmanifest_") || !name.ends_with(".acf") {
            continue;
        }
        let Ok(text) = fs::read_to_string(entry.path()) else {
            continue;
        };
        let Ok(nodes) = parse_vdf_text(&text) else {
            continue;
        };
        let Some(appstate) = nodes.iter().find(|node| node.key == "AppState") else {
            continue;
        };
        let get = |key: &str| {
            find_child(appstate, key)
                .and_then(|node| node.value.clone())
                .unwrap_or_default()
        };
        let appid = get("appid");
        let app_name = get("name");
        if appid.is_empty() || is_steam_tool(&app_name) {
            continue;
        }
        apps.push(InstalledApp { appid });
    }
}

fn is_steam_tool(name: &str) -> bool {
    let name = name.trim().to_ascii_lowercase();
    name.starts_with("proton")
        || name.starts_with("steam linux runtime")
        || name.starts_with("steamworks common redistributables")
        || name.starts_with("steamvr")
        || name.contains("steam runtime")
}

fn steam_roots() -> Vec<PathBuf> {
    if let Some(path) = std::env::var_os("MIUNI_STEAM_ROOT") {
        let path = PathBuf::from(path);
        if path.is_dir() {
            return vec![path];
        }
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let Some(home) = home else {
        return Vec::new();
    };
    let mut candidates = vec![
        home.join(".local/share/Steam"),
        home.join(".steam/steam"),
        home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
    ];
    if let Some(data_home) = std::env::var_os("XDG_DATA_HOME") {
        candidates.push(PathBuf::from(data_home).join("Steam"));
    }
    let mut roots = Vec::new();
    let mut seen = HashSet::new();
    for candidate in candidates {
        if !candidate.is_dir() {
            continue;
        }
        let canonical = candidate.canonicalize().unwrap_or(candidate);
        if seen.insert(canonical.clone()) {
            roots.push(canonical);
        }
    }
    roots
}

fn steam_running(root: &Path) -> bool {
    let pid_file = root.join(".steam/steam.pid");
    let Ok(pid) = fs::read_to_string(pid_file) else {
        return false;
    };
    let Ok(pid) = pid.trim().parse::<u32>() else {
        return false;
    };
    if pid == 0 {
        return false;
    }
    let comm = fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
    if comm.to_ascii_lowercase().contains("steam") {
        return true;
    }
    let cmdline = fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
    let cmdline = String::from_utf8_lossy(&cmdline);
    !cmdline.is_empty() && cmdline.to_ascii_lowercase().contains("steam")
}

fn default_state_path() -> PathBuf {
    if let Some(state_home) = std::env::var_os("XDG_STATE_HOME") {
        return PathBuf::from(state_home)
            .join("miuni")
            .join(STATE_FILE_NAME);
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home)
            .join(".local/state/miuni")
            .join(STATE_FILE_NAME);
    }
    PathBuf::from(STATE_FILE_NAME)
}

fn load_state(path: &Path) -> HashSet<(String, String, String)> {
    let Ok(text) = fs::read_to_string(path) else {
        return HashSet::new();
    };
    let mut out = HashSet::new();
    for line in text.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.splitn(3, '\t');
        let (Some(root), Some(account), Some(appid)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        out.insert((root.to_owned(), account.to_owned(), appid.to_owned()));
    }
    out
}

fn save_state(path: &Path, state: &HashSet<(String, String, String)>) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut lines: Vec<String> = state
        .iter()
        .map(|(root, account, appid)| format!("{root}\t{account}\t{appid}\n"))
        .collect();
    lines.sort();
    let mut body = String::from("# Miuni auto-configured Steam games: root\\taccount\\tappid\n");
    for line in lines {
        body.push_str(&line);
    }
    write_atomic(path, &body)
}

fn write_atomic(path: &Path, contents: &str) -> io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let permissions = fs::metadata(path).ok().map(|meta| meta.permissions());
    let mut temp = tempfile::Builder::new()
        .prefix(".miuni-steam-")
        .tempfile_in(parent)?;
    temp.write_all(contents.as_bytes())?;
    temp.flush()?;
    if let Some(permissions) = permissions {
        temp.as_file().set_permissions(permissions)?;
    }
    temp.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\"UserLocalConfigStore\"\n\
{\n\
\t\"Software\"\n\
\t{\n\
\t\t\"Valve\"\n\
\t\t{\n\
\t\t\t\"Steam\"\n\
\t\t\t{\n\
\t\t\t\t\"apps\"\n\
\t\t\t\t{\n\
\t\t\t\t\t\"100\"\n\
\t\t\t\t\t{\n\
\t\t\t\t\t\t\"LastPlayed\"\t\t\"1\"\n\
\t\t\t\t\t}\n\
\t\t\t\t}\n\
\t\t\t}\n\
\t\t}\n\
\t}\n\
}\n";

    #[test]
    fn adds_launch_options_to_existing_and_new_apps() {
        let appids = vec!["100".to_owned(), "200".to_owned()];
        let (updated, count) = configure_localconfig(SAMPLE, &appids).unwrap();
        assert_eq!(count, 2);
        assert!(updated.contains("\"100\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"LastPlayed\"\t\t\"1\"\n\t\t\t\t\t\t\"LaunchOptions\"\t\t\"XMODIFIERS=@im=none %command%\"\n\t\t\t\t\t}"));
        assert!(updated.contains("\"200\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"LaunchOptions\"\t\t\"XMODIFIERS=@im=none %command%\"\n\t\t\t\t\t}"));
        let (again, count) = configure_localconfig(&updated, &appids).unwrap();
        assert_eq!(count, 0);
        assert_eq!(again, updated);
    }

    #[test]
    fn preserves_existing_launch_options_and_user_xim_override() {
        let sample = SAMPLE.replace(
            "\t\t\t\t\t\t\"LastPlayed\"\t\t\"1\"\n",
            "\t\t\t\t\t\t\"LaunchOptions\"\t\t\"MANGOHUD=1 %command% -novid\"\n\
             \t\t\t\t\t\t\"LastPlayed\"\t\t\"1\"\n",
        );
        let (updated, count) = configure_localconfig(&sample, &["100".to_owned()]).unwrap();
        assert_eq!(count, 1);
        assert!(
            updated.contains(
                "\"LaunchOptions\"\t\t\"XMODIFIERS=@im=none MANGOHUD=1 %command% -novid\""
            )
        );

        let user_override = SAMPLE.replace(
            "\t\t\t\t\t\t\"LastPlayed\"\t\t\"1\"\n",
            "\t\t\t\t\t\t\"LaunchOptions\"\t\t\"XMODIFIERS=@im=fcitx %command%\"\n\
             \t\t\t\t\t\t\"LastPlayed\"\t\t\"1\"\n",
        );
        let (updated, count) = configure_localconfig(&user_override, &["100".to_owned()]).unwrap();
        assert_eq!(count, 0);
        assert_eq!(updated, user_override);
    }

    #[test]
    fn skips_steam_tools() {
        assert!(is_steam_tool("Proton Experimental"));
        assert!(is_steam_tool("Steam Linux Runtime 3.0 (sniper)"));
        assert!(is_steam_tool("Steamworks Common Redistributables"));
        assert!(!is_steam_tool("Cities: Skylines"));
        assert!(!is_steam_tool("Wallpaper Engine"));
    }

    #[test]
    fn sync_configures_existing_games_once_and_reinstalled_games_again() {
        let root = tempfile::tempdir().unwrap();
        let steamapps = root.path().join("steamapps");
        let account_config = root.path().join("userdata/42/config");
        fs::create_dir_all(&steamapps).unwrap();
        fs::create_dir_all(&account_config).unwrap();
        let manifest = steamapps.join("appmanifest_100.acf");
        fs::write(
            &manifest,
            "\"AppState\"\n{\n\t\"appid\"\t\t\"100\"\n\t\"name\"\t\t\"Game\"\n\t\"StateFlags\"\t\t\"4\"\n}\n",
        )
        .unwrap();
        let localconfig = account_config.join("localconfig.vdf");
        fs::write(&localconfig, SAMPLE).unwrap();
        let state_path = root.path().join("state/steam-auto-config.state");

        let summary = sync_all_roots(&[root.path().to_path_buf()], &state_path).unwrap();
        assert_eq!(summary.configured_apps, 1);
        let updated = fs::read_to_string(&localconfig).unwrap();
        assert!(updated.contains("\"LaunchOptions\"\t\t\"XMODIFIERS=@im=none %command%\""));

        // A user removing the generated option is respected.
        fs::write(&localconfig, SAMPLE).unwrap();
        let summary = sync_all_roots(&[root.path().to_path_buf()], &state_path).unwrap();
        assert_eq!(summary.configured_apps, 0);
        assert_eq!(fs::read_to_string(&localconfig).unwrap(), SAMPLE);

        // Uninstalling and later reinstalling the game makes it new again.
        fs::remove_file(&manifest).unwrap();
        sync_all_roots(&[root.path().to_path_buf()], &state_path).unwrap();
        fs::write(
            &manifest,
            "\"AppState\"\n{\n\t\"appid\"\t\t\"100\"\n\t\"name\"\t\t\"Game\"\n\t\"StateFlags\"\t\t\"4\"\n}\n",
        )
        .unwrap();
        let summary = sync_all_roots(&[root.path().to_path_buf()], &state_path).unwrap();
        assert_eq!(summary.configured_apps, 1);
        assert!(
            fs::read_to_string(&localconfig)
                .unwrap()
                .contains("XMODIFIERS=@im=none %command%")
        );
    }
}

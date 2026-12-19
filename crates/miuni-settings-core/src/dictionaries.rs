//! Personal-dictionary discovery for the settings UI.
//!
//! The daemon owns the dictionaries; this module only reads their on-disk
//! layout (`<root>/<name>/meta.toml` + `dict.tsv`). All functions are blocking
//! and must run off the GTK main thread.

use std::fs;
use std::path::{Path, PathBuf};

use miuni_dict::{Dictionary, UserDictStore};

/// One personal dictionary as shown in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DictInfo {
    pub name: String,
    pub language: String,
    pub priority: i32,
    pub enabled: bool,
    pub entry_count: usize,
    pub dir: PathBuf,
}

/// One `code<TAB>surface<TAB>weight` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub code: String,
    pub surface: String,
    pub weight: u64,
}

/// Resolve `[user_dict].dir`, falling back to the daemon's default location.
pub fn root(dir_setting: &str) -> PathBuf {
    let trimmed = dir_setting.trim();
    if trimmed.is_empty() {
        UserDictStore::default_root().unwrap_or_else(|| PathBuf::from("."))
    } else {
        expand_tilde(trimmed)
    }
}

pub fn expand_tilde(path: &str) -> PathBuf {
    if let Some(rest) = path.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    if path == "~" {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home);
        }
    }
    PathBuf::from(path)
}

/// Scan a dictionary root. Missing directories are an empty list, not an error.
pub fn scan(root: &Path) -> Result<Vec<DictInfo>, String> {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("{}: {error}", root.display())),
    };

    let mut dictionaries = Vec::new();
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let meta_path = dir.join("meta.toml");
        let Ok(text) = fs::read_to_string(&meta_path) else {
            continue;
        };
        let value: toml::Value = match text.parse() {
            Ok(value) => value,
            Err(_) => continue,
        };
        let fallback_name = dir
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let name = value
            .get("name")
            .and_then(toml::Value::as_str)
            .unwrap_or(&fallback_name)
            .to_owned();
        let language = value
            .get("language")
            .and_then(toml::Value::as_str)
            .unwrap_or("zh")
            .to_owned();
        let priority = value
            .get("priority")
            .and_then(toml::Value::as_integer)
            .and_then(|value| i32::try_from(value).ok())
            .unwrap_or(0);
        let enabled = value
            .get("enabled")
            .and_then(toml::Value::as_bool)
            .unwrap_or(true);
        let entry_count = count_entries(&dir.join("dict.tsv"));
        dictionaries.push(DictInfo {
            name,
            language,
            priority,
            enabled,
            entry_count,
            dir,
        });
    }
    dictionaries.sort_by(|left, right| {
        right
            .priority
            .cmp(&left.priority)
            .then_with(|| left.name.cmp(&right.name))
    });
    Ok(dictionaries)
}

fn count_entries(path: &Path) -> usize {
    let Ok(text) = fs::read_to_string(path) else {
        return 0;
    };
    text.lines().filter(|line| !line.trim().is_empty()).count()
}

/// Load every entry of one dictionary, preserving the file order.
pub fn load_entries(tsv: &Path) -> Result<Vec<Entry>, String> {
    let dictionary = Dictionary::load(tsv).map_err(|error| error.to_string())?;
    let mut entries = Vec::with_capacity(dictionary.len());
    for (code, candidates) in dictionary.iter() {
        for candidate in candidates {
            entries.push(Entry {
                code: code.to_owned(),
                surface: candidate.surface.to_owned(),
                weight: candidate.weight,
            });
        }
    }
    Ok(entries)
}

pub fn tsv_path(info: &DictInfo) -> PathBuf {
    info.dir.join("dict.tsv")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_dict(root: &Path, name: &str, language: &str, rows: &[(&str, &str, u64)]) {
        let dir = root.join(name);
        fs::create_dir_all(&dir).expect("mkdir");
        fs::write(
            dir.join("meta.toml"),
            format!("name = \"{name}\"\nlanguage = \"{language}\"\npriority = 3\nenabled = true\n"),
        )
        .expect("meta");
        let body: String = rows
            .iter()
            .map(|(code, surface, weight)| format!("{code}\t{surface}\t{weight}\n"))
            .collect();
        fs::write(dir.join("dict.tsv"), body).expect("tsv");
    }

    #[test]
    fn scans_metadata_and_counts_entries() {
        let dir = tempfile::tempdir().expect("tempdir");
        write_dict(
            dir.path(),
            "工作",
            "zh",
            &[("nihao", "你好", 10), ("shijie", "世界", 9)],
        );
        let dicts = scan(dir.path()).expect("scan");
        assert_eq!(dicts.len(), 1);
        assert_eq!(dicts[0].name, "工作");
        assert_eq!(dicts[0].language, "zh");
        assert_eq!(dicts[0].entry_count, 2);
        assert!(dicts[0].enabled);
    }

    #[test]
    fn missing_root_is_empty() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(scan(&dir.path().join("nope")).expect("scan").is_empty());
    }

    #[test]
    fn loads_tsv_entries() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("d.tsv");
        fs::write(&path, "nihao\t你好\t10\nnihao\t尼好\t5\n").expect("write");
        let entries = load_entries(&path).expect("load");
        assert_eq!(entries.len(), 2);
        assert!(entries.iter().any(|entry| entry.surface == "你好"));
    }

    #[test]
    fn tilde_expansion_uses_home() {
        let expanded = expand_tilde("~/miuni");
        assert!(expanded.is_absolute());
        assert!(expanded.ends_with("miuni"));
    }
}

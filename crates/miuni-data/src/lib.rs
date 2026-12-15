//! Locate dictionaries and fonts installed with Miuni at runtime.
//!
//! The data files are shipped in the distribution packages, not compiled into
//! the binaries. Installed packages place dictionaries in
//! `/usr/share/miuni/dicts` and fonts in `/usr/share/fonts/miuni`; source
//! checkouts keep them under `data/` and `data/fonts`.
//!
//! Lookup order:
//!
//! 1. `MIUNI_DATA_DIR` (dictionaries) / `MIUNI_FONT_DIR` (fonts)
//! 2. `$XDG_DATA_HOME` (default `~/.local/share`) for per-user installs
//! 3. `$XDG_DATA_DIRS` entries (default `/usr/local/share:/usr/share`) with
//!    Miuni-specific and standard font subdirectories
//! 4. the standard system paths used by installed packages
//! 5. a `data/` directory in the current working directory, its ancestors, or
//!    the executable's ancestors (for `cargo run`, tests and portable trees)

use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};

pub const ENV_DATA_DIR: &str = "MIUNI_DATA_DIR";
pub const ENV_FONT_DIR: &str = "MIUNI_FONT_DIR";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataKind {
    Dictionary,
    Font,
}

impl DataKind {
    fn label(self) -> &'static str {
        match self {
            Self::Dictionary => "dictionary",
            Self::Font => "font",
        }
    }

    fn env(self) -> &'static str {
        match self {
            Self::Dictionary => ENV_DATA_DIR,
            Self::Font => ENV_FONT_DIR,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataError {
    pub kind: DataKind,
    pub file_name: String,
    pub searched: Vec<PathBuf>,
}

impl fmt::Display for DataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} {:?} not found; install the Miuni data files or set {} (searched: ",
            self.kind.label(),
            self.file_name,
            self.kind.env()
        )?;
        for (index, dir) in self.searched.iter().enumerate() {
            if index > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{}", dir.display())?;
        }
        f.write_str(")")
    }
}

impl std::error::Error for DataError {}

/// Find a packaged dictionary TSV by file name.
pub fn dictionary_path(file_name: &str) -> Result<PathBuf, DataError> {
    find(file_name, DataKind::Dictionary)
}

/// Find a packaged candidate font by file name.
pub fn font_path(file_name: &str) -> Result<PathBuf, DataError> {
    find(file_name, DataKind::Font)
}

/// Directories searched for packaged dictionaries, in priority order.
pub fn dictionary_search_dirs() -> Vec<PathBuf> {
    search_dirs(DataKind::Dictionary)
}

/// Directories searched for packaged fonts, in priority order.
pub fn font_search_dirs() -> Vec<PathBuf> {
    search_dirs(DataKind::Font)
}

fn find(file_name: &str, kind: DataKind) -> Result<PathBuf, DataError> {
    let searched = search_dirs(kind);
    for dir in &searched {
        let candidate = dir.join(file_name);
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    Err(DataError {
        kind,
        file_name: file_name.to_owned(),
        searched,
    })
}

fn search_dirs(kind: DataKind) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |path: PathBuf| {
        if seen.insert(path.clone()) {
            dirs.push(path);
        }
    };

    if let Some(root) = non_empty_env(ENV_DATA_DIR) {
        match kind {
            DataKind::Dictionary => {
                push(root.clone());
                push(root.join("dicts"));
                push(root.join("data"));
            }
            DataKind::Font => {
                push(root.join("fonts"));
                push(root.join("data").join("fonts"));
                push(root);
            }
        }
    }
    if let Some(root) = non_empty_env(ENV_FONT_DIR) {
        match kind {
            DataKind::Font => push(root),
            DataKind::Dictionary => {}
        }
    }

    let mut data_dirs = Vec::new();
    let user_data = non_empty_env("XDG_DATA_HOME").or_else(|| {
        std::env::var_os("HOME")
            .filter(|value| !value.is_empty())
            .map(|home| PathBuf::from(home).join(".local").join("share"))
    });
    if let Some(user_data) = user_data {
        data_dirs.push(user_data);
    }
    data_dirs.extend(
        non_empty_env("XDG_DATA_DIRS")
            .map(|value| std::env::split_paths(&value).collect::<Vec<_>>())
            .filter(|entries| !entries.is_empty())
            .unwrap_or_else(|| {
                vec![
                    PathBuf::from("/usr/local/share"),
                    PathBuf::from("/usr/share"),
                ]
            }),
    );
    for prefix in data_dirs {
        match kind {
            DataKind::Dictionary => {
                push(prefix.join("miuni").join("dicts"));
                push(prefix.join("miuni").join("data"));
                push(prefix.join("miuni"));
            }
            DataKind::Font => {
                push(prefix.join("fonts").join("miuni"));
                push(prefix.join("miuni").join("fonts"));
                push(prefix.join("miuni").join("data").join("fonts"));
                push(prefix.join("miuni"));
            }
        }
    }

    match kind {
        DataKind::Dictionary => {
            push(PathBuf::from("/usr/local/share/miuni/dicts"));
            push(PathBuf::from("/usr/share/miuni/dicts"));
            push(PathBuf::from("/usr/local/share/miuni/data"));
            push(PathBuf::from("/usr/share/miuni/data"));
        }
        DataKind::Font => {
            push(PathBuf::from("/usr/local/share/fonts/miuni"));
            push(PathBuf::from("/usr/share/fonts/miuni"));
            push(PathBuf::from("/usr/local/share/miuni/fonts"));
            push(PathBuf::from("/usr/share/miuni/fonts"));
            push(PathBuf::from("/usr/share/miuni/data/fonts"));
        }
    }

    // Source checkouts and `cargo run` / `cargo test`: look for data/ next to
    // the working directory or the executable, never in the build output.
    if let Ok(cwd) = std::env::current_dir() {
        let mut ancestors = cwd.ancestors().collect::<Vec<_>>();
        ancestors.reverse();
        for ancestor in ancestors {
            add_source_data_dirs(&mut push, ancestor, kind);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        // Prefer the closest project root above target/... over unrelated
        // ancestors; push in nearest-first order.
        for ancestor in exe.ancestors().skip(1) {
            add_source_data_dirs(&mut push, ancestor, kind);
        }
    }

    dirs
}

fn add_source_data_dirs(push: &mut impl FnMut(PathBuf), ancestor: &Path, kind: DataKind) {
    let data = ancestor.join("data");
    if !data.is_dir() {
        return;
    }
    match kind {
        DataKind::Dictionary => push(data),
        DataKind::Font => {
            push(data.join("fonts"));
            push(data);
        }
    }
}

fn non_empty_env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_repository_dictionaries_and_fonts() {
        let dictionary = dictionary_path("zh-pinyin.tsv").expect("repo dictionary");
        assert!(dictionary.is_file());
        assert!(dictionary.ends_with("data/zh-pinyin.tsv"));

        let font = font_path("MiSans-Medium.ttf").expect("repo font");
        assert!(font.is_file());
        assert!(font.ends_with("data/fonts/MiSans-Medium.ttf"));
    }

    #[test]
    fn missing_file_reports_searched_directories() {
        let error = dictionary_path("does-not-exist.tsv").expect_err("missing file");
        assert_eq!(error.kind, DataKind::Dictionary);
        assert_eq!(error.file_name, "does-not-exist.tsv");
        assert!(!error.searched.is_empty());
        let message = error.to_string();
        assert!(message.contains("MIUNI_DATA_DIR"));
        assert!(message.contains("does-not-exist.tsv"));
    }
}

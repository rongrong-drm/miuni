//! Multiple named personal dictionaries.
//!
//! Layout under one root:
//!
//! ```text
//! ~/.local/share/miuni/dicts/
//!   personal/
//!     meta.toml   # name, language, priority, enabled
//!     dict.tsv    # code<TAB>surface<TAB>weight
//!   工作/
//!     meta.toml
//!     dict.tsv
//! ```
//!
//! Every dictionary has its own directory and can be created, imported,
//! renamed or removed independently. The daemon merges them by language and
//! boosts their weights above the system dictionaries.

use std::fmt;
use std::path::{Path, PathBuf};

use crate::Dictionary;
use crate::import::{ImportFilter, ImportFormat, import_file};

/// Personal entries should outrank bundled and imported system entries.
pub const USER_WEIGHT_BOOST: u64 = 1_000_000;
/// Weight used by "move to first".
pub const USER_TOP_WEIGHT: u64 = 1_000_000_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserDictMeta {
    pub name: String,
    pub language: String,
    pub priority: i32,
    pub enabled: bool,
}

#[derive(Clone, Debug)]
pub struct UserDict {
    pub meta: UserDictMeta,
    pub dir: PathBuf,
    pub dictionary: Dictionary,
}

impl UserDict {
    pub fn tsv_path(&self) -> PathBuf {
        self.dir.join("dict.tsv")
    }

    pub fn meta_path(&self) -> PathBuf {
        self.dir.join("meta.toml")
    }
}

#[derive(Debug)]
pub enum UserDictError {
    Io(String),
    NotFound(String),
    DuplicateName(String),
    Meta(String),
}

impl fmt::Display for UserDictError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(message) => f.write_str(message),
            Self::NotFound(name) => write!(f, "no personal dictionary named {name:?}"),
            Self::DuplicateName(name) => {
                write!(f, "a personal dictionary named {name:?} already exists")
            }
            Self::Meta(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for UserDictError {}

/// All personal dictionaries under one root directory.
#[derive(Clone, Debug, Default)]
pub struct UserDictStore {
    root: PathBuf,
    dictionaries: Vec<UserDict>,
    warnings: Vec<String>,
}

impl UserDictStore {
    /// Default root: `$MIUNI_USER_DICT_DIR`, else
    /// `$XDG_DATA_HOME/miuni/dicts`, else `~/.local/share/miuni/dicts`.
    pub fn default_root() -> Option<PathBuf> {
        if let Some(path) = std::env::var_os("MIUNI_USER_DICT_DIR").filter(|path| !path.is_empty())
        {
            return Some(PathBuf::from(path));
        }
        let base = std::env::var_os("XDG_DATA_HOME")
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .filter(|path| !path.is_empty())
                    .map(|home| PathBuf::from(home).join(".local").join("share"))
            });
        base.map(|base| base.join("miuni").join("dicts"))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub fn list(&self) -> &[UserDict] {
        &self.dictionaries
    }

    pub fn is_empty(&self) -> bool {
        self.dictionaries.is_empty()
    }

    pub fn load(root: impl AsRef<Path>) -> Self {
        let root = root.as_ref().to_path_buf();
        let mut store = Self {
            root: root.clone(),
            dictionaries: Vec::new(),
            warnings: Vec::new(),
        };
        let entries = match std::fs::read_dir(&root) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return store,
            Err(error) => {
                store
                    .warnings
                    .push(format!("cannot read {}: {error}", root.display()));
                return store;
            }
        };

        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            match load_one(&path) {
                Ok(dictionary) => {
                    if !dictionary.meta.enabled {
                        continue;
                    }
                    if store
                        .dictionaries
                        .iter()
                        .any(|current| current.meta.name == dictionary.meta.name)
                    {
                        store.warnings.push(format!(
                            "duplicate personal dictionary name {:?} in {}",
                            dictionary.meta.name,
                            path.display()
                        ));
                        continue;
                    }
                    store.dictionaries.push(dictionary);
                }
                Err(message) => store.warnings.push(message),
            }
        }
        store.dictionaries.sort_by(|a, b| {
            a.meta
                .priority
                .cmp(&b.meta.priority)
                .then_with(|| a.meta.name.cmp(&b.meta.name))
        });
        store
    }

    /// Create a named dictionary, or return the existing index.
    pub fn ensure(&mut self, name: &str, language: &str) -> Result<usize, UserDictError> {
        if let Some(index) = self.index_of(name) {
            return Ok(index);
        }
        self.create(name, language)
    }

    pub fn create(&mut self, name: &str, language: &str) -> Result<usize, UserDictError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(UserDictError::Meta("dictionary name is empty".to_owned()));
        }
        if self.index_of(name).is_some() {
            return Err(UserDictError::DuplicateName(name.to_owned()));
        }
        std::fs::create_dir_all(&self.root)
            .map_err(|error| UserDictError::Io(format!("{}: {error}", self.root.display())))?;

        let base = slugify(name);
        let mut dir = self.root.join(&base);
        let mut suffix = 2;
        while dir.exists() {
            dir = self.root.join(format!("{base}-{suffix}"));
            suffix += 1;
        }
        std::fs::create_dir_all(&dir)
            .map_err(|error| UserDictError::Io(format!("{}: {error}", dir.display())))?;

        let dictionary = UserDict {
            meta: UserDictMeta {
                name: name.to_owned(),
                language: language.to_owned(),
                priority: 0,
                enabled: true,
            },
            dir,
            dictionary: Dictionary::new(),
        };
        self.dictionaries.push(dictionary);
        let index = self.dictionaries.len() - 1;
        self.write_meta(index)?;
        self.write_dictionary(index)?;
        self.sort();
        Ok(self.index_of(name).unwrap_or(index))
    }

    pub fn import(
        &mut self,
        name: &str,
        language: &str,
        source: impl AsRef<Path>,
        format: ImportFormat,
        filter: ImportFilter,
    ) -> Result<usize, UserDictError> {
        let (dictionary, _) = import_file(source, format, filter)
            .map_err(|error| UserDictError::Io(error.to_string()))?;
        let index = self.ensure(name, language)?;
        self.dictionaries[index].dictionary.merge(dictionary);
        self.write_dictionary(index)?;
        Ok(index)
    }

    pub fn add(
        &mut self,
        name: &str,
        code: &str,
        surface: &str,
        weight: u64,
    ) -> Result<(), UserDictError> {
        let index = self
            .index_of(name)
            .ok_or_else(|| UserDictError::NotFound(name.to_owned()))?;
        self.dictionaries[index]
            .dictionary
            .insert(code, surface, weight);
        self.write_dictionary(index)
    }

    pub fn rename(&mut self, old: &str, new: &str) -> Result<(), UserDictError> {
        let new = new.trim();
        if new.is_empty() {
            return Err(UserDictError::Meta("dictionary name is empty".to_owned()));
        }
        if self
            .index_of(new)
            .is_some_and(|index| self.dictionaries[index].meta.name != old)
        {
            return Err(UserDictError::DuplicateName(new.to_owned()));
        }
        let index = self
            .index_of(old)
            .ok_or_else(|| UserDictError::NotFound(old.to_owned()))?;
        self.dictionaries[index].meta.name = new.to_owned();
        self.write_meta(index)?;
        self.sort();
        Ok(())
    }

    pub fn remove(&mut self, name: &str) -> Result<(), UserDictError> {
        let index = self
            .index_of(name)
            .ok_or_else(|| UserDictError::NotFound(name.to_owned()))?;
        let dictionary = self.dictionaries.remove(index);
        std::fs::remove_dir_all(&dictionary.dir)
            .map_err(|error| UserDictError::Io(format!("{}: {error}", dictionary.dir.display())))
    }

    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.dictionaries
            .iter()
            .position(|dictionary| dictionary.meta.name == name)
    }

    pub fn contains_surface(&self, surface: &str) -> bool {
        self.dictionaries
            .iter()
            .any(|dictionary| dictionary.dictionary.exact_surface(surface))
    }

    /// Remove a surface from one named dictionary.
    pub fn remove_surface_in(&mut self, name: &str, surface: &str) -> Result<usize, UserDictError> {
        let index = self
            .index_of(name)
            .ok_or_else(|| UserDictError::NotFound(name.to_owned()))?;
        let removed = self.dictionaries[index].dictionary.remove_surface(surface);
        if removed > 0 {
            self.write_dictionary(index)?;
        }
        Ok(removed)
    }

    /// Remove a surface from every personal dictionary. Returns rows removed.
    pub fn remove_surface(&mut self, surface: &str) -> usize {
        let mut removed = 0;
        for index in 0..self.dictionaries.len() {
            let count = self.dictionaries[index].dictionary.remove_surface(surface);
            if count > 0 {
                removed += count;
                let _ = self.write_dictionary(index);
            }
        }
        removed
    }

    /// Put `surface` under `code` in the named dictionary with top weight.
    pub fn promote(
        &mut self,
        name: &str,
        language: &str,
        code: &str,
        surface: &str,
    ) -> Result<(), UserDictError> {
        let index = self.ensure(name, language)?;
        if self.dictionaries[index].meta.language != language
            && self.dictionaries[index].meta.language != "any"
        {
            return Err(UserDictError::Meta(format!(
                "personal dictionary {name:?} is for {}, not {language}",
                self.dictionaries[index].meta.language
            )));
        }
        self.dictionaries[index]
            .dictionary
            .insert(code, surface, USER_TOP_WEIGHT);
        self.write_dictionary(index)
    }

    /// Merge every enabled dictionary of `language` (or `any`), boosted above
    /// the system dictionaries. Later priorities override earlier ones.
    pub fn merged_for_language(&self, language: &str) -> Dictionary {
        let mut merged = Dictionary::new();
        for dictionary in &self.dictionaries {
            if dictionary.meta.language != language && dictionary.meta.language != "any" {
                continue;
            }
            let mut copy = dictionary.dictionary.clone();
            copy.boost_weights(USER_WEIGHT_BOOST);
            merged.merge_override(copy);
        }
        merged
    }

    /// Paths worth watching for hot reload.
    pub fn watch_paths(&self) -> Vec<PathBuf> {
        if self.root.as_os_str().is_empty() {
            return Vec::new();
        }
        let mut paths = vec![self.root.clone()];
        for dictionary in &self.dictionaries {
            paths.push(dictionary.tsv_path());
            paths.push(dictionary.meta_path());
        }
        paths
    }

    fn sort(&mut self) {
        self.dictionaries.sort_by(|a, b| {
            a.meta
                .priority
                .cmp(&b.meta.priority)
                .then_with(|| a.meta.name.cmp(&b.meta.name))
        });
    }

    fn write_meta(&self, index: usize) -> Result<(), UserDictError> {
        let dictionary = &self.dictionaries[index];
        let text = format!(
            "name = {}\nlanguage = {}\npriority = {}\nenabled = {}\n",
            toml_string(&dictionary.meta.name),
            toml_string(&dictionary.meta.language),
            dictionary.meta.priority,
            dictionary.meta.enabled
        );
        std::fs::write(dictionary.meta_path(), text).map_err(|error| {
            UserDictError::Io(format!("{}: {error}", dictionary.meta_path().display()))
        })
    }

    fn write_dictionary(&self, index: usize) -> Result<(), UserDictError> {
        let dictionary = &self.dictionaries[index];
        std::fs::create_dir_all(&dictionary.dir)
            .map_err(|error| UserDictError::Io(format!("{}: {error}", dictionary.dir.display())))?;
        let path = dictionary.tsv_path();
        let temp = path.with_extension("tsv.tmp");
        let text = format!(
            "# Miuni personal dictionary: {}\n# code<TAB>surface<TAB>weight\n{}",
            dictionary.meta.name,
            dictionary.dictionary.to_tsv()
        );
        std::fs::write(&temp, text)
            .map_err(|error| UserDictError::Io(format!("{}: {error}", temp.display())))?;
        std::fs::rename(&temp, &path)
            .map_err(|error| UserDictError::Io(format!("{}: {error}", path.display())))
    }
}

fn load_one(dir: &Path) -> Result<UserDict, String> {
    let meta_path = dir.join("meta.toml");
    let mut meta = UserDictMeta {
        name: dir
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("personal")
            .to_owned(),
        language: "zh".to_owned(),
        priority: 0,
        enabled: true,
    };
    if meta_path.exists() {
        let text = std::fs::read_to_string(&meta_path)
            .map_err(|error| format!("{}: {error}", meta_path.display()))?;
        let value: toml::Value = text
            .parse()
            .map_err(|error| format!("{}: {error}", meta_path.display()))?;
        if let Some(name) = value.get("name").and_then(|value| value.as_str()) {
            meta.name = name.to_owned();
        }
        if let Some(language) = value.get("language").and_then(|value| value.as_str()) {
            meta.language = language.to_owned();
        }
        if let Some(priority) = value.get("priority").and_then(|value| value.as_integer()) {
            meta.priority = priority as i32;
        }
        if let Some(enabled) = value.get("enabled").and_then(|value| value.as_bool()) {
            meta.enabled = enabled;
        }
    }

    let tsv_path = dir.join("dict.tsv");
    let dictionary =
        Dictionary::load(&tsv_path).map_err(|error| format!("{}: {error}", tsv_path.display()))?;
    Ok(UserDict {
        meta,
        dir: dir.to_path_buf(),
        dictionary,
    })
}

fn slugify(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch);
        } else if ch.is_whitespace() {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "dict".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn toml_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, UserDictStore) {
        let directory = tempfile::tempdir().expect("tempdir");
        let store = UserDictStore::load(directory.path());
        (directory, store)
    }

    #[test]
    fn create_add_list_and_reload() {
        let (directory, mut store) = store();
        store.ensure("工作", "zh").expect("create");
        store.add("工作", "nihao", "你好", 10).expect("add");
        store.add("工作", "shijie", "世界", 5).expect("add");

        assert_eq!(store.list().len(), 1);
        assert_eq!(store.list()[0].meta.name, "工作");
        assert_eq!(store.list()[0].dictionary.len(), 2);

        let reloaded = UserDictStore::load(directory.path());
        assert_eq!(reloaded.list().len(), 1);
        assert_eq!(
            reloaded.list()[0]
                .dictionary
                .exact("nihao")
                .first()
                .unwrap()
                .surface,
            "你好"
        );
    }

    #[test]
    fn multiple_dictionaries_and_languages() {
        let (_directory, mut store) = store();
        store.ensure("personal", "zh").expect("create");
        store.ensure("日本語", "ja").expect("create");
        store.add("personal", "nihao", "你好", 1).expect("add");
        store.add("日本語", "かに", "蟹", 1).expect("add");

        assert_eq!(store.merged_for_language("zh").len(), 1);
        assert_eq!(store.merged_for_language("ja").len(), 1);
        assert_eq!(
            store
                .merged_for_language("ja")
                .exact("かに")
                .first()
                .unwrap()
                .surface,
            "蟹"
        );
    }

    #[test]
    fn promote_and_delete_by_surface() {
        let (_directory, mut store) = store();
        store.ensure("personal", "zh").expect("create");
        store.add("personal", "nihao", "你好", 1).expect("add");
        store
            .promote("personal", "zh", "nihao", "你好")
            .expect("promote");
        assert_eq!(
            store
                .merged_for_language("zh")
                .exact("nihao")
                .first()
                .unwrap()
                .weight,
            USER_TOP_WEIGHT + USER_WEIGHT_BOOST
        );

        assert_eq!(store.remove_surface("你好"), 1);
        assert!(!store.contains_surface("你好"));
    }

    #[test]
    fn rename_and_remove_dictionary() {
        let (_directory, mut store) = store();
        store.ensure("old", "zh").expect("create");
        store.rename("old", "新名字").expect("rename");
        assert_eq!(store.list()[0].meta.name, "新名字");
        store.remove("新名字").expect("remove");
        assert!(store.list().is_empty());
    }

    #[test]
    fn duplicate_names_are_rejected() {
        let (_directory, mut store) = store();
        store.ensure("personal", "zh").expect("create");
        assert!(matches!(
            store.create("personal", "zh"),
            Err(UserDictError::DuplicateName(_))
        ));
    }
}

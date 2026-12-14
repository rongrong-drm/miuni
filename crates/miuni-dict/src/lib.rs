//! Small, code-indexed dictionaries for the input modules.
//!
//! The on-disk format is deliberately plain text so any table can be imported
//! without a compiler:
//!
//! ```text
//! # comment
//! code<TAB>surface<TAB>weight
//! wo    我    328841
//! ```
//!
//! `code` is the raw ASCII code the user types, `surface` is what gets
//! committed, and `weight` is a non-negative frequency used for ordering.
//! Higher weight is better. A zero weight is allowed and simply sorts last.
//!
//! The dictionary is a `BTreeMap` from code to entries, which gives exact lookup
//! and prefix lookup without a trie. That is enough for pinyin (about 73k rows)
//! and wubi (about 70k rows): both are built once at startup.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::Path;

pub mod import;
pub mod userdict;

pub use import::{ImportError, ImportFilter, ImportFormat, ImportReport, import_file, import_text};
pub use userdict::{
    USER_TOP_WEIGHT, USER_WEIGHT_BOOST, UserDict, UserDictError, UserDictMeta, UserDictStore,
};

/// One candidate for a code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DictEntry {
    pub surface: String,
    /// Frequency. Higher is better.
    pub weight: u64,
}

/// A code -> candidates mapping.
#[derive(Clone, Debug, Default)]
pub struct Dictionary {
    by_code: BTreeMap<String, Vec<DictEntry>>,
    rows: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DictError {
    Io(String),
    MalformedLine { line: usize, text: String },
    InvalidCode { line: usize, code: String },
    EmptySurface { line: usize },
}

impl fmt::Display for DictError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(message) => write!(f, "{message}"),
            Self::MalformedLine { line, text } => {
                write!(
                    f,
                    "line {line}: expected code<TAB>surface<TAB>weight: {text:?}"
                )
            }
            Self::InvalidCode { line, code } => {
                write!(f, "line {line}: code must be ASCII letters: {code:?}")
            }
            Self::EmptySurface { line } => write!(f, "line {line}: empty surface"),
        }
    }
}

impl std::error::Error for DictError {}

impl Dictionary {
    pub fn new() -> Self {
        Self::default()
    }

    /// Load a TSV dictionary from disk.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, DictError> {
        let path = path.as_ref();
        let text = fs::read_to_string(path)
            .map_err(|error| DictError::Io(format!("{}: {error}", path.display())))?;
        Self::parse_tsv(&text)
    }

    /// Parse `code<TAB>surface<TAB>weight`, ignoring blank and `#` lines.
    pub fn parse_tsv(text: &str) -> Result<Self, DictError> {
        let mut dictionary = Self::new();
        for (index, raw) in text.lines().enumerate() {
            let line = index + 1;
            let trimmed = raw.trim_end_matches('\r');
            if trimmed.trim().is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let mut fields = trimmed.split('\t');
            let code = fields.next().unwrap_or_default();
            let Some(surface) = fields.next() else {
                return Err(DictError::MalformedLine {
                    line,
                    text: raw.to_owned(),
                });
            };
            let weight = match fields.next() {
                Some(value) => {
                    value
                        .trim()
                        .parse::<u64>()
                        .map_err(|_| DictError::MalformedLine {
                            line,
                            text: raw.to_owned(),
                        })?
                }
                None => 0,
            };
            if fields.next().is_some() {
                return Err(DictError::MalformedLine {
                    line,
                    text: raw.to_owned(),
                });
            }
            if !is_valid_code(code) {
                return Err(DictError::InvalidCode {
                    line,
                    code: code.to_owned(),
                });
            }
            if surface.is_empty() {
                return Err(DictError::EmptySurface { line });
            }

            // One row per (code, surface); a repeated pair keeps the best
            // weight instead of producing duplicate candidates.
            let entries = dictionary.by_code.entry(code.to_owned()).or_default();
            match entries.iter_mut().find(|entry| entry.surface == surface) {
                Some(entry) => entry.weight = entry.weight.max(weight),
                None => {
                    entries.push(DictEntry {
                        surface: surface.to_owned(),
                        weight,
                    });
                    dictionary.rows += 1;
                }
            }
        }
        for entries in dictionary.by_code.values_mut() {
            sort_entries(entries);
        }
        Ok(dictionary)
    }

    /// Add all rows whose surface consists only of CJK unified ideographs.
    ///
    /// Every module that produces Chinese, Japanese kanji or any other East
    /// Asian ideograph goes through this filter, so a table can never leak a
    /// compatibility variant, a kana or an ASCII word into the ideograph
    /// candidate list.
    pub fn retain_unified_ideographs(&mut self) -> usize {
        self.retain_surfaces(miuni_cjk::is_all_unified_ideographs)
    }

    /// Add only rows whose surface can be committed as Japanese text: unified
    /// ideographs plus hiragana, katakana and the usual word-internal marks.
    pub fn retain_japanese_text(&mut self) -> usize {
        self.retain_surfaces(miuni_cjk::is_all_japanese_text)
    }

    fn retain_surfaces(&mut self, keep: impl Fn(&str) -> bool) -> usize {
        let mut dropped = 0;
        let mut rows = 0;
        self.by_code.retain(|_, entries| {
            let before = entries.len();
            entries.retain(|entry| keep(&entry.surface));
            dropped += before - entries.len();
            rows += entries.len();
            !entries.is_empty()
        });
        self.rows = rows;
        dropped
    }

    /// Build a dictionary from rows without re-sorting after every insert.
    pub fn from_rows<I>(rows: I) -> Self
    where
        I: IntoIterator<Item = (String, String, u64)>,
    {
        let mut dictionary = Self::new();
        for (code, surface, weight) in rows {
            if code.is_empty() || surface.is_empty() {
                continue;
            }
            let entries = dictionary.by_code.entry(code).or_default();
            match entries.iter_mut().find(|entry| entry.surface == surface) {
                Some(entry) => entry.weight = entry.weight.max(weight),
                None => {
                    entries.push(DictEntry { surface, weight });
                    dictionary.rows += 1;
                }
            }
        }
        for entries in dictionary.by_code.values_mut() {
            sort_entries(entries);
        }
        dictionary
    }

    /// Iterate codes in order with their ranked entries.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &[DictEntry])> {
        self.by_code
            .iter()
            .map(|(code, entries)| (code.as_str(), entries.as_slice()))
    }

    /// Serialize as the same TSV format [`Dictionary::parse_tsv`] reads.
    pub fn to_tsv(&self) -> String {
        let mut out = String::new();
        for (code, entries) in self.iter() {
            for entry in entries {
                out.push_str(code);
                out.push('\t');
                out.push_str(&entry.surface);
                out.push('\t');
                out.push_str(&entry.weight.to_string());
                out.push('\n');
            }
        }
        out
    }

    pub fn insert(&mut self, code: impl Into<String>, surface: impl Into<String>, weight: u64) {
        let code = code.into();
        let surface = surface.into();
        let entries = self.by_code.entry(code).or_default();
        match entries.iter_mut().find(|entry| entry.surface == surface) {
            Some(entry) => entry.weight = entry.weight.max(weight),
            None => {
                entries.push(DictEntry { surface, weight });
                self.rows += 1;
            }
        }
        sort_entries(entries);
    }

    /// Merge another dictionary into this one, keeping the best weight.
    pub fn merge(&mut self, other: Dictionary) {
        for (code, entries) in other.by_code {
            let target = self.by_code.entry(code).or_default();
            for entry in entries {
                match target
                    .iter_mut()
                    .find(|current| current.surface == entry.surface)
                {
                    Some(current) => current.weight = current.weight.max(entry.weight),
                    None => {
                        target.push(entry);
                        self.rows += 1;
                    }
                }
            }
            sort_entries(target);
        }
    }

    /// Merge another dictionary, letting its weights replace existing rows.
    ///
    /// Used for user-imported dictionaries: a Rime/Mozc entry should win over
    /// the bundled fallback even when its weight is lower.
    pub fn merge_override(&mut self, other: Dictionary) {
        for (code, entries) in other.by_code {
            let target = self.by_code.entry(code).or_default();
            for entry in entries {
                match target
                    .iter_mut()
                    .find(|current| current.surface == entry.surface)
                {
                    Some(current) => current.weight = entry.weight,
                    None => {
                        target.push(entry);
                        self.rows += 1;
                    }
                }
            }
            sort_entries(target);
        }
    }

    /// Raise every weight by `delta`, saturating at `u64::MAX`.
    pub fn boost_weights(&mut self, delta: u64) {
        for entries in self.by_code.values_mut() {
            for entry in entries {
                entry.weight = entry.weight.saturating_add(delta);
            }
        }
    }

    /// Remove every row with this surface. Returns the number removed.
    pub fn remove_surface(&mut self, surface: &str) -> usize {
        let mut removed = 0;
        self.by_code.retain(|_, entries| {
            let before = entries.len();
            entries.retain(|entry| entry.surface != surface);
            removed += before - entries.len();
            !entries.is_empty()
        });
        self.rows -= removed;
        removed
    }

    pub fn is_empty(&self) -> bool {
        self.rows == 0
    }

    /// Number of `(code, surface)` rows.
    pub fn len(&self) -> usize {
        self.rows
    }

    /// Number of distinct codes.
    pub fn code_count(&self) -> usize {
        self.by_code.len()
    }

    pub fn exact(&self, code: &str) -> &[DictEntry] {
        self.by_code.get(code).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn contains_code(&self, code: &str) -> bool {
        self.by_code.contains_key(code)
    }

    /// Whether any code maps to this exact surface.
    pub fn exact_surface(&self, surface: &str) -> bool {
        self.by_code
            .values()
            .any(|entries| entries.iter().any(|entry| entry.surface == surface))
    }

    /// Longest code length, useful to bound prefix scans.
    pub fn max_code_len(&self) -> usize {
        self.by_code.keys().map(String::len).max().unwrap_or(0)
    }

    /// All codes that start with `prefix`, in code order.
    pub fn prefix<'a>(
        &'a self,
        prefix: &'a str,
    ) -> impl Iterator<Item = (&'a str, &'a [DictEntry])> + 'a {
        self.by_code
            .range(prefix.to_owned()..)
            .take_while(move |(code, _)| code.starts_with(prefix))
            .map(|(code, entries)| (code.as_str(), entries.as_slice()))
    }

    /// Prefix matches ranked by weight instead of code order.
    ///
    /// Completion lists want frequent words, not lexicographic neighbours, so
    /// this scans at most `max_keys` codes and returns the best
    /// `max_entries` rows. Bounded so a one-letter query cannot walk the whole
    /// dictionary on every keystroke.
    pub fn prefix_ranked<'a>(
        &'a self,
        prefix: &'a str,
        max_keys: usize,
        max_entries: usize,
    ) -> Vec<(&'a str, &'a DictEntry)> {
        let mut rows = Vec::new();
        for (code, entries) in self.prefix(prefix).take(max_keys) {
            for entry in entries {
                rows.push((code, entry));
            }
        }
        rows.sort_by(|a, b| {
            b.1.weight
                .cmp(&a.1.weight)
                .then_with(|| a.0.cmp(b.0))
                .then_with(|| b.1.surface.len().cmp(&a.1.surface.len()))
        });
        rows.truncate(max_entries);
        rows
    }
}

fn is_valid_code(code: &str) -> bool {
    // Pinyin and wubi codes are ASCII lowercase, Japanese readings are kana.
    // A code is one non-empty token with no uppercase ASCII.
    !code.is_empty()
        && !code
            .chars()
            .any(|ch| ch.is_ascii_uppercase() || ch.is_whitespace() || ch.is_control())
}

fn sort_entries(entries: &mut [DictEntry]) {
    entries.sort_by(|a, b| {
        b.weight
            .cmp(&a.weight)
            .then_with(|| a.surface.len().cmp(&b.surface.len()))
            .then_with(|| a.surface.cmp(&b.surface))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_sorts_by_weight() {
        let dictionary =
            Dictionary::parse_tsv("# comment\nwo\t我\t10\nwo\t窝\t2\nwo\t握\t5\nha\t哈\t3\n")
                .expect("valid dictionary");

        assert_eq!(dictionary.len(), 4);
        assert_eq!(dictionary.code_count(), 2);
        let surfaces: Vec<_> = dictionary
            .exact("wo")
            .iter()
            .map(|entry| entry.surface.as_str())
            .collect();
        assert_eq!(surfaces, ["我", "握", "窝"]);
    }

    #[test]
    fn duplicate_pair_keeps_best_weight() {
        let dictionary =
            Dictionary::parse_tsv("wo\t我\t10\nwo\t我\t99\n").expect("valid dictionary");
        assert_eq!(dictionary.len(), 1);
        assert_eq!(dictionary.exact("wo")[0].weight, 99);
    }

    #[test]
    fn prefix_scan_is_ordered_and_bounded() {
        let dictionary =
            Dictionary::parse_tsv("wo\t我\t1\nwoyong\t我用\t2\nwom\t我们\t3\nzhong\t中\t4\n")
                .expect("valid dictionary");

        let keys: Vec<_> = dictionary.prefix("wo").map(|(code, _)| code).collect();
        assert_eq!(keys, ["wo", "wom", "woyong"]);
        assert_eq!(dictionary.prefix("zzz").count(), 0);
    }

    #[test]
    fn rejects_malformed_rows() {
        // A missing weight is allowed and means zero; a bad weight is not.
        let dictionary = Dictionary::parse_tsv("wo\t我\n").expect("weight is optional");
        assert_eq!(dictionary.exact("wo")[0].weight, 0);
        assert!(matches!(
            Dictionary::parse_tsv("wo\t我\tmany\n"),
            Err(DictError::MalformedLine { .. })
        ));
        assert!(matches!(
            Dictionary::parse_tsv("wo\t我\t1\textra\n"),
            Err(DictError::MalformedLine { .. })
        ));
        assert!(matches!(
            Dictionary::parse_tsv("WO\t我\t1\n"),
            Err(DictError::InvalidCode { .. })
        ));
        assert!(matches!(
            Dictionary::parse_tsv("wo\t\t1\n"),
            Err(DictError::EmptySurface { .. })
        ));
    }

    #[test]
    fn drops_non_unified_surfaces() {
        let mut dictionary =
            Dictionary::parse_tsv("wo\t我\t1\nwo\tA\t2\nwo\t\u{F900}\t3\n").expect("valid");
        dictionary.retain_unified_ideographs();
        let surfaces: Vec<_> = dictionary
            .exact("wo")
            .iter()
            .map(|entry| entry.surface.as_str())
            .collect();
        assert_eq!(surfaces, ["我"]);
        assert_eq!(dictionary.len(), 1);
    }

    #[test]
    fn japanese_filter_keeps_kana_and_kanji() {
        let mut dictionary =
            Dictionary::parse_tsv("かに\t蟹\t10\nかに\tカニ\t5\nかに\tA\t1\n").expect("valid");
        dictionary.retain_japanese_text();
        assert_eq!(dictionary.len(), 2);
        assert_eq!(dictionary.exact("かに")[0].surface, "蟹");
    }

    #[test]
    fn kana_codes_are_valid() {
        let dictionary = Dictionary::parse_tsv("かに\t蟹\t10\n").expect("valid");
        assert_eq!(dictionary.exact("かに")[0].surface, "蟹");
        assert!(Dictionary::parse_tsv("KaNi\t蟹\t10\n").is_err());
    }

    #[test]
    fn rows_and_tsv_round_trip() {
        let dictionary = Dictionary::from_rows(vec![
            ("かに".to_owned(), "蟹".to_owned(), 10),
            ("かに".to_owned(), "カニ".to_owned(), 5),
            ("か".to_owned(), "蚊".to_owned(), 1),
        ]);
        assert_eq!(dictionary.len(), 3);
        let text = dictionary.to_tsv();
        let parsed = Dictionary::parse_tsv(&text).expect("round trip");
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed.exact("かに")[0].surface, "蟹");
    }

    #[test]
    fn merge_overrides_existing_weights() {
        let mut dictionary = Dictionary::parse_tsv("wo\t我\t100\n").expect("valid");
        let user = Dictionary::parse_tsv("wo\t我\t1\nwo\t窝\t50\n").expect("valid");
        dictionary.merge_override(user);
        assert_eq!(dictionary.exact("wo")[0].surface, "窝");
        let wo = dictionary
            .exact("wo")
            .iter()
            .find(|entry| entry.surface == "我")
            .expect("我");
        assert_eq!(wo.weight, 1);
    }

    #[test]
    fn merges_user_rows() {
        let mut dictionary = Dictionary::parse_tsv("wo\t我\t1\n").expect("valid");
        let user = Dictionary::parse_tsv("wo\t我\t50\nni\t你\t2\n").expect("valid");
        dictionary.merge(user);
        assert_eq!(dictionary.exact("wo")[0].weight, 50);
        assert_eq!(dictionary.exact("ni")[0].surface, "你");
        assert_eq!(dictionary.len(), 2);
    }
}

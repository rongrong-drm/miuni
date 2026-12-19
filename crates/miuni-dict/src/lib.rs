//! Compact, code-indexed dictionaries for the input modules.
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
//! Dictionaries are stored in contiguous arenas rather than a tree of `String`s
//! and `Vec`s. A 1.7M-row lexicon therefore costs a few tens of megabytes
//! instead of hundreds, loading can parse and sort in parallel, and cloning a
//! built-in dictionary is a single `Arc` increment. User dictionaries are tiny
//! and still support the same insertion, merge and removal operations.

use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::fmt;
use std::fs;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use rayon::prelude::*;

pub mod import;
pub mod userdict;

pub use import::{ImportError, ImportFilter, ImportFormat, ImportReport, import_file, import_text};
pub use userdict::{
    USER_TOP_WEIGHT, USER_WEIGHT_BOOST, UserDict, UserDictError, UserDictMeta, UserDictStore,
};

/// Largest input file chunk parsed by one worker. Large enough to amortize
/// scheduling, small enough to keep all cores busy on a 45 MB lexicon.
const PARSE_CHUNK_BYTES: usize = 128 * 1024;
/// Fanout of the range-max index used for top-weight prefix queries.
const RANGE_FANOUT: usize = 16;

/// One candidate borrowed from the dictionary arenas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DictEntry<'a> {
    pub surface: &'a str,
    /// Frequency. Higher is better.
    pub weight: u64,
}

/// A borrowed, double-ended view over the entries of one code.
#[derive(Clone, Debug)]
pub struct DictEntries<'a> {
    data: &'a DictionaryData,
    range: Range<usize>,
}

impl<'a> DictEntries<'a> {
    fn empty(data: &'a DictionaryData) -> Self {
        Self { data, range: 0..0 }
    }

    pub fn len(&self) -> usize {
        self.range.len()
    }

    pub fn is_empty(&self) -> bool {
        self.range.is_empty()
    }

    pub fn first(&self) -> Option<DictEntry<'a>> {
        self.get(0)
    }

    pub fn get(&self, index: usize) -> Option<DictEntry<'a>> {
        let index = self.range.start.checked_add(index)?;
        (index < self.range.end).then(|| self.data.entry(index))
    }

    /// Kept for call-site compatibility with the old `Vec<DictEntry>` API.
    pub fn iter(&self) -> Self {
        self.clone()
    }
}

impl<'a> Iterator for DictEntries<'a> {
    type Item = DictEntry<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        self.range.next().map(|index| self.data.entry(index))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let len = self.range.len();
        (len, Some(len))
    }

    fn nth(&mut self, n: usize) -> Option<Self::Item> {
        self.range.nth(n).map(|index| self.data.entry(index))
    }
}

impl DoubleEndedIterator for DictEntries<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.range.next_back().map(|index| self.data.entry(index))
    }
}

impl ExactSizeIterator for DictEntries<'_> {}

/// A code -> candidates mapping.
///
/// Cloning is O(1): the compact arenas are shared behind an `Arc`. Mutations
/// build a new arena and are intended for personal dictionaries.
#[derive(Clone, Debug, Default)]
pub struct Dictionary {
    data: Arc<DictionaryData>,
}

#[derive(Clone, Copy, Debug)]
struct CodeRecord {
    code_off: u32,
    code_len: u32,
    first_entry: u32,
    entry_len: u32,
}

#[derive(Clone, Copy, Debug)]
struct EntryRecord {
    surface_off: u32,
    surface_len: u32,
    weight: u64,
}

#[derive(Debug, Default)]
struct DictionaryData {
    codes: Box<[u8]>,
    code_records: Box<[CodeRecord]>,
    entries: Box<[EntryRecord]>,
    surfaces: Box<[u8]>,
    /// Fanout-16 range-max tree over each code's best entry weight.
    ///
    /// `range_max[k][i]` is the maximum code weight in the block of
    /// `16^(k+1)` codes starting at `i * 16^(k+1)`. Leaf weights live in
    /// `entries[code_records[i].first_entry].weight`, so the extra index uses
    /// only ~1/15 of the code records instead of scanning the whole dictionary
    /// in weight order for every prefix query.
    range_max: Box<[Box<[u64]>]>,
    max_code_len: usize,
}

impl DictionaryData {
    fn code_count(&self) -> usize {
        self.code_records.len()
    }

    fn code_bytes_of(&self, record: CodeRecord) -> &[u8] {
        let start = record.code_off as usize;
        &self.codes[start..start + record.code_len as usize]
    }

    fn code_bytes(&self, index: usize) -> &[u8] {
        self.code_bytes_of(self.code_records[index])
    }

    fn code(&self, index: usize) -> &str {
        std::str::from_utf8(self.code_bytes(index)).expect("dictionary code is valid UTF-8")
    }

    fn surface(&self, record: EntryRecord) -> &str {
        let start = record.surface_off as usize;
        std::str::from_utf8(&self.surfaces[start..start + record.surface_len as usize])
            .expect("dictionary surface is valid UTF-8")
    }

    fn entry(&self, index: usize) -> DictEntry<'_> {
        let record = self.entries[index];
        DictEntry {
            surface: self.surface(record),
            weight: record.weight,
        }
    }

    fn code_entries(&self, code_index: usize) -> DictEntries<'_> {
        let record = self.code_records[code_index];
        let start = record.first_entry as usize;
        DictEntries {
            data: self,
            range: start..start + record.entry_len as usize,
        }
    }

    fn find_code(&self, code: &str) -> Option<usize> {
        let needle = code.as_bytes();
        self.code_records
            .binary_search_by(|record| self.code_bytes_of(*record).cmp(needle))
            .ok()
    }

    fn exact_range(&self, code: &str) -> Range<usize> {
        let Some(index) = self.find_code(code) else {
            return 0..0;
        };
        let record = self.code_records[index];
        let start = record.first_entry as usize;
        start..start + record.entry_len as usize
    }

    fn prefix_code_range(&self, prefix: &str) -> Range<usize> {
        let needle = prefix.as_bytes();
        let start = self
            .code_records
            .partition_point(|record| self.code_bytes_of(*record) < needle);
        let end = match prefix_upper_bound(needle) {
            Some(upper) => self
                .code_records
                .partition_point(|record| self.code_bytes_of(*record) < upper.as_slice()),
            None => self.code_records.len(),
        };
        start..end.max(start)
    }

    fn build_range_max(code_records: &[CodeRecord], entries: &[EntryRecord]) -> Box<[Box<[u64]>]> {
        if code_records.len() <= 1 {
            return Box::new([]);
        }
        let mut previous: Vec<u64> = code_records
            .iter()
            .map(|record| {
                entries
                    .get(record.first_entry as usize)
                    .map_or(0, |entry| entry.weight)
            })
            .collect();
        let mut levels: Vec<Box<[u64]>> = Vec::new();
        while previous.len() > 1 {
            let next: Vec<u64> = previous
                .chunks(RANGE_FANOUT)
                .map(|chunk| chunk.iter().copied().max().unwrap_or(0))
                .collect();
            levels.push(next.into_boxed_slice());
            previous = levels.last().expect("level was just pushed").to_vec();
        }
        levels.into_boxed_slice()
    }

    fn code_weight(&self, code_index: usize) -> u64 {
        let record = self.code_records[code_index];
        self.entries
            .get(record.first_entry as usize)
            .map_or(0, |entry| entry.weight)
    }
}

/// Exclusive byte-wise upper bound for all strings starting with `prefix`.
fn prefix_upper_bound(prefix: &[u8]) -> Option<Vec<u8>> {
    if prefix.is_empty() {
        return None;
    }
    let mut upper = prefix.to_vec();
    while let Some(last) = upper.last_mut() {
        if *last < u8::MAX {
            *last += 1;
            return Some(upper);
        }
        upper.pop();
    }
    None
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

    /// Load and merge several TSV files in parallel, keeping only rows whose
    /// surface satisfies `keep`.
    ///
    /// This is the fast path used by the bundled lexicons: all input files are
    /// parsed concurrently and the combined rows are sorted once, avoiding
    /// intermediate dictionaries and copy-on-merge peaks.
    pub fn load_many_filtered<P, F>(paths: &[P], keep: F) -> Result<Self, DictError>
    where
        P: AsRef<Path> + Sync,
        F: Fn(&str) -> bool + Sync,
    {
        if paths.is_empty() {
            return Ok(Self::new());
        }
        let texts: Vec<String> = paths
            .par_iter()
            .map(|path| {
                let path = path.as_ref();
                fs::read_to_string(path)
                    .map_err(|error| DictError::Io(format!("{}: {error}", path.display())))
            })
            .collect::<Result<_, _>>()?;

        let per_file: Vec<Result<Vec<RawRow<'_>>, DictError>> = texts
            .par_iter()
            .map(|text| parse_rows_parallel(text, Some(&keep)))
            .collect();

        let mut rows = Vec::new();
        for part in per_file {
            rows.extend(part?);
        }
        Self::from_raw_rows(rows)
    }

    /// Load and merge several code-sorted TSV files in parallel.
    ///
    /// The bundled lexicons are sorted by code on disk. Parsing them as
    /// already-sorted groups avoids a global multi-million-row sort and keeps
    /// each worker's temporary memory tiny. If a file is not actually sorted
    /// the function transparently falls back to the general parser.
    pub fn load_many_sorted_filtered<P, F>(paths: &[P], keep: F) -> Result<Self, DictError>
    where
        P: AsRef<Path> + Sync,
        F: Fn(&str) -> bool + Sync,
    {
        if paths.is_empty() {
            return Ok(Self::new());
        }
        let texts: Vec<String> = paths
            .par_iter()
            .map(|path| {
                let path = path.as_ref();
                fs::read_to_string(path)
                    .map_err(|error| DictError::Io(format!("{}: {error}", path.display())))
            })
            .collect::<Result<_, _>>()?;
        let built: Vec<DictionaryData> = texts
            .par_iter()
            .map(|text| build_sorted_data(text, &keep))
            .collect::<Result<_, _>>()?;
        let mut built = built.into_iter();
        let mut data = built.next().expect("paths is non-empty");
        for extra in built {
            if extra.entries.is_empty() {
                continue;
            }
            if data.entries.is_empty() {
                data = extra;
            } else {
                data = merge_data(&data, &extra, MergeMode::MaxWeight);
            }
        }
        Ok(Self {
            data: Arc::new(data),
        })
    }

    /// Load one code-sorted TSV file, filtering surfaces during parsing.
    pub fn load_sorted_filtered<P, F>(path: P, keep: F) -> Result<Self, DictError>
    where
        P: AsRef<Path>,
        F: Fn(&str) -> bool + Sync,
    {
        let path = path.as_ref();
        let text = fs::read_to_string(path)
            .map_err(|error| DictError::Io(format!("{}: {error}", path.display())))?;
        Ok(Self {
            data: Arc::new(build_sorted_data(&text, &keep)?),
        })
    }

    /// Load one TSV file while filtering surfaces during parsing.
    pub fn load_filtered<P, F>(path: P, keep: F) -> Result<Self, DictError>
    where
        P: AsRef<Path>,
        F: Fn(&str) -> bool + Sync,
    {
        let path = path.as_ref();
        let text = fs::read_to_string(path)
            .map_err(|error| DictError::Io(format!("{}: {error}", path.display())))?;
        Self::parse_tsv_filtered(&text, keep)
    }

    /// Parse `code<TAB>surface<TAB>weight`, ignoring blank and `#` lines.
    pub fn parse_tsv(text: &str) -> Result<Self, DictError> {
        Self::parse_tsv_filtered(text, |_| true)
    }

    /// Parse a TSV while discarding rows that fail `keep`.
    pub fn parse_tsv_filtered<F>(text: &str, keep: F) -> Result<Self, DictError>
    where
        F: Fn(&str) -> bool + Sync,
    {
        Ok(Self {
            data: Arc::new(build_unsorted_from_text(text, &keep)?),
        })
    }

    fn from_raw_rows(mut rows: Vec<RawRow<'_>>) -> Result<Self, DictError> {
        if rows.is_empty() {
            return Ok(Self::new());
        }
        rows.par_sort_unstable_by(|left, right| {
            row_order(
                left.code,
                left.surface,
                left.weight,
                right.code,
                right.surface,
                right.weight,
            )
        });
        let capacity = BuildCapacity {
            entries: rows.len(),
            code_bytes: rows.par_iter().map(|row| row.code.len()).sum(),
            surface_bytes: rows.par_iter().map(|row| row.surface.len()).sum(),
        };
        let data = finalize_sorted_rows(
            rows.iter().map(|row| (row.code, row.surface, row.weight)),
            capacity,
        );
        Ok(Self {
            data: Arc::new(data),
        })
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
        let before = self.len();
        let data = rebuild_filtered(&self.data, |surface| keep(surface));
        let after = data.entries.len();
        self.data = Arc::new(data);
        before.saturating_sub(after)
    }

    /// Build a dictionary from rows without re-sorting after every insert.
    pub fn from_rows<I>(rows: I) -> Self
    where
        I: IntoIterator<Item = (String, String, u64)>,
    {
        let mut rows: Vec<(String, String, u64)> = rows.into_iter().collect();
        if rows.is_empty() {
            return Self::new();
        }
        rows.par_sort_unstable_by(|left, right| {
            row_order(&left.0, &left.1, left.2, &right.0, &right.1, right.2)
        });
        let capacity = BuildCapacity {
            entries: rows.len(),
            code_bytes: rows.iter().map(|row| row.0.len()).sum(),
            surface_bytes: rows.iter().map(|row| row.1.len()).sum(),
        };
        let data = finalize_sorted_rows(
            rows.iter()
                .map(|row| (row.0.as_str(), row.1.as_str(), row.2)),
            capacity,
        );
        Self {
            data: Arc::new(data),
        }
    }

    /// Iterate codes in order with their ranked entries.
    pub fn iter(&self) -> impl Iterator<Item = (&str, DictEntries<'_>)> + '_ {
        (0..self.data.code_count())
            .map(move |index| (self.data.code(index), self.data.code_entries(index)))
    }

    /// Serialize as the same TSV format [`Dictionary::parse_tsv`] reads.
    pub fn to_tsv(&self) -> String {
        let mut out = String::with_capacity(self.len().saturating_mul(16));
        for (code, entries) in self.iter() {
            for entry in entries {
                out.push_str(code);
                out.push('\t');
                out.push_str(entry.surface);
                out.push('\t');
                out.push_str(&entry.weight.to_string());
                out.push('\n');
            }
        }
        out
    }

    pub fn insert(&mut self, code: impl Into<String>, surface: impl Into<String>, weight: u64) {
        let single = Self::from_rows([(code.into(), surface.into(), weight)]);
        self.merge(single);
    }

    /// Merge another dictionary into this one, keeping the best weight.
    pub fn merge(&mut self, other: Dictionary) {
        if other.is_empty() {
            return;
        }
        if self.is_empty() {
            *self = other;
            return;
        }
        let merged = merge_data(&self.data, &other.data, MergeMode::MaxWeight);
        self.data = Arc::new(merged);
    }

    /// Merge another dictionary, letting its weights replace existing rows.
    ///
    /// Used for user-imported dictionaries: an imported entry should win over
    /// the bundled fallback even when its weight is lower.
    pub fn merge_override(&mut self, other: Dictionary) {
        if other.is_empty() {
            return;
        }
        if self.is_empty() {
            *self = other;
            return;
        }
        let merged = merge_data(&self.data, &other.data, MergeMode::Override);
        self.data = Arc::new(merged);
    }

    /// Raise every weight by `delta`, saturating at `u64::MAX`.
    pub fn boost_weights(&mut self, delta: u64) {
        if delta == 0 || self.is_empty() {
            return;
        }
        let data = rebuild_boosted(&self.data, delta);
        self.data = Arc::new(data);
    }

    /// Remove every row with this surface. Returns the number removed.
    pub fn remove_surface(&mut self, surface: &str) -> usize {
        let before = self.len();
        if before == 0 {
            return 0;
        }
        let data = rebuild_filtered(&self.data, |candidate| candidate != surface);
        let after = data.entries.len();
        self.data = Arc::new(data);
        before.saturating_sub(after)
    }

    pub fn is_empty(&self) -> bool {
        self.data.entries.is_empty()
    }

    /// Number of `(code, surface)` rows.
    pub fn len(&self) -> usize {
        self.data.entries.len()
    }

    /// Number of distinct codes.
    pub fn code_count(&self) -> usize {
        self.data.code_count()
    }

    pub fn exact(&self, code: &str) -> DictEntries<'_> {
        let range = self.data.exact_range(code);
        if range.is_empty() {
            DictEntries::empty(&self.data)
        } else {
            DictEntries {
                data: &self.data,
                range,
            }
        }
    }

    pub fn contains_code(&self, code: &str) -> bool {
        self.data.find_code(code).is_some()
    }

    /// Whether any code maps to this exact surface.
    pub fn exact_surface(&self, surface: &str) -> bool {
        self.data
            .entries
            .iter()
            .any(|record| self.data.surface(*record) == surface)
    }

    /// Longest code length, useful to bound prefix scans.
    pub fn max_code_len(&self) -> usize {
        self.data.max_code_len
    }

    /// All codes that start with `prefix`, in code order.
    pub fn prefix<'a>(
        &'a self,
        prefix: &'a str,
    ) -> impl Iterator<Item = (&'a str, DictEntries<'a>)> + 'a {
        self.data
            .prefix_code_range(prefix)
            .map(move |index| (self.data.code(index), self.data.code_entries(index)))
    }

    /// Prefix matches ranked by weight instead of code order.
    ///
    /// Completion lists want frequent words, not lexicographic neighbours.
    /// Small matching ranges are scanned directly. Larger ranges are queried
    /// through the range-max tree, which pops only the highest-weight matching
    /// blocks/codes and stops as soon as no remaining block can beat the
    /// current top list. At most `max_keys` matching codes are inspected so a
    /// one-letter query cannot walk the whole dictionary on every keystroke.
    pub fn prefix_ranked<'a>(
        &'a self,
        prefix: &'a str,
        max_keys: usize,
        max_entries: usize,
    ) -> Vec<(&'a str, DictEntry<'a>)> {
        if max_entries == 0 || self.data.entries.is_empty() {
            return Vec::new();
        }
        let max_keys = max_keys.max(1);
        let range = self.data.prefix_code_range(prefix);
        if range.is_empty() {
            return Vec::new();
        }

        let mut heap: BinaryHeap<std::cmp::Reverse<Ranked<'a>>> = BinaryHeap::new();
        if range.len() <= 32.min(max_keys) {
            for code_index in range {
                scan_code(&self.data, code_index, max_entries, &mut heap);
            }
        } else {
            let mut cells: BinaryHeap<RangeCell> = BinaryHeap::new();
            cover_prefix_range(&self.data, range.start, range.end, &mut cells);
            let mut visited_leaves = 0usize;
            while let Some(cell) = cells.pop() {
                if heap.len() >= max_entries {
                    if let Some(std::cmp::Reverse(worst)) = heap.peek() {
                        if cell.weight < worst.entry.weight {
                            break;
                        }
                    }
                }
                if cell.height == 0 {
                    visited_leaves += 1;
                    scan_code(&self.data, cell.index as usize, max_entries, &mut heap);
                    if visited_leaves >= max_keys {
                        break;
                    }
                } else {
                    expand_cell(&self.data, range.start, range.end, cell, &mut cells);
                }
            }
        }

        let mut ranked: Vec<Ranked<'a>> = heap
            .into_iter()
            .map(|std::cmp::Reverse(item)| item)
            .collect();
        ranked.sort_unstable_by(|left, right| right.cmp(left));
        ranked
            .into_iter()
            .map(|item| (item.code, item.entry))
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RangeCell {
    weight: u64,
    height: u8,
    index: u32,
}

impl PartialOrd for RangeCell {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for RangeCell {
    fn cmp(&self, other: &Self) -> Ordering {
        self.weight
            .cmp(&other.weight)
            .then_with(|| self.height.cmp(&other.height))
            .then_with(|| self.index.cmp(&other.index))
    }
}

fn span_for_height(height: u8) -> usize {
    RANGE_FANOUT.saturating_pow(height as u32)
}

fn cover_prefix_range(
    data: &DictionaryData,
    start: usize,
    end: usize,
    cells: &mut BinaryHeap<RangeCell>,
) {
    let count = data.code_records.len();
    if count == 0 || start >= end {
        return;
    }
    let top_height = data.range_max.len();
    if top_height == 0 {
        // Zero or one code: no aggregate levels exist.
        if start == 0 && end > 0 && count > 0 {
            cells.push(RangeCell {
                weight: data.code_weight(0),
                height: 0,
                index: 0,
            });
        }
        return;
    }
    let height = top_height as u8;
    let span = span_for_height(height);
    let cell_start = 0usize;
    let cell_end = span.min(count);
    if start <= cell_start && cell_end <= end {
        cells.push(RangeCell {
            weight: data.range_max[top_height - 1][0],
            height,
            index: 0,
        });
        return;
    }
    push_partial_children(data, start, end, height, 0, cells);
}

fn push_partial_children(
    data: &DictionaryData,
    query_start: usize,
    query_end: usize,
    height: u8,
    index: u32,
    cells: &mut BinaryHeap<RangeCell>,
) {
    let count = data.code_records.len();
    if height == 1 {
        let block_start = index as usize * RANGE_FANOUT;
        let block_end = (block_start + RANGE_FANOUT).min(count);
        for code_index in block_start.max(query_start)..block_end.min(query_end) {
            cells.push(RangeCell {
                weight: data.code_weight(code_index),
                height: 0,
                index: code_index as u32,
            });
        }
        return;
    }
    let child_height = height - 1;
    let child_span = span_for_height(child_height);
    let first_child = index as usize * RANGE_FANOUT;
    let child_count = data.range_max[child_height as usize - 1].len();
    for child in first_child..(first_child + RANGE_FANOUT).min(child_count) {
        let child_start = child.saturating_mul(child_span);
        let child_end = child_start.saturating_add(child_span).min(count);
        if child_end <= query_start || child_start >= query_end {
            continue;
        }
        if query_start <= child_start && child_end <= query_end {
            cells.push(RangeCell {
                weight: data.range_max[child_height as usize - 1][child],
                height: child_height,
                index: child as u32,
            });
        } else {
            push_partial_children(
                data,
                query_start,
                query_end,
                child_height,
                child as u32,
                cells,
            );
        }
    }
}

fn expand_cell(
    data: &DictionaryData,
    query_start: usize,
    query_end: usize,
    cell: RangeCell,
    cells: &mut BinaryHeap<RangeCell>,
) {
    push_partial_children(data, query_start, query_end, cell.height, cell.index, cells);
}

#[derive(Clone, Copy)]
struct Ranked<'a> {
    code: &'a str,
    entry: DictEntry<'a>,
}

impl PartialEq for Ranked<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Ranked<'_> {}

impl PartialOrd for Ranked<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Ranked<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        self.entry
            .weight
            .cmp(&other.entry.weight)
            .then_with(|| other.code.cmp(self.code))
            .then_with(|| self.entry.surface.len().cmp(&other.entry.surface.len()))
            .then_with(|| other.entry.surface.cmp(self.entry.surface))
    }
}

fn scan_code<'a>(
    data: &'a DictionaryData,
    code_index: usize,
    max_entries: usize,
    heap: &mut BinaryHeap<std::cmp::Reverse<Ranked<'a>>>,
) {
    let code = data.code(code_index);
    for entry in data.code_entries(code_index) {
        let ranked = Ranked { code, entry };
        if heap.len() < max_entries {
            heap.push(std::cmp::Reverse(ranked));
            continue;
        }
        if let Some(std::cmp::Reverse(worst)) = heap.peek() {
            if ranked > *worst {
                heap.pop();
                heap.push(std::cmp::Reverse(ranked));
            } else {
                // Entries inside one code are sorted by weight descending, so
                // no later entry from this code can beat the current worst.
                break;
            }
        }
    }
}

struct RawRow<'a> {
    code: &'a str,
    surface: &'a str,
    weight: u64,
}

struct BuildCapacity {
    entries: usize,
    code_bytes: usize,
    surface_bytes: usize,
}

fn row_order(
    left_code: &str,
    left_surface: &str,
    left_weight: u64,
    right_code: &str,
    right_surface: &str,
    right_weight: u64,
) -> Ordering {
    left_code
        .cmp(right_code)
        .then_with(|| left_surface.cmp(right_surface))
        .then_with(|| right_weight.cmp(&left_weight))
        .then_with(|| right_surface.len().cmp(&left_surface.len()))
}

fn parse_rows_parallel<'a>(
    text: &'a str,
    keep: Option<&(dyn Fn(&str) -> bool + Sync)>,
) -> Result<Vec<RawRow<'a>>, DictError> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let chunks = line_chunks(text);
    let parsed: Vec<Result<Vec<RawRow<'a>>, DictError>> = chunks
        .par_iter()
        .map(|&(start, end, line_offset)| parse_rows_chunk(&text[start..end], line_offset, keep))
        .collect();
    let mut rows = Vec::new();
    for part in parsed {
        rows.extend(part?);
    }
    Ok(rows)
}

/// Split text into newline-aligned chunks and record each chunk's zero-based
/// starting line offset.
fn line_chunks(text: &str) -> Vec<(usize, usize, usize)> {
    let bytes = text.as_bytes();
    let mut chunks = Vec::new();
    let mut chunk_start = 0usize;
    let mut chunk_line_start = 0usize;
    let mut lines_seen = 0usize;
    let mut pos = 0usize;
    while pos < bytes.len() {
        if bytes[pos] == b'\n' {
            lines_seen += 1;
            if pos + 1 - chunk_start >= PARSE_CHUNK_BYTES {
                chunks.push((chunk_start, pos + 1, chunk_line_start));
                chunk_start = pos + 1;
                chunk_line_start += lines_seen;
                lines_seen = 0;
            }
        }
        pos += 1;
    }
    if chunk_start < bytes.len() {
        chunks.push((chunk_start, bytes.len(), chunk_line_start));
    }
    chunks
}

fn parse_rows_chunk<'a>(
    chunk: &'a str,
    line_offset: usize,
    keep: Option<&(dyn Fn(&str) -> bool + Sync)>,
) -> Result<Vec<RawRow<'a>>, DictError> {
    let mut rows = Vec::new();
    for (local_index, raw) in chunk.lines().enumerate() {
        let line = line_offset + local_index + 1;
        let Some(row) = parse_line(raw, line)? else {
            continue;
        };
        if keep.is_some_and(|keep| !keep(row.surface)) {
            continue;
        }
        rows.push(row);
    }
    Ok(rows)
}

fn parse_line<'a>(raw: &'a str, line: usize) -> Result<Option<RawRow<'a>>, DictError> {
    let trimmed = raw.trim_end_matches('\r');
    if trimmed.trim().is_empty() || trimmed.starts_with('#') {
        return Ok(None);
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
        Some(value) => value
            .trim()
            .parse::<u64>()
            .map_err(|_| DictError::MalformedLine {
                line,
                text: raw.to_owned(),
            })?,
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
    Ok(Some(RawRow {
        code,
        surface,
        weight,
    }))
}

fn build_unsorted_from_text<F>(text: &str, keep: &F) -> Result<DictionaryData, DictError>
where
    F: Fn(&str) -> bool + Sync,
{
    let keep_dyn: &(dyn Fn(&str) -> bool + Sync) = keep;
    let mut rows = parse_rows_parallel(text, Some(keep_dyn))?;
    if rows.is_empty() {
        return Ok(DictionaryData::default());
    }
    rows.par_sort_unstable_by(|left, right| {
        row_order(
            left.code,
            left.surface,
            left.weight,
            right.code,
            right.surface,
            right.weight,
        )
    });
    let capacity = BuildCapacity {
        entries: rows.len(),
        code_bytes: rows.par_iter().map(|row| row.code.len()).sum(),
        surface_bytes: rows.par_iter().map(|row| row.surface.len()).sum(),
    };
    Ok(finalize_sorted_rows(
        rows.iter().map(|row| (row.code, row.surface, row.weight)),
        capacity,
    ))
}

/// Parse a file whose codes are already in ascending lexicographic order.
///
/// Only the entries of the current code are held together; there is no global
/// row vector or multi-million-row sort. Unsorted input falls back to the
/// general chunked parser transparently.
fn build_sorted_data<F>(text: &str, keep: &F) -> Result<DictionaryData, DictError>
where
    F: Fn(&str) -> bool + Sync,
{
    if text.is_empty() {
        return Ok(DictionaryData::default());
    }
    let line_count = text
        .as_bytes()
        .iter()
        .filter(|byte| **byte == b'\n')
        .count()
        + 1;
    let mut codes = Vec::with_capacity(text.len() / 3);
    let mut surfaces = Vec::with_capacity(text.len() / 2);
    let mut entries = Vec::with_capacity(line_count.min(2_000_000));
    let mut code_records = Vec::with_capacity(line_count.min(2_000_000));
    let mut max_code_len = 0usize;
    let mut group: Vec<(&str, u64)> = Vec::new();
    let mut current_code: Option<&str> = None;

    for (index, raw) in text.lines().enumerate() {
        let line = index + 1;
        let Some(row) = parse_line(raw, line)? else {
            continue;
        };
        if !keep(row.surface) {
            continue;
        }
        match current_code {
            Some(code) if row.code < code => {
                // The bundled lexicons are sorted; custom files may not be.
                // Fall back so callers never receive a half-ordered table.
                return build_unsorted_from_text(text, keep);
            }
            Some(code) if row.code == code => {
                group.push((row.surface, row.weight));
            }
            Some(code) => {
                push_sorted_group(
                    code,
                    &mut group,
                    &mut codes,
                    &mut code_records,
                    &mut entries,
                    &mut surfaces,
                    &mut max_code_len,
                );
                current_code = Some(row.code);
                group.push((row.surface, row.weight));
            }
            None => {
                current_code = Some(row.code);
                group.push((row.surface, row.weight));
            }
        }
    }
    if let Some(code) = current_code {
        push_sorted_group(
            code,
            &mut group,
            &mut codes,
            &mut code_records,
            &mut entries,
            &mut surfaces,
            &mut max_code_len,
        );
    }

    let codes = codes.into_boxed_slice();
    let code_records = code_records.into_boxed_slice();
    let entries = entries.into_boxed_slice();
    let surfaces = surfaces.into_boxed_slice();
    let range_max = DictionaryData::build_range_max(&code_records, &entries);
    Ok(DictionaryData {
        codes,
        code_records,
        entries,
        surfaces,
        range_max,
        max_code_len,
    })
}

#[allow(clippy::too_many_arguments)]
fn push_sorted_group(
    code: &str,
    group: &mut Vec<(&str, u64)>,
    codes: &mut Vec<u8>,
    code_records: &mut Vec<CodeRecord>,
    entries: &mut Vec<EntryRecord>,
    surfaces: &mut Vec<u8>,
    max_code_len: &mut usize,
) {
    if group.is_empty() {
        return;
    }
    if group.len() > 1 {
        group
            .sort_unstable_by(|left, right| left.0.cmp(right.0).then_with(|| right.1.cmp(&left.1)));
        let mut write = 0usize;
        for read in 0..group.len() {
            if write == 0 || group[write - 1].0 != group[read].0 {
                group[write] = group[read];
                write += 1;
            }
        }
        group.truncate(write);
        group.sort_unstable_by(|left, right| simple_entry_order(left.1, left.0, right.1, right.0));
    }

    let code_off = codes.len();
    codes.extend_from_slice(code.as_bytes());
    *max_code_len = (*max_code_len).max(code.len());
    let first_entry = entries.len();
    for &(surface, weight) in group.iter() {
        let surface_off = surfaces.len();
        surfaces.extend_from_slice(surface.as_bytes());
        entries.push(EntryRecord {
            surface_off: surface_off as u32,
            surface_len: surface.len() as u32,
            weight,
        });
    }
    code_records.push(CodeRecord {
        code_off: code_off as u32,
        code_len: code.len() as u32,
        first_entry: first_entry as u32,
        entry_len: (entries.len() - first_entry) as u32,
    });
    group.clear();
}

fn simple_entry_order(
    left_weight: u64,
    left_surface: &str,
    right_weight: u64,
    right_surface: &str,
) -> Ordering {
    right_weight
        .cmp(&left_weight)
        .then_with(|| left_surface.len().cmp(&right_surface.len()))
        .then_with(|| left_surface.cmp(right_surface))
}

fn sort_entry_group(entries: &mut [EntryRecord], surfaces: &[u8]) {
    entries.sort_unstable_by(|left, right| {
        let left_surface = &surfaces[left.surface_off as usize..][..left.surface_len as usize];
        let right_surface = &surfaces[right.surface_off as usize..][..right.surface_len as usize];
        let left_str = std::str::from_utf8(left_surface).unwrap_or("");
        let right_str = std::str::from_utf8(right_surface).unwrap_or("");
        simple_entry_order(left.weight, left_str, right.weight, right_str)
    });
}

fn finalize_sorted_rows<'a, I>(rows: I, capacity: BuildCapacity) -> DictionaryData
where
    I: Iterator<Item = (&'a str, &'a str, u64)>,
{
    let mut codes = Vec::with_capacity(capacity.code_bytes);
    let mut surfaces = Vec::with_capacity(capacity.surface_bytes);
    let mut entries = Vec::with_capacity(capacity.entries);
    let mut code_records = Vec::with_capacity(capacity.entries.min(1 << 20));
    let mut max_code_len = 0usize;

    let mut iter = rows.peekable();
    while let Some((code, first_surface, first_weight)) = iter.next() {
        let code_off = codes.len();
        codes.extend_from_slice(code.as_bytes());
        max_code_len = max_code_len.max(code.len());
        let first_entry = entries.len();
        {
            let mut last_surface: Option<&'a str> = None;
            push_row(
                &mut surfaces,
                &mut entries,
                &mut last_surface,
                first_surface,
                first_weight,
            );
            while let Some(&(next_code, next_surface, next_weight)) = iter.peek() {
                if next_code != code {
                    break;
                }
                iter.next();
                push_row(
                    &mut surfaces,
                    &mut entries,
                    &mut last_surface,
                    next_surface,
                    next_weight,
                );
            }
        }

        let entry_len = entries.len() - first_entry;
        sort_entry_group(&mut entries[first_entry..], &surfaces);
        code_records.push(CodeRecord {
            code_off: code_off as u32,
            code_len: code.len() as u32,
            first_entry: first_entry as u32,
            entry_len: entry_len as u32,
        });
    }

    let codes = codes.into_boxed_slice();
    let code_records = code_records.into_boxed_slice();
    let entries = entries.into_boxed_slice();
    let surfaces = surfaces.into_boxed_slice();
    let range_max = DictionaryData::build_range_max(&code_records, &entries);

    DictionaryData {
        codes,
        code_records,
        entries,
        surfaces,
        range_max,
        max_code_len,
    }
}

fn push_row<'a>(
    surfaces: &mut Vec<u8>,
    entries: &mut Vec<EntryRecord>,
    last_surface: &mut Option<&'a str>,
    surface: &'a str,
    weight: u64,
) {
    if *last_surface == Some(surface) {
        return;
    }
    *last_surface = Some(surface);
    let surface_off = surfaces.len();
    surfaces.extend_from_slice(surface.as_bytes());
    entries.push(EntryRecord {
        surface_off: surface_off as u32,
        surface_len: surface.len() as u32,
        weight,
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MergeMode {
    MaxWeight,
    Override,
}

fn merge_data(base: &DictionaryData, extra: &DictionaryData, mode: MergeMode) -> DictionaryData {
    let mut codes = Vec::with_capacity(base.codes.len() + extra.codes.len());
    let mut surfaces = Vec::with_capacity(base.surfaces.len() + extra.surfaces.len());
    let mut entries = Vec::with_capacity(base.entries.len() + extra.entries.len());
    let mut code_records = Vec::with_capacity(base.code_count() + extra.code_count());
    let mut max_code_len = base.max_code_len.max(extra.max_code_len);
    let mut scratch: Vec<(&str, u64)> = Vec::new();

    let mut left_index = 0usize;
    let mut right_index = 0usize;
    while left_index < base.code_count() || right_index < extra.code_count() {
        let left_code = (left_index < base.code_count()).then(|| base.code(left_index));
        let right_code = (right_index < extra.code_count()).then(|| extra.code(right_index));
        let code = match (left_code, right_code) {
            (Some(left), Some(right)) => left.min(right),
            (Some(left), None) => left,
            (None, Some(right)) => right,
            (None, None) => break,
        };

        scratch.clear();
        let mut left_used = false;
        let mut right_used = false;
        if left_code == Some(code) {
            for entry in base.code_entries(left_index) {
                scratch.push((entry.surface, entry.weight));
            }
            left_used = true;
        }
        if right_code == Some(code) {
            for entry in extra.code_entries(right_index) {
                let incoming_weight = entry.weight;
                if let Some(existing) = scratch
                    .iter_mut()
                    .find(|(surface, _)| *surface == entry.surface)
                {
                    existing.1 = match mode {
                        MergeMode::MaxWeight => existing.1.max(incoming_weight),
                        MergeMode::Override => incoming_weight,
                    };
                } else {
                    scratch.push((entry.surface, incoming_weight));
                }
            }
            right_used = true;
        }
        if left_used {
            left_index += 1;
        }
        if right_used {
            right_index += 1;
        }

        scratch
            .sort_unstable_by(|left, right| simple_entry_order(left.1, left.0, right.1, right.0));

        let code_off = codes.len();
        codes.extend_from_slice(code.as_bytes());
        max_code_len = max_code_len.max(code.len());
        let first_entry = entries.len();
        for (surface, weight) in &scratch {
            let surface_off = surfaces.len();
            surfaces.extend_from_slice(surface.as_bytes());
            entries.push(EntryRecord {
                surface_off: surface_off as u32,
                surface_len: surface.len() as u32,
                weight: *weight,
            });
        }
        code_records.push(CodeRecord {
            code_off: code_off as u32,
            code_len: code.len() as u32,
            first_entry: first_entry as u32,
            entry_len: (entries.len() - first_entry) as u32,
        });
    }

    let codes = codes.into_boxed_slice();
    let code_records = code_records.into_boxed_slice();
    let entries = entries.into_boxed_slice();
    let surfaces = surfaces.into_boxed_slice();
    let range_max = DictionaryData::build_range_max(&code_records, &entries);
    DictionaryData {
        codes,
        code_records,
        entries,
        surfaces,
        range_max,
        max_code_len,
    }
}

fn rebuild_filtered(data: &DictionaryData, keep: impl Fn(&str) -> bool) -> DictionaryData {
    let mut codes = Vec::with_capacity(data.codes.len());
    let mut surfaces = Vec::with_capacity(data.surfaces.len());
    let mut entries = Vec::with_capacity(data.entries.len());
    let mut code_records = Vec::with_capacity(data.code_count());
    let mut max_code_len = 0usize;

    for code_index in 0..data.code_count() {
        let code = data.code(code_index);
        let first_entry = entries.len();
        for entry in data.code_entries(code_index) {
            if !keep(entry.surface) {
                continue;
            }
            let surface_off = surfaces.len();
            surfaces.extend_from_slice(entry.surface.as_bytes());
            entries.push(EntryRecord {
                surface_off: surface_off as u32,
                surface_len: entry.surface.len() as u32,
                weight: entry.weight,
            });
        }
        let entry_len = entries.len() - first_entry;
        if entry_len == 0 {
            continue;
        }
        let code_off = codes.len();
        codes.extend_from_slice(code.as_bytes());
        max_code_len = max_code_len.max(code.len());
        code_records.push(CodeRecord {
            code_off: code_off as u32,
            code_len: code.len() as u32,
            first_entry: first_entry as u32,
            entry_len: entry_len as u32,
        });
    }

    let codes = codes.into_boxed_slice();
    let code_records = code_records.into_boxed_slice();
    let entries = entries.into_boxed_slice();
    let surfaces = surfaces.into_boxed_slice();
    let range_max = DictionaryData::build_range_max(&code_records, &entries);
    DictionaryData {
        codes,
        code_records,
        entries,
        surfaces,
        range_max,
        max_code_len,
    }
}

fn rebuild_boosted(data: &DictionaryData, delta: u64) -> DictionaryData {
    let codes = data.codes.clone();
    let code_records = data.code_records.clone();
    let surfaces = data.surfaces.clone();
    let mut entries = data.entries.clone();
    for entry in &mut entries {
        entry.weight = entry.weight.saturating_add(delta);
    }
    for record in &code_records {
        let start = record.first_entry as usize;
        let end = start + record.entry_len as usize;
        sort_entry_group(&mut entries[start..end], &surfaces);
    }
    let range_max = DictionaryData::build_range_max(&code_records, &entries);
    DictionaryData {
        codes,
        code_records,
        entries,
        surfaces,
        range_max,
        max_code_len: data.max_code_len,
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
            .map(|entry| entry.surface)
            .collect();
        assert_eq!(surfaces, ["我", "握", "窝"]);
    }

    #[test]
    fn duplicate_pair_keeps_best_weight() {
        let dictionary =
            Dictionary::parse_tsv("wo\t我\t10\nwo\t我\t99\n").expect("valid dictionary");
        assert_eq!(dictionary.len(), 1);
        assert_eq!(dictionary.exact("wo").first().unwrap().weight, 99);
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
    fn prefix_ranked_finds_global_top_not_lexicographic_edges() {
        let mut rows = vec![
            ("za".to_owned(), "杂".to_owned(), 1),
            ("zz".to_owned(), "最".to_owned(), 900),
        ];
        for index in 0..50 {
            rows.push((format!("za{index:02}"), format!("字{index}"), 100));
        }
        let dictionary = Dictionary::from_rows(rows);
        let ranked = dictionary.prefix_ranked("z", 8, 3);
        assert_eq!(ranked.len(), 3);
        assert_eq!(ranked[0].1.surface, "最");
        assert_eq!(ranked[0].0, "zz");
    }

    #[test]
    fn rejects_malformed_rows() {
        // A missing weight is allowed and means zero; a bad weight is not.
        let dictionary = Dictionary::parse_tsv("wo\t我\n").expect("weight is optional");
        assert_eq!(dictionary.exact("wo").first().unwrap().weight, 0);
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
    fn malformed_line_numbers_survive_parallel_chunking() {
        let mut text = String::new();
        for index in 0..10_000 {
            text.push_str(&format!("w{index}\t我{index}\t1\n"));
        }
        text.push_str("bad line\n");
        let error = Dictionary::parse_tsv(&text).expect_err("malformed line");
        assert!(matches!(
            error,
            DictError::MalformedLine { line: 10_001, .. }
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
            .map(|entry| entry.surface)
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
        assert_eq!(dictionary.exact("かに").first().unwrap().surface, "蟹");
    }

    #[test]
    fn kana_codes_are_valid() {
        let dictionary = Dictionary::parse_tsv("かに\t蟹\t10\n").expect("valid");
        assert_eq!(dictionary.exact("かに").first().unwrap().surface, "蟹");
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
        assert_eq!(parsed.exact("かに").first().unwrap().surface, "蟹");
    }

    #[test]
    fn merge_overrides_existing_weights() {
        let mut dictionary = Dictionary::parse_tsv("wo\t我\t100\n").expect("valid");
        let user = Dictionary::parse_tsv("wo\t我\t1\nwo\t窝\t50\n").expect("valid");
        dictionary.merge_override(user);
        assert_eq!(dictionary.exact("wo").first().unwrap().surface, "窝");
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
        assert_eq!(dictionary.exact("wo").first().unwrap().weight, 50);
        assert_eq!(dictionary.exact("ni").first().unwrap().surface, "你");
        assert_eq!(dictionary.len(), 2);
    }

    #[test]
    fn inserts_and_removes_surfaces() {
        let mut dictionary = Dictionary::parse_tsv("wo\t我\t1\n").expect("valid");
        dictionary.insert("ni", "你", 10);
        assert_eq!(dictionary.exact("ni").first().unwrap().weight, 10);
        assert_eq!(dictionary.remove_surface("我"), 1);
        assert!(!dictionary.exact_surface("我"));
        assert!(!dictionary.contains_code("wo"));
        assert_eq!(dictionary.len(), 1);
    }

    #[test]
    fn clone_is_shared_until_mutated() {
        let dictionary = Dictionary::parse_tsv("wo\t我\t1\n").expect("valid");
        let mut clone = dictionary.clone();
        assert!(Arc::ptr_eq(&dictionary.data, &clone.data));
        clone.insert("ni", "你", 5);
        assert!(!Arc::ptr_eq(&dictionary.data, &clone.data));
        assert_eq!(clone.len(), 2);
        assert_eq!(dictionary.len(), 1);
    }

    #[test]
    fn loads_multiple_files_with_filter_and_chunking() {
        let directory = tempfile::tempdir().expect("tempdir");
        let first = directory.path().join("a.tsv");
        let second = directory.path().join("b.tsv");
        let mut large = String::new();
        for index in 0..20_000 {
            large.push_str(&format!("a{index}\t字{index}\t{index}\n"));
        }
        fs::write(&first, &large).expect("write first");
        fs::write(&second, "a1\t新\t999999\nzz\tA\t1\nzz\t最\t5\n").expect("write second");
        let dictionary =
            Dictionary::load_many_filtered(&[first, second], miuni_cjk::is_all_unified_ideographs)
                .expect("load");
        assert_eq!(dictionary.exact("a1").first().unwrap().surface, "新");
        assert_eq!(dictionary.exact("a1").first().unwrap().weight, 999_999);
        assert_eq!(dictionary.exact("zz").len(), 1);
        assert_eq!(dictionary.exact("zz").first().unwrap().surface, "最");
    }

    #[test]
    fn sorted_loader_dedupes_filters_and_falls_back_for_unsorted_input() {
        let directory = tempfile::tempdir().expect("tempdir");
        let first = directory.path().join("sorted.tsv");
        let second = directory.path().join("unsorted.tsv");
        fs::write(
            &first,
            "a\t啊\t5\na\t阿\t10\na\t阿\t20\nzz\tA\t1\nzz\t最\t7\n",
        )
        .expect("write");
        let sorted = Dictionary::load_sorted_filtered(&first, miuni_cjk::is_all_unified_ideographs)
            .expect("sorted load");
        assert_eq!(sorted.exact("a").len(), 2);
        assert_eq!(sorted.exact("a").first().unwrap().surface, "阿");
        assert_eq!(sorted.exact("a").first().unwrap().weight, 20);
        assert_eq!(sorted.exact("zz").len(), 1);
        assert_eq!(sorted.exact("zz").first().unwrap().surface, "最");

        fs::write(&second, "zz\t最\t3\na\t呵\t2\n").expect("write");
        let fallback =
            Dictionary::load_sorted_filtered(&second, miuni_cjk::is_all_unified_ideographs)
                .expect("unsorted fallback");
        let expected = Dictionary::parse_tsv("zz\t最\t3\na\t呵\t2\n").expect("reference");
        assert_eq!(fallback.to_tsv(), expected.to_tsv());

        fs::write(&second, "a\t阿\t1\nb\t贝\tnot-a-number\n").expect("write");
        let error = Dictionary::load_sorted_filtered(&second, miuni_cjk::is_all_unified_ideographs)
            .expect_err("malformed line");
        assert!(matches!(error, DictError::MalformedLine { line: 2, .. }));
    }

    #[test]
    fn sorted_many_merges_duplicate_codes_across_files() {
        let directory = tempfile::tempdir().expect("tempdir");
        let first = directory.path().join("one.tsv");
        let second = directory.path().join("two.tsv");
        fs::write(&first, "a\t阿\t1\nb\t波\t5\n").expect("write");
        fs::write(&second, "a\t阿\t9\na\t啊\t3\nc\t词\t2\n").expect("write");
        let dictionary = Dictionary::load_many_sorted_filtered(
            &[&first, &second],
            miuni_cjk::is_all_unified_ideographs,
        )
        .expect("merged");
        assert_eq!(dictionary.exact("a").first().unwrap().weight, 9);
        assert_eq!(dictionary.exact("a").len(), 2);
        assert_eq!(dictionary.code_count(), 3);
    }

    #[test]
    fn prefix_ranked_matches_brute_force_across_tree_levels() {
        let mut rows = Vec::new();
        for group in 0..1_200usize {
            let code = match group % 4 {
                0 => format!("a{group:04}"),
                1 => format!("ab{group:03}"),
                2 => format!("z{group:04}"),
                _ => format!("か{group:04}"),
            };
            for entry in 0..=(group % 2) {
                rows.push((
                    code.clone(),
                    format!("字{group}x{entry}"),
                    ((group * 37 + entry * 101) % 1000) as u64,
                ));
            }
        }
        let dictionary = Dictionary::from_rows(rows);
        for prefix in ["", "a", "ab", "z", "か", "none"] {
            for limit in [1usize, 8, 64] {
                let got = dictionary.prefix_ranked(prefix, 100_000, limit);
                let mut expected: Vec<(&str, DictEntry<'_>)> = dictionary
                    .iter()
                    .filter(|(code, _)| code.starts_with(prefix))
                    .flat_map(|(code, entries)| entries.into_iter().map(move |entry| (code, entry)))
                    .collect();
                expected.sort_by(|left, right| {
                    right
                        .1
                        .weight
                        .cmp(&left.1.weight)
                        .then_with(|| left.0.cmp(right.0))
                        .then_with(|| right.1.surface.len().cmp(&left.1.surface.len()))
                        .then_with(|| left.1.surface.cmp(right.1.surface))
                });
                expected.truncate(limit);
                assert_eq!(got, expected, "prefix={prefix:?} limit={limit}");
            }
        }
    }
}

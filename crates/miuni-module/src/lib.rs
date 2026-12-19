//! Input scheme interface and lattice edge types.

use std::collections::HashSet;

use miuni_core::{Assembly, BytePos, ContentPurpose, LanguageId, ModuleId};

/// Metadata for a registered input scheme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModuleDescriptor {
    pub id: ModuleId,
    pub language: LanguageId,
    pub display_name: &'static str,
}

/// Context passed to every module during analysis.
#[derive(Clone, Debug)]
pub struct ModuleContext<'a> {
    pub surrounding_text: &'a str,
    pub content_purpose: ContentPurpose,
}

/// Whether an edge can be committed immediately or is still composing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Completion {
    Complete,
    Partial,
    LiteralFallback,
}

/// A candidate edge in the mixed-language lattice.
#[derive(Clone, Debug, PartialEq)]
pub struct LatticeEdge {
    pub start: BytePos,
    pub end: BytePos,
    pub module: ModuleId,
    pub language: LanguageId,
    pub surface: String,
    /// Negative log probability. Lower is better.
    pub cost: f32,
    pub completion: Completion,
    pub reading: Option<String>,
}

impl LatticeEdge {
    pub fn new(
        start: BytePos,
        end: BytePos,
        module: ModuleId,
        language: LanguageId,
        surface: impl Into<String>,
        cost: f32,
        completion: Completion,
    ) -> Self {
        Self {
            start,
            end,
            module,
            language,
            surface: surface.into(),
            cost,
            completion,
            reading: None,
        }
    }

    pub fn with_reading(mut self, reading: impl Into<String>) -> Self {
        self.reading = Some(reading.into());
        self
    }
}

/// Keep the cheapest edge for every `(start, end, surface)` and cap the result.
///
/// The stable cost sort preserves the module's original rank order for equal
/// costs, while the hash set makes deduplication linear instead of the old
/// O(n²) scan over every edge.
pub fn dedup_edges(mut edges: Vec<LatticeEdge>, limit: usize) -> Vec<LatticeEdge> {
    if edges.is_empty() || limit == 0 {
        return Vec::new();
    }
    edges.sort_by(|left, right| left.cost.total_cmp(&right.cost));
    let mut seen = HashSet::with_capacity(edges.len());
    let mut keep = Vec::with_capacity(limit.min(edges.len()));
    for (index, edge) in edges.iter().enumerate() {
        if seen.insert((edge.start, edge.end, edge.surface.as_str())) {
            keep.push(index);
            if keep.len() == limit {
                break;
            }
        }
    }
    drop(seen);
    let mut slots: Vec<Option<LatticeEdge>> = edges.into_iter().map(Some).collect();
    keep.into_iter()
        .filter_map(|index| slots[index].take())
        .collect()
}

/// A language/scheme module. Implementations should be stateless with respect to
/// the raw buffer; the coordinator owns composition state.
pub trait ImeModule: Send + Sync {
    fn descriptor(&self) -> ModuleDescriptor;

    fn analyze(&self, input: &str, start: BytePos, ctx: &ModuleContext<'_>) -> Vec<LatticeEdge>;
}

/// Per-position scores aligned with the languages of one assembly.
///
/// Row length equals `languages().len()`, and rows are indexed by byte offset.
/// Keeping the language list alongside the rows is what makes an arbitrary
/// 1..=3 selection possible; nothing here assumes a fixed language set.
#[derive(Clone, Debug, PartialEq)]
pub struct PriorScores {
    languages: Vec<LanguageId>,
    rows: Vec<Box<[f32]>>,
}

impl PriorScores {
    pub fn new(languages: Vec<LanguageId>, rows: Vec<Box<[f32]>>) -> Self {
        debug_assert!(
            rows.iter().all(|row| row.len() == languages.len()),
            "prior row length must match the assembly language count"
        );
        Self { languages, rows }
    }

    /// Zero prior for `buffer_len` bytes, e.g. when no model is available.
    pub fn empty(languages: Vec<LanguageId>, buffer_len: usize) -> Self {
        let width = languages.len();
        Self {
            languages,
            rows: (0..buffer_len)
                .map(|_| vec![0.0; width].into_boxed_slice())
                .collect(),
        }
    }

    pub fn languages(&self) -> &[LanguageId] {
        &self.languages
    }

    pub fn row(&self, byte: usize) -> Option<&[f32]> {
        self.rows.get(byte).map(|row| row.as_ref())
    }

    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    /// Slot index for a language in this particular selection.
    pub fn index_of(&self, language: LanguageId) -> Option<usize> {
        self.languages
            .iter()
            .position(|candidate| *candidate == language)
    }

    /// Rebuild against a different selection, dropping rows for languages that
    /// are no longer present. Used when the user swaps a language mid-session.
    pub fn retain(&self, languages: &[LanguageId]) -> Self {
        let mut rows = Vec::with_capacity(self.rows.len());
        for row in &self.rows {
            let mut mapped = Vec::with_capacity(languages.len());
            for language in languages {
                match self.index_of(*language) {
                    Some(index) => mapped.push(row[index]),
                    None => mapped.push(0.0),
                }
            }
            rows.push(mapped.into_boxed_slice());
        }
        Self::new(languages.to_vec(), rows)
    }
}

/// A per-language scorer. One implementation exists per language, independent
/// of which other languages happen to be selected.
pub trait LanguageScorer: Send + Sync {
    fn language(&self) -> LanguageId;

    /// Log evidence per byte position for this language only.
    fn score(&self, buffer: &str) -> Vec<f32>;

    /// Structural evidence for one candidate span of this language.
    ///
    /// This is where syllable and dictionary legality belongs: `woyong` is a
    /// legal pinyin span, `woyon` is not, `rust` is a word, `grust` is not.
    /// Returning `None` means the language has no structural model.
    fn span_evidence(&self, _span: &str) -> Option<f32> {
        None
    }
}

/// Optional learned prior consumed by the lattice decoder.
///
/// Called with the current assembly on every analysis, so the selection can be
/// changed at runtime without rebuilding or retraining anything.
pub trait LanguagePrior: Send + Sync {
    fn score(&self, buffer: &str, assembly: &Assembly) -> PriorScores;

    /// Structural evidence for a span of `language`, delegated to that
    /// language's scorer. Default: no structural model.
    fn span_evidence(&self, _language: LanguageId, _span: &str) -> Option<f32> {
        None
    }
}

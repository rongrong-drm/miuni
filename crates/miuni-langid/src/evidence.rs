//! Syllable and dictionary evidence for per-language scorers.
//!
//! Language *probability* per byte is answered by the n-gram model. Language
//! *structure* is a property of a candidate span, not of a single byte: a byte
//! inside `yong` is still Chinese even though no syllable starts there. So the
//! tables here answer a different question, attached to the same scorer:
//!
//! - `woyong` fully segments into pinyin syllables -> positive evidence
//! - `woyon` does not -> negative evidence
//! - `rust` is an English word -> positive evidence
//! - `grust` is neither a word nor a word prefix -> negative evidence
//!
//! The coordinator adds this to the cost of the lattice edge that produced the
//! span, which is where a span-level signal belongs.

use std::collections::HashSet;

use miuni_core::LanguageId;
use miuni_module::LanguageScorer;

use crate::NgramScorer;

/// A set of legal syllables for one language.
#[derive(Clone, Debug)]
pub struct SyllableTable {
    language: LanguageId,
    syllables: HashSet<&'static str>,
    prefixes: HashSet<&'static str>,
    max_len: usize,
}

impl SyllableTable {
    pub fn new(language: LanguageId, syllables: &'static [&'static str]) -> Self {
        let mut set = HashSet::with_capacity(syllables.len());
        let mut prefixes = HashSet::new();
        let mut max_len = 1;

        for syllable in syllables {
            if syllable.is_empty() || !syllable.bytes().all(|byte| byte.is_ascii_alphabetic()) {
                continue;
            }
            set.insert(*syllable);
            max_len = max_len.max(syllable.len());
            for end in 1..=syllable.len() {
                prefixes.insert(&syllable[..end]);
            }
        }

        Self {
            language,
            syllables: set,
            prefixes,
            max_len,
        }
    }

    pub fn language(&self) -> LanguageId {
        self.language
    }

    pub fn len(&self) -> usize {
        self.syllables.len()
    }

    pub fn is_empty(&self) -> bool {
        self.syllables.is_empty()
    }

    pub fn max_len(&self) -> usize {
        self.max_len
    }

    pub fn contains(&self, text: &str) -> bool {
        self.syllables.contains(text)
    }

    /// True when `text` is a prefix of some syllable, i.e. still typeable.
    pub fn is_prefix(&self, text: &str) -> bool {
        text.is_empty() || self.prefixes.contains(text)
    }

    /// Number of syllables needed to cover `text`, or `None` if impossible.
    pub fn segment_count(&self, text: &str) -> Option<usize> {
        if self.syllables.is_empty() || text.is_empty() {
            return None;
        }

        let bytes = text.as_bytes();
        let mut best: Vec<Option<usize>> = vec![None; bytes.len() + 1];
        best[0] = Some(0);

        for start in 0..bytes.len() {
            let Some(count) = best[start] else {
                continue;
            };
            for len in 1..=self.max_len {
                let end = start + len;
                if end > bytes.len() {
                    break;
                }
                if self.syllables.contains(&text[start..end]) {
                    let candidate = count + 1;
                    if best[end].is_none_or(|current| candidate < current) {
                        best[end] = Some(candidate);
                    }
                }
            }
        }

        best[bytes.len()]
    }

    /// Longest prefix of `text` that can be split entirely into syllables.
    pub fn max_segmentable_prefix(&self, text: &str) -> usize {
        if self.syllables.is_empty() || text.is_empty() {
            return 0;
        }

        let bytes = text.as_bytes();
        let mut reachable = vec![false; bytes.len() + 1];
        reachable[0] = true;
        let mut best = 0;

        for start in 0..bytes.len() {
            if !reachable[start] {
                continue;
            }
            best = best.max(start);
            for len in 1..=self.max_len {
                let end = start + len;
                if end > bytes.len() {
                    break;
                }
                if self.syllables.contains(&text[start..end]) {
                    reachable[end] = true;
                }
            }
        }

        if reachable[bytes.len()] {
            bytes.len()
        } else {
            best
        }
    }

    pub fn fully_segmentable(&self, text: &str) -> bool {
        !text.is_empty() && self.segment_count(text).is_some()
    }
}

/// A word list for one language.
#[derive(Clone, Debug)]
pub struct WordTable {
    language: LanguageId,
    words: HashSet<&'static str>,
    prefixes: HashSet<&'static str>,
}

impl WordTable {
    pub fn new(language: LanguageId, words: &'static [&'static str]) -> Self {
        let mut set = HashSet::with_capacity(words.len());
        let mut prefixes = HashSet::new();

        for word in words {
            // One- and two-letter entries are almost always syllables, and
            // treating them as words would reward fragmenting a legal span.
            if word.len() < 3 || !word.bytes().all(|byte| byte.is_ascii_alphabetic()) {
                continue;
            }
            set.insert(*word);
            for end in 1..=word.len() {
                prefixes.insert(&word[..end]);
            }
        }

        Self {
            language,
            words: set,
            prefixes,
        }
    }

    pub fn language(&self) -> LanguageId {
        self.language
    }

    pub fn len(&self) -> usize {
        self.words.len()
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    pub fn exact(&self, text: &str) -> bool {
        self.words.contains(text)
    }

    pub fn is_prefix(&self, text: &str) -> bool {
        text.is_empty() || self.prefixes.contains(text)
    }
}

/// Weights for the structural evidence.
#[derive(Clone, Copy, Debug)]
pub struct EvidenceConfig {
    /// Evidence for a span that is a complete legal structure.
    pub complete_bonus: f32,
    /// Evidence lost per uncovered fraction of a span.
    pub incomplete_penalty: f32,
    /// Extra evidence per extra syllable, so longer legal spans are not worse.
    pub per_syllable_bonus: f32,
    /// Evidence for an exact dictionary word.
    pub word_bonus: f32,
    /// Evidence for a token that is still a word prefix.
    pub word_prefix_bonus: f32,
    /// Evidence for a token that is neither.
    pub word_penalty: f32,
}

impl Default for EvidenceConfig {
    fn default() -> Self {
        Self {
            complete_bonus: 0.5,
            incomplete_penalty: 2.0,
            per_syllable_bonus: 0.05,
            word_bonus: 0.9,
            word_prefix_bonus: 0.1,
            word_penalty: -0.3,
        }
    }
}

impl EvidenceConfig {
    pub fn syllables_only() -> Self {
        Self {
            word_bonus: 0.0,
            word_prefix_bonus: 0.0,
            word_penalty: 0.0,
            ..Self::default()
        }
    }
}

/// Per-language scorer combining n-gram probability and structural evidence.
#[derive(Clone, Debug)]
pub struct EvidenceScorer {
    language: LanguageId,
    ngram: NgramScorer,
    syllables: Option<SyllableTable>,
    words: Option<WordTable>,
    config: EvidenceConfig,
}

impl EvidenceScorer {
    pub fn ngram_only(language: LanguageId, ngram: NgramScorer) -> Self {
        Self {
            language,
            ngram,
            syllables: None,
            words: None,
            config: EvidenceConfig::default(),
        }
    }

    pub fn with_tables(
        language: LanguageId,
        ngram: NgramScorer,
        syllables: Option<SyllableTable>,
        words: Option<WordTable>,
        config: EvidenceConfig,
    ) -> Self {
        Self {
            language,
            ngram,
            syllables,
            words,
            config,
        }
    }

    pub fn entries(&self) -> usize {
        self.ngram.entries()
            + self.syllables.as_ref().map_or(0, SyllableTable::len)
            + self.words.as_ref().map_or(0, WordTable::len)
    }

    fn syllable_evidence(&self, table: &SyllableTable, span: &str) -> f32 {
        match table.segment_count(span) {
            Some(count) => {
                self.config.complete_bonus + self.config.per_syllable_bonus * count as f32
            }
            None => {
                let covered = table.max_segmentable_prefix(span) as f32 / span.len().max(1) as f32;
                -self.config.incomplete_penalty * (1.0 - covered)
            }
        }
    }

    fn word_evidence(&self, table: &WordTable, span: &str) -> f32 {
        let token = alpha_token(span);
        let token = if token.is_empty() { span } else { token };
        if table.exact(token) {
            self.config.word_bonus
        } else if table.is_prefix(token) {
            self.config.word_prefix_bonus
        } else {
            self.config.word_penalty
        }
    }
}

impl LanguageScorer for EvidenceScorer {
    fn language(&self) -> LanguageId {
        self.language
    }

    fn score(&self, buffer: &str) -> Vec<f32> {
        self.ngram.score(buffer)
    }

    fn span_evidence(&self, span: &str) -> Option<f32> {
        if span.is_empty() {
            return None;
        }

        let syllable = self
            .syllables
            .as_ref()
            .map(|table| self.syllable_evidence(table, span));
        let word = self
            .words
            .as_ref()
            .map(|table| self.word_evidence(table, span));

        match (syllable, word) {
            // Take the stronger signal instead of stacking them, so a legal
            // syllable span is not dragged down by an incomplete word list.
            (Some(syllable), Some(word)) => Some(syllable.max(word)),
            (Some(syllable), None) => Some(syllable),
            (None, Some(word)) => Some(word),
            (None, None) => None,
        }
    }
}

fn alpha_token(text: &str) -> &str {
    let end = text
        .bytes()
        .take(24)
        .take_while(u8::is_ascii_alphabetic)
        .count();
    &text[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pinyin() -> SyllableTable {
        SyllableTable::new(
            LanguageId::ZH,
            &[
                "wo", "yong", "zhong", "guo", "ni", "hao", "shi", "jie", "ru", "yo",
            ],
        )
    }

    fn english() -> WordTable {
        WordTable::new(LanguageId::EN, &["rust", "linux", "hello", "help"])
    }

    fn zh_scorer() -> EvidenceScorer {
        let training = ["woyong", "zhongguo"];
        let ngram = NgramScorer::train(LanguageId::ZH, &training.map(str::to_owned), 3, 4, 0.1);
        EvidenceScorer::with_tables(
            LanguageId::ZH,
            ngram,
            Some(pinyin()),
            None,
            EvidenceConfig::default(),
        )
    }

    fn en_scorer() -> EvidenceScorer {
        let training = ["rust", "linux"];
        let ngram = NgramScorer::train(LanguageId::EN, &training.map(str::to_owned), 3, 4, 0.1);
        EvidenceScorer::with_tables(
            LanguageId::EN,
            ngram,
            None,
            Some(english()),
            EvidenceConfig::default(),
        )
    }

    #[test]
    fn syllable_table_segments_complete_spans() {
        let table = pinyin();
        assert!(table.fully_segmentable("woyong"));
        assert!(table.fully_segmentable("zhongguo"));
        assert_eq!(table.segment_count("woyong"), Some(2));
        assert!(!table.fully_segmentable("woyon"));
    }

    #[test]
    fn syllable_table_reports_longest_covered_prefix() {
        let table = pinyin();
        // "wo" + "yong" + "ru" is legal, the trailing "st" is not.
        assert_eq!(table.max_segmentable_prefix("woyongrust"), 8);
        assert_eq!(table.max_segmentable_prefix("xyz"), 0);
    }

    #[test]
    fn word_table_distinguishes_exact_prefix_and_unknown() {
        let table = english();
        assert!(table.exact("rust"));
        assert!(!table.exact("grust"));
        assert!(table.is_prefix("rus"));
        assert!(!table.is_prefix("grust"));
    }

    #[test]
    fn syllable_span_evidence_separates_legal_and_illegal_spans() {
        let scorer = zh_scorer();
        let legal = scorer.span_evidence("woyong").expect("scored");
        let illegal = scorer.span_evidence("woyon").expect("scored");
        assert!(legal > 0.0);
        assert!(illegal < 0.0);
        assert!(legal > illegal);
    }

    #[test]
    fn word_span_evidence_separates_words_and_noise() {
        let scorer = en_scorer();
        let word = scorer.span_evidence("rust").expect("scored");
        let noise = scorer.span_evidence("grust").expect("scored");
        assert!(word > 0.0);
        assert!(noise < 0.0);
    }

    #[test]
    fn scorer_without_tables_has_no_span_evidence() {
        let ngram = NgramScorer::train(LanguageId::EN, &["rust".to_owned()], 3, 4, 0.1);
        let scorer = EvidenceScorer::ngram_only(LanguageId::EN, ngram);
        assert_eq!(scorer.span_evidence("rust"), None);
    }
}

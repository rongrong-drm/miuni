//! CPU n-gram scorers and the assembly composition layer.
//!
//! The model side is a *bank of independent per-language scorers*. The
//! composition side turns any `1` / `1+1` / `2+1` / `1+1+1` selection into one
//! per-position prior. Adding a language to the pool means adding a scorer plus
//! its data; nothing here enumerates combinations.

use std::collections::HashMap;
use std::sync::Arc;

use miuni_core::{Assembly, LanguageId};
use miuni_module::{LanguagePrior, LanguageScorer, PriorScores};

pub use evidence::{EvidenceConfig, EvidenceScorer, SyllableTable, WordTable};
pub use synthetic::{
    POOL, TrainingExample, TrainingSegment, ambiguous_examples, is_supported, mixed_examples,
    segments, syllable_inventory, word_inventory,
};

mod evidence;
mod synthetic;

const VOCAB_SIZE: usize = 28;
const OTHER_SYMBOL: u8 = 27;
const MAX_ORDER: usize = 4;

#[derive(Clone, Debug)]
struct NgramModel {
    /// `counts[n]` stores n-grams of length n, including the current symbol.
    counts: Vec<HashMap<u32, u32>>,
    /// `contexts[n]` stores contexts of length n.
    contexts: Vec<HashMap<u32, u32>>,
}

impl NgramModel {
    fn new(order: usize) -> Self {
        Self {
            counts: (0..=order).map(|_| HashMap::new()).collect(),
            contexts: (0..order).map(|_| HashMap::new()).collect(),
        }
    }

    fn entries(&self) -> usize {
        self.counts.iter().map(HashMap::len).sum()
    }

    fn observe(&mut self, order: usize, context: &[u8], symbol: u8) {
        let max_context = context.len().min(order - 1);
        for context_len in 0..=max_context {
            let suffix = &context[context.len() - context_len..];
            let mut ngram = suffix.to_vec();
            ngram.push(symbol);
            *self.counts[context_len + 1]
                .entry(encode_symbols(&ngram))
                .or_default() += 1;
            *self.contexts[context_len]
                .entry(encode_symbols(suffix))
                .or_default() += 1;
        }
    }

    fn probability(&self, order: usize, alpha: f32, context: &[u8], symbol: u8) -> f32 {
        let max_context = context.len().min(order - 1);
        let max_weight_context = (order - 1) as i32;
        let mut weighted = 0.0_f32;
        let mut weight_sum = 0.0_f32;

        for context_len in 0..=max_context {
            let suffix = &context[context.len() - context_len..];
            let mut ngram = suffix.to_vec();
            ngram.push(symbol);
            let count = self.counts[context_len + 1]
                .get(&encode_symbols(&ngram))
                .copied()
                .unwrap_or(0);
            let total = self.contexts[context_len]
                .get(&encode_symbols(suffix))
                .copied()
                .unwrap_or(0);
            let probability = (count as f32 + alpha) / (total as f32 + alpha * VOCAB_SIZE as f32);
            let weight = 0.5_f32.powi(max_weight_context - context_len as i32);
            weighted += probability * weight;
            weight_sum += weight;
        }

        weighted / weight_sum
    }
}

/// One language's character n-gram scorer.
///
/// Scores are raw mean log probabilities for this language alone. They are
/// deliberately *not* normalized across languages: normalization belongs to the
/// composition layer, which knows the active selection.
#[derive(Clone, Debug)]
pub struct NgramScorer {
    language: LanguageId,
    order: usize,
    window: usize,
    alpha: f32,
    model: NgramModel,
}

impl NgramScorer {
    pub fn train(
        language: LanguageId,
        segments: &[String],
        order: usize,
        window: usize,
        alpha: f32,
    ) -> Self {
        let order = order.clamp(1, MAX_ORDER);
        let mut scorer = Self {
            language,
            order,
            window: window.clamp(1, 8),
            alpha: alpha.max(f32::EPSILON),
            model: NgramModel::new(order),
        };

        for segment in segments {
            let mut context = Vec::with_capacity(order.saturating_sub(1));
            for byte in segment.bytes() {
                let symbol = encode_byte(byte);
                scorer.model.observe(order, &context, symbol);
                context.push(symbol);
                if context.len() >= order {
                    context.remove(0);
                }
            }
        }

        scorer
    }

    pub fn entries(&self) -> usize {
        self.model.entries()
    }

    fn window_log_probability(&self, bytes: &[u8], start: usize) -> f32 {
        let mut context = Vec::with_capacity(self.order.saturating_sub(1));
        let mut log_probability = 0.0_f32;
        let mut count = 0;

        for byte in bytes.iter().skip(start).take(self.window) {
            let symbol = encode_byte(*byte);
            let probability = self
                .model
                .probability(self.order, self.alpha, &context, symbol);
            log_probability += probability.max(1e-6).ln();
            context.push(symbol);
            if context.len() >= self.order {
                context.remove(0);
            }
            count += 1;
        }

        if count == 0 {
            0.0
        } else {
            log_probability / count as f32
        }
    }
}

impl LanguageScorer for NgramScorer {
    fn language(&self) -> LanguageId {
        self.language
    }

    fn score(&self, buffer: &str) -> Vec<f32> {
        let bytes = buffer.as_bytes();
        (0..bytes.len())
            .map(|start| self.window_log_probability(bytes, start))
            .collect()
    }
}

/// All per-language scorers available in this installation.
#[derive(Clone, Default)]
pub struct ScorerBank {
    scorers: HashMap<LanguageId, Arc<dyn LanguageScorer>>,
    sizes: HashMap<LanguageId, usize>,
    order: usize,
    window: usize,
    alpha: f32,
}

impl ScorerBank {
    pub fn new(order: usize, window: usize, alpha: f32) -> Self {
        Self {
            scorers: HashMap::new(),
            sizes: HashMap::new(),
            order: order.clamp(1, MAX_ORDER),
            window: window.clamp(1, 8),
            alpha,
        }
    }

    /// Add or replace one language using n-gram evidence only.
    pub fn add(&mut self, language: LanguageId, training_segments: &[String]) {
        let ngram = NgramScorer::train(
            language,
            training_segments,
            self.order,
            self.window,
            self.alpha,
        );
        let size = ngram.entries();
        self.insert(language, ngram, size);
    }

    /// Add or replace one language with syllable and dictionary evidence.
    ///
    /// Tables are looked up from the language's own inventory, so adding a
    /// language never changes another language's scorer.
    pub fn add_evidence(
        &mut self,
        language: LanguageId,
        training_segments: &[String],
        config: EvidenceConfig,
    ) {
        let ngram = NgramScorer::train(
            language,
            training_segments,
            self.order,
            self.window,
            self.alpha,
        );
        let syllables =
            syllable_inventory(language).map(|inventory| SyllableTable::new(language, inventory));
        // A neutral word configuration means "no dictionary evidence"; skip the
        // table entirely so it cannot neutralize syllable evidence via `max`.
        let use_words = config.word_bonus != 0.0
            || config.word_prefix_bonus != 0.0
            || config.word_penalty != 0.0;
        let words = use_words
            .then(|| word_inventory(language).map(|inventory| WordTable::new(language, inventory)))
            .flatten();
        let scorer = EvidenceScorer::with_tables(language, ngram, syllables, words, config);
        let size = scorer.entries();
        self.insert(language, scorer, size);
    }

    fn insert<S>(&mut self, language: LanguageId, scorer: S, size: usize)
    where
        S: LanguageScorer + 'static,
    {
        self.scorers.insert(language, Arc::new(scorer));
        self.sizes.insert(language, size);
    }

    pub fn languages(&self) -> Vec<LanguageId> {
        let mut languages: Vec<_> = self.scorers.keys().copied().collect();
        languages.sort_by_key(|language| language.as_str());
        languages
    }

    pub fn entries(&self) -> usize {
        self.sizes.values().sum()
    }

    pub fn score(&self, language: LanguageId, buffer: &str) -> Option<Vec<f32>> {
        self.scorers
            .get(&language)
            .map(|scorer| scorer.score(buffer))
    }

    pub fn span_evidence(&self, language: LanguageId, span: &str) -> Option<f32> {
        self.scorers
            .get(&language)
            .and_then(|scorer| scorer.span_evidence(span))
    }
}

/// Adapts a scorer bank to the decoder's prior interface.
///
/// The assembly is supplied per call, so swapping a language at runtime does not
/// rebuild or retrain anything.
#[derive(Clone)]
pub struct ComposedPrior {
    bank: Arc<ScorerBank>,
}

impl ComposedPrior {
    pub fn new(bank: Arc<ScorerBank>) -> Self {
        Self { bank }
    }

    pub fn bank(&self) -> &Arc<ScorerBank> {
        &self.bank
    }
}

impl LanguagePrior for ComposedPrior {
    fn score(&self, buffer: &str, assembly: &Assembly) -> PriorScores {
        let slots = assembly.slots();
        let per_language: Vec<Vec<f32>> = slots
            .iter()
            .map(|slot| {
                self.bank
                    .score(slot.language, buffer)
                    .unwrap_or_else(|| vec![0.0; buffer.len()])
            })
            .collect();

        // Transpose language-major scores into byte-major logits.
        let mut rows: Vec<Vec<f32>> = vec![Vec::with_capacity(slots.len()); buffer.len()];
        for (slot, scores) in slots.iter().zip(&per_language) {
            let weight = slot.weight.max(f32::EPSILON).ln();
            for (row, score) in rows.iter_mut().zip(scores) {
                row.push(score + weight);
            }
        }

        for row in &mut rows {
            let max = row.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            let log_sum_exp = max
                + row
                    .iter()
                    .map(|value| (value - max).exp())
                    .sum::<f32>()
                    .ln();
            for logit in row.iter_mut() {
                *logit -= log_sum_exp;
            }
        }

        let rows = rows.into_iter().map(Vec::into_boxed_slice).collect();
        PriorScores::new(slots.iter().map(|slot| slot.language).collect(), rows)
    }

    fn span_evidence(&self, language: LanguageId, span: &str) -> Option<f32> {
        self.bank.span_evidence(language, span)
    }
}

fn encode_byte(byte: u8) -> u8 {
    if byte.is_ascii_lowercase() {
        byte - b'a' + 1
    } else if byte.is_ascii_uppercase() {
        byte - b'A' + 1
    } else {
        OTHER_SYMBOL
    }
}

fn encode_symbols(symbols: &[u8]) -> u32 {
    let mut key = 0_u32;
    for symbol in symbols {
        key = (key << 5) | u32::from(*symbol);
    }
    key
}

#[cfg(test)]
mod tests {
    use super::*;
    use miuni_core::{BytePos, LanguageSlot, ModuleId};
    use miuni_engine::Coordinator;
    use miuni_lattice::DecoderConfig;
    use miuni_module::{Completion, ImeModule, LatticeEdge, ModuleContext, ModuleDescriptor};

    /// Emits every substring, so the decoder has to decide the boundary itself.
    struct AnySpan {
        language: LanguageId,
    }

    impl ImeModule for AnySpan {
        fn descriptor(&self) -> ModuleDescriptor {
            ModuleDescriptor {
                id: match self.language.as_str() {
                    "zh" => ModuleId("any-zh"),
                    _ => ModuleId("any-en"),
                },
                language: self.language,
                display_name: "any",
            }
        }

        fn analyze(
            &self,
            input: &str,
            start: BytePos,
            _ctx: &ModuleContext<'_>,
        ) -> Vec<LatticeEdge> {
            (start + 1..=input.len().min(start + 16))
                .map(|end| {
                    LatticeEdge::new(
                        start,
                        end,
                        self.descriptor().id,
                        self.language,
                        &input[start..end],
                        0.0,
                        Completion::Complete,
                    )
                })
                .collect()
        }
    }

    fn evidence_bank() -> Arc<ScorerBank> {
        let mut bank = ScorerBank::new(3, 4, 0.1);
        bank.add_evidence(
            LanguageId::ZH,
            &segments(LanguageId::ZH, 2_000, 11),
            EvidenceConfig::default(),
        );
        bank.add_evidence(
            LanguageId::EN,
            &segments(LanguageId::EN, 2_000, 12),
            EvidenceConfig::default(),
        );
        Arc::new(bank)
    }

    #[test]
    fn structural_evidence_finds_the_language_boundary() {
        let prior: Arc<dyn LanguagePrior> = Arc::new(ComposedPrior::new(evidence_bank()));
        let assembly = Assembly::try_new([
            LanguageSlot::new(LanguageId::ZH, 1.0),
            LanguageSlot::new(LanguageId::EN, 1.0),
        ])
        .expect("assembly");

        let mut coordinator = Coordinator::with_prior(
            vec![
                Box::new(AnySpan {
                    language: LanguageId::ZH,
                }),
                Box::new(AnySpan {
                    language: LanguageId::EN,
                }),
            ],
            prior,
            assembly,
            DecoderConfig {
                top_k: 1,
                language_weight_lambda: 1.0,
                switch_penalty: 0.5,
                partial_penalty: 0.0,
                language_prior_lambda: 1.0,
                span_evidence_lambda: 1.0,
            },
        );

        coordinator.push_text("woyongrust");
        let path = coordinator.candidates().first().expect("path");
        let segments = path
            .edges
            .iter()
            .map(|edge| (edge.language, edge.surface.as_str()))
            .collect::<Vec<_>>();

        assert_eq!(
            segments,
            vec![(LanguageId::ZH, "woyong"), (LanguageId::EN, "rust")]
        );
    }

    fn trained_bank() -> Arc<ScorerBank> {
        let mut bank = ScorerBank::new(3, 4, 0.1);
        for (index, language) in POOL.iter().enumerate() {
            bank.add(*language, &segments(*language, 3_000, 100 + index as u64));
        }
        Arc::new(bank)
    }

    fn assembly(languages: &[LanguageId]) -> Assembly {
        Assembly::try_new(
            languages
                .iter()
                .map(|language| LanguageSlot::new(*language, 1.0)),
        )
        .expect("valid assembly")
    }

    fn argmax(row: &[f32]) -> usize {
        row.iter()
            .enumerate()
            .max_by(|left, right| left.1.total_cmp(right.1))
            .map(|(index, _)| index)
            .expect("non-empty row")
    }

    #[test]
    fn each_language_scores_its_own_sample_highest() {
        let bank = trained_bank();
        for language in POOL {
            let samples = segments(*language, 8, 7);
            let mut wins = 0;
            for sample in &samples {
                let candidate = bank.score(*language, sample).expect("trained language");
                let best = candidate.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                let others: Vec<f32> = POOL
                    .iter()
                    .filter(|other| *other != language)
                    .filter_map(|other| bank.score(*other, sample))
                    .map(|scores| scores.iter().copied().fold(f32::NEG_INFINITY, f32::max))
                    .collect();
                if others.iter().all(|other| best > *other) {
                    wins += 1;
                }
            }
            assert!(wins >= 6, "{language}: only {wins}/8 samples won");
        }
    }

    #[test]
    fn prior_rows_follow_the_assembly_order() {
        let prior = ComposedPrior::new(trained_bank());
        let selection = assembly(&[LanguageId("ko"), LanguageId::ZH]);
        // A distinctly Korean romanization, not a pinyin-shaped one.
        let scores = prior.score("gamsahamnida", &selection);

        assert_eq!(scores.languages(), &[LanguageId("ko"), LanguageId::ZH]);
        assert_eq!(scores.index_of(LanguageId("ko")), Some(0));
        assert_eq!(scores.index_of(LanguageId::JA), None);
        assert_eq!(scores.row_count(), "gamsahamnida".len());
        assert_eq!(argmax(scores.row(0).unwrap()), 0);
    }

    #[test]
    fn prior_rows_are_normalized() {
        let prior = ComposedPrior::new(trained_bank());
        let scores = prior.score("woyongrust", &assembly(&[LanguageId::ZH, LanguageId::EN]));
        for byte in 0..scores.row_count() {
            let sum: f32 = scores.row(byte).unwrap().iter().map(|v| v.exp()).sum();
            assert!((sum - 1.0).abs() < 1e-5);
        }
    }

    #[test]
    fn weights_shift_the_posterior() {
        let prior = ComposedPrior::new(trained_bank());
        let neutral = prior.score("rust", &assembly(&[LanguageId::ZH, LanguageId::EN]));

        let boosted = assembly(&[LanguageId::ZH, LanguageId::EN])
            .with_weight(LanguageId::EN, 20.0)
            .expect("valid weight");
        let weighted = prior.score("rust", &boosted);

        let neutral_en = neutral.row(0).unwrap()[1];
        let weighted_en = weighted.row(0).unwrap()[1];
        assert!(weighted_en > neutral_en);
    }

    #[test]
    fn missing_language_scores_zero_without_panicking() {
        let bank = Arc::new(ScorerBank::new(3, 4, 0.1));
        let prior = ComposedPrior::new(bank);
        let scores = prior.score("abc", &assembly(&[LanguageId::ZH, LanguageId::EN]));
        // No scorer means equal evidence, so the row is uniform over the two slots.
        let uniform = -(2.0_f32.ln());
        let row = scores.row(0).expect("row");
        assert!(row.iter().all(|value| (*value - uniform).abs() < 1e-6));
    }

    #[test]
    fn single_and_pair_assemblies_work() {
        let prior = ComposedPrior::new(trained_bank());

        let single = prior.score("rust", &assembly(&[LanguageId::EN]));
        assert_eq!(single.languages(), &[LanguageId::EN]);
        assert!((single.row(0).unwrap()[0]).abs() < 1e-6);

        let pair = prior.score("rustlinux", &assembly(&[LanguageId::JA, LanguageId::EN]));
        assert_eq!(pair.languages(), &[LanguageId::JA, LanguageId::EN]);
        assert_eq!(pair.row(0).unwrap().len(), 2);
    }

    #[test]
    fn adding_a_language_leaves_existing_scorers_unchanged() {
        let mut bank = ScorerBank::new(3, 4, 0.1);
        bank.add(LanguageId::ZH, &segments(LanguageId::ZH, 500, 1));
        bank.add(LanguageId::EN, &segments(LanguageId::EN, 500, 2));
        let before = bank.score(LanguageId::ZH, "woyong").expect("zh");

        bank.add(LanguageId("ko"), &segments(LanguageId("ko"), 500, 3));
        let after = bank.score(LanguageId::ZH, "woyong").expect("zh");

        assert_eq!(before, after);
    }
}

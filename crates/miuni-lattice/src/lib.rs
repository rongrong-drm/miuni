//! Top-K decoding over a mixed-language lattice.

use std::collections::{HashMap, HashSet};

use miuni_core::{Assembly, LanguageId};
use miuni_module::{Completion, LatticeEdge, PriorScores};

/// Decoder parameters.
#[derive(Clone, Copy, Debug)]
pub struct DecoderConfig {
    pub top_k: usize,
    /// Strength of the language weight prior.
    pub language_weight_lambda: f32,
    /// Cost for switching to a different language within one composition.
    pub switch_penalty: f32,
    /// Extra cost for a path whose final edge is still composing.
    pub partial_penalty: f32,
    /// Strength of the optional learned per-position language prior.
    pub language_prior_lambda: f32,
    /// Strength of span-level structural evidence supplied by the coordinator.
    pub span_evidence_lambda: f32,
}

impl Default for DecoderConfig {
    fn default() -> Self {
        Self {
            top_k: 8,
            language_weight_lambda: 1.0,
            switch_penalty: 0.15,
            partial_penalty: 0.75,
            language_prior_lambda: 1.0,
            span_evidence_lambda: 1.0,
        }
    }
}

/// One complete path through the lattice.
#[derive(Clone, Debug)]
pub struct DecodedPath {
    pub edges: Vec<LatticeEdge>,
    pub cost: f32,
}

impl DecodedPath {
    pub fn surface(&self) -> String {
        self.edges
            .iter()
            .map(|edge| edge.surface.as_str())
            .collect()
    }

    pub fn is_complete(&self) -> bool {
        self.edges
            .iter()
            .all(|edge| edge.completion != Completion::Partial)
    }

    pub fn languages(&self) -> Vec<LanguageId> {
        let mut languages = Vec::new();
        for edge in &self.edges {
            if languages.last().copied() != Some(edge.language) {
                languages.push(edge.language);
            }
        }
        languages
    }
}

#[derive(Clone, Debug)]
struct PartialPath {
    edges: Vec<LatticeEdge>,
    cost: f32,
}

fn push_top_k(paths: &mut Vec<PartialPath>, candidate: PartialPath, top_k: usize) {
    if top_k == 0 {
        return;
    }

    let pos = paths
        .binary_search_by(|probe| probe.cost.total_cmp(&candidate.cost))
        .unwrap_or_else(|pos| pos);
    paths.insert(pos, candidate);
    paths.truncate(top_k);
}

/// Decode the best complete paths covering `input`.
///
/// Only languages present in `assembly` participate. Literal fallback edges are
/// always allowed so the user can always type the raw characters.
pub fn decode(
    input: &str,
    edges: &[LatticeEdge],
    assembly: &Assembly,
    config: DecoderConfig,
) -> Vec<DecodedPath> {
    decode_with_prior(input, edges, assembly, None, config)
}

/// Decode with an optional learned language prior.
pub fn decode_with_prior(
    input: &str,
    edges: &[LatticeEdge],
    assembly: &Assembly,
    priors: Option<&PriorScores>,
    config: DecoderConfig,
) -> Vec<DecodedPath> {
    if input.is_empty() || config.top_k == 0 {
        return Vec::new();
    }

    let mut by_start: Vec<Vec<&LatticeEdge>> = vec![Vec::new(); input.len() + 1];
    for edge in edges {
        if edge.start < edge.end
            && edge.end <= input.len()
            && input.is_char_boundary(edge.start)
            && input.is_char_boundary(edge.end)
        {
            by_start[edge.start].push(edge);
        }
    }

    // DP state: position -> previous language -> top-K partial paths.
    let mut states: Vec<HashMap<Option<LanguageId>, Vec<PartialPath>>> =
        (0..=input.len()).map(|_| HashMap::new()).collect();
    states[0].insert(
        None,
        vec![PartialPath {
            edges: Vec::new(),
            cost: 0.0,
        }],
    );

    for pos in 0..input.len() {
        if states[pos].is_empty() {
            continue;
        }

        let current_states = states[pos].clone();
        for (last_language, paths) in current_states {
            for path in paths {
                for edge in &by_start[pos] {
                    // Structural selection: a language outside the assembly does
                    // not compete at all, regardless of its weight. Fallback
                    // edges still pass through with a neutral weight.
                    let weight = match assembly.weight_of(edge.language) {
                        Some(weight) => weight,
                        None if edge.completion == Completion::LiteralFallback => 1.0,
                        None => continue,
                    };

                    let mut cost = path.cost + edge.cost;
                    if last_language != Some(edge.language) {
                        cost -= config.language_weight_lambda * weight.max(f32::EPSILON).ln();
                        if last_language.is_some() {
                            cost += config.switch_penalty;
                        }
                    }
                    if edge.completion == Completion::Partial {
                        cost += config.partial_penalty;
                    }
                    if let Some(priors) = priors {
                        if let Some(slot) = priors.index_of(edge.language) {
                            for byte in edge.start..edge.end {
                                if let Some(row) = priors.row(byte) {
                                    cost -= config.language_prior_lambda * row[slot];
                                }
                            }
                        }
                    }

                    let mut edges = path.edges.clone();
                    edges.push((*edge).clone());
                    push_top_k(
                        states[edge.end].entry(Some(edge.language)).or_default(),
                        PartialPath { edges, cost },
                        config.top_k,
                    );
                }
            }
        }
    }

    let mut final_paths: Vec<PartialPath> = states
        .pop()
        .expect("final lattice state")
        .into_values()
        .flatten()
        .collect();
    final_paths.sort_by(|a, b| a.cost.total_cmp(&b.cost));

    let mut seen_surfaces = HashSet::new();
    let mut result = Vec::new();
    for path in final_paths {
        let surface: String = path
            .edges
            .iter()
            .map(|edge| edge.surface.as_str())
            .collect();
        if seen_surfaces.insert(surface) {
            result.push(DecodedPath {
                edges: path.edges,
                cost: path.cost,
            });
            if result.len() == config.top_k {
                break;
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use miuni_core::{BytePos, LanguageSlot, ModuleId};
    use miuni_module::LatticeEdge;

    fn assembly(languages: &[LanguageId]) -> Assembly {
        Assembly::try_new(
            languages
                .iter()
                .map(|language| LanguageSlot::new(*language, 1.0)),
        )
        .expect("valid assembly")
    }

    fn zh_ja_en() -> Assembly {
        assembly(&[LanguageId::ZH, LanguageId::JA, LanguageId::EN])
    }

    fn edge(
        start: BytePos,
        end: BytePos,
        language: LanguageId,
        surface: &str,
        cost: f32,
    ) -> LatticeEdge {
        LatticeEdge::new(
            start,
            end,
            ModuleId("test"),
            language,
            surface,
            cost,
            Completion::Complete,
        )
    }

    #[test]
    fn decodes_mixed_chinese_and_english_path() {
        let input = "woyongrust";
        let edges = vec![
            edge(0, 6, LanguageId::ZH, "我用", 1.0),
            edge(6, 10, LanguageId::EN, "Rust", 0.5),
        ];

        let paths = decode(input, &edges, &zh_ja_en(), DecoderConfig::default());
        assert_eq!(paths.len(), 1);
        assert_eq!(paths[0].surface(), "我用Rust");
        assert_eq!(paths[0].languages(), vec![LanguageId::ZH, LanguageId::EN]);
    }

    #[test]
    fn language_weight_changes_winner() {
        let input = "a";
        let edges = vec![
            edge(0, 1, LanguageId::ZH, "中", 0.9),
            edge(0, 1, LanguageId::EN, "A", 1.0),
        ];

        let neutral = decode(input, &edges, &zh_ja_en(), DecoderConfig::default());
        assert_eq!(neutral[0].surface(), "中");

        let boosted_assembly = zh_ja_en()
            .with_weight(LanguageId::EN, 4.0)
            .expect("valid weight");
        let boosted = decode(input, &edges, &boosted_assembly, DecoderConfig::default());
        assert_eq!(boosted[0].surface(), "A");
    }

    #[test]
    fn switch_penalty_can_keep_one_language() {
        let input = "ab";
        let edges = vec![
            edge(0, 2, LanguageId::ZH, "中文", 1.0),
            edge(0, 1, LanguageId::ZH, "甲", 0.1),
            edge(1, 2, LanguageId::EN, "B", 0.1),
        ];

        let paths = decode(
            input,
            &edges,
            &zh_ja_en(),
            DecoderConfig {
                switch_penalty: 10.0,
                ..DecoderConfig::default()
            },
        );
        assert_eq!(paths[0].surface(), "中文");
    }

    #[test]
    fn partial_edge_is_penalized() {
        let input = "a";
        let mut partial = edge(0, 1, LanguageId::JA, "あ", 0.1);
        partial.completion = Completion::Partial;
        let edges = vec![partial, edge(0, 1, LanguageId::EN, "A", 0.5)];

        let paths = decode(input, &edges, &zh_ja_en(), DecoderConfig::default());
        assert_eq!(paths[0].surface(), "A");
        assert!(paths[0].is_complete());
    }

    #[test]
    fn learned_prior_changes_language_choice() {
        let input = "a";
        let edges = vec![
            edge(0, 1, LanguageId::ZH, "中", 0.5),
            edge(0, 1, LanguageId::EN, "A", 0.5),
        ];
        let priors = PriorScores::new(
            vec![LanguageId::ZH, LanguageId::JA, LanguageId::EN],
            vec![vec![-3.0, -3.0, -0.1].into_boxed_slice()],
        );
        let paths = decode_with_prior(
            input,
            &edges,
            &zh_ja_en(),
            Some(&priors),
            DecoderConfig::default(),
        );
        assert_eq!(paths[0].surface(), "A");
    }

    #[test]
    fn returns_nothing_without_full_coverage() {
        let paths = decode(
            "ab",
            &[edge(0, 1, LanguageId::EN, "A", 0.0)],
            &zh_ja_en(),
            DecoderConfig::default(),
        );
        assert!(paths.is_empty());
    }

    #[test]
    fn unselected_language_does_not_compete() {
        let input = "a";
        let edges = vec![
            edge(0, 1, LanguageId::ZH, "中", 0.0),
            edge(0, 1, LanguageId::EN, "A", 0.5),
        ];

        let only_english = assembly(&[LanguageId::EN]);
        let paths = decode(input, &edges, &only_english, DecoderConfig::default());
        assert_eq!(paths.len(), 1);
        assert_eq!(paths[0].surface(), "A");
    }

    #[test]
    fn prior_aligns_with_assembly_slot_order() {
        let input = "a";
        let edges = vec![
            edge(0, 1, LanguageId::ZH, "中", 0.5),
            edge(0, 1, LanguageId::EN, "A", 0.5),
        ];

        // English first: the prior row must follow this order, not a fixed one.
        let english_first = assembly(&[LanguageId::EN, LanguageId::ZH]);
        let priors = PriorScores::new(
            vec![LanguageId::EN, LanguageId::ZH],
            vec![vec![-0.1, -3.0].into_boxed_slice()],
        );
        let paths = decode_with_prior(
            input,
            &edges,
            &english_first,
            Some(&priors),
            DecoderConfig::default(),
        );
        assert_eq!(paths[0].surface(), "A");
    }
}

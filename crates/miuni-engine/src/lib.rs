//! Composition coordinator shared by standalone and mixed-language profiles.

use std::sync::Arc;

use rayon::prelude::*;

use miuni_core::{Assembly, ContentPurpose, LanguageId, LanguageSlot, ModuleId};
use miuni_lattice::{DecodeScratch, DecodedPath, DecoderConfig, decode_with_prior_in};
use miuni_module::{Completion, ImeModule, LanguagePrior, LatticeEdge, ModuleContext};

const LITERAL_MODULE: ModuleId = ModuleId("literal");

pub struct Coordinator {
    modules: Vec<Box<dyn ImeModule>>,
    assembly: Assembly,
    decoder_config: DecoderConfig,
    prior: Option<Arc<dyn LanguagePrior>>,
    buffer: String,
    candidates: Vec<DecodedPath>,
    selected: usize,
    surrounding_text: String,
    content_purpose: ContentPurpose,
    decode_scratch: DecodeScratch,
}

impl Coordinator {
    pub fn new(modules: Vec<Box<dyn ImeModule>>) -> Self {
        let assembly = default_assembly(&modules);
        Self::assemble(modules, assembly, None, DecoderConfig::default())
    }

    pub fn with_modules(modules: Vec<Box<dyn ImeModule>>, decoder_config: DecoderConfig) -> Self {
        let assembly = default_assembly(&modules);
        Self::assemble(modules, assembly, None, decoder_config)
    }

    /// Build a coordinator for an explicit selection (`1`, `1+1`, `2+1`, ...).
    pub fn with_prior(
        modules: Vec<Box<dyn ImeModule>>,
        prior: Arc<dyn LanguagePrior>,
        assembly: Assembly,
        decoder_config: DecoderConfig,
    ) -> Self {
        Self::assemble(modules, assembly, Some(prior), decoder_config)
    }

    fn assemble(
        modules: Vec<Box<dyn ImeModule>>,
        assembly: Assembly,
        prior: Option<Arc<dyn LanguagePrior>>,
        decoder_config: DecoderConfig,
    ) -> Self {
        Self {
            modules,
            assembly,
            decoder_config,
            prior,
            buffer: String::new(),
            candidates: Vec::new(),
            selected: 0,
            surrounding_text: String::new(),
            content_purpose: ContentPurpose::Normal,
            decode_scratch: DecodeScratch::default(),
        }
    }

    pub fn assembly(&self) -> &Assembly {
        &self.assembly
    }

    /// Swap the active selection. Modules, models and dictionaries are untouched.
    pub fn set_assembly(&mut self, assembly: Assembly) {
        self.assembly = assembly;
        self.reanalyze();
    }

    pub fn set_language_prior(&mut self, prior: Option<Arc<dyn LanguagePrior>>) {
        self.prior = prior;
        self.reanalyze();
    }

    /// Replace decoder weights/top-k without rebuilding modules.
    pub fn set_decoder_config(&mut self, config: DecoderConfig) {
        self.decoder_config = config;
        self.reanalyze();
    }

    pub fn decoder_config(&self) -> DecoderConfig {
        self.decoder_config
    }

    pub fn buffer(&self) -> &str {
        &self.buffer
    }

    pub fn is_empty(&self) -> bool {
        self.buffer.is_empty()
    }

    pub fn candidates(&self) -> &[DecodedPath] {
        &self.candidates
    }

    pub fn candidate_surfaces(&self) -> Vec<String> {
        self.candidates.iter().map(DecodedPath::surface).collect()
    }

    pub fn selected_index(&self) -> usize {
        self.selected
    }

    pub fn selected_surface(&self) -> Option<String> {
        self.candidates.get(self.selected).map(DecodedPath::surface)
    }

    pub fn set_surrounding_text(&mut self, text: String) {
        self.surrounding_text = text;
    }

    pub fn set_content_purpose(&mut self, purpose: ContentPurpose) {
        self.content_purpose = purpose;
    }

    /// Adjust one language's weight inside the current assembly.
    pub fn set_language_weight(&mut self, language: LanguageId, weight: f32) {
        if let Ok(assembly) = self.assembly.with_weight(language, weight) {
            self.assembly = assembly;
            self.reanalyze();
        }
    }

    pub fn push_char(&mut self, ch: char) {
        self.buffer.push(ch);
        self.reanalyze();
    }

    pub fn push_text(&mut self, text: &str) {
        self.buffer.push_str(text);
        self.reanalyze();
    }

    pub fn backspace(&mut self) {
        if self.buffer.pop().is_some() {
            self.reanalyze();
        }
    }

    pub fn clear(&mut self) {
        self.buffer.clear();
        self.candidates.clear();
        self.selected = 0;
    }

    pub fn cycle_candidate(&mut self) {
        if self.candidates.len() > 1 {
            self.selected = (self.selected + 1) % self.candidates.len();
        }
    }

    /// Select one candidate by index. Returns false when out of range.
    pub fn select(&mut self, index: usize) -> bool {
        if index < self.candidates.len() {
            self.selected = index;
            true
        } else {
            false
        }
    }

    pub fn commit_selected(&mut self) -> Option<String> {
        let text = self.selected_surface()?;
        self.clear();
        Some(text)
    }

    pub fn commit_raw(&mut self) -> Option<String> {
        if self.buffer.is_empty() {
            return None;
        }
        let text = std::mem::take(&mut self.buffer);
        self.candidates.clear();
        self.selected = 0;
        Some(text)
    }

    /// Commit whatever the candidate window currently shows: the selected
    /// candidate (slot 1 by default), or the raw buffer if there is none.
    pub fn commit_pending(&mut self) -> Option<String> {
        self.commit_selected().or_else(|| self.commit_raw())
    }

    fn reanalyze(&mut self) {
        if self.buffer.is_empty() {
            self.candidates.clear();
            self.selected = 0;
            return;
        }

        let ctx = ModuleContext {
            surrounding_text: &self.surrounding_text,
            content_purpose: self.content_purpose,
        };
        let starts: Vec<usize> = self.buffer.char_indices().map(|(start, _)| start).collect();
        let tasks_per_start = self.modules.len() + 1;
        let total_tasks = starts.len() * tasks_per_start;
        let mut edges = if total_tasks >= 4 && rayon::current_num_threads() > 1 {
            let parts: Vec<Vec<LatticeEdge>> = (0..total_tasks)
                .into_par_iter()
                .map(|task| {
                    let start = starts[task / tasks_per_start];
                    let slot = task % tasks_per_start;
                    match self.modules.get(slot) {
                        Some(module) => module.analyze(&self.buffer, start, &ctx),
                        None => vec![self.literal_edge(start)],
                    }
                })
                .collect();
            let capacity: usize = parts.iter().map(Vec::len).sum();
            let mut edges = Vec::with_capacity(capacity);
            for part in parts {
                edges.extend(part);
            }
            edges
        } else {
            let mut edges = Vec::new();
            for start in starts {
                edges.extend(self.analyze_at(start, &ctx));
            }
            edges
        };

        // Span-level structural evidence (syllables, dictionary words) belongs to
        // the edge that produced the span, not to individual bytes.
        if let Some(prior) = &self.prior {
            let scale = self.decoder_config.span_evidence_lambda;
            for edge in &mut edges {
                if edge.completion == Completion::LiteralFallback {
                    continue;
                }
                let span = &self.buffer[edge.start..edge.end];
                if let Some(evidence) = prior.span_evidence(edge.language, span) {
                    // Per byte, so splitting a legal span into several legal
                    // sub-spans neither gains nor loses evidence.
                    let bytes = (edge.end - edge.start) as f32;
                    edge.cost -= scale * evidence * bytes;
                }
            }
        }

        let priors = self
            .prior
            .as_ref()
            .map(|prior| prior.score(&self.buffer, &self.assembly));
        self.candidates = decode_with_prior_in(
            &self.buffer,
            &edges,
            &self.assembly,
            priors.as_ref(),
            self.decoder_config,
            &mut self.decode_scratch,
        );
        self.selected = 0;
    }

    /// Analyze every module at one start offset plus the literal fallback.
    fn analyze_at(&self, start: usize, ctx: &ModuleContext<'_>) -> Vec<LatticeEdge> {
        let mut edges = Vec::new();
        for module in &self.modules {
            edges.extend(module.analyze(&self.buffer, start, ctx));
        }
        edges.push(self.literal_edge(start));
        edges
    }

    /// Guarantee that every raw character remains typeable even when no
    /// language module recognizes the current sequence.
    fn literal_edge(&self, start: usize) -> LatticeEdge {
        let ch = self.buffer[start..].chars().next().expect("char boundary");
        LatticeEdge::new(
            start,
            start + ch.len_utf8(),
            LITERAL_MODULE,
            LanguageId::EN,
            ch.to_string(),
            4.0,
            Completion::LiteralFallback,
        )
    }
}

/// Default selection: the distinct languages provided by the modules, capped at
/// the slot limit. Pools larger than the cap rely on explicit configuration.
fn default_assembly(modules: &[Box<dyn ImeModule>]) -> Assembly {
    let mut slots: Vec<LanguageSlot> = Vec::new();
    for module in modules {
        let language = module.descriptor().language;
        if slots.iter().any(|slot| slot.language == language) {
            continue;
        }
        if slots.len() == miuni_core::MAX_ASSEMBLY_SLOTS {
            break;
        }
        slots.push(LanguageSlot::new(language, 1.0));
    }

    if slots.is_empty() {
        return Assembly::single(LanguageId::EN);
    }

    Assembly::try_new(slots).expect("default assembly is valid")
}

#[cfg(test)]
mod tests {
    use super::*;
    use miuni_core::{BytePos, ModuleId};
    use miuni_english::EnglishModule;
    use miuni_module::{ModuleDescriptor, PriorScores};

    struct ZhNiModule;

    impl ImeModule for ZhNiModule {
        fn descriptor(&self) -> ModuleDescriptor {
            ModuleDescriptor {
                id: ModuleId("test-zh"),
                language: LanguageId::ZH,
                display_name: "test zh",
            }
        }

        fn analyze(
            &self,
            input: &str,
            start: BytePos,
            _ctx: &ModuleContext<'_>,
        ) -> Vec<LatticeEdge> {
            if start == 0 && input.starts_with("nu") {
                vec![LatticeEdge::new(
                    0,
                    2,
                    ModuleId("test-zh"),
                    LanguageId::ZH,
                    "努",
                    1.5,
                    Completion::Complete,
                )]
            } else {
                Vec::new()
            }
        }
    }

    struct ZhPrior;

    impl LanguagePrior for ZhPrior {
        fn score(&self, buffer: &str, assembly: &Assembly) -> PriorScores {
            let languages = assembly.languages().collect::<Vec<_>>();
            let mut rows = Vec::with_capacity(buffer.len());
            for _ in 0..buffer.len() {
                let row = languages
                    .iter()
                    .map(|language| {
                        if *language == LanguageId::ZH {
                            -0.1
                        } else {
                            -3.0
                        }
                    })
                    .collect::<Vec<_>>();
                rows.push(row.into_boxed_slice());
            }
            PriorScores::new(languages, rows)
        }
    }

    fn zh_en_assembly() -> Assembly {
        Assembly::try_new([
            LanguageSlot::new(LanguageId::ZH, 1.0),
            LanguageSlot::new(LanguageId::EN, 1.0),
        ])
        .expect("valid assembly")
    }

    #[test]
    fn default_assembly_follows_modules() {
        let coordinator = Coordinator::new(vec![
            Box::new(EnglishModule::default()),
            Box::new(ZhNiModule),
        ]);
        assert!(coordinator.assembly().contains(LanguageId::EN));
        assert!(coordinator.assembly().contains(LanguageId::ZH));
    }

    #[test]
    fn learned_prior_can_change_coordinator_winner() {
        let mut without_prior = Coordinator::new(vec![
            Box::new(EnglishModule::default()),
            Box::new(ZhNiModule),
        ]);
        without_prior.push_text("nu");
        assert_eq!(without_prior.selected_surface().as_deref(), Some("nu"));

        let mut with_prior = Coordinator::with_prior(
            vec![Box::new(EnglishModule::default()), Box::new(ZhNiModule)],
            Arc::new(ZhPrior),
            zh_en_assembly(),
            DecoderConfig::default(),
        );
        with_prior.push_text("nu");
        assert_eq!(with_prior.selected_surface().as_deref(), Some("努"));
    }

    #[test]
    fn switching_assembly_drops_the_language() {
        let mut coordinator = Coordinator::with_prior(
            vec![Box::new(EnglishModule::default()), Box::new(ZhNiModule)],
            Arc::new(ZhPrior),
            zh_en_assembly(),
            DecoderConfig::default(),
        );
        coordinator.push_text("nu");
        assert_eq!(coordinator.selected_surface().as_deref(), Some("努"));

        coordinator.set_assembly(Assembly::single(LanguageId::EN));
        assert_eq!(coordinator.selected_surface().as_deref(), Some("nu"));
    }

    #[test]
    fn english_completion_and_commit() {
        let mut coordinator = Coordinator::new(vec![Box::new(EnglishModule::default())]);
        coordinator.push_text("hel");
        assert_eq!(coordinator.buffer(), "hel");
        assert_eq!(coordinator.selected_surface().as_deref(), Some("hello"));
        assert_eq!(coordinator.commit_selected().as_deref(), Some("hello"));
        assert!(coordinator.is_empty());
    }

    #[test]
    fn raw_commit_keeps_unknown_text() {
        let mut coordinator = Coordinator::new(vec![Box::new(EnglishModule::default())]);
        coordinator.push_text("qzxqzx");
        assert_eq!(coordinator.commit_raw().as_deref(), Some("qzxqzx"));
    }

    #[test]
    fn commit_pending_takes_the_selected_candidate() {
        let mut coordinator = Coordinator::new(vec![Box::new(EnglishModule::default())]);
        coordinator.push_text("hel");
        assert_eq!(coordinator.selected_surface().as_deref(), Some("hello"));
        assert_eq!(coordinator.commit_pending().as_deref(), Some("hello"));
        assert!(coordinator.is_empty());
    }

    #[test]
    fn commit_pending_falls_back_to_raw_text() {
        let mut coordinator = Coordinator::new(vec![Box::new(EnglishModule::default())]);
        coordinator.push_text("qzxqzx");
        assert_eq!(coordinator.commit_pending().as_deref(), Some("qzxqzx"));
        assert!(coordinator.is_empty());
    }

    #[test]
    fn commit_pending_is_none_when_nothing_is_composing() {
        let mut coordinator = Coordinator::new(vec![Box::new(EnglishModule::default())]);
        assert_eq!(coordinator.commit_pending(), None);
    }

    #[test]
    fn backspace_reanalyzes() {
        let mut coordinator = Coordinator::new(vec![Box::new(EnglishModule::default())]);
        coordinator.push_text("rust");
        coordinator.backspace();
        assert_eq!(coordinator.buffer(), "rus");
        assert!(!coordinator.candidates().is_empty());
    }

    #[test]
    fn full_pinyin_module_commits_chinese() {
        let mut coordinator = Coordinator::new(vec![Box::new(miuni_pinyin::PinyinModule::full())]);
        coordinator.push_text("nihao");
        assert_eq!(coordinator.selected_surface().as_deref(), Some("你好"));
        assert_eq!(coordinator.commit_pending().as_deref(), Some("你好"));
    }

    #[test]
    fn double_pinyin_module_commits_chinese() {
        let mut coordinator = Coordinator::new(vec![Box::new(miuni_pinyin::PinyinModule::double(
            miuni_pinyin::DoublePinyinSchemeKind::Ziranma,
        ))]);
        // nihk = ni + hao
        coordinator.push_text("nihk");
        assert_eq!(coordinator.selected_surface().as_deref(), Some("你好"));
    }

    #[test]
    fn romaji_module_commits_hiragana_and_katakana() {
        let mut hiragana = Coordinator::new(vec![Box::new(miuni_romaji::RomajiModule::default())]);
        hiragana.push_text("kani");
        assert_eq!(hiragana.selected_surface().as_deref(), Some("かに"));

        let mut katakana = Coordinator::new(vec![Box::new(miuni_romaji::RomajiModule::default())]);
        katakana.push_text("KANI");
        assert_eq!(katakana.selected_surface().as_deref(), Some("カニ"));
    }

    #[test]
    fn chinese_and_english_mix_in_one_composition() {
        let mut coordinator = Coordinator::new(vec![
            Box::new(miuni_pinyin::PinyinModule::full()),
            Box::new(EnglishModule::default()),
        ]);
        coordinator.push_text("wohello");
        assert_eq!(coordinator.selected_surface().as_deref(), Some("我hello"));
    }

    #[test]
    fn candidate_selection_by_index() {
        let mut coordinator = Coordinator::new(vec![Box::new(miuni_pinyin::PinyinModule::full())]);
        coordinator.push_text("ni");
        assert!(coordinator.candidates().len() > 1);
        assert!(coordinator.select(1));
        let second = coordinator.selected_surface();
        assert!(second.is_some());
        assert!(!coordinator.select(999));
    }

    #[test]
    fn short_code_keeps_a_long_paging_candidate_list() {
        // `yi` has hundreds of readings; with the default decoder the
        // coordinator must expose well over a hundred candidates so the
        // window can keep paging instead of stopping after 8.
        let mut coordinator = Coordinator::new(vec![Box::new(miuni_pinyin::PinyinModule::full())]);
        coordinator.push_text("yi");
        assert!(
            coordinator.candidates().len() > 100,
            "yi candidates: {}",
            coordinator.candidates().len()
        );
        assert_eq!(coordinator.selected_surface().as_deref(), Some("以"));
    }
}

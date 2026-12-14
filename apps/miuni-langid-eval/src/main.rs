use std::{sync::Arc, time::Instant};

use miuni_core::{Assembly, BytePos, LanguageId, LanguageSlot, ModuleId};
use miuni_engine::Coordinator;
use miuni_langid::{
    ComposedPrior, EvidenceConfig, POOL, ScorerBank, TrainingExample, mixed_examples, segments,
};
use miuni_lattice::DecoderConfig;
use miuni_module::{
    Completion, ImeModule, LanguagePrior, LatticeEdge, ModuleContext, ModuleDescriptor,
};

struct AnySubstringModule {
    language: LanguageId,
    max_len: usize,
}

impl ImeModule for AnySubstringModule {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor {
            id: match self.language.as_str() {
                "zh" => ModuleId("eval-zh"),
                "ja" => ModuleId("eval-ja"),
                "ko" => ModuleId("eval-ko"),
                _ => ModuleId("eval-en"),
            },
            language: self.language,
            display_name: "eval",
        }
    }

    fn analyze(&self, input: &str, start: BytePos, _ctx: &ModuleContext<'_>) -> Vec<LatticeEdge> {
        let end = input.len().min(start + self.max_len);
        (start + 1..=end)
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

#[derive(Clone, Copy)]
enum Mode {
    Ngram,
    Syllables,
    Full,
}

impl Mode {
    fn label(self) -> &'static str {
        match self {
            Self::Ngram => "n-gram only",
            Self::Syllables => "n-gram + syllables",
            Self::Full => "n-gram + syllables + dictionary",
        }
    }

    fn build(self) -> Arc<ScorerBank> {
        let mut bank = ScorerBank::new(3, 4, 0.1);
        for (index, language) in POOL.iter().enumerate() {
            let data = segments(*language, 4_000, 0x1000 + index as u64);
            match self {
                Self::Ngram => bank.add(*language, &data),
                Self::Syllables => {
                    bank.add_evidence(*language, &data, EvidenceConfig::syllables_only())
                }
                Self::Full => bank.add_evidence(*language, &data, EvidenceConfig::default()),
            }
        }
        Arc::new(bank)
    }
}

#[derive(Default, Clone, Copy)]
struct Metrics {
    char_correct: usize,
    char_total: usize,
}

impl Metrics {
    fn char_accuracy(self) -> f32 {
        self.char_correct as f32 / self.char_total.max(1) as f32
    }
}

fn assembly_of(languages: &[LanguageId]) -> Assembly {
    Assembly::try_new(
        languages
            .iter()
            .map(|language| LanguageSlot::new(*language, 1.0)),
    )
    .expect("valid assembly")
}

fn modules(languages: &[LanguageId]) -> Vec<Box<dyn ImeModule>> {
    languages
        .iter()
        .map(|language| {
            Box::new(AnySubstringModule {
                language: *language,
                max_len: 16,
            }) as Box<dyn ImeModule>
        })
        .collect()
}

fn decoder_config() -> DecoderConfig {
    DecoderConfig {
        top_k: 1,
        language_weight_lambda: 1.0,
        switch_penalty: 1.0,
        partial_penalty: 0.0,
        language_prior_lambda: 1.0,
        span_evidence_lambda: 1.0,
    }
}

fn labels_from_path(coordinator: &Coordinator, len: usize) -> Vec<LanguageId> {
    let mut labels = vec![LanguageId::EN; len];
    if let Some(path) = coordinator.candidates().first() {
        for edge in &path.edges {
            for label in &mut labels[edge.start..edge.end] {
                *label = edge.language;
            }
        }
    }
    labels
}

fn evaluate(
    examples: &[TrainingExample],
    assembly: &Assembly,
    prior: Arc<dyn LanguagePrior>,
) -> Metrics {
    let languages = assembly.languages().collect::<Vec<_>>();
    let mut metrics = Metrics::default();
    let mut coordinator = Coordinator::with_prior(
        modules(&languages),
        prior,
        assembly.clone(),
        decoder_config(),
    );

    for example in examples {
        let buffer = example.buffer();
        let truth = example.labels();

        coordinator.clear();
        coordinator.push_text(&buffer);
        let predicted = labels_from_path(&coordinator, buffer.len());

        for (expected, actual) in truth.iter().zip(&predicted) {
            if expected == actual {
                metrics.char_correct += 1;
            }
            metrics.char_total += 1;
        }
    }

    metrics
}

fn measure_keystrokes(assembly: &Assembly, prior: Arc<dyn LanguagePrior>) -> (u128, u128) {
    let languages = assembly.languages().collect::<Vec<_>>();
    let mut coordinator = Coordinator::with_prior(
        modules(&languages),
        prior,
        assembly.clone(),
        decoder_config(),
    );

    let text = "woyongrustlinuxnihonhanguk";
    let mut timings = Vec::with_capacity(text.len());
    for ch in text.chars() {
        let start = Instant::now();
        coordinator.push_char(ch);
        timings.push(start.elapsed().as_nanos());
    }
    timings.sort_unstable();
    let avg = timings.iter().sum::<u128>() as f64 / timings.len() as f64;
    (avg as u128, timings[(timings.len() - 1) * 99 / 100])
}

fn triples(pool: &[LanguageId]) -> Vec<Vec<LanguageId>> {
    let mut result = Vec::new();
    for i in 0..pool.len() {
        for j in i + 1..pool.len() {
            for k in j + 1..pool.len() {
                result.push(vec![pool[i], pool[j], pool[k]]);
            }
        }
    }
    result
}

fn pairs(pool: &[LanguageId]) -> Vec<Vec<LanguageId>> {
    let mut result = Vec::new();
    for i in 0..pool.len() {
        for j in i + 1..pool.len() {
            result.push(vec![pool[i], pool[j]]);
        }
    }
    result
}

fn describe(coordinator: &Coordinator) -> String {
    match coordinator.candidates().first() {
        Some(path) => path
            .edges
            .iter()
            .map(|edge| format!("{}:{}", edge.language.as_str(), edge.surface))
            .collect::<Vec<_>>()
            .join(" "),
        None => "<none>".to_owned(),
    }
}

fn main() {
    println!(
        "pool: {:?}",
        POOL.iter().map(|l| l.as_str()).collect::<Vec<_>>()
    );

    let mut summary = Vec::new();

    for mode in [Mode::Ngram, Mode::Syllables, Mode::Full] {
        let bank = mode.build();
        let prior: Arc<dyn LanguagePrior> = Arc::new(ComposedPrior::new(bank.clone()));
        println!("\n== {} ==", mode.label());
        println!("  model entries: {}", bank.entries());

        let triples = triples(POOL);
        let mut triple_char = 0.0_f64;
        for selection in &triples {
            let assembly = assembly_of(selection);
            let examples = mixed_examples(selection, 400, 0x2000);
            let metrics = evaluate(&examples, &assembly, prior.clone());
            println!(
                "  triple {:?} char={:.2}%",
                selection
                    .iter()
                    .map(|language| language.as_str())
                    .collect::<Vec<_>>(),
                metrics.char_accuracy() * 100.0
            );
            triple_char += metrics.char_accuracy() as f64;
        }
        let triple_macro = triple_char / triples.len() as f64;

        let pairs = pairs(POOL);
        let mut pair_char = 0.0_f64;
        for selection in &pairs {
            let assembly = assembly_of(selection);
            let examples = mixed_examples(selection, 400, 0x2000);
            let metrics = evaluate(&examples, &assembly, prior.clone());
            pair_char += metrics.char_accuracy() as f64;
        }
        let pair_macro = pair_char / pairs.len() as f64;

        let zh_ja_en = assembly_of(&[LanguageId::ZH, LanguageId::JA, LanguageId::EN]);
        let mut example = Coordinator::with_prior(
            modules(&zh_ja_en.languages().collect::<Vec<_>>()),
            prior.clone(),
            zh_ja_en.clone(),
            decoder_config(),
        );
        example.push_text("woyongrust");
        let (key_avg, key_p99) = measure_keystrokes(&zh_ja_en, prior.clone());

        println!("  triple macro char={:.2}%", triple_macro * 100.0);
        println!("  pair   macro char={:.2}%", pair_macro * 100.0);
        println!("  woyongrust -> {}", describe(&example));
        println!("  key_avg={key_avg}ns key_p99={key_p99}ns");

        summary.push((mode.label(), triple_macro, pair_macro, key_avg));
    }

    println!("\n== summary ==");
    for (label, triple, pair, key_avg) in summary {
        println!(
            "  {label:<32} triple={:.2}% pair={:.2}% key_avg={}ns",
            triple * 100.0,
            pair * 100.0,
            key_avg
        );
    }
}

//! Chinese pinyin module.
//!
//! Two input modes share one dictionary:
//!
//! * [`PinyinMode::Full`] — the user types the full pinyin spelling (`nihao`).
//! * [`PinyinMode::Double`] — every syllable is two keys, decoded by a
//!   [`DoublePinyinScheme`]. Only [`Ziranma`] is implemented so far, but adding
//!   Xiaohe, Microsoft or Sogou is a new scheme struct plus a registry entry;
//!   no module, dictionary or decoder change is needed.
//!
//! The dictionary is keyed by the *full* pinyin spelling, so a scheme only has
//! to map two keys to a spelling. That keeps the data format scheme-neutral and
//! means a dictionary imported for one scheme works for every other scheme.

mod syllables;

use std::sync::{Arc, OnceLock};

use miuni_core::{BytePos, LanguageId, ModuleId};
use miuni_dict::{DictEntry, Dictionary};
use miuni_module::{
    Completion, ImeModule, LatticeEdge, ModuleContext, ModuleDescriptor, dedup_edges,
};

pub use syllables::SYLLABLES;

const MODULE_ID: ModuleId = ModuleId("zh-pinyin");
/// Edges kept per analyze() call after dedup. The bundled lexicon has
/// ~900 readings for `yi` alone, so this must be in the hundreds for the
/// candidate window to page like a mainstream IME instead of stopping
/// after a couple of pages. The lattice decoder's top_k (256 by default)
/// is the final cut; this cap only bounds per-span work.
const MAX_EDGES: usize = 320;
/// Exact readings kept for the whole typed code.
const MAX_EXACT_EDGES: usize = 256;
/// Prefix-completion rows kept for the whole typed code.
const MAX_COMPLETION_EDGES: usize = 128;
/// Codes scanned for prefix completions. The Wanxiang lexicon has over a
/// million codes, so scanning only the first few hundred lexicographic
/// codes (the old limit) hid most completions behind `zha*`/`yi[a]*`.
const MAX_COMPLETION_KEYS: usize = 2048;
/// Exact readings kept per shorter prefix when segmenting (`ni|hao`).
const MAX_SEGMENT_EDGES: usize = 128;
const MAX_WORD_SYLLABLES: usize = 4;

/// MIT-licensed base pinyin dictionary, installed with the application.
const BASE_DICTIONARY_FILE: &str = "zh-pinyin.tsv";
/// Wanxiang Pinyin words, converted to Miuni TSV. Kept as a separate packaged
/// file so its CC BY 4.0 attribution stays distinct from the MIT-licensed base
/// lexicon.
const WANXIANG_DICTIONARY_FILE: &str = "zh-wanxiang.tsv";

/// One double-pinyin key layout.
///
/// The API is intentionally tiny: encode any full pinyin syllable to two keys,
/// and decode two keys back to the set of legal syllables. A new scheme only
/// implements these two methods.
pub trait DoublePinyinScheme: Send + Sync {
    fn id(&self) -> &'static str;
    fn display_name(&self) -> &'static str;

    /// Two ASCII keys for a full pinyin syllable, or `None` if the syllable is
    /// not expressible in this scheme.
    fn encode_syllable(&self, syllable: &str) -> Option<[u8; 2]>;

    /// All syllables that the two keys can stand for, in a stable order.
    fn syllables_for(&self, keys: [u8; 2]) -> Vec<&'static str> {
        let mut result = Vec::new();
        for syllable in SYLLABLES {
            if self.encode_syllable(syllable) == Some(keys) {
                result.push(*syllable);
            }
        }
        result
    }
}

/// The natural-code (自然码) layout.
///
/// Initials: `zh -> v`, `ch -> i`, `sh -> u`, everything else is itself.
/// Finals: `iu q, ia/ua w, uan r, ue/ve t, ing/uai y, u i, o/uo o, un p,
/// iong/ong s, iang/uang d, en f, eng g, ang h, an j, ao k, ai l, ei z,
/// ie x, iao c, ui/v v, ou b, in n, ian m`.
///
/// Zero-initial syllables follow the classic rule: `a/o/e` double the letter,
/// `ai/ei/ao/ou/an/en/er` are typed literally, `ang -> ah`, `eng -> eg`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ziranma;

impl DoublePinyinScheme for Ziranma {
    fn id(&self) -> &'static str {
        "ziranma"
    }

    fn display_name(&self) -> &'static str {
        "自然码"
    }

    fn encode_syllable(&self, syllable: &str) -> Option<[u8; 2]> {
        let syllable = syllable.trim().to_ascii_lowercase();
        if syllable.is_empty() || !syllable.bytes().all(|byte| byte.is_ascii_lowercase()) {
            return None;
        }

        // Zero-initial syllables do not follow the initial+final rule.
        let zero_initial = match syllable.as_str() {
            "a" => Some(*b"aa"),
            "o" => Some(*b"oo"),
            "e" => Some(*b"ee"),
            "ai" => Some(*b"ai"),
            "ei" => Some(*b"ei"),
            "ao" => Some(*b"ao"),
            "ou" => Some(*b"ou"),
            "an" => Some(*b"an"),
            "en" => Some(*b"en"),
            "er" => Some(*b"er"),
            "ang" => Some(*b"ah"),
            "eng" => Some(*b"eg"),
            _ => None,
        };
        if let Some(keys) = zero_initial {
            return Some(keys);
        }

        let (initial, final_part) = split_initial(&syllable)?;
        let initial_key = match initial {
            "zh" => b'v',
            "ch" => b'i',
            "sh" => b'u',
            _ => *initial.as_bytes().first()?,
        };
        let final_key = final_key(final_part)?;
        Some([initial_key, final_key])
    }
}

fn split_initial(syllable: &str) -> Option<(&str, &str)> {
    for initial in ["zh", "ch", "sh"] {
        if let Some(rest) = syllable.strip_prefix(initial) {
            return (!rest.is_empty()).then_some((initial, rest));
        }
    }
    let first = syllable.chars().next()?;
    if first.is_ascii_lowercase() && !is_vowel(first as u8) {
        let end = first.len_utf8();
        let rest = &syllable[end..];
        return (!rest.is_empty()).then_some((&syllable[..end], rest));
    }
    None
}

fn is_vowel(byte: u8) -> bool {
    matches!(byte, b'a' | b'o' | b'e' | b'i' | b'u' | b'v')
}

fn final_key(final_part: &str) -> Option<u8> {
    Some(match final_part {
        "a" => b'a',
        "o" => b'o',
        "e" => b'e',
        "i" => b'i',
        "u" => b'u',
        "v" => b'v',
        "ai" => b'l',
        "ei" => b'z',
        "ao" => b'k',
        "ou" => b'b',
        "an" => b'j',
        "en" => b'f',
        "ang" => b'h',
        "eng" => b'g',
        "er" => b'r',
        "ia" => b'w',
        "ua" => b'w',
        "iao" => b'c',
        "ie" => b'x',
        "iu" => b'q',
        "ian" => b'm',
        "in" => b'n',
        "iang" => b'd',
        "uang" => b'd',
        "ing" => b'y',
        "uai" => b'y',
        "iong" => b's',
        "ong" => b's',
        "uo" => b'o',
        "ui" => b'v',
        "uan" => b'r',
        "un" => b'p',
        "ue" => b't',
        "ve" => b't',
        _ => return None,
    })
}

/// Available double-pinyin schemes.
pub const DOUBLE_PINYIN_SCHEMES: &[&str] = &["ziranma"];

/// Resolve a scheme id. Adding a scheme means adding a case here.
pub fn scheme_by_id(id: &str) -> Option<Box<dyn DoublePinyinScheme>> {
    match id.trim().to_ascii_lowercase().as_str() {
        "ziranma" | "natural" => Some(Box::new(Ziranma)),
        _ => None,
    }
}

/// Input mode of one pinyin module.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PinyinMode {
    /// Full pinyin spelling.
    #[default]
    Full,
    /// Two keys per syllable using a named scheme.
    Double(DoublePinyinSchemeKind),
}

/// A scheme name kept as a copyable enum so `PinyinMode` stays `Copy`.
///
/// New schemes add one variant plus a `scheme_by_id` arm; old code keeps
/// compiling because the match is exhaustive and local to this crate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DoublePinyinSchemeKind {
    #[default]
    Ziranma,
}

impl DoublePinyinSchemeKind {
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "ziranma" | "natural" | "zrm" => Some(Self::Ziranma),
            _ => None,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Ziranma => "ziranma",
        }
    }

    pub fn scheme(self) -> Box<dyn DoublePinyinScheme> {
        match self {
            Self::Ziranma => Box::new(Ziranma),
        }
    }
}

/// Chinese pinyin input module.
pub struct PinyinModule {
    mode: PinyinMode,
    scheme: Option<Box<dyn DoublePinyinScheme>>,
    dictionary: Arc<Dictionary>,
}

impl Clone for PinyinModule {
    fn clone(&self) -> Self {
        Self::with_dictionary(self.mode, self.dictionary.clone())
    }
}

impl Default for PinyinModule {
    fn default() -> Self {
        Self::full()
    }
}

impl PinyinModule {
    /// Full pinyin with the bundled dictionary.
    pub fn full() -> Self {
        Self {
            mode: PinyinMode::Full,
            scheme: None,
            dictionary: builtin_dictionary(),
        }
    }

    /// Double pinyin using `kind` and the bundled dictionary.
    pub fn double(kind: DoublePinyinSchemeKind) -> Self {
        Self {
            mode: PinyinMode::Double(kind),
            scheme: Some(kind.scheme()),
            dictionary: builtin_dictionary(),
        }
    }

    pub fn with_dictionary(mode: PinyinMode, dictionary: Arc<Dictionary>) -> Self {
        let scheme = match mode {
            PinyinMode::Full => None,
            PinyinMode::Double(kind) => Some(kind.scheme()),
        };
        Self {
            mode,
            scheme,
            dictionary,
        }
    }

    pub fn mode(&self) -> PinyinMode {
        self.mode
    }

    pub fn dictionary(&self) -> &Dictionary {
        &self.dictionary
    }

    fn analyze_full(&self, input: &str, start: BytePos, query: &str) -> Vec<LatticeEdge> {
        let mut edges = Vec::new();
        let end = input.len();
        let total = query.len();

        // The whole typed string is a code: exact candidates and completions.
        for (rank, entry) in self
            .dictionary
            .exact(query)
            .iter()
            .take(MAX_EXACT_EDGES)
            .enumerate()
        {
            push_edge(
                &mut edges,
                start,
                end,
                entry,
                rank,
                0.10,
                Completion::Complete,
                query,
            );
        }
        for (rank, (code, entry)) in self
            .dictionary
            .prefix_ranked(query, MAX_COMPLETION_KEYS, MAX_COMPLETION_EDGES)
            .into_iter()
            .enumerate()
        {
            if code.len() == total {
                continue;
            }
            let missing = (code.len() - total) as f32;
            push_edge(
                &mut edges,
                start,
                end,
                entry,
                rank,
                0.55 + 0.20 * missing,
                Completion::Complete,
                code,
            );
        }

        // A shorter code that prefixes the typed string: `wo|yong`.
        for (index, _) in query.char_indices().skip(1) {
            let prefix = &query[..index];
            for (rank, entry) in self
                .dictionary
                .exact(prefix)
                .iter()
                .take(MAX_SEGMENT_EDGES)
                .enumerate()
            {
                push_edge(
                    &mut edges,
                    start,
                    start + index,
                    entry,
                    rank,
                    0.25,
                    Completion::Complete,
                    prefix,
                );
            }
        }

        finish_edges(edges)
    }

    fn analyze_double(&self, start: BytePos, query: &str) -> Vec<LatticeEdge> {
        let Some(scheme) = self.scheme.as_deref() else {
            return Vec::new();
        };
        let bytes = query.as_bytes();
        // Double pinyin is two keys per syllable. Start offsets inside a
        // syllable cannot produce a candidate; only aligned offsets can.
        if start % 2 != 0 {
            return Vec::new();
        }

        let mut edges = Vec::new();
        let max_units = (bytes.len() / 2).min(MAX_WORD_SYLLABLES);
        for units in 1..=max_units {
            let mut combinations: Vec<String> = vec![String::new()];
            for unit in 0..units {
                let keys = [bytes[unit * 2], bytes[unit * 2 + 1]];
                let syllables = scheme.syllables_for(keys);
                if syllables.is_empty() {
                    combinations.clear();
                    break;
                }
                let mut next = Vec::new();
                for prefix in &combinations {
                    for syllable in &syllables {
                        let mut candidate = prefix.clone();
                        candidate.push_str(syllable);
                        next.push(candidate);
                        if next.len() >= 32 {
                            break;
                        }
                    }
                    if next.len() >= 32 {
                        break;
                    }
                }
                combinations = next;
            }

            let end = start + units * 2;
            for code in combinations {
                for (rank, entry) in self
                    .dictionary
                    .exact(&code)
                    .iter()
                    .take(MAX_EXACT_EDGES)
                    .enumerate()
                {
                    push_edge(
                        &mut edges,
                        start,
                        end,
                        entry,
                        rank,
                        0.10,
                        Completion::Complete,
                        &code,
                    );
                }
            }
        }

        finish_edges(edges)
    }
}

impl ImeModule for PinyinModule {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor {
            id: MODULE_ID,
            language: LanguageId::ZH,
            display_name: "拼音",
        }
    }

    fn analyze(&self, input: &str, start: BytePos, _ctx: &ModuleContext<'_>) -> Vec<LatticeEdge> {
        if start >= input.len() || !input.is_char_boundary(start) {
            return Vec::new();
        }
        let suffix = &input[start..];
        if !suffix.bytes().all(|byte| byte.is_ascii_alphabetic()) {
            return Vec::new();
        }
        let query = suffix.to_ascii_lowercase();
        match self.mode {
            PinyinMode::Full => self.analyze_full(input, start, &query),
            PinyinMode::Double(_) => self.analyze_double(start, &query),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn push_edge(
    edges: &mut Vec<LatticeEdge>,
    start: BytePos,
    end: BytePos,
    entry: DictEntry<'_>,
    rank: usize,
    base_cost: f32,
    completion: Completion,
    code: &str,
) {
    // Longer words get a small bonus so a dictionary word beats the same
    // characters produced by chaining single-character edges. Rank keeps the
    // most frequent reading ahead of a less frequent one even when the decoder
    // would otherwise see a tie.
    let extra_chars = entry.surface.chars().count().saturating_sub(1) as f32;
    let cost = (base_cost + 0.03 * rank as f32 - 0.10 * extra_chars).max(0.01);
    edges.push(
        LatticeEdge::new(
            start,
            end,
            MODULE_ID,
            LanguageId::ZH,
            entry.surface.to_owned(),
            cost,
            completion,
        )
        .with_reading(code.to_owned()),
    );
}

fn finish_edges(edges: Vec<LatticeEdge>) -> Vec<LatticeEdge> {
    dedup_edges(edges, MAX_EDGES)
}

fn load_builtin_dictionary() -> Result<Arc<Dictionary>, String> {
    let base_path =
        miuni_data::dictionary_path(BASE_DICTIONARY_FILE).map_err(|error| error.to_string())?;
    let wanxiang_path =
        miuni_data::dictionary_path(WANXIANG_DICTIONARY_FILE).map_err(|error| error.to_string())?;
    let dictionary = Dictionary::load_many_filtered(
        &[base_path, wanxiang_path],
        miuni_cjk::is_all_unified_ideographs,
    )
    .map_err(|error| format!("cannot load pinyin dictionaries: {error}"))?;
    Ok(Arc::new(dictionary))
}

/// Load the installed Chinese dictionaries once and share them between modules.
///
/// The MIT/Apache base lexicon is merged with the CC BY 4.0 Wanxiang Pinyin
/// data. Duplicate code/surface rows keep the higher weight, so Wanxiang's
/// curated frequencies rank its entries while the base lexicon fills in
/// characters and readings not present there.
///
/// The dictionaries are read from the data files installed with Miuni (see
/// [`miuni_data`]); they are not compiled into the binary. Returns a readable
/// error when the files are missing so the daemon can warn and continue with
/// user-provided dictionaries.
pub fn try_builtin_dictionary() -> Result<Arc<Dictionary>, String> {
    static DICTIONARY: OnceLock<Result<Arc<Dictionary>, String>> = OnceLock::new();
    DICTIONARY.get_or_init(load_builtin_dictionary).clone()
}

/// Convenience wrapper around [`try_builtin_dictionary`] that panics when the
/// installed dictionaries cannot be found. Used by tests and library defaults;
/// the daemon uses the fallible function.
pub fn builtin_dictionary() -> Arc<Dictionary> {
    try_builtin_dictionary().unwrap_or_else(|error| panic!("{error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use miuni_core::ContentPurpose;

    fn families(module: &PinyinModule, input: &str, start: usize) -> Vec<String> {
        let ctx = ModuleContext {
            surrounding_text: "",
            content_purpose: ContentPurpose::Normal,
        };
        module
            .analyze(input, start, &ctx)
            .into_iter()
            .map(|edge| edge.surface)
            .collect()
    }

    #[test]
    fn bundled_wanxiang_words_are_merged_above_the_base_lexicon() {
        let dictionary = builtin_dictionary();
        let nihao: Vec<&str> = dictionary
            .exact("nihao")
            .iter()
            .map(|entry| entry.surface)
            .collect();
        assert!(nihao.contains(&"你好"));
        assert_eq!(nihao.first().copied(), Some("你好"));
        assert_eq!(dictionary.exact("a").first().unwrap().surface, "啊");
    }

    #[test]
    fn ziranma_initial_and_final_mapping() {
        let z = Ziranma;
        assert_eq!(z.encode_syllable("zhong"), Some(*b"vs"));
        assert_eq!(z.encode_syllable("chuang"), Some(*b"id"));
        assert_eq!(z.encode_syllable("shuang"), Some(*b"ud"));
        assert_eq!(z.encode_syllable("xian"), Some(*b"xm"));
        assert_eq!(z.encode_syllable("hao"), Some(*b"hk"));
        assert_eq!(z.encode_syllable("ni"), Some(*b"ni"));
        assert_eq!(z.encode_syllable("wo"), Some(*b"wo"));
        assert_eq!(z.encode_syllable("lv"), Some(*b"lv"));
        assert_eq!(z.encode_syllable("ue"), None);
    }

    #[test]
    fn ziranma_zero_initial_rules() {
        let z = Ziranma;
        assert_eq!(z.encode_syllable("a"), Some(*b"aa"));
        assert_eq!(z.encode_syllable("o"), Some(*b"oo"));
        assert_eq!(z.encode_syllable("ai"), Some(*b"ai"));
        assert_eq!(z.encode_syllable("an"), Some(*b"an"));
        assert_eq!(z.encode_syllable("ang"), Some(*b"ah"));
        assert_eq!(z.encode_syllable("eng"), Some(*b"eg"));
        assert_eq!(z.encode_syllable("er"), Some(*b"er"));
    }

    #[test]
    fn two_keys_decode_to_all_legal_syllables() {
        let z = Ziranma;
        assert!(z.syllables_for(*b"vs").contains(&"zhong"));
        assert!(z.syllables_for(*b"hk").contains(&"hao"));
        assert!(z.syllables_for(*b"ni").contains(&"ni"));
    }

    #[test]
    fn full_pinyin_exact_candidate_is_first() {
        let module = PinyinModule::full();
        let surfaces = families(&module, "ni", 0);
        assert_eq!(surfaces.first().map(String::as_str), Some("你"));
    }

    #[test]
    fn full_pinyin_keeps_a_long_exact_candidate_list() {
        // `yi` alone has ~900 readings in the bundled lexicon; the module
        // must keep hundreds so the window can page through them like a
        // mainstream IME instead of stopping at 40.
        let module = PinyinModule::full();
        let surfaces = families(&module, "yi", 0);
        assert!(surfaces.len() > 200, "yi edges: {}", surfaces.len());
        assert_eq!(surfaces.first().map(String::as_str), Some("以"));
    }

    #[test]
    fn full_pinyin_word_beats_two_single_characters() {
        let module = PinyinModule::full();
        let surfaces = families(&module, "nihao", 0);
        assert!(surfaces.iter().take(3).any(|surface| surface == "你好"));
        assert_eq!(
            families(&module, "zhongguo", 0).first().map(String::as_str),
            Some("中国")
        );
        assert_eq!(
            families(&module, "women", 0).first().map(String::as_str),
            Some("我们")
        );
    }

    #[test]
    fn full_pinyin_splits_shorter_codes() {
        let module = PinyinModule::full();
        let ctx = ModuleContext {
            surrounding_text: "",
            content_purpose: ContentPurpose::Normal,
        };
        let edges = module.analyze("nihao", 0, &ctx);
        assert!(
            edges
                .iter()
                .any(|edge| edge.start == 0 && edge.end == 2 && edge.surface == "你")
        );
    }

    #[test]
    fn double_pinyin_decodes_a_word() {
        let module = PinyinModule::double(DoublePinyinSchemeKind::Ziranma);
        // ni = ni, hao = hk
        let surfaces = families(&module, "nihk", 0);
        assert!(surfaces.iter().take(4).any(|surface| surface == "你好"));
    }

    #[test]
    fn double_pinyin_ignores_mid_syllable_offsets() {
        let module = PinyinModule::double(DoublePinyinSchemeKind::Ziranma);
        assert!(families(&module, "nihk", 1).is_empty());
    }

    #[test]
    fn double_pinyin_zhongguo() {
        let module = PinyinModule::double(DoublePinyinSchemeKind::Ziranma);
        // zhong = vs, guo = go
        let surfaces = families(&module, "vsgo", 0);
        assert!(surfaces.iter().take(4).any(|surface| surface == "中国"));
    }

    #[test]
    fn scheme_registry_is_extensible() {
        assert!(scheme_by_id("ziranma").is_some());
        assert!(scheme_by_id("natural").is_some());
        assert!(scheme_by_id("nope").is_none());
        assert_eq!(
            DoublePinyinSchemeKind::parse("zrm"),
            Some(DoublePinyinSchemeKind::Ziranma)
        );
        assert_eq!(DOUBLE_PINYIN_SCHEMES, ["ziranma"]);
    }

    #[test]
    fn non_ascii_input_produces_nothing() {
        let module = PinyinModule::full();
        assert!(families(&module, "你", 0).is_empty());
    }
}

//! Chinese wubi module.
//!
//! The module owns the *engine*: code lengths, prefix matching, candidate
//! ranking and the lattice edges. The character table is data, loaded from TSV,
//! because wubi versions differ mainly in their root layout and code table.
//!
//! The default version is **Wubi 98** (98 版五笔). Adding 86 or other versions
//! is a new [`WubiVersion`] implementation plus a registry arm; the analysis
//! code does not change.
//!
//! The default Wubi 98 table comes from Shuishan's IME dictionary and is
//! installed as `wubi-shuishan.tsv` with the application (loaded through
//! [`bundled_dictionary`]). Point `zh.wubi.table` / `--wubi-table` at another
//! table to replace it; [`WubiModule::from_dictionary`] accepts the same TSV
//! format as the pinyin dictionary (`code<TAB>surface<TAB>weight`).

use std::sync::{Arc, OnceLock};

use miuni_core::{BytePos, LanguageId, ModuleId};
use miuni_dict::{DictError, Dictionary};
use miuni_module::{
    Completion, ImeModule, LatticeEdge, ModuleContext, ModuleDescriptor, dedup_edges,
};

const MODULE_ID: ModuleId = ModuleId("zh-wubi");
/// Edges kept per analyze() call. Short wubi codes prefix-match many
/// characters/words, so this needs to be in the hundreds for the paging
/// candidate list mainstream IMEs offer; the decoder's top_k is the
/// final cut.
const MAX_EDGES: usize = 192;
const MAX_PREFIX_KEYS: usize = 2048;
const MAX_PREFIX_EDGES: usize = 96;
/// Shuishan Wubi 98 table converted to Miuni TSV and installed with the app.
const DEFAULT_DICTIONARY_FILE: &str = "wubi-shuishan.tsv";

/// Properties that distinguish one wubi table generation from another.
pub trait WubiVersion: Send + Sync {
    fn id(&self) -> &'static str;
    fn display_name(&self) -> &'static str;
    /// Maximum number of letters in one full code (4 for 86, 98 and New Century).
    fn max_code_len(&self) -> usize;
}

/// Wubi 98 (98 版五笔).
#[derive(Clone, Copy, Debug, Default)]
pub struct Wubi98;

impl WubiVersion for Wubi98 {
    fn id(&self) -> &'static str {
        "98"
    }

    fn display_name(&self) -> &'static str {
        "五笔98"
    }

    fn max_code_len(&self) -> usize {
        4
    }
}

/// A copyable version selector, mirroring the pinyin scheme selector.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WubiVersionKind {
    #[default]
    Wubi98,
}

impl WubiVersionKind {
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "98" | "wubi98" | "wubi-98" | "98wubi" | "98版" | "五笔98" => Some(Self::Wubi98),
            _ => None,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Wubi98 => "98",
        }
    }

    pub fn version(self) -> Box<dyn WubiVersion> {
        match self {
            Self::Wubi98 => Box::new(Wubi98),
        }
    }
}

/// Available wubi versions.
pub const WUBI_VERSIONS: &[&str] = &["98"];

/// Resolve a version id. Future versions add one arm.
pub fn version_by_id(id: &str) -> Option<Box<dyn WubiVersion>> {
    WubiVersionKind::parse(id).map(WubiVersionKind::version)
}

fn load_bundled_dictionary() -> Result<Arc<Dictionary>, String> {
    let path =
        miuni_data::dictionary_path(DEFAULT_DICTIONARY_FILE).map_err(|error| error.to_string())?;
    let dictionary = Dictionary::load_sorted_filtered(&path, miuni_cjk::is_all_unified_ideographs)
        .map_err(|error| format!("cannot load {}: {error}", path.display()))?;
    Ok(Arc::new(dictionary))
}

/// Load the installed Shuishan Wubi 98 table once and share it between modules.
///
/// The TSV is read from the data files installed with Miuni, not compiled into
/// the binary. Returns a readable error when the file is missing so the daemon
/// can warn and fall back to a custom table or personal entries.
pub fn try_bundled_dictionary() -> Result<Arc<Dictionary>, String> {
    static DICTIONARY: OnceLock<Result<Arc<Dictionary>, String>> = OnceLock::new();
    DICTIONARY.get_or_init(load_bundled_dictionary).clone()
}

/// Convenience wrapper around [`try_bundled_dictionary`] for tests and callers
/// that treat missing installed data as fatal.
pub fn bundled_dictionary() -> Arc<Dictionary> {
    try_bundled_dictionary().unwrap_or_else(|error| panic!("{error}"))
}

/// Wubi input module backed by a code table.
pub struct WubiModule {
    version: Box<dyn WubiVersion>,
    dictionary: Arc<Dictionary>,
}

impl WubiModule {
    pub fn from_dictionary(kind: WubiVersionKind, dictionary: Arc<Dictionary>) -> Self {
        Self {
            version: kind.version(),
            dictionary,
        }
    }

    /// Load a TSV code table (`code<TAB>surface<TAB>weight`).
    pub fn load(
        kind: WubiVersionKind,
        path: impl AsRef<std::path::Path>,
    ) -> Result<Self, DictError> {
        let dictionary = Dictionary::load_filtered(path, miuni_cjk::is_all_unified_ideographs)?;
        Ok(Self::from_dictionary(kind, Arc::new(dictionary)))
    }

    pub fn version(&self) -> &dyn WubiVersion {
        self.version.as_ref()
    }

    pub fn dictionary(&self) -> &Dictionary {
        &self.dictionary
    }

    pub fn is_empty(&self) -> bool {
        self.dictionary.is_empty()
    }
}

impl ImeModule for WubiModule {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor {
            id: MODULE_ID,
            language: LanguageId::ZH,
            display_name: "五笔",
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
        // Wubi codes are at most four letters. A fifth letter means the user is
        // starting the next character; returning no edge lets the coordinator
        // keep the raw text instead of committing `字e`.
        if query.len() > self.version.max_code_len() {
            return Vec::new();
        }
        let length = query.len();
        let prefix = &query[..length];
        let end = start + length;

        let mut edges = Vec::new();
        // Exact code: the common case once the full code is typed.
        for entry in self.dictionary.exact(prefix) {
            edges.push(edge(start, end, entry.surface.to_owned(), 0.10, prefix));
        }

        // Prefix matches: a longer code is still being typed. Rank by weight;
        // every edge covers the whole typed span so the next key re-filters
        // instead of leaving stale shorter candidates.
        for (code, entry) in
            self.dictionary
                .prefix_ranked(prefix, MAX_PREFIX_KEYS, MAX_PREFIX_EDGES)
        {
            if code.len() == length {
                continue;
            }
            let missing = (code.len() - length) as f32;
            let cost = 0.35 + 0.25 * missing;
            edges.push(edge(start, end, entry.surface.to_owned(), cost, code));
        }

        dedup(edges)
    }
}

fn edge(start: BytePos, end: BytePos, surface: String, cost: f32, code: &str) -> LatticeEdge {
    LatticeEdge::new(
        start,
        end,
        MODULE_ID,
        LanguageId::ZH,
        surface,
        cost,
        Completion::Complete,
    )
    .with_reading(code.to_owned())
}

fn dedup(edges: Vec<LatticeEdge>) -> Vec<LatticeEdge> {
    dedup_edges(edges, MAX_EDGES)
}

#[cfg(test)]
mod tests {
    use super::*;
    use miuni_core::ContentPurpose;

    fn module(tsv: &str) -> WubiModule {
        let mut dictionary = Dictionary::parse_tsv(tsv).expect("valid table");
        dictionary.retain_unified_ideographs();
        WubiModule::from_dictionary(WubiVersionKind::Wubi98, Arc::new(dictionary))
    }

    fn analyze(module: &WubiModule, input: &str, start: usize) -> Vec<LatticeEdge> {
        let ctx = ModuleContext {
            surrounding_text: "",
            content_purpose: ContentPurpose::Normal,
        };
        module.analyze(input, start, &ctx)
    }

    #[test]
    fn exact_and_prefix_codes_produce_candidates() {
        let module = module("a\t工\t10\nab\t戈\t20\nabc\t中\t30\n");
        let edges = analyze(&module, "ab", 0);
        let surfaces: Vec<_> = edges.iter().map(|edge| edge.surface.as_str()).collect();
        assert!(surfaces.contains(&"戈"));
        assert!(surfaces.contains(&"中"));
        // A shorter code no longer matches once more keys are typed.
        assert!(!surfaces.contains(&"工"));
        assert_eq!(analyze(&module, "a", 0)[0].surface, "工");
    }

    #[test]
    fn prefix_candidates_cover_only_the_typed_span() {
        let module = module("abc\t中\t30\n");
        let edges = analyze(&module, "ab", 0);
        assert!(edges.iter().all(|edge| edge.start == 0 && edge.end == 2));
    }

    #[test]
    fn full_code_wins_over_one_letter_code() {
        let module = module("a\t工\t10\nabcd\t王\t90\n");
        let edges = analyze(&module, "abcd", 0);
        assert_eq!(edges[0].surface, "王");
        assert_eq!(edges[0].end, 4);
    }

    #[test]
    fn non_ideograph_surfaces_are_filtered() {
        let module = module("a\tA\t1\na\t工\t2\n");
        assert_eq!(module.dictionary().len(), 1);
        let edges = analyze(&module, "a", 0);
        assert_eq!(edges[0].surface, "工");
    }

    #[test]
    fn bundled_shuishan_dictionary_is_available() {
        let dictionary = bundled_dictionary();
        assert!(!dictionary.is_empty());
        assert_eq!(dictionary.exact("wq").first().unwrap().surface, "你");
        let module = WubiModule::from_dictionary(WubiVersionKind::Wubi98, dictionary);
        let edges = analyze(&module, "a", 0);
        assert_eq!(edges.first().map(|edge| edge.surface.as_str()), Some("工"));
        let edges = analyze(&module, "wq", 0);
        assert_eq!(edges.first().map(|edge| edge.surface.as_str()), Some("你"));
        // A one-letter code prefix-matches many longer codes; keep far more
        // than the old 40-edge cap so the list pages like a mainstream IME.
        assert!(analyze(&module, "a", 0).len() > 40);
    }

    #[test]
    fn version_registry_is_extensible() {
        assert!(version_by_id("98").is_some());
        assert!(version_by_id("wubi98").is_some());
        assert!(version_by_id("86").is_none());
        assert_eq!(
            WubiVersionKind::parse("98版"),
            Some(WubiVersionKind::Wubi98)
        );
        assert_eq!(WUBI_VERSIONS, ["98"]);
        assert_eq!(Wubi98.max_code_len(), 4);
    }

    #[test]
    fn five_keys_do_not_leave_a_trailing_raw_letter() {
        let module = module("abcd\t王\t90\n");
        assert!(analyze(&module, "abcde", 0).is_empty());
    }

    #[test]
    fn non_ascii_input_produces_nothing() {
        let module = module("a\t工\t1\n");
        assert!(analyze(&module, "工", 0).is_empty());
    }
}

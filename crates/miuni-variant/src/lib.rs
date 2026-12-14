//! Han character variant conversion shared by the Chinese and Japanese modules.
//!
//! Two optional, independent switches are supported:
//!
//! * **Traditional Chinese** — every Chinese candidate can be converted from
//!   Simplified to Traditional (`简体中文` -> `簡體中文`). Word-level entries
//!   from the bundled pinyin dictionary resolve ambiguous characters such as
//!   `头发` -> `頭髮`, and a character table handles everything else.
//! * **Japanese kyūjitai** (旧字体) — kanji candidates can be converted from
//!   shinjitai to their old forms (`広島` -> `廣島`, `学校` -> `學校`).
//!
//! Both tables are generated from OpenCC by [`tools/build_variants.py`] and
//! checked in as TSV, so the runtime has no external dependency. Longest match
//! wins: a phrase entry is preferred over converting its characters one by
//! one.
//!
//! The conversion is exposed both as plain functions and as an [`ImeModule`]
//! wrapper, which lets the daemon enable it per language without teaching each
//! input scheme about character variants.

use std::collections::HashMap;
use std::sync::OnceLock;

use miuni_core::{BytePos, LanguageId};
use miuni_module::{ImeModule, LatticeEdge, ModuleContext, ModuleDescriptor};

const ZH_TABLE: &str = include_str!("../../../data/zh-hans-hant.tsv");
const JA_TABLE: &str = include_str!("../../../data/ja-shinjitai-kyujitai.tsv");

/// A supported target variant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    /// Simplified Chinese -> Traditional Chinese (OpenCC Standard).
    TraditionalChinese,
    /// Japanese shinjitai -> kyūjitai (旧字体).
    JapaneseKyujitai,
}

impl Variant {
    /// Convert `text`, leaving characters without a mapping untouched.
    pub fn convert(self, text: &str) -> String {
        table(self).convert(text)
    }
}

/// Convert Simplified Chinese text to Traditional Chinese.
pub fn to_traditional(text: &str) -> String {
    Variant::TraditionalChinese.convert(text)
}

/// Convert Japanese shinjitai kanji to kyūjitai (旧字体).
pub fn to_kyujitai(text: &str) -> String {
    Variant::JapaneseKyujitai.convert(text)
}

fn table(variant: Variant) -> &'static VariantTable {
    static ZH: OnceLock<VariantTable> = OnceLock::new();
    static JA: OnceLock<VariantTable> = OnceLock::new();
    match variant {
        Variant::TraditionalChinese => ZH.get_or_init(|| VariantTable::parse(ZH_TABLE)),
        Variant::JapaneseKyujitai => JA.get_or_init(|| VariantTable::parse(JA_TABLE)),
    }
}

/// A parsed `source<TAB>target` table.
///
/// Entries borrow from the included string, so parsing allocates only the
/// lookup map. Comment lines start with `#`, matching the generated data.
struct VariantTable {
    entries: HashMap<&'static str, &'static str>,
    max_chars: usize,
}

impl VariantTable {
    fn parse(text: &'static str) -> Self {
        let mut entries = HashMap::new();
        let mut max_chars = 0;
        for line in text.lines() {
            let line = line.trim_end_matches('\r');
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((source, target)) = line.split_once('\t') else {
                continue;
            };
            if source.is_empty() || target.is_empty() {
                continue;
            }
            entries.insert(source, target);
            max_chars = max_chars.max(source.chars().count());
        }
        Self { entries, max_chars }
    }

    /// Longest-match conversion. Unknown characters are copied unchanged.
    fn convert(&self, text: &str) -> String {
        if self.entries.is_empty() || self.max_chars == 0 {
            return text.to_owned();
        }
        let mut out = String::with_capacity(text.len());
        let mut position = 0;
        while position < text.len() {
            let rest = &text[position..];
            let mut best: Option<(usize, &'static str)> = None;
            let mut chars = 0;
            for (offset, ch) in rest.char_indices() {
                let end = offset + ch.len_utf8();
                chars += 1;
                if let Some(value) = self.entries.get(&rest[..end]) {
                    // Keep overwriting: later prefixes are longer matches.
                    best = Some((end, *value));
                }
                if chars >= self.max_chars || end == rest.len() {
                    break;
                }
            }
            match best {
                Some((end, value)) => {
                    out.push_str(value);
                    position += end;
                }
                None => {
                    let ch = rest.chars().next().expect("non-empty remainder");
                    out.push(ch);
                    position += ch.len_utf8();
                }
            }
        }
        out
    }
}

/// An [`ImeModule`] decorator that converts the surfaces of one language.
///
/// Readings, costs, spans and completion states are preserved, so candidate
/// selection and personal-dictionary actions keep working on the original
/// dictionary entry.
pub struct VariantModule {
    inner: Box<dyn ImeModule>,
    language: LanguageId,
    variant: Variant,
}

impl VariantModule {
    pub fn new(inner: Box<dyn ImeModule>, variant: Variant) -> Self {
        let language = inner.descriptor().language;
        Self {
            inner,
            language,
            variant,
        }
    }
}

/// Wrap a module in a variant converter. Keeps call sites short.
pub fn wrap(inner: Box<dyn ImeModule>, variant: Variant) -> Box<dyn ImeModule> {
    Box::new(VariantModule::new(inner, variant))
}

impl ImeModule for VariantModule {
    fn descriptor(&self) -> ModuleDescriptor {
        self.inner.descriptor()
    }

    fn analyze(&self, input: &str, start: BytePos, ctx: &ModuleContext<'_>) -> Vec<LatticeEdge> {
        self.inner
            .analyze(input, start, ctx)
            .into_iter()
            .map(|mut edge| {
                if edge.language == self.language && !edge.surface.is_empty() {
                    edge.surface = self.variant.convert(&edge.surface);
                }
                edge
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use miuni_core::ContentPurpose;
    use miuni_core::ModuleId;
    use miuni_module::Completion;

    #[test]
    fn simplified_to_traditional_at_character_level() {
        assert_eq!(to_traditional("简体中文"), "簡體中文");
        assert_eq!(to_traditional("国"), "國");
        assert_eq!(to_traditional("hello 中国!"), "hello 中國!");
    }

    #[test]
    fn simplified_to_traditional_prefers_phrases() {
        // Character-level conversion alone would give 發, but the word is 頭髮.
        assert_eq!(to_traditional("头发"), "頭髮");
        assert_eq!(to_traditional("干净"), "乾淨");
        assert_eq!(to_traditional("面条"), "麪條");
    }

    #[test]
    fn kyujitai_conversion_keeps_kana_and_marks() {
        assert_eq!(to_kyujitai("広島の学校"), "廣島の學校");
        assert_eq!(to_kyujitai("鉄道と気持ち"), "鐵道と氣持ち");
        assert_eq!(to_kyujitai("カタカナ"), "カタカナ");
    }

    #[test]
    fn kyujitai_conversion_prefers_phrases() {
        // 弁 alone maps to 辨, but the word uses 辯 / 瓣.
        assert_eq!(to_kyujitai("弁護士"), "辯護士");
        assert_eq!(to_kyujitai("花弁"), "花瓣");
        assert_eq!(to_kyujitai("弁当"), "辨當");
    }

    #[test]
    fn already_converted_text_is_unchanged() {
        assert_eq!(to_traditional("繁體中文"), "繁體中文");
        assert_eq!(to_kyujitai("廣島"), "廣島");
    }

    struct FixedModule;

    impl ImeModule for FixedModule {
        fn descriptor(&self) -> ModuleDescriptor {
            ModuleDescriptor {
                id: ModuleId("fixed"),
                language: LanguageId::JA,
                display_name: "fixed",
            }
        }

        fn analyze(
            &self,
            _input: &str,
            start: BytePos,
            _ctx: &ModuleContext<'_>,
        ) -> Vec<LatticeEdge> {
            vec![
                LatticeEdge::new(
                    start,
                    start + 2,
                    ModuleId("fixed"),
                    LanguageId::JA,
                    "学校",
                    0.1,
                    Completion::Complete,
                )
                .with_reading("がっこう"),
            ]
        }
    }

    #[test]
    fn module_wrapper_converts_surface_but_keeps_reading() {
        let module = wrap(Box::new(FixedModule), Variant::JapaneseKyujitai);
        let ctx = ModuleContext {
            surrounding_text: "",
            content_purpose: ContentPurpose::Normal,
        };
        let edges = module.analyze("gakkou", 0, &ctx);
        assert_eq!(edges.len(), 1);
        assert_eq!(edges[0].surface, "學校");
        assert_eq!(edges[0].reading.as_deref(), Some("がっこう"));
        assert_eq!(edges[0].end, 2);
    }
}

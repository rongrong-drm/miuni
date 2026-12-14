//! Japanese romaji module.
//!
//! The module converts an ASCII romaji buffer into kana. It does not need a
//! dictionary: kanji conversion is a later stage. Two output scripts:
//!
//! * lowercase input -> hiragana (`kani` -> かに)
//! * any uppercase in the buffer -> full-width katakana (`KANI` -> カニ)
//!
//! Caps Lock and a held Shift both make XKB report uppercase keysyms, so the
//! daemon does not need a separate Caps Lock flag: uppercase in the buffer is
//! the signal, which also makes the rule testable without a Wayland session.
//!
//! The input tables are a superset of Hepburn (平文式), Kunrei-shiki (训令式)
//! and Nihon-shiki (日本式): `shi`/`si`, `chi`/`ti`, `tsu`/`tu`, `fu`/`hu`,
//! `ja`/`zya` all work. The selected [`RomajiStandard`] is recorded for future
//! kana-to-romaji output and annotations; it never rejects another standard's
//! spelling.

use std::sync::Arc;

use miuni_core::{BytePos, LanguageId, ModuleId};
use miuni_dict::Dictionary;
use miuni_module::{Completion, ImeModule, LatticeEdge, ModuleContext, ModuleDescriptor};

const MODULE_ID: ModuleId = ModuleId("ja-romaji");
const MAX_EDGES: usize = 64;

/// Supported romanization standards.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RomajiStandard {
    /// Hepburn: shi, chi, tsu, fu, ji.
    #[default]
    Hepburn,
    /// Kunrei-shiki: si, ti, tu, hu, zi.
    Kunrei,
    /// Nihon-shiki: si, ti, tu, hu, zi, di, du.
    Nihon,
}

impl RomajiStandard {
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "hepburn" | "hyojun" | "hyoujun" | "平文" => Some(Self::Hepburn),
            "kunrei" | "kunrei-shiki" | "训令" => Some(Self::Kunrei),
            "nihon" | "nihon-shiki" | "日本" => Some(Self::Nihon),
            _ => None,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Hepburn => "hepburn",
            Self::Kunrei => "kunrei",
            Self::Nihon => "nihon",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Hepburn => "平文式",
            Self::Kunrei => "训令式",
            Self::Nihon => "日本式",
        }
    }
}

/// One romaji spelling -> kana mapping. The table is a superset of the three
/// standards above, so a user never has to relearn spelling when switching.
const RULES: &[(&str, &str)] = &[
    // vowels
    ("a", "あ"),
    ("i", "い"),
    ("u", "う"),
    ("e", "え"),
    ("o", "お"),
    // k
    ("ka", "か"),
    ("ki", "き"),
    ("ku", "く"),
    ("ke", "け"),
    ("ko", "こ"),
    ("kya", "きゃ"),
    ("kyu", "きゅ"),
    ("kyo", "きょ"),
    // s
    ("sa", "さ"),
    ("si", "し"),
    ("shi", "し"),
    ("su", "す"),
    ("se", "せ"),
    ("so", "そ"),
    ("sya", "しゃ"),
    ("sha", "しゃ"),
    ("syu", "しゅ"),
    ("shu", "しゅ"),
    ("syo", "しょ"),
    ("sho", "しょ"),
    ("she", "しぇ"),
    ("swi", "すぃ"),
    // z / j
    ("za", "ざ"),
    ("zi", "じ"),
    ("ji", "じ"),
    ("zu", "ず"),
    ("ze", "ぜ"),
    ("zo", "ぞ"),
    ("zya", "じゃ"),
    ("ja", "じゃ"),
    ("zyu", "じゅ"),
    ("ju", "じゅ"),
    ("zyo", "じょ"),
    ("jo", "じょ"),
    ("je", "じぇ"),
    // t / ch / ts
    ("ta", "た"),
    ("ti", "ち"),
    ("chi", "ち"),
    ("tu", "つ"),
    ("tsu", "つ"),
    ("te", "て"),
    ("to", "と"),
    ("tya", "ちゃ"),
    ("cha", "ちゃ"),
    ("tyu", "ちゅ"),
    ("chu", "ちゅ"),
    ("tyo", "ちょ"),
    ("cho", "ちょ"),
    ("che", "ちぇ"),
    ("tsa", "つぁ"),
    ("tsi", "つぃ"),
    ("tse", "つぇ"),
    ("tso", "つぉ"),
    ("thi", "てぃ"),
    ("twu", "とぅ"),
    ("twa", "とぁ"),
    ("two", "とぉ"),
    // d
    ("da", "だ"),
    ("di", "ぢ"),
    ("du", "づ"),
    ("de", "で"),
    ("do", "ど"),
    ("dya", "ぢゃ"),
    ("dyu", "ぢゅ"),
    ("dyo", "ぢょ"),
    ("dzi", "ぢ"),
    ("dzu", "づ"),
    ("dhi", "でぃ"),
    // n
    ("na", "な"),
    ("ni", "に"),
    ("nu", "ぬ"),
    ("ne", "ね"),
    ("no", "の"),
    ("nya", "にゃ"),
    ("nyu", "にゅ"),
    ("nyo", "にょ"),
    // h / f
    ("ha", "は"),
    ("hi", "ひ"),
    ("hu", "ふ"),
    ("fu", "ふ"),
    ("he", "へ"),
    ("ho", "ほ"),
    ("hya", "ひゃ"),
    ("hyu", "ひゅ"),
    ("hyo", "ひょ"),
    ("fa", "ふぁ"),
    ("fi", "ふぃ"),
    ("fe", "ふぇ"),
    ("fo", "ふぉ"),
    ("fyu", "ふゅ"),
    // b
    ("ba", "ば"),
    ("bi", "び"),
    ("bu", "ぶ"),
    ("be", "べ"),
    ("bo", "ぼ"),
    ("bya", "びゃ"),
    ("byu", "びゅ"),
    ("byo", "びょ"),
    // p
    ("pa", "ぱ"),
    ("pi", "ぴ"),
    ("pu", "ぷ"),
    ("pe", "ぺ"),
    ("po", "ぽ"),
    ("pya", "ぴゃ"),
    ("pyu", "ぴゅ"),
    ("pyo", "ぴょ"),
    // m
    ("ma", "ま"),
    ("mi", "み"),
    ("mu", "む"),
    ("me", "め"),
    ("mo", "も"),
    ("mya", "みゃ"),
    ("myu", "みゅ"),
    ("myo", "みょ"),
    // y
    ("ya", "や"),
    ("yi", "い"),
    ("yu", "ゆ"),
    ("yo", "よ"),
    ("ye", "いぇ"),
    // r
    ("ra", "ら"),
    ("ri", "り"),
    ("ru", "る"),
    ("re", "れ"),
    ("ro", "ろ"),
    ("rya", "りゃ"),
    ("ryu", "りゅ"),
    ("ryo", "りょ"),
    // w
    ("wa", "わ"),
    ("wi", "うぃ"),
    ("wu", "う"),
    ("we", "うぇ"),
    ("wo", "を"),
    ("wha", "うぁ"),
    ("whi", "うぃ"),
    ("whe", "うぇ"),
    ("who", "うぉ"),
    ("wyi", "ゐ"),
    ("wye", "ゑ"),
    // g
    ("ga", "が"),
    ("gi", "ぎ"),
    ("gu", "ぐ"),
    ("ge", "げ"),
    ("go", "ご"),
    ("gya", "ぎゃ"),
    ("gyu", "ぎゅ"),
    ("gyo", "ぎょ"),
    ("gwa", "ぐぁ"),
    // v (foreign)
    ("vu", "ゔ"),
    ("va", "ゔぁ"),
    ("vi", "ゔぃ"),
    ("ve", "ゔぇ"),
    ("vo", "ゔぉ"),
    // foreign k / w
    ("kwa", "くぁ"),
    ("kwi", "くぃ"),
    ("kwe", "くぇ"),
    ("kwo", "くぉ"),
    // small kana via x or l
    ("xa", "ぁ"),
    ("la", "ぁ"),
    ("xi", "ぃ"),
    ("li", "ぃ"),
    ("xu", "ぅ"),
    ("lu", "ぅ"),
    ("xe", "ぇ"),
    ("le", "ぇ"),
    ("xo", "ぉ"),
    ("lo", "ぉ"),
    ("xya", "ゃ"),
    ("lya", "ゃ"),
    ("xyu", "ゅ"),
    ("lyu", "ゅ"),
    ("xyo", "ょ"),
    ("lyo", "ょ"),
    ("xtu", "っ"),
    ("ltu", "っ"),
    ("xtsu", "っ"),
    ("ltsu", "っ"),
    ("xwa", "ゎ"),
    ("lwa", "ゎ"),
    ("xka", "ゕ"),
    ("lka", "ゕ"),
    ("xke", "ゖ"),
    ("lke", "ゖ"),
];

const CONSONANTS: &[u8] = b"bcdfghjklmpqrstvwxyz";

/// Japanese romaji input module.
#[derive(Clone, Debug)]
pub struct RomajiModule {
    standard: RomajiStandard,
    /// Upper case (Shift / Caps Lock) output as katakana.
    katakana_on_shift: bool,
    /// Optional kana-reading -> surface dictionary (Mozc import).
    dictionary: Option<Arc<Dictionary>>,
}

impl Default for RomajiModule {
    fn default() -> Self {
        Self::new(RomajiStandard::default())
    }
}

impl RomajiModule {
    pub fn new(standard: RomajiStandard) -> Self {
        Self::with_options(standard, true)
    }

    pub fn with_options(standard: RomajiStandard, katakana_on_shift: bool) -> Self {
        Self {
            standard,
            katakana_on_shift,
            dictionary: None,
        }
    }

    pub fn with_dictionary(
        standard: RomajiStandard,
        katakana_on_shift: bool,
        dictionary: Arc<Dictionary>,
    ) -> Self {
        Self {
            standard,
            katakana_on_shift,
            dictionary: Some(dictionary),
        }
    }

    pub fn standard(&self) -> RomajiStandard {
        self.standard
    }

    pub fn katakana_on_shift(&self) -> bool {
        self.katakana_on_shift
    }

    pub fn dictionary(&self) -> Option<&Dictionary> {
        self.dictionary.as_deref()
    }

    /// Convert the longest parsable prefix of `input` to kana.
    ///
    /// Returns the kana and the byte length consumed. `complete` is true when
    /// the whole input was consumed. An empty result with zero consumed means
    /// the prefix cannot start a syllable.
    fn transcribe(&self, input: &str) -> (String, usize, bool) {
        let mut out = String::new();
        let mut pos = 0;
        while pos < input.len() {
            let rest = &input[pos..];
            let Some((kana, consumed)) = self.token(rest) else {
                break;
            };
            out.push_str(kana);
            pos += consumed;
        }
        (out, pos, pos == input.len())
    }

    /// Convert one token at the front of `rest`.
    fn token<'a>(&self, rest: &'a str) -> Option<(&'a str, usize)> {
        // ん written explicitly.
        if rest.starts_with("n'") {
            return Some(("ん", 2));
        }
        // `nn` is ん, but when a vowel follows the second n it is ん + na/ni/...
        // so `konnichi` becomes こんにち rather than こんいち.
        if rest.starts_with("nn") {
            let next_is_vowel = rest.as_bytes().get(2).is_some_and(|byte| is_vowel(*byte));
            return Some(("ん", if next_is_vowel { 1 } else { 2 }));
        }

        // っ from a doubled consonant, plus the common tch/cch spelling.
        let bytes = rest.as_bytes();
        if bytes.len() >= 3 && (&rest[..3] == "tch" || &rest[..3] == "cch") {
            return Some(("っ", 1));
        }
        if bytes.len() >= 2 {
            let first = bytes[0];
            let second = bytes[1];
            if first == second && CONSONANTS.contains(&first) && first != b'n' {
                return Some(("っ", 1));
            }
        }

        // Long vowel mark.
        if bytes[0] == b'-' {
            return Some(("ー", 1));
        }

        // Longest table match wins, so `sha` beats `sa` and `kya` beats `ka`.
        let mut best: Option<(&str, usize)> = None;
        for (romaji, kana) in RULES {
            if rest.starts_with(romaji) && best.is_none_or(|(_, length)| romaji.len() > length) {
                best = Some((*kana, romaji.len()));
            }
        }
        if let Some(found) = best {
            return Some(found);
        }

        // A bare n before a consonant or at the end is ん. `nya` and friends
        // already matched the table above, so this only handles the rest.
        if bytes[0] == b'n' && (bytes.len() == 1 || bytes[1] == b' ' || !is_vowel(bytes[1])) {
            return Some(("ん", 1));
        }

        None
    }

    fn is_katakana(input: &str) -> bool {
        input.bytes().any(|byte| byte.is_ascii_uppercase())
    }

    fn output(&self, kana: &str, katakana: bool) -> String {
        if katakana {
            to_katakana(kana)
        } else {
            kana.to_owned()
        }
    }
}

fn is_vowel(byte: u8) -> bool {
    matches!(byte, b'a' | b'i' | b'u' | b'e' | b'o')
}

/// Hiragana -> full-width katakana.
pub fn to_katakana(text: &str) -> String {
    text.chars()
        .map(|ch| match ch as u32 {
            0x3041..=0x3096 => char::from_u32(ch as u32 + 0x60).unwrap_or(ch),
            0x309D => 'ヽ',
            0x309E => 'ヾ',
            _ => ch,
        })
        .collect()
}

impl ImeModule for RomajiModule {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor {
            id: MODULE_ID,
            language: LanguageId::JA,
            display_name: "ローマ字",
        }
    }

    fn analyze(&self, input: &str, start: BytePos, _ctx: &ModuleContext<'_>) -> Vec<LatticeEdge> {
        if start >= input.len() || !input.is_char_boundary(start) {
            return Vec::new();
        }
        let suffix = &input[start..];
        if !suffix
            .bytes()
            .all(|byte| byte.is_ascii_alphabetic() || byte == b'\'' || byte == b'-')
        {
            return Vec::new();
        }
        let lower = suffix.to_ascii_lowercase();
        let katakana = self.katakana_on_shift && Self::is_katakana(suffix);
        let (kana, consumed, complete) = self.transcribe(&lower);
        if consumed == 0 {
            return Vec::new();
        }

        let mut edges = Vec::new();
        if complete {
            // Dictionary candidates are keyed by the hiragana reading. Katakana
            // mode is an explicit script choice, so it never converts to kanji.
            if !katakana {
                if let Some(dictionary) = &self.dictionary {
                    for (rank, entry) in dictionary.exact(&kana).iter().enumerate() {
                        edges.push(
                            LatticeEdge::new(
                                start,
                                start + consumed,
                                MODULE_ID,
                                LanguageId::JA,
                                entry.surface.clone(),
                                0.02 + 0.01 * rank as f32,
                                Completion::Complete,
                            )
                            .with_reading(kana.clone()),
                        );
                    }
                    for (rank, (code, entry)) in dictionary
                        .prefix_ranked(&kana, 128, 16)
                        .into_iter()
                        .enumerate()
                    {
                        if code == kana {
                            continue;
                        }
                        let missing =
                            code.chars().count().saturating_sub(kana.chars().count()) as f32;
                        edges.push(
                            LatticeEdge::new(
                                start,
                                start + consumed,
                                MODULE_ID,
                                LanguageId::JA,
                                entry.surface.clone(),
                                0.30 + 0.02 * rank as f32 + 0.05 * missing,
                                Completion::Complete,
                            )
                            .with_reading(code.to_owned()),
                        );
                    }
                }
            }

            let surface = self.output(&kana, katakana);
            let cost = 0.06 + 0.01 * surface.chars().count() as f32;
            edges.push(LatticeEdge::new(
                start,
                start + consumed,
                MODULE_ID,
                LanguageId::JA,
                surface,
                cost,
                Completion::Complete,
            ));
        }

        // Token-level edges keep the module usable inside a mixed-language
        // lattice, where a Japanese span may sit next to English or Chinese.
        let mut offset = 0;
        while offset < consumed {
            let rest = &lower[offset..];
            let Some((token, length)) = self.token(rest) else {
                break;
            };
            edges.push(LatticeEdge::new(
                start + offset,
                start + offset + length,
                MODULE_ID,
                LanguageId::JA,
                self.output(token, katakana),
                0.08,
                Completion::Complete,
            ));
            offset += length;
        }

        edges.sort_by(|a, b| a.cost.total_cmp(&b.cost));
        let mut deduped: Vec<LatticeEdge> = Vec::new();
        for edge in edges {
            if deduped.iter().any(|current| {
                current.start == edge.start
                    && current.end == edge.end
                    && current.surface == edge.surface
            }) {
                continue;
            }
            deduped.push(edge);
        }
        deduped.truncate(MAX_EDGES);
        deduped
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use miuni_core::ContentPurpose;

    fn convert(module: &RomajiModule, input: &str) -> String {
        let ctx = ModuleContext {
            surrounding_text: "",
            content_purpose: ContentPurpose::Normal,
        };
        module
            .analyze(input, 0, &ctx)
            .into_iter()
            .filter(|edge| edge.start == 0)
            .max_by(|a, b| {
                (a.end - a.start)
                    .cmp(&(b.end - b.start))
                    .then_with(|| b.cost.total_cmp(&a.cost))
            })
            .map(|edge| edge.surface)
            .unwrap_or_default()
    }

    #[test]
    fn basic_kana() {
        let m = RomajiModule::default();
        assert_eq!(convert(&m, "ka"), "か");
        assert_eq!(convert(&m, "kani"), "かに");
        assert_eq!(convert(&m, "nihon"), "にほん");
        assert_eq!(convert(&m, "toukyou"), "とうきょう");
    }

    #[test]
    fn hepburn_and_alternate_standards_are_both_accepted() {
        let m = RomajiModule::default();
        for (input, expected) in [
            ("shi", "し"),
            ("si", "し"),
            ("chi", "ち"),
            ("ti", "ち"),
            ("tsu", "つ"),
            ("tu", "つ"),
            ("fu", "ふ"),
            ("hu", "ふ"),
            ("ji", "じ"),
            ("zi", "じ"),
            ("sha", "しゃ"),
            ("sya", "しゃ"),
            ("ja", "じゃ"),
            ("zya", "じゃ"),
        ] {
            assert_eq!(convert(&m, input), expected, "{input}");
        }
    }

    #[test]
    fn gemination_and_n() {
        let m = RomajiModule::default();
        assert_eq!(convert(&m, "gakkou"), "がっこう");
        assert_eq!(convert(&m, "konnichiha"), "こんにちは");
        assert_eq!(convert(&m, "shinjuku"), "しんじゅく");
        assert_eq!(convert(&m, "n"), "ん");
        assert_eq!(convert(&m, "kan"), "かん");
        assert_eq!(convert(&m, "kannji"), "かんじ");
        assert_eq!(convert(&m, "tch"), "っ");
    }

    #[test]
    fn small_kana_and_foreign_combinations() {
        let m = RomajiModule::default();
        assert_eq!(convert(&m, "xa"), "ぁ");
        assert_eq!(convert(&m, "xtu"), "っ");
        assert_eq!(convert(&m, "fa"), "ふぁ");
        assert_eq!(convert(&m, "dhi"), "でぃ");
        assert_eq!(convert(&m, "kwa"), "くぁ");
    }

    #[test]
    fn uppercase_and_caps_lock_output_is_katakana() {
        let m = RomajiModule::default();
        assert_eq!(convert(&m, "kani"), "かに");
        assert_eq!(convert(&m, "KANI"), "カニ");
        assert_eq!(convert(&m, "KaNi"), "カニ");
        assert_eq!(convert(&m, "Gakkou"), "ガッコウ");
        assert_eq!(convert(&m, "XTU"), "ッ");
    }

    #[test]
    fn uppercase_marks_come_from_xkb_shift_or_caps_lock() {
        // The daemon pushes the keysym's character, so Shift/CapsLock both
        // arrive here as uppercase input and need no extra protocol state.
        assert!(RomajiModule::is_katakana("KA"));
        assert!(!RomajiModule::is_katakana("ka"));
    }

    #[test]
    fn partial_input_has_no_complete_edge() {
        let m = RomajiModule::default();
        let ctx = ModuleContext {
            surrounding_text: "",
            content_purpose: ContentPurpose::Normal,
        };
        let edges = m.analyze("k", 0, &ctx);
        assert!(edges.is_empty());
    }

    #[test]
    fn standard_registry() {
        assert_eq!(
            RomajiStandard::parse("hepburn"),
            Some(RomajiStandard::Hepburn)
        );
        assert_eq!(
            RomajiStandard::parse("kunrei"),
            Some(RomajiStandard::Kunrei)
        );
        assert_eq!(RomajiStandard::parse("nihon"), Some(RomajiStandard::Nihon));
        assert_eq!(RomajiStandard::default().id(), "hepburn");
        assert_eq!(RomajiStandard::Kunrei.display_name(), "训令式");
        assert_eq!(RomajiStandard::parse("nope"), None);
    }

    #[test]
    fn katakana_conversion_keeps_marks() {
        assert_eq!(to_katakana("ゔぁー"), "ヴァー");
    }

    #[test]
    fn mozc_dictionary_converts_kana_to_kanji() {
        let dictionary = Dictionary::from_rows(vec![
            ("かに".to_owned(), "蟹".to_owned(), 100),
            ("かんじ".to_owned(), "漢字".to_owned(), 200),
        ]);
        let module = RomajiModule::with_dictionary(
            RomajiStandard::default(),
            true,
            std::sync::Arc::new(dictionary),
        );
        assert_eq!(convert(&module, "kani"), "蟹");
        assert_eq!(convert(&module, "kanji"), "漢字");
        // Katakana mode is an explicit script choice and skips kanji conversion.
        assert_eq!(convert(&module, "KANI"), "カニ");
    }
}

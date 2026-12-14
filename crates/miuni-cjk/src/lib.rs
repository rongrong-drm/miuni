//! The CJK Unified Ideographs standard, shared by every East Asian module.
//!
//! Miuni targets the Unicode **CJK Unified Ideographs** blocks rather than a
//! national subset such as GB2312 or JIS X 0208. A dictionary entry is accepted
//! when its surface is one of these code points, so Chinese characters, Japanese
//! kanji, Korean hanja, Vietnamese chữ Nôm and Zhuang sawndip all use one rule
//! and one range table.
//!
//! The ranges below are exactly the `CJK Unified Ideographs*` blocks from
//! Unicode 18.0.0 (`Blocks-18.0.0.txt`, dated 2026-07-08). Compatibility
//! ideographs are deliberately *not* included: they are presentation variants
//! of unified characters, not new characters.

/// A Unicode block made of unified ideographs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CjkBlock {
    pub name: &'static str,
    pub first: u32,
    pub last: u32,
}

impl CjkBlock {
    pub const fn contains(self, ch: char) -> bool {
        let cp = ch as u32;
        cp >= self.first && cp <= self.last
    }

    pub const fn len(self) -> u32 {
        self.last - self.first + 1
    }

    pub const fn is_empty(self) -> bool {
        self.len() == 0
    }
}

/// Every `CJK Unified Ideographs` block in Unicode 18.0.0, in code point order.
pub const CJK_UNIFIED_BLOCKS: &[CjkBlock] = &[
    CjkBlock {
        name: "CJK Unified Ideographs Extension A",
        first: 0x3400,
        last: 0x4DBF,
    },
    CjkBlock {
        name: "CJK Unified Ideographs",
        first: 0x4E00,
        last: 0x9FFF,
    },
    CjkBlock {
        name: "CJK Unified Ideographs Extension B",
        first: 0x20000,
        last: 0x2A6DF,
    },
    CjkBlock {
        name: "CJK Unified Ideographs Extension C",
        first: 0x2A700,
        last: 0x2B73F,
    },
    CjkBlock {
        name: "CJK Unified Ideographs Extension D",
        first: 0x2B740,
        last: 0x2B81F,
    },
    CjkBlock {
        name: "CJK Unified Ideographs Extension E",
        first: 0x2B820,
        last: 0x2CEAF,
    },
    CjkBlock {
        name: "CJK Unified Ideographs Extension F",
        first: 0x2CEB0,
        last: 0x2EBEF,
    },
    CjkBlock {
        name: "CJK Unified Ideographs Extension I",
        first: 0x2EBF0,
        last: 0x2EE5F,
    },
    CjkBlock {
        name: "CJK Unified Ideographs Extension G",
        first: 0x30000,
        last: 0x3134F,
    },
    CjkBlock {
        name: "CJK Unified Ideographs Extension H",
        first: 0x31350,
        last: 0x323AF,
    },
    CjkBlock {
        name: "CJK Unified Ideographs Extension J",
        first: 0x323B0,
        last: 0x3347F,
    },
];

/// Unicode version the range table is generated from.
pub const UNICODE_VERSION: &str = "18.0.0";

/// Block that owns `ch`, or `None` for non-ideographs.
pub fn block_of(ch: char) -> Option<CjkBlock> {
    CJK_UNIFIED_BLOCKS
        .iter()
        .copied()
        .find(|block| block.contains(ch))
}

/// Whether `ch` is a unified ideograph in any block, including extensions.
///
/// This is the only membership test dictionary importers and modules should
/// use. It is intentionally independent of language: the same character may be
/// Chinese, Japanese, Korean or Vietnamese.
pub fn is_unified_ideograph(ch: char) -> bool {
    block_of(ch).is_some()
}

/// Whether every character of `text` is a unified ideograph.
pub fn is_all_unified_ideographs(text: &str) -> bool {
    !text.is_empty() && text.chars().all(is_unified_ideograph)
}

/// Hiragana block.
pub fn is_hiragana(ch: char) -> bool {
    matches!(ch as u32, 0x3041..=0x3096 | 0x309D | 0x309E)
}

/// Katakana block, including the prolonged sound mark and middle dot.
pub fn is_katakana(ch: char) -> bool {
    matches!(ch as u32, 0x30A1..=0x30FA | 0x30FC..=0x30FE | 0x31F0..=0x31FF)
}

pub fn is_kana(ch: char) -> bool {
    is_hiragana(ch) || is_katakana(ch)
}

/// Characters allowed in a Japanese surface: unified ideographs, kana and the
/// common marks that appear inside Japanese words.
pub fn is_japanese_text(ch: char) -> bool {
    is_unified_ideograph(ch)
        || is_kana(ch)
        || matches!(ch, 'ー' | '・' | '々' | '〆' | 'ヶ' | 'ゔ' | 'ヴ')
}

/// Whether every character of `text` can be committed as Japanese text.
pub fn is_all_japanese_text(text: &str) -> bool {
    !text.is_empty() && text.chars().all(is_japanese_text)
}

/// Total number of code points covered by the unified blocks.
pub fn code_point_count() -> u32 {
    CJK_UNIFIED_BLOCKS.iter().map(|block| block.len()).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_and_extension_boundaries() {
        for block in CJK_UNIFIED_BLOCKS {
            let first = char::from_u32(block.first).expect("valid first");
            let last = char::from_u32(block.last).expect("valid last");
            assert!(is_unified_ideograph(first), "{} first", block.name);
            assert!(is_unified_ideograph(last), "{} last", block.name);
            if let Some(before) = char::from_u32(block.first - 1) {
                assert!(!block.contains(before), "{} before", block.name);
            }
            if let Some(after) = char::from_u32(block.last + 1) {
                assert!(!block.contains(after), "{} after", block.name);
            }
        }
    }

    #[test]
    fn common_characters_are_unified() {
        for ch in ['中', '日', '本', '語', '漢', '喃', '𠀀', '𪜀'] {
            assert!(is_unified_ideograph(ch), "{ch}");
        }
    }

    #[test]
    fn compatibility_ideographs_are_not_unified() {
        // U+F900 is a CJK Compatibility Ideograph, a presentation variant.
        assert!(!is_unified_ideograph('\u{F900}'));
        assert!(!is_unified_ideograph('A'));
        assert!(!is_unified_ideograph('あ'));
    }

    #[test]
    fn extension_j_is_covered() {
        let block = block_of('\u{323B0}').expect("extension J");
        assert_eq!(block.name, "CJK Unified Ideographs Extension J");
        assert!(is_unified_ideograph('\u{3347F}'));
        assert!(!is_unified_ideograph('\u{33480}'));
    }

    #[test]
    fn all_unified_requires_every_character() {
        assert!(is_all_unified_ideographs("中文"));
        assert!(!is_all_unified_ideographs("中a"));
        assert!(!is_all_unified_ideographs(""));
    }

    #[test]
    fn japanese_text_accepts_kanji_and_kana() {
        assert!(is_all_japanese_text("漢字かなカナ"));
        assert!(is_all_japanese_text("ヴァイオリン"));
        assert!(is_all_japanese_text("ヶ所"));
        assert!(!is_all_japanese_text("漢字abc"));
        assert!(!is_all_japanese_text(""));
    }

    #[test]
    fn table_matches_unicode_18_block_count() {
        assert_eq!(CJK_UNIFIED_BLOCKS.len(), 11);
        assert_eq!(UNICODE_VERSION, "18.0.0");
    }
}

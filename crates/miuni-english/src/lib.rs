//! Lightweight English completion module used by the first standalone profile.

use miuni_core::{BytePos, LanguageId, ModuleId};
use miuni_module::{Completion, ImeModule, LatticeEdge, ModuleContext, ModuleDescriptor};

const MODULE_ID: ModuleId = ModuleId("en-latin");

/// Completions kept per analyze() call. User dictionaries can add many
/// words, so this must comfortably exceed a screenful for paging.
const MAX_EDGES: usize = 256;

pub const COMMON_WORDS: &[&str] = &[
    "the",
    "be",
    "to",
    "of",
    "and",
    "a",
    "in",
    "that",
    "have",
    "i",
    "it",
    "for",
    "not",
    "on",
    "with",
    "he",
    "as",
    "you",
    "do",
    "at",
    "this",
    "but",
    "his",
    "by",
    "from",
    "they",
    "we",
    "say",
    "her",
    "she",
    "or",
    "an",
    "will",
    "my",
    "one",
    "all",
    "would",
    "there",
    "their",
    "what",
    "so",
    "up",
    "out",
    "if",
    "about",
    "who",
    "get",
    "which",
    "go",
    "me",
    "when",
    "make",
    "can",
    "like",
    "time",
    "no",
    "just",
    "him",
    "know",
    "take",
    "people",
    "into",
    "year",
    "your",
    "good",
    "some",
    "could",
    "them",
    "see",
    "other",
    "than",
    "then",
    "now",
    "look",
    "only",
    "come",
    "its",
    "over",
    "think",
    "also",
    "back",
    "after",
    "use",
    "two",
    "how",
    "our",
    "work",
    "first",
    "well",
    "way",
    "even",
    "new",
    "want",
    "because",
    "any",
    "these",
    "give",
    "day",
    "most",
    "us",
    "hello",
    "help",
    "world",
    "computer",
    "keyboard",
    "input",
    "method",
    "language",
    "english",
    "chinese",
    "japanese",
    "rust",
    "wayland",
    "linux",
    "niri",
    "miuni",
    "project",
    "module",
    "lattice",
    "candidate",
    "composition",
    "window",
    "screen",
    "text",
    "type",
    "typing",
    "open",
    "source",
    "code",
    "file",
    "folder",
    "system",
    "settings",
    "config",
    "configuration",
    "test",
    "testing",
    "build",
    "cargo",
    "rustc",
    "daemon",
    "protocol",
    "compositor",
    "application",
    "user",
    "dictionary",
    "profile",
    "assembly",
    "weight",
    "mixed",
    "standalone",
    "native",
    "lightweight",
    "fast",
    "simple",
    "small",
    "large",
    "start",
    "stop",
    "run",
    "read",
    "write",
    "select",
    "commit",
    "cancel",
    "delete",
    "space",
    "enter",
    "escape",
    "tab",
    "shift",
    "control",
    "super",
    "pointer",
    "focus",
    "active",
    "inactive",
    "buffer",
    "prefix",
    "suffix",
    "word",
    "words",
    "line",
    "lines",
    "page",
    "view",
    "display",
    "render",
    "pixel",
    "color",
    "font",
    "surface",
    "popup",
    "preedit",
];

#[derive(Clone, Debug)]
pub struct EnglishModule {
    words: Vec<String>,
}

impl Default for EnglishModule {
    fn default() -> Self {
        Self {
            words: COMMON_WORDS.iter().map(|word| (*word).to_owned()).collect(),
        }
    }
}

impl EnglishModule {
    pub fn with_extra_words<I>(words: I) -> Self
    where
        I: IntoIterator<Item = String>,
    {
        let mut module = Self::default();
        for word in words {
            let word = word.trim();
            if !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_alphabetic()) {
                let word = word.to_ascii_lowercase();
                if !module.words.contains(&word) {
                    module.words.push(word);
                }
            }
        }
        module
    }

    fn apply_case(input: &str, word: &str) -> String {
        let first_upper = input.chars().next().is_some_and(|ch| ch.is_uppercase());
        let all_upper = input.chars().all(|ch| !ch.is_lowercase());
        if all_upper {
            word.to_ascii_uppercase()
        } else if first_upper {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
                None => String::new(),
            }
        } else {
            word.to_owned()
        }
    }
}

impl ImeModule for EnglishModule {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor {
            id: MODULE_ID,
            language: LanguageId::EN,
            display_name: "English",
        }
    }

    fn analyze(&self, input: &str, start: BytePos, _ctx: &ModuleContext<'_>) -> Vec<LatticeEdge> {
        if start >= input.len() || !input.is_char_boundary(start) {
            return Vec::new();
        }

        let suffix = &input[start..];
        if suffix.is_empty() || !suffix.bytes().all(|byte| byte.is_ascii_alphabetic()) {
            return Vec::new();
        }

        let query = suffix.to_ascii_lowercase();
        let mut edges = Vec::new();

        for (rank, word) in self
            .words
            .iter()
            .filter(|word| word.starts_with(&query))
            .take(MAX_EDGES)
            .enumerate()
        {
            let exact = word.len() == query.len();
            let cost = if exact {
                0.05 + rank as f32 * 0.01
            } else {
                0.35 + rank as f32 * 0.04 + (word.len() - query.len()) as f32 * 0.03
            };
            edges.push(LatticeEdge::new(
                start,
                input.len(),
                MODULE_ID,
                LanguageId::EN,
                Self::apply_case(suffix, word),
                cost,
                Completion::Complete,
            ));
        }

        edges.push(LatticeEdge::new(
            start,
            input.len(),
            MODULE_ID,
            LanguageId::EN,
            suffix,
            1.2 + suffix.len() as f32 * 0.08,
            Completion::LiteralFallback,
        ));

        edges
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use miuni_core::ContentPurpose;

    fn analyze(input: &str) -> Vec<LatticeEdge> {
        let module = EnglishModule::default();
        let ctx = ModuleContext {
            surrounding_text: "",
            content_purpose: ContentPurpose::Normal,
        };
        module.analyze(input, 0, &ctx)
    }

    #[test]
    fn exact_word_is_first() {
        let edges = analyze("rust");
        assert_eq!(edges[0].surface, "rust");
        assert_eq!(edges[0].completion, Completion::Complete);
    }

    #[test]
    fn prefix_generates_completions() {
        let edges = analyze("hel");
        assert!(edges.iter().any(|edge| edge.surface == "hello"));
        assert!(edges.iter().any(|edge| edge.surface == "help"));
    }

    #[test]
    fn unknown_input_has_literal_fallback() {
        let edges = analyze("qzxqzx");
        assert_eq!(edges.len(), 1);
        assert_eq!(edges[0].surface, "qzxqzx");
        assert_eq!(edges[0].completion, Completion::LiteralFallback);
    }

    #[test]
    fn preserves_case_style() {
        let edges = analyze("Rust");
        assert_eq!(edges[0].surface, "Rust");
    }
}

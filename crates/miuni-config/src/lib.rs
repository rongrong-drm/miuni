//! Single source of truth for every user-settable Miuni option.
//!
//! Three things live here and must stay in sync:
//!
//! 1. [`Config`] — typed defaults, used by the runtime.
//! 2. [`option_specs`] — annotated metadata for every field: path, type,
//!    range, default, description and whether the runtime already honours it.
//! 3. [`schema_json`] / [`schema_markdown`] — machine- and human-readable
//!    exports of that metadata, for a future config file and settings UI.
//!
//! Every option is addressed by a dotted path such as `slots.shift_tap`, which
//! is also the key a config file or UI should use.

use std::fmt;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use miuni_core::{
    Assembly, LanguageId, LanguageSlot, MAX_ASSEMBLY_SLOTS, ShiftTapMode, SlotTrigger,
};

pub const SCHEMA_VERSION: u32 = 6;
pub const PROFILE_COUNT: usize = 3;
pub const PROFILE_KINDS: &[&str] = &["1+1", "1+1+1", "2+1", "mixed"];

/// Runtime configuration. Defaults match the behaviour of the current daemon.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Config {
    pub slots: SlotsConfig,
    pub profiles: ProfilesConfig,
    pub modes: ModesConfig,
    pub anti_mistouch: AntiMistouchConfig,
    pub composition: CompositionConfig,
    pub candidates: CandidatesConfig,
    pub popup: PopupConfig,
    pub zh: ZhConfig,
    pub ja: JaConfig,
    pub user_dict: UserDictConfig,
    pub reload: ReloadConfig,
    pub debug: DebugConfig,
}

/// The four composition shapes available to each of the three input modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileKind {
    /// Two languages mixed in one composition (`1+1`).
    Pair,
    /// Three independent single-language slots, switched by `slots.bindings`.
    Slots,
    /// First two languages mixed, third single, switched by `slots.bindings`.
    PairPlusOne,
    /// Weighted 1..=3 languages mixed in one composition.
    Mixed,
}

impl ProfileKind {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "1+1" | "pair" => Some(Self::Pair),
            "1+1+1" | "slots" => Some(Self::Slots),
            "2+1" => Some(Self::PairPlusOne),
            "mixed" | "3" | "3-mixed" => Some(Self::Mixed),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pair => "1+1",
            Self::Slots => "1+1+1",
            Self::PairPlusOne => "2+1",
            Self::Mixed => "mixed",
        }
    }
}

/// One customizable input mode.
#[derive(Clone, Debug, PartialEq)]
pub struct ProfileConfig {
    /// One of [`PROFILE_KINDS`].
    pub kind: String,
    /// Languages in order, each `language[:weight]`.
    pub languages: Vec<String>,
}

/// Three input modes switched by `ctrl+space` (configurable via `bindings`).
#[derive(Clone, Debug, PartialEq)]
pub struct ProfilesConfig {
    /// Binding specs such as `ctrl+space=cycle`.
    pub bindings: Vec<String>,
    pub profiles: [ProfileConfig; PROFILE_COUNT],
}

/// Optional input modes entered by a configurable key.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModesConfig {
    pub u: UModeConfig,
    pub v: VModeConfig,
}

/// U mode: Unicode code point input, e.g. `U+4E00` -> 一.
#[derive(Clone, Debug, PartialEq)]
pub struct UModeConfig {
    pub enabled: bool,
    /// `enter+u`, `ctrl+u`, `alt+u`, or a bare `u`.
    pub trigger: String,
    /// Accept only CJK unified ideographs, not arbitrary Unicode characters.
    pub cjk_only: bool,
}

/// V mode: numeric, date, time and symbol conversion.
#[derive(Clone, Debug, PartialEq)]
pub struct VModeConfig {
    pub enabled: bool,
    /// `enter+v`, `ctrl+v`, `alt+v`, or a bare `v`.
    pub trigger: String,
    /// Single digits 1-9 show symbol groups.
    pub symbols: bool,
}

/// Accidental-touch protection.
#[derive(Clone, Debug, PartialEq)]
pub struct AntiMistouchConfig {
    /// Ignore auto-repeat for alphabetic and digit keys while enabled.
    pub enabled: bool,
}

/// Personal dictionary settings.
#[derive(Clone, Debug, PartialEq)]
pub struct UserDictConfig {
    pub enabled: bool,
    /// Root directory. Empty means `$XDG_DATA_HOME/miuni/dicts`.
    pub dir: String,
    /// Dictionary used by "delete" / "move to first" in the candidate menu.
    pub default: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReloadConfig {
    /// Re-read config and dictionaries on the next key press or activation.
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SlotsConfig {
    /// Binding specs for switching slots inside 1+1+1 and 2+1 modes.
    pub bindings: Vec<String>,
    /// How a lone Shift press is handled at the protocol level.
    pub shift_tap: ShiftTapMode,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CompositionConfig {
    /// Maximum number of candidates produced by the lattice decoder.
    pub max_candidates: usize,
    /// Strength of the per-language weight prior.
    pub language_weight: f32,
    /// Cost of switching language inside one composition.
    pub switch_penalty: f32,
    /// Extra cost for an unfinished trailing span.
    pub partial_penalty: f32,
    /// Strength of the learned per-byte language prior.
    pub prior_weight: f32,
    /// Strength of span-level syllable/dictionary evidence.
    pub span_evidence_weight: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CandidatesConfig {
    /// Candidates shown per page.
    pub page_size: usize,
    /// Chinese/fallback CJK font path. Empty means the installed MiSans Medium,
    /// with missing glyphs falling back to installed Lorchin Sans P0/P2.
    pub font: String,
    /// Japanese font path. Empty means the installed Noto Sans CJK JP face, with
    /// missing glyphs falling back to installed Lorchin Sans P0/P2.
    pub japanese_font: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PopupConfig {
    /// `auto` follows the desktop colour scheme, `light`/`dark` force it.
    pub theme: String,
    /// Advance width of one bitmap glyph column, in pixels.
    pub char_width: i32,
    /// Row height, in pixels.
    pub line_height: i32,
    /// Maximum popup width, in pixels.
    pub max_width: i32,
    /// Inner padding, in pixels.
    pub padding: i32,
    /// Corner radius of the Material 3 panel, in pixels.
    pub corner_radius: i32,
    /// Panel colour override, 0xAARRGGBB; 0 follows the theme.
    pub background: u32,
    /// Border colour override, 0xAARRGGBB; 0 follows the theme.
    pub border: u32,
    /// Selected-row colour override, 0xAARRGGBB; 0 follows the theme.
    pub selected: u32,
    /// Text colour override, 0xAARRGGBB; 0 follows the theme.
    pub text: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DebugConfig {
    /// Print key, candidate and commit diagnostics to stderr.
    pub verbose: bool,
    /// Insert a sample composition on activation, for protocol testing.
    pub demo: bool,
}

/// Chinese schemes and their settings.
#[derive(Clone, Debug, PartialEq)]
pub struct ZhConfig {
    /// Enabled schemes: `pinyin`, `wubi`, or both.
    pub schemes: Vec<String>,
    /// Convert Chinese candidate surfaces to Traditional Chinese.
    pub traditional: bool,
    pub pinyin: PinyinConfig,
    pub wubi: WubiConfig,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PinyinConfig {
    /// Decode two keys per syllable instead of full pinyin.
    pub double_pinyin: bool,
    /// Double-pinyin layout id; currently only `ziranma`.
    pub double_pinyin_scheme: String,
    /// Optional extra TSV dictionary merged over the installed MIT + Wanxiang one.
    pub dictionary: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WubiConfig {
    /// Wubi generation id; currently only `98`.
    pub version: String,
    /// Path to a TSV code table. Empty uses the installed Shuishan Wubi 98
    /// dictionary; non-empty replaces it.
    pub table: String,
}

/// Japanese romaji settings.
#[derive(Clone, Debug, PartialEq)]
pub struct JaConfig {
    /// `hepburn`, `kunrei` or `nihon`. Input accepts all spellings regardless.
    pub romaji_standard: String,
    /// Upper case (Shift or Caps Lock) produces full-width katakana.
    pub katakana_on_shift: bool,
    /// Convert kanji candidate surfaces to kyūjitai (旧字体).
    pub kyujitai: bool,
    /// Optional Mozc-imported TSV: kana reading -> surface. Empty uses the
    /// installed full Mozc dictionary.
    pub dictionary: String,
}

impl Default for SlotsConfig {
    fn default() -> Self {
        Self {
            bindings: vec!["shift-tap=cycle".to_owned()],
            shift_tap: ShiftTapMode::default(),
        }
    }
}

impl Default for ProfilesConfig {
    fn default() -> Self {
        Self {
            bindings: vec!["ctrl+space=cycle".to_owned()],
            profiles: [
                ProfileConfig {
                    kind: "1+1+1".to_owned(),
                    languages: vec![
                        "zh:1.0".to_owned(),
                        "ja:0.8".to_owned(),
                        "en:1.2".to_owned(),
                    ],
                },
                ProfileConfig {
                    kind: "2+1".to_owned(),
                    languages: vec![
                        "zh:1.0".to_owned(),
                        "en:1.2".to_owned(),
                        "ja:0.8".to_owned(),
                    ],
                },
                ProfileConfig {
                    kind: "mixed".to_owned(),
                    languages: vec![
                        "zh:1.0".to_owned(),
                        "ja:0.8".to_owned(),
                        "en:1.2".to_owned(),
                    ],
                },
            ],
        }
    }
}

impl Default for CompositionConfig {
    fn default() -> Self {
        Self {
            max_candidates: 256,
            language_weight: 1.0,
            switch_penalty: 0.15,
            partial_penalty: 0.75,
            prior_weight: 1.0,
            span_evidence_weight: 1.0,
        }
    }
}

impl Default for CandidatesConfig {
    fn default() -> Self {
        Self {
            page_size: 5,
            font: String::new(),
            japanese_font: String::new(),
        }
    }
}

impl Default for PopupConfig {
    fn default() -> Self {
        Self {
            theme: "auto".to_owned(),
            char_width: 12,
            line_height: 22,
            max_width: 640,
            padding: 8,
            corner_radius: 16,
            background: 0,
            border: 0,
            selected: 0,
            text: 0,
        }
    }
}

impl Default for ZhConfig {
    fn default() -> Self {
        Self {
            schemes: vec!["pinyin".to_owned()],
            traditional: false,
            pinyin: PinyinConfig::default(),
            wubi: WubiConfig::default(),
        }
    }
}

impl Default for UModeConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            trigger: "enter+u".to_owned(),
            cjk_only: true,
        }
    }
}

impl Default for VModeConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            trigger: "enter+v".to_owned(),
            symbols: true,
        }
    }
}

impl Default for AntiMistouchConfig {
    fn default() -> Self {
        Self { enabled: true }
    }
}

impl Default for UserDictConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            dir: String::new(),
            default: "personal".to_owned(),
        }
    }
}

impl Default for ReloadConfig {
    fn default() -> Self {
        Self { enabled: true }
    }
}

impl Default for PinyinConfig {
    fn default() -> Self {
        Self {
            double_pinyin: false,
            double_pinyin_scheme: "ziranma".to_owned(),
            dictionary: String::new(),
        }
    }
}

impl Default for WubiConfig {
    fn default() -> Self {
        Self {
            version: "98".to_owned(),
            table: String::new(),
        }
    }
}

impl Default for JaConfig {
    fn default() -> Self {
        Self {
            romaji_standard: "hepburn".to_owned(),
            katakana_on_shift: true,
            kyujitai: false,
            dictionary: String::new(),
        }
    }
}

/// A problem found while validating a configuration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    pub path: &'static str,
    pub message: String,
}

fn parse_language_slots(specs: &[String], context: &str) -> Result<Vec<LanguageSlot>, String> {
    let mut slots: Vec<LanguageSlot> = Vec::new();
    for spec in specs {
        let spec = spec.trim();
        if spec.is_empty() {
            continue;
        }
        let (name, weight) = match spec.split_once(':') {
            Some((name, weight)) => {
                let weight = weight
                    .trim()
                    .parse::<f32>()
                    .map_err(|_| format!("invalid weight in {spec:?}"))?;
                (name.trim(), weight)
            }
            None => (spec, 1.0),
        };
        if !(weight.is_finite() && weight > 0.0) {
            return Err(format!("weight must be finite and positive in {spec:?}"));
        }
        let language =
            language_id(name).ok_or_else(|| format!("unknown language {name:?} in {context}"))?;
        slots.push(LanguageSlot::new(language, weight));
    }
    if slots.is_empty() {
        return Err(format!("{context} needs at least one language"));
    }
    if slots.len() > MAX_ASSEMBLY_SLOTS {
        return Err(format!(
            "{context} has {} languages; at most {MAX_ASSEMBLY_SLOTS} are supported",
            slots.len()
        ));
    }
    Ok(slots)
}

fn ensure_distinct(slots: &[LanguageSlot], context: &str) -> Result<(), String> {
    for (index, slot) in slots.iter().enumerate() {
        if slots[..index]
            .iter()
            .any(|other| other.language == slot.language)
        {
            return Err(format!("duplicate language {} in {context}", slot.language));
        }
    }
    Ok(())
}

impl Config {
    pub fn profile_kind(&self, index: usize) -> Result<ProfileKind, String> {
        let profile = self
            .profiles
            .profiles
            .get(index)
            .ok_or_else(|| format!("invalid mode index {index}"))?;
        ProfileKind::parse(&profile.kind)
            .ok_or_else(|| format!("unknown mode kind {:?}", profile.kind))
    }

    /// Parse and shape-check one mode's `language[:weight]` list.
    pub fn profile_slots(&self, index: usize) -> Result<Vec<LanguageSlot>, String> {
        let profile = self
            .profiles
            .profiles
            .get(index)
            .ok_or_else(|| format!("invalid mode index {index}"))?;
        let kind = self.profile_kind(index)?;
        let context = format!("profiles.{}.languages", index + 1);
        let slots = parse_language_slots(&profile.languages, &context)?;
        match kind {
            ProfileKind::Pair => {
                if slots.len() != 2 {
                    return Err(format!(
                        "1+1 mode needs exactly 2 languages, got {}",
                        slots.len()
                    ));
                }
                ensure_distinct(&slots, &context)?;
            }
            ProfileKind::Slots => {
                if slots.len() != 3 {
                    return Err(format!(
                        "1+1+1 mode needs exactly 3 languages, got {}",
                        slots.len()
                    ));
                }
            }
            ProfileKind::PairPlusOne => {
                if slots.len() != 3 {
                    return Err(format!(
                        "2+1 mode needs exactly 3 languages, got {}",
                        slots.len()
                    ));
                }
                ensure_distinct(&slots[..2], &context)?;
            }
            ProfileKind::Mixed => {
                if slots.len() > MAX_ASSEMBLY_SLOTS {
                    return Err(format!(
                        "mixed mode has {} languages; at most {MAX_ASSEMBLY_SLOTS} are supported",
                        slots.len()
                    ));
                }
                ensure_distinct(&slots, &context)?;
            }
        }
        Ok(slots)
    }

    /// Languages available to one mode (all of them, for module loading).
    pub fn profile_languages(&self, index: usize) -> Result<Vec<LanguageId>, String> {
        Ok(self
            .profile_slots(index)?
            .into_iter()
            .map(|slot| slot.language)
            .collect())
    }

    /// Assembly for one mode. For 1+1+1 `internal_active` is the active slot
    /// (0..2); for 2+1 it is 0 for the mixed pair and 1 for the single language.
    pub fn profile_assembly(
        &self,
        index: usize,
        internal_active: usize,
    ) -> Result<Assembly, String> {
        let kind = self.profile_kind(index)?;
        let slots = self.profile_slots(index)?;
        match kind {
            ProfileKind::Pair => Assembly::try_new(slots).map_err(|error| error.to_string()),
            ProfileKind::Slots => {
                let slot = slots
                    .get(internal_active.min(slots.len() - 1))
                    .ok_or_else(|| format!("mode {} has no slot {internal_active}", index + 1))?;
                Ok(Assembly::single(slot.language))
            }
            ProfileKind::PairPlusOne => {
                if internal_active == 0 {
                    Assembly::try_new(slots[..2].to_vec()).map_err(|error| error.to_string())
                } else {
                    Ok(Assembly::single(slots[2].language))
                }
            }
            ProfileKind::Mixed => Assembly::try_new(slots).map_err(|error| error.to_string()),
        }
    }

    /// Validate ranges and enum values. Unknown languages are warnings only,
    /// because a language module may be installed later.
    pub fn validate(&self) -> Vec<Issue> {
        let mut issues = Vec::new();

        for (index, (kind_path, languages_path)) in [
            ("profiles.1.kind", "profiles.1.languages"),
            ("profiles.2.kind", "profiles.2.languages"),
            ("profiles.3.kind", "profiles.3.languages"),
        ]
        .into_iter()
        .enumerate()
        {
            if let Err(message) = self.profile_kind(index) {
                issues.push(Issue {
                    path: kind_path,
                    message,
                });
            } else if let Err(message) = self.profile_slots(index) {
                issues.push(Issue {
                    path: languages_path,
                    message,
                });
            }
        }

        if self.profiles.bindings.is_empty() {
            issues.push(Issue {
                path: "profiles.bindings",
                message: "no mode switch binding configured".to_owned(),
            });
        } else if let Err(error) = miuni_core::SlotBindings::parse(&self.profiles.bindings) {
            issues.push(Issue {
                path: "profiles.bindings",
                message: error.to_string(),
            });
        }

        if self.slots.bindings.is_empty() {
            issues.push(Issue {
                path: "slots.bindings",
                message: "no switch binding configured".to_owned(),
            });
        } else if let Err(error) = miuni_core::SlotBindings::parse(&self.slots.bindings) {
            issues.push(Issue {
                path: "slots.bindings",
                message: error.to_string(),
            });
        }

        if !(1..=1024).contains(&self.composition.max_candidates) {
            issues.push(Issue {
                path: "composition.max_candidates",
                message: "must be between 1 and 1024".to_owned(),
            });
        }
        for (path, value) in [
            (
                "composition.language_weight",
                self.composition.language_weight,
            ),
            (
                "composition.switch_penalty",
                self.composition.switch_penalty,
            ),
            (
                "composition.partial_penalty",
                self.composition.partial_penalty,
            ),
            ("composition.prior_weight", self.composition.prior_weight),
            (
                "composition.span_evidence_weight",
                self.composition.span_evidence_weight,
            ),
        ] {
            if !(value.is_finite() && (0.0..=10.0).contains(&value)) {
                issues.push(Issue {
                    path,
                    message: "must be a finite value between 0 and 10".to_owned(),
                });
            }
        }

        if !(1..=10).contains(&self.candidates.page_size) {
            issues.push(Issue {
                path: "candidates.page_size",
                message: "must be between 1 and 10".to_owned(),
            });
        }

        if !(6..=32).contains(&self.popup.char_width) {
            issues.push(Issue {
                path: "popup.char_width",
                message: "must be between 6 and 32".to_owned(),
            });
        }
        if !(12..=64).contains(&self.popup.line_height) {
            issues.push(Issue {
                path: "popup.line_height",
                message: "must be between 12 and 64".to_owned(),
            });
        }
        if !(120..=2048).contains(&self.popup.max_width) {
            issues.push(Issue {
                path: "popup.max_width",
                message: "must be between 120 and 2048".to_owned(),
            });
        }
        if !(0..=32).contains(&self.popup.padding) {
            issues.push(Issue {
                path: "popup.padding",
                message: "must be between 0 and 32".to_owned(),
            });
        }
        if !(0..=32).contains(&self.popup.corner_radius) {
            issues.push(Issue {
                path: "popup.corner_radius",
                message: "must be between 0 and 32".to_owned(),
            });
        }
        if !POPUP_THEMES.contains(&self.popup.theme.as_str()) {
            issues.push(Issue {
                path: "popup.theme",
                message: "expected auto, light or dark".to_owned(),
            });
        }

        if self.user_dict.enabled && self.user_dict.default.trim().is_empty() {
            issues.push(Issue {
                path: "user_dict.default",
                message: "default personal dictionary name is empty".to_owned(),
            });
        }
        if self.modes.u.enabled {
            validate_mode_trigger("modes.u.trigger", &self.modes.u.trigger, &mut issues);
        }
        if self.modes.v.enabled {
            validate_mode_trigger("modes.v.trigger", &self.modes.v.trigger, &mut issues);
        }
        if self.modes.u.enabled
            && self.modes.v.enabled
            && self.modes.u.trigger.trim() == self.modes.v.trigger.trim()
        {
            issues.push(Issue {
                path: "modes.v.trigger",
                message: "U and V modes cannot use the same trigger".to_owned(),
            });
        }

        if self.zh.schemes.is_empty() {
            issues.push(Issue {
                path: "zh.schemes",
                message: "at least one Chinese scheme is required".to_owned(),
            });
        }
        for scheme in &self.zh.schemes {
            if !ZH_SCHEMES.contains(&scheme.as_str()) {
                issues.push(Issue {
                    path: "zh.schemes",
                    message: format!("unknown Chinese scheme {scheme:?}; expected pinyin or wubi"),
                });
            }
        }
        if !DOUBLE_PINYIN_SCHEMES.contains(&self.zh.pinyin.double_pinyin_scheme.as_str()) {
            issues.push(Issue {
                path: "zh.pinyin.double_pinyin_scheme",
                message: format!(
                    "unknown double-pinyin scheme {:?}; expected ziranma",
                    self.zh.pinyin.double_pinyin_scheme
                ),
            });
        }
        if !WUBI_VERSIONS.contains(&self.zh.wubi.version.as_str()) {
            issues.push(Issue {
                path: "zh.wubi.version",
                message: format!(
                    "unknown wubi version {:?}; expected 98",
                    self.zh.wubi.version
                ),
            });
        }
        if !ROMAJI_STANDARDS.contains(&self.ja.romaji_standard.as_str()) {
            issues.push(Issue {
                path: "ja.romaji.standard",
                message: format!(
                    "unknown romaji standard {:?}; expected hepburn, kunrei or nihon",
                    self.ja.romaji_standard
                ),
            });
        }

        issues
    }

    /// Effective configuration as JSON, for `--print-config` and UI previews.
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        out.push_str("{\n");
        out.push_str("  \"schema_version\": ");
        let _ = writeln!(out, "{SCHEMA_VERSION},");
        out.push_str("  \"slots\": {\n");
        out.push_str("    \"bindings\": ");
        out.push_str(&json_string_array(&self.slots.bindings));
        let _ = writeln!(
            out,
            ",\n    \"shift_tap\": \"{}\"\n  }},",
            shift_tap_name(self.slots.shift_tap)
        );
        out.push_str("  \"profiles\": {\n    \"bindings\": ");
        out.push_str(&json_string_array(&self.profiles.bindings));
        out.push_str(",\n    \"profiles\": [\n");
        for (index, profile) in self.profiles.profiles.iter().enumerate() {
            out.push_str("      {\n");
            let _ = writeln!(out, "        \"kind\": \"{}\",", json_escape(&profile.kind));
            let _ = writeln!(
                out,
                "        \"languages\": {}\n      }}{}",
                json_string_array(&profile.languages),
                if index + 1 < PROFILE_COUNT { "," } else { "" }
            );
        }
        out.push_str("    ]\n  },\n");
        let _ = writeln!(
            out,
            "  \"modes\": {{\n    \"u\": {{\n      \"enabled\": {},\n      \"trigger\": \"{}\",\n      \"cjk_only\": {}\n    }},\n    \"v\": {{\n      \"enabled\": {},\n      \"trigger\": \"{}\",\n      \"symbols\": {}\n    }}\n  }},",
            self.modes.u.enabled,
            json_escape(&self.modes.u.trigger),
            self.modes.u.cjk_only,
            self.modes.v.enabled,
            json_escape(&self.modes.v.trigger),
            self.modes.v.symbols
        );
        let _ = writeln!(
            out,
            "  \"anti_mistouch\": {{\n    \"enabled\": {}\n  }},",
            self.anti_mistouch.enabled
        );
        let _ = writeln!(
            out,
            "  \"composition\": {{\n    \"max_candidates\": {},\n    \"language_weight\": {},\n    \"switch_penalty\": {},\n    \"partial_penalty\": {},\n    \"prior_weight\": {},\n    \"span_evidence_weight\": {}\n  }},",
            self.composition.max_candidates,
            self.composition.language_weight,
            self.composition.switch_penalty,
            self.composition.partial_penalty,
            self.composition.prior_weight,
            self.composition.span_evidence_weight
        );
        let _ = writeln!(
            out,
            "  \"candidates\": {{\n    \"page_size\": {},\n    \"font\": \"{}\",\n    \"japanese_font\": \"{}\"\n  }},",
            self.candidates.page_size,
            json_escape(&self.candidates.font),
            json_escape(&self.candidates.japanese_font)
        );
        let _ = writeln!(
            out,
            "  \"popup\": {{\n    \"theme\": \"{}\",\n    \"char_width\": {},\n    \"line_height\": {},\n    \"max_width\": {},\n    \"padding\": {},\n    \"corner_radius\": {},\n    \"background\": \"0x{:08x}\",\n    \"border\": \"0x{:08x}\",\n    \"selected\": \"0x{:08x}\",\n    \"text\": \"0x{:08x}\"\n  }},",
            json_escape(&self.popup.theme),
            self.popup.char_width,
            self.popup.line_height,
            self.popup.max_width,
            self.popup.padding,
            self.popup.corner_radius,
            self.popup.background,
            self.popup.border,
            self.popup.selected,
            self.popup.text
        );
        let _ = writeln!(
            out,
            "  \"zh\": {{\n    \"schemes\": {},\n    \"traditional\": {},\n    \"pinyin\": {{\n      \"double_pinyin\": {},\n      \"double_pinyin_scheme\": \"{}\",\n      \"dictionary\": \"{}\"\n    }},\n    \"wubi\": {{\n      \"version\": \"{}\",\n      \"table\": \"{}\"\n    }}\n  }},",
            json_string_array(&self.zh.schemes),
            self.zh.traditional,
            self.zh.pinyin.double_pinyin,
            json_escape(&self.zh.pinyin.double_pinyin_scheme),
            json_escape(&self.zh.pinyin.dictionary),
            json_escape(&self.zh.wubi.version),
            json_escape(&self.zh.wubi.table)
        );
        let _ = writeln!(
            out,
            "  \"ja\": {{\n    \"romaji\": {{\n      \"standard\": \"{}\"\n    }},\n    \"katakana_on_shift\": {},\n    \"kyujitai\": {},\n    \"dictionary\": \"{}\"\n  }},",
            json_escape(&self.ja.romaji_standard),
            self.ja.katakana_on_shift,
            self.ja.kyujitai,
            json_escape(&self.ja.dictionary)
        );
        let _ = writeln!(
            out,
            "  \"user_dict\": {{\n    \"enabled\": {},\n    \"dir\": \"{}\",\n    \"default\": \"{}\"\n  }},",
            self.user_dict.enabled,
            json_escape(&self.user_dict.dir),
            json_escape(&self.user_dict.default)
        );
        let _ = writeln!(
            out,
            "  \"reload\": {{\n    \"enabled\": {}\n  }},",
            self.reload.enabled
        );
        let _ = writeln!(
            out,
            "  \"debug\": {{\n    \"verbose\": {},\n    \"demo\": {}\n  }}\n}}",
            self.debug.verbose, self.debug.demo
        );
        out
    }

    /// Serialize the effective configuration as a complete TOML document.
    ///
    /// Every option is written explicitly, so the result is a valid standalone
    /// config file that round-trips through [`Config::from_toml`]. Comments in
    /// an existing file are not preserved; the settings UI writes this document
    /// when the user saves.
    pub fn to_toml(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "# Miuni configuration (schema v{SCHEMA_VERSION})");
        let _ = writeln!(out, "schema_version = {SCHEMA_VERSION}\n");

        let _ = writeln!(out, "[slots]");
        let _ = writeln!(
            out,
            "bindings = {}",
            toml_string_array(&self.slots.bindings)
        );
        let _ = writeln!(
            out,
            "shift_tap = \"{}\"\n",
            shift_tap_name(self.slots.shift_tap)
        );

        let _ = writeln!(out, "[profiles]");
        let _ = writeln!(
            out,
            "bindings = {}\n",
            toml_string_array(&self.profiles.bindings)
        );
        for (index, profile) in self.profiles.profiles.iter().enumerate() {
            let _ = writeln!(out, "[profiles.{}]", index + 1);
            let _ = writeln!(out, "kind = \"{}\"", toml_escape(&profile.kind));
            let _ = writeln!(
                out,
                "languages = {}\n",
                toml_string_array(&profile.languages)
            );
        }

        let _ = writeln!(out, "[modes.u]");
        let _ = writeln!(out, "enabled = {}", self.modes.u.enabled);
        let _ = writeln!(out, "trigger = \"{}\"", toml_escape(&self.modes.u.trigger));
        let _ = writeln!(out, "cjk_only = {}\n", self.modes.u.cjk_only);

        let _ = writeln!(out, "[modes.v]");
        let _ = writeln!(out, "enabled = {}", self.modes.v.enabled);
        let _ = writeln!(out, "trigger = \"{}\"", toml_escape(&self.modes.v.trigger));
        let _ = writeln!(out, "symbols = {}\n", self.modes.v.symbols);

        let _ = writeln!(out, "[anti_mistouch]");
        let _ = writeln!(out, "enabled = {}\n", self.anti_mistouch.enabled);

        let _ = writeln!(out, "[reload]");
        let _ = writeln!(out, "enabled = {}\n", self.reload.enabled);

        let _ = writeln!(out, "[composition]");
        let _ = writeln!(out, "max_candidates = {}", self.composition.max_candidates);
        for (key, value) in [
            ("language_weight", self.composition.language_weight),
            ("switch_penalty", self.composition.switch_penalty),
            ("partial_penalty", self.composition.partial_penalty),
            ("prior_weight", self.composition.prior_weight),
            (
                "span_evidence_weight",
                self.composition.span_evidence_weight,
            ),
        ] {
            let _ = writeln!(out, "{key} = {}", toml_float(value));
        }
        out.push('\n');

        let _ = writeln!(out, "[candidates]");
        let _ = writeln!(out, "page_size = {}", self.candidates.page_size);
        let _ = writeln!(out, "font = \"{}\"", toml_escape(&self.candidates.font));
        let _ = writeln!(
            out,
            "japanese_font = \"{}\"\n",
            toml_escape(&self.candidates.japanese_font)
        );

        let _ = writeln!(out, "[popup]");
        let _ = writeln!(out, "theme = \"{}\"", toml_escape(&self.popup.theme));
        let _ = writeln!(out, "char_width = {}", self.popup.char_width);
        let _ = writeln!(out, "line_height = {}", self.popup.line_height);
        let _ = writeln!(out, "max_width = {}", self.popup.max_width);
        let _ = writeln!(out, "padding = {}", self.popup.padding);
        let _ = writeln!(out, "corner_radius = {}", self.popup.corner_radius);
        let _ = writeln!(
            out,
            "# Colour overrides; 0x00000000 follows the Material 3 theme."
        );
        for (key, value) in [
            ("background", self.popup.background),
            ("border", self.popup.border),
            ("selected", self.popup.selected),
            ("text", self.popup.text),
        ] {
            let _ = writeln!(out, "{key} = \"0x{value:08x}\"");
        }
        out.push('\n');

        let _ = writeln!(out, "[zh]");
        let _ = writeln!(out, "schemes = {}", toml_string_array(&self.zh.schemes));
        let _ = writeln!(out, "traditional = {}\n", self.zh.traditional);

        let _ = writeln!(out, "[zh.pinyin]");
        let _ = writeln!(out, "double_pinyin = {}", self.zh.pinyin.double_pinyin);
        let _ = writeln!(
            out,
            "double_pinyin_scheme = \"{}\"",
            toml_escape(&self.zh.pinyin.double_pinyin_scheme)
        );
        let _ = writeln!(
            out,
            "dictionary = \"{}\"\n",
            toml_escape(&self.zh.pinyin.dictionary)
        );

        let _ = writeln!(out, "[zh.wubi]");
        let _ = writeln!(out, "version = \"{}\"", toml_escape(&self.zh.wubi.version));
        let _ = writeln!(out, "table = \"{}\"\n", toml_escape(&self.zh.wubi.table));

        let _ = writeln!(out, "[ja]");
        let _ = writeln!(out, "katakana_on_shift = {}", self.ja.katakana_on_shift);
        let _ = writeln!(out, "kyujitai = {}", self.ja.kyujitai);
        let _ = writeln!(
            out,
            "dictionary = \"{}\"\n",
            toml_escape(&self.ja.dictionary)
        );

        let _ = writeln!(out, "[ja.romaji]");
        let _ = writeln!(
            out,
            "standard = \"{}\"\n",
            toml_escape(&self.ja.romaji_standard)
        );

        let _ = writeln!(out, "[user_dict]");
        let _ = writeln!(out, "enabled = {}", self.user_dict.enabled);
        let _ = writeln!(out, "dir = \"{}\"", toml_escape(&self.user_dict.dir));
        let _ = writeln!(
            out,
            "default = \"{}\"\n",
            toml_escape(&self.user_dict.default)
        );

        let _ = writeln!(out, "[debug]");
        let _ = writeln!(out, "verbose = {}", self.debug.verbose);
        let _ = writeln!(out, "demo = {}", self.debug.demo);

        out
    }
}

/// One problem in a config file: a bad value, a wrong type or an unknown key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigIssue {
    /// Dotted path such as `zh.pinyin.double_pinyin`.
    pub path: String,
    pub message: String,
}

impl fmt::Display for ConfigIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path, self.message)
    }
}

/// Failure to read or understand a config file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfigFileError {
    Io {
        path: PathBuf,
        message: String,
    },
    Parse {
        path: PathBuf,
        message: String,
    },
    Invalid {
        path: PathBuf,
        issues: Vec<ConfigIssue>,
    },
}

impl fmt::Display for ConfigFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, message } => {
                write!(f, "cannot read {}: {message}", path.display())
            }
            Self::Parse { path, message } => {
                write!(f, "cannot parse {}: {message}", path.display())
            }
            Self::Invalid { path, issues } => {
                write!(
                    f,
                    "{} has {} invalid option(s):",
                    path.display(),
                    issues.len()
                )?;
                for issue in issues {
                    write!(f, "\n  {issue}")?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for ConfigFileError {}

impl Config {
    /// Default config file: `$MIUNI_CONFIG`, else
    /// `$XDG_CONFIG_HOME/miuni/config.toml`, else
    /// `~/.config/miuni/config.toml`.
    pub fn default_config_path() -> Option<PathBuf> {
        if let Some(path) = std::env::var_os("MIUNI_CONFIG").filter(|path| !path.is_empty()) {
            return Some(PathBuf::from(path));
        }
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .filter(|path| !path.is_empty())
                    .map(|home| PathBuf::from(home).join(".config"))
            });
        base.map(|base| base.join("miuni").join("config.toml"))
    }

    /// Parse a TOML document over the built-in defaults.
    pub fn from_toml(text: &str) -> Result<Self, Vec<ConfigIssue>> {
        let mut config = Self::default();
        config.apply_toml(text)?;
        Ok(config)
    }

    /// Apply a TOML document to this config, keeping unspecified options.
    pub fn apply_toml(&mut self, text: &str) -> Result<(), Vec<ConfigIssue>> {
        let value: toml::Value = match text.parse() {
            Ok(value) => value,
            Err(error) => {
                return Err(vec![ConfigIssue {
                    path: "<file>".to_owned(),
                    message: error.to_string(),
                }]);
            }
        };
        self.apply_value_root(&value)
    }

    /// Read and parse a config file.
    pub fn load_file(path: impl AsRef<Path>) -> Result<Self, ConfigFileError> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path).map_err(|error| ConfigFileError::Io {
            path: path.to_path_buf(),
            message: error.to_string(),
        })?;
        let value: toml::Value =
            text.parse::<toml::Value>()
                .map_err(|error| ConfigFileError::Parse {
                    path: path.to_path_buf(),
                    message: error.to_string(),
                })?;

        let mut config = Self::default();
        let issues = config.apply_value_root(&value).err().unwrap_or_default();
        if issues.is_empty() {
            Ok(config)
        } else {
            Err(ConfigFileError::Invalid {
                path: path.to_path_buf(),
                issues,
            })
        }
    }

    fn apply_value_root(&mut self, value: &toml::Value) -> Result<(), Vec<ConfigIssue>> {
        let Some(table) = value.as_table() else {
            return Err(vec![ConfigIssue {
                path: "<file>".to_owned(),
                message: "top level must be a table".to_owned(),
            }]);
        };
        let mut issues = Vec::new();
        self.apply_table("", table, &mut issues);
        if issues.is_empty() {
            for (index, (kind_path, languages_path)) in [
                ("profiles.1.kind", "profiles.1.languages"),
                ("profiles.2.kind", "profiles.2.languages"),
                ("profiles.3.kind", "profiles.3.languages"),
            ]
            .into_iter()
            .enumerate()
            {
                if let Err(message) = self.profile_kind(index) {
                    issues.push(ConfigIssue {
                        path: kind_path.to_owned(),
                        message,
                    });
                } else if let Err(message) = self.profile_slots(index) {
                    issues.push(ConfigIssue {
                        path: languages_path.to_owned(),
                        message,
                    });
                }
            }
            if self.profiles.bindings.is_empty() {
                issues.push(ConfigIssue {
                    path: "profiles.bindings".to_owned(),
                    message: "no mode switch binding configured".to_owned(),
                });
            } else if let Err(error) = miuni_core::SlotBindings::parse(&self.profiles.bindings) {
                issues.push(ConfigIssue {
                    path: "profiles.bindings".to_owned(),
                    message: error.to_string(),
                });
            }
        }
        if issues.is_empty() {
            for (path, enabled, spec) in [
                (
                    "modes.u.trigger",
                    self.modes.u.enabled,
                    self.modes.u.trigger.as_str(),
                ),
                (
                    "modes.v.trigger",
                    self.modes.v.enabled,
                    self.modes.v.trigger.as_str(),
                ),
            ] {
                if enabled {
                    if let Some(message) = mode_trigger_error(spec) {
                        issues.push(ConfigIssue {
                            path: path.to_owned(),
                            message,
                        });
                    }
                }
            }
            if self.modes.u.enabled
                && self.modes.v.enabled
                && self.modes.u.trigger.trim() == self.modes.v.trigger.trim()
            {
                issues.push(ConfigIssue {
                    path: "modes.v.trigger".to_owned(),
                    message: "U and V modes cannot use the same trigger".to_owned(),
                });
            }
        }
        if issues.is_empty() {
            Ok(())
        } else {
            Err(issues)
        }
    }

    fn apply_table(
        &mut self,
        prefix: &str,
        table: &toml::map::Map<String, toml::Value>,
        issues: &mut Vec<ConfigIssue>,
    ) {
        for (key, value) in table {
            let path = if prefix.is_empty() {
                key.clone()
            } else {
                format!("{prefix}.{key}")
            };
            if let toml::Value::Table(child) = value {
                if !is_known_section(&path) {
                    issues.push(ConfigIssue {
                        path,
                        message: "unknown section".to_owned(),
                    });
                } else {
                    self.apply_table(&path, child, issues);
                }
            } else {
                self.apply_value(&path, value, issues);
            }
        }
    }

    fn apply_value(&mut self, path: &str, value: &toml::Value, issues: &mut Vec<ConfigIssue>) {
        match path {
            "schema_version" => match value.as_integer() {
                Some(version) if version == SCHEMA_VERSION as i64 => {}
                Some(version) => push_issue(
                    issues,
                    path,
                    format!("schema version {version} is not supported; expected {SCHEMA_VERSION}"),
                ),
                None => push_issue(issues, path, "expected an integer"),
            },
            "profiles.bindings" => set_string_vec(&mut self.profiles.bindings, value, path, issues),
            "profiles.1.kind" => set_enum_string(
                &mut self.profiles.profiles[0].kind,
                value,
                PROFILE_KINDS,
                path,
                issues,
            ),
            "profiles.1.languages" => set_string_vec(
                &mut self.profiles.profiles[0].languages,
                value,
                path,
                issues,
            ),
            "profiles.2.kind" => set_enum_string(
                &mut self.profiles.profiles[1].kind,
                value,
                PROFILE_KINDS,
                path,
                issues,
            ),
            "profiles.2.languages" => set_string_vec(
                &mut self.profiles.profiles[1].languages,
                value,
                path,
                issues,
            ),
            "profiles.3.kind" => set_enum_string(
                &mut self.profiles.profiles[2].kind,
                value,
                PROFILE_KINDS,
                path,
                issues,
            ),
            "profiles.3.languages" => set_string_vec(
                &mut self.profiles.profiles[2].languages,
                value,
                path,
                issues,
            ),
            "user_dict.enabled" => set_bool(&mut self.user_dict.enabled, value, path, issues),
            "user_dict.dir" => set_string(&mut self.user_dict.dir, value, path, issues),
            "user_dict.default" => set_string(&mut self.user_dict.default, value, path, issues),
            "reload.enabled" => set_bool(&mut self.reload.enabled, value, path, issues),
            "modes.u.enabled" => set_bool(&mut self.modes.u.enabled, value, path, issues),
            "modes.u.trigger" => set_string(&mut self.modes.u.trigger, value, path, issues),
            "modes.u.cjk_only" => set_bool(&mut self.modes.u.cjk_only, value, path, issues),
            "modes.v.enabled" => set_bool(&mut self.modes.v.enabled, value, path, issues),
            "modes.v.trigger" => set_string(&mut self.modes.v.trigger, value, path, issues),
            "modes.v.symbols" => set_bool(&mut self.modes.v.symbols, value, path, issues),
            "anti_mistouch.enabled" => {
                set_bool(&mut self.anti_mistouch.enabled, value, path, issues)
            }
            "slots.bindings" => set_string_vec(&mut self.slots.bindings, value, path, issues),
            "slots.shift_tap" => match value.as_str().and_then(ShiftTapMode::parse) {
                Some(mode) => self.slots.shift_tap = mode,
                None => push_issue(issues, path, "expected forward or swallow"),
            },
            "composition.max_candidates" => {
                set_usize(&mut self.composition.max_candidates, value, path, issues)
            }
            "composition.language_weight" => {
                set_f32(&mut self.composition.language_weight, value, path, issues)
            }
            "composition.switch_penalty" => {
                set_f32(&mut self.composition.switch_penalty, value, path, issues)
            }
            "composition.partial_penalty" => {
                set_f32(&mut self.composition.partial_penalty, value, path, issues)
            }
            "composition.prior_weight" => {
                set_f32(&mut self.composition.prior_weight, value, path, issues)
            }
            "composition.span_evidence_weight" => set_f32(
                &mut self.composition.span_evidence_weight,
                value,
                path,
                issues,
            ),
            "candidates.page_size" => {
                set_usize(&mut self.candidates.page_size, value, path, issues)
            }
            "candidates.font" => set_string(&mut self.candidates.font, value, path, issues),
            "candidates.japanese_font" => {
                set_string(&mut self.candidates.japanese_font, value, path, issues)
            }
            "popup.theme" => {
                set_enum_string(&mut self.popup.theme, value, POPUP_THEMES, path, issues)
            }
            "popup.char_width" => set_i32(&mut self.popup.char_width, value, path, issues),
            "popup.line_height" => set_i32(&mut self.popup.line_height, value, path, issues),
            "popup.max_width" => set_i32(&mut self.popup.max_width, value, path, issues),
            "popup.padding" => set_i32(&mut self.popup.padding, value, path, issues),
            "popup.corner_radius" => set_i32(&mut self.popup.corner_radius, value, path, issues),
            "popup.background" => set_color(&mut self.popup.background, value, path, issues),
            "popup.border" => set_color(&mut self.popup.border, value, path, issues),
            "popup.selected" => set_color(&mut self.popup.selected, value, path, issues),
            "popup.text" => set_color(&mut self.popup.text, value, path, issues),
            "zh.schemes" => match to_enum_list(value, ZH_SCHEMES) {
                Ok(schemes) => self.zh.schemes = schemes,
                Err(message) => push_issue(issues, path, message),
            },
            "zh.traditional" => set_bool(&mut self.zh.traditional, value, path, issues),
            "zh.pinyin.double_pinyin" => {
                set_bool(&mut self.zh.pinyin.double_pinyin, value, path, issues)
            }
            "zh.pinyin.double_pinyin_scheme" => set_enum_string(
                &mut self.zh.pinyin.double_pinyin_scheme,
                value,
                DOUBLE_PINYIN_SCHEMES,
                path,
                issues,
            ),
            "zh.pinyin.dictionary" => {
                set_string(&mut self.zh.pinyin.dictionary, value, path, issues)
            }
            "zh.wubi.version" => set_enum_string(
                &mut self.zh.wubi.version,
                value,
                WUBI_VERSIONS,
                path,
                issues,
            ),
            "zh.wubi.table" => set_string(&mut self.zh.wubi.table, value, path, issues),
            "ja.romaji.standard" => set_enum_string(
                &mut self.ja.romaji_standard,
                value,
                ROMAJI_STANDARDS,
                path,
                issues,
            ),
            "ja.katakana_on_shift" => set_bool(&mut self.ja.katakana_on_shift, value, path, issues),
            "ja.kyujitai" => set_bool(&mut self.ja.kyujitai, value, path, issues),
            "ja.dictionary" => set_string(&mut self.ja.dictionary, value, path, issues),
            "debug.verbose" => set_bool(&mut self.debug.verbose, value, path, issues),
            "debug.demo" => set_bool(&mut self.debug.demo, value, path, issues),
            _ => push_issue(issues, path, "unknown option"),
        }
    }
}

fn is_known_section(path: &str) -> bool {
    let prefix = format!("{path}.");
    OPTION_SPECS
        .iter()
        .any(|spec| spec.path.starts_with(&prefix))
}

fn push_issue(issues: &mut Vec<ConfigIssue>, path: &str, message: impl Into<String>) {
    issues.push(ConfigIssue {
        path: path.to_owned(),
        message: message.into(),
    });
}

fn mode_trigger_error(spec: &str) -> Option<String> {
    match SlotTrigger::parse(spec) {
        Some(trigger) if trigger.is_chord() => None,
        Some(_) => Some("mode trigger must be a key or chord, not a modifier tap".to_owned()),
        None => Some(format!("invalid key or chord: {spec:?}")),
    }
}

fn validate_mode_trigger(path: &'static str, spec: &str, issues: &mut Vec<Issue>) {
    if let Some(message) = mode_trigger_error(spec) {
        issues.push(Issue { path, message });
    }
}

fn set_bool(target: &mut bool, value: &toml::Value, path: &str, issues: &mut Vec<ConfigIssue>) {
    match value.as_bool() {
        Some(value) => *target = value,
        None => push_issue(issues, path, "expected true or false"),
    }
}

fn set_string(target: &mut String, value: &toml::Value, path: &str, issues: &mut Vec<ConfigIssue>) {
    match value.as_str() {
        Some(value) => *target = value.to_owned(),
        None => push_issue(issues, path, "expected a string"),
    }
}

fn set_string_vec(
    target: &mut Vec<String>,
    value: &toml::Value,
    path: &str,
    issues: &mut Vec<ConfigIssue>,
) {
    match to_string_vec(value) {
        Ok(values) => *target = values,
        Err(message) => push_issue(issues, path, message),
    }
}

fn set_enum_string(
    target: &mut String,
    value: &toml::Value,
    allowed: &[&str],
    path: &str,
    issues: &mut Vec<ConfigIssue>,
) {
    match to_enum_string(value, allowed) {
        Ok(value) => *target = value,
        Err(message) => push_issue(issues, path, message),
    }
}

fn set_usize(target: &mut usize, value: &toml::Value, path: &str, issues: &mut Vec<ConfigIssue>) {
    match value.as_integer() {
        Some(value) if value >= 0 => *target = value as usize,
        _ => push_issue(issues, path, "expected a non-negative integer"),
    }
}

fn set_i32(target: &mut i32, value: &toml::Value, path: &str, issues: &mut Vec<ConfigIssue>) {
    match value.as_integer() {
        Some(value) if (i32::MIN as i64..=i32::MAX as i64).contains(&value) => {
            *target = value as i32;
        }
        _ => push_issue(issues, path, "expected a 32-bit integer"),
    }
}

fn set_f32(target: &mut f32, value: &toml::Value, path: &str, issues: &mut Vec<ConfigIssue>) {
    let number = value
        .as_float()
        .or_else(|| value.as_integer().map(|value| value as f64));
    match number {
        Some(value) => *target = value as f32,
        None => push_issue(issues, path, "expected a number"),
    }
}

fn set_color(target: &mut u32, value: &toml::Value, path: &str, issues: &mut Vec<ConfigIssue>) {
    match to_color(value) {
        Ok(value) => *target = value,
        Err(message) => push_issue(issues, path, message),
    }
}

fn to_string_vec(value: &toml::Value) -> Result<Vec<String>, String> {
    let Some(array) = value.as_array() else {
        return Err("expected an array of strings".to_owned());
    };
    array
        .iter()
        .map(|item| {
            item.as_str()
                .map(str::to_owned)
                .ok_or_else(|| "expected an array of strings".to_owned())
        })
        .collect()
}

fn to_enum_string(value: &toml::Value, allowed: &[&str]) -> Result<String, String> {
    let value = value
        .as_str()
        .ok_or_else(|| "expected a string".to_owned())?;
    if allowed.contains(&value) {
        Ok(value.to_owned())
    } else {
        Err(format!(
            "unknown value {value:?}; expected one of {}",
            allowed.join(", ")
        ))
    }
}

fn to_enum_list(value: &toml::Value, allowed: &[&str]) -> Result<Vec<String>, String> {
    let values = to_string_vec(value)?;
    if values.is_empty() {
        return Err("expected at least one value".to_owned());
    }
    for value in &values {
        if !allowed.contains(&value.as_str()) {
            return Err(format!(
                "unknown value {value:?}; expected one of {}",
                allowed.join(", ")
            ));
        }
    }
    Ok(values)
}

fn to_color(value: &toml::Value) -> Result<u32, String> {
    if let Some(integer) = value.as_integer() {
        return u32::try_from(integer)
            .map_err(|_| "expected a colour between 0x00000000 and 0xffffffff".to_owned());
    }
    let Some(text) = value.as_str() else {
        return Err("expected a colour string like 0xff20242c or an integer".to_owned());
    };
    let trimmed = text
        .trim()
        .strip_prefix("0x")
        .or_else(|| text.trim().strip_prefix("0X"))
        .or_else(|| text.trim().strip_prefix('#'))
        .unwrap_or(text.trim());
    let value = u32::from_str_radix(trimmed, 16)
        .map_err(|_| format!("invalid colour {text:?}; expected 0xAARRGGBB"))?;
    match trimmed.len() {
        6 => Ok(0xff00_0000 | value),
        8 => Ok(value),
        _ => Err(format!(
            "invalid colour {text:?}; expected 6 or 8 hex digits, or 0xAARRGGBB"
        )),
    }
}

pub const KNOWN_LANGUAGES: &[&str] = &["zh", "ja", "en", "ko"];

pub const POPUP_THEMES: &[&str] = &["auto", "light", "dark"];
pub const ZH_SCHEMES: &[&str] = &["pinyin", "wubi"];
pub const DOUBLE_PINYIN_SCHEMES: &[&str] = &["ziranma"];
pub const WUBI_VERSIONS: &[&str] = &["98"];
pub const ROMAJI_STANDARDS: &[&str] = &["hepburn", "kunrei", "nihon"];

/// Map a config language name to the fixed ids used by the engine.
pub fn language_id(name: &str) -> Option<LanguageId> {
    match name.trim().to_ascii_lowercase().as_str() {
        "zh" | "zh-cn" | "chs" => Some(LanguageId::ZH),
        "ja" | "jp" => Some(LanguageId::JA),
        "en" => Some(LanguageId::EN),
        "ko" | "kr" => Some(LanguageId("ko")),
        _ => None,
    }
}

/// Whether the runtime already reads an option, or it is defined for upcoming
/// work so the config file and UI can reserve space for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Active,
    Reserved,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OptionKind {
    Bool,
    Integer { min: i64, max: i64 },
    Float { min: f64, max: f64 },
    Enum { values: &'static [&'static str] },
    StringList,
    Text,
    Color,
}

impl OptionKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Bool => "bool",
            Self::Integer { .. } => "integer",
            Self::Float { .. } => "float",
            Self::Enum { .. } => "enum",
            Self::StringList => "string_list",
            Self::Text => "text",
            Self::Color => "color",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DefaultValue {
    Bool(bool),
    Integer(i64),
    Float(f64),
    Text(&'static str),
    List(&'static [&'static str]),
}

/// Annotated metadata for one option.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OptionSpec {
    /// Dotted key, e.g. `slots.shift_tap`.
    pub path: &'static str,
    pub section: &'static str,
    pub kind: OptionKind,
    pub default: DefaultValue,
    /// Short user-facing explanation. Chinese is the primary locale.
    pub description: &'static str,
    pub status: Status,
    /// Whether changing it requires restarting the daemon.
    pub restart_required: bool,
}

const SHIFT_TAP_VALUES: &[&str] = &["forward", "swallow"];

/// Every option the config file and settings UI should know about.
pub const OPTION_SPECS: &[OptionSpec] = &[
    OptionSpec {
        path: "profiles.bindings",
        section: "profiles",
        kind: OptionKind::StringList,
        default: DefaultValue::List(&["ctrl+space=cycle"]),
        description: "模式 1/2/3 切换按键，格式 trigger=action，默认 Ctrl+Space 循环切换",
        status: Status::Active,
        restart_required: false,
    },
    OptionSpec {
        path: "profiles.1.kind",
        section: "profiles",
        kind: OptionKind::Enum {
            values: PROFILE_KINDS,
        },
        default: DefaultValue::Text("1+1+1"),
        description: "模式 1 类型：1+1 双语言混合、1+1+1 三单语言槽位、2+1 双语言混合+单语言、mixed 三语言加权混合",
        status: Status::Active,
        restart_required: false,
    },
    OptionSpec {
        path: "profiles.1.languages",
        section: "profiles",
        kind: OptionKind::StringList,
        default: DefaultValue::List(&["zh:1.0", "ja:0.8", "en:1.2"]),
        description: "模式 1 的语言与权重（language[:weight]）",
        status: Status::Active,
        restart_required: false,
    },
    OptionSpec {
        path: "profiles.2.kind",
        section: "profiles",
        kind: OptionKind::Enum {
            values: PROFILE_KINDS,
        },
        default: DefaultValue::Text("2+1"),
        description: "模式 2 类型：1+1、1+1+1、2+1 或 mixed",
        status: Status::Active,
        restart_required: false,
    },
    OptionSpec {
        path: "profiles.2.languages",
        section: "profiles",
        kind: OptionKind::StringList,
        default: DefaultValue::List(&["zh:1.0", "en:1.2", "ja:0.8"]),
        description: "模式 2 的语言与权重（language[:weight]）",
        status: Status::Active,
        restart_required: false,
    },
    OptionSpec {
        path: "profiles.3.kind",
        section: "profiles",
        kind: OptionKind::Enum {
            values: PROFILE_KINDS,
        },
        default: DefaultValue::Text("mixed"),
        description: "模式 3 类型：1+1、1+1+1、2+1 或 mixed",
        status: Status::Active,
        restart_required: false,
    },
    OptionSpec {
        path: "profiles.3.languages",
        section: "profiles",
        kind: OptionKind::StringList,
        default: DefaultValue::List(&["zh:1.0", "ja:0.8", "en:1.2"]),
        description: "模式 3 的语言与权重（language[:weight]）",
        status: Status::Active,
        restart_required: false,
    },
    OptionSpec {
        path: "slots.bindings",
        section: "slots",
        kind: OptionKind::StringList,
        default: DefaultValue::List(&["shift-tap=cycle"]),
        description: "模式内部槽位切换按键，格式 trigger=action，例如 shift-tap=cycle、ctrl+space=toggle:0,2",
        status: Status::Active,
        restart_required: false,
    },
    OptionSpec {
        path: "slots.shift_tap",
        section: "slots",
        kind: OptionKind::Enum {
            values: SHIFT_TAP_VALUES,
        },
        default: DefaultValue::Text("forward"),
        description: "Shift 单击处理：forward 立即转发；swallow 完全吞掉但组合键有延迟",
        status: Status::Active,
        restart_required: false,
    },
    OptionSpec {
        path: "zh.schemes",
        section: "zh",
        kind: OptionKind::StringList,
        default: DefaultValue::List(&["pinyin"]),
        description: "启用的中文方案：pinyin、wubi，可同时启用",
        status: Status::Active,
        restart_required: true,
    },
    OptionSpec {
        path: "zh.traditional",
        section: "zh",
        kind: OptionKind::Bool,
        default: DefaultValue::Bool(false),
        description: "把中文候选转换成繁体中文（词语级优先，单字回退）",
        status: Status::Active,
        restart_required: false,
    },
    OptionSpec {
        path: "zh.pinyin.double_pinyin",
        section: "zh",
        kind: OptionKind::Bool,
        default: DefaultValue::Bool(false),
        description: "双拼开关；关闭时为全拼",
        status: Status::Active,
        restart_required: true,
    },
    OptionSpec {
        path: "zh.pinyin.double_pinyin_scheme",
        section: "zh",
        kind: OptionKind::Enum {
            values: DOUBLE_PINYIN_SCHEMES,
        },
        default: DefaultValue::Text("ziranma"),
        description: "双拼方案；当前只实现自然码",
        status: Status::Active,
        restart_required: true,
    },
    OptionSpec {
        path: "zh.pinyin.dictionary",
        section: "zh",
        kind: OptionKind::Text,
        default: DefaultValue::Text(""),
        description: "额外的拼音 TSV 词库路径；留空使用随应用安装的 MIT + 万象拼音词库，同名条目覆盖默认词库",
        status: Status::Active,
        restart_required: true,
    },
    OptionSpec {
        path: "zh.wubi.version",
        section: "zh",
        kind: OptionKind::Enum {
            values: WUBI_VERSIONS,
        },
        default: DefaultValue::Text("98"),
        description: "五笔版本；当前实现 98 版",
        status: Status::Active,
        restart_required: true,
    },
    OptionSpec {
        path: "zh.wubi.table",
        section: "zh",
        kind: OptionKind::Text,
        default: DefaultValue::Text(""),
        description: "五笔 98 TSV 码表路径；留空使用随应用安装的水杉输入法 98 五笔词库",
        status: Status::Active,
        restart_required: true,
    },
    OptionSpec {
        path: "ja.romaji.standard",
        section: "ja",
        kind: OptionKind::Enum {
            values: ROMAJI_STANDARDS,
        },
        default: DefaultValue::Text("hepburn"),
        description: "罗马字标准；输入同时兼容平文式、训令式、日本式拼写",
        status: Status::Active,
        restart_required: true,
    },
    OptionSpec {
        path: "ja.katakana_on_shift",
        section: "ja",
        kind: OptionKind::Bool,
        default: DefaultValue::Bool(true),
        description: "大写锁定或按住 Shift 时输出全角片假名",
        status: Status::Active,
        restart_required: true,
    },
    OptionSpec {
        path: "ja.kyujitai",
        section: "ja",
        kind: OptionKind::Bool,
        default: DefaultValue::Bool(false),
        description: "把日文汉字候选转换成旧字体（kyūjitai），例如 広 → 廣",
        status: Status::Active,
        restart_required: false,
    },
    OptionSpec {
        path: "ja.dictionary",
        section: "ja",
        kind: OptionKind::Text,
        default: DefaultValue::Text(""),
        description: "Mozc TSV 日语词典路径（假名读音 → 汉字/假名）；留空使用随应用安装的全量 Mozc 词库",
        status: Status::Active,
        restart_required: true,
    },
    OptionSpec {
        path: "modes.u.enabled",
        section: "modes",
        kind: OptionKind::Bool,
        default: DefaultValue::Bool(true),
        description: "启用 U 模式（Unicode 码位输入）",
        status: Status::Active,
        restart_required: true,
    },
    OptionSpec {
        path: "modes.u.trigger",
        section: "modes",
        kind: OptionKind::Text,
        default: DefaultValue::Text("enter+u"),
        description: "U 模式触发键，例如 enter+u、ctrl+u、alt+u 或单独的 u",
        status: Status::Active,
        restart_required: true,
    },
    OptionSpec {
        path: "modes.u.cjk_only",
        section: "modes",
        kind: OptionKind::Bool,
        default: DefaultValue::Bool(true),
        description: "U 模式只接受 CJK 统一表意文字，拒绝其他 Unicode 字符",
        status: Status::Active,
        restart_required: true,
    },
    OptionSpec {
        path: "modes.v.enabled",
        section: "modes",
        kind: OptionKind::Bool,
        default: DefaultValue::Bool(true),
        description: "启用 V 模式（数字/日期/时间/符号转换）",
        status: Status::Active,
        restart_required: true,
    },
    OptionSpec {
        path: "modes.v.trigger",
        section: "modes",
        kind: OptionKind::Text,
        default: DefaultValue::Text("enter+v"),
        description: "V 模式触发键，例如 enter+v、ctrl+v、alt+v 或单独的 v",
        status: Status::Active,
        restart_required: true,
    },
    OptionSpec {
        path: "modes.v.symbols",
        section: "modes",
        kind: OptionKind::Bool,
        default: DefaultValue::Bool(true),
        description: "V 模式输入单个数字 1–9 时显示符号组",
        status: Status::Active,
        restart_required: true,
    },
    OptionSpec {
        path: "anti_mistouch.enabled",
        section: "anti_mistouch",
        kind: OptionKind::Bool,
        default: DefaultValue::Bool(true),
        description: "防误触：开启后长按数字或字母键不会连续输入（仅适用于数字和字母）",
        status: Status::Active,
        restart_required: false,
    },
    OptionSpec {
        path: "user_dict.enabled",
        section: "user_dict",
        kind: OptionKind::Bool,
        default: DefaultValue::Bool(true),
        description: "启用个人词库；候选框右键可删除或置顶个人词条",
        status: Status::Active,
        restart_required: true,
    },
    OptionSpec {
        path: "user_dict.dir",
        section: "user_dict",
        kind: OptionKind::Text,
        default: DefaultValue::Text(""),
        description: "个人词库根目录；留空为 $XDG_DATA_HOME/miuni/dicts",
        status: Status::Active,
        restart_required: true,
    },
    OptionSpec {
        path: "user_dict.default",
        section: "user_dict",
        kind: OptionKind::Text,
        default: DefaultValue::Text("personal"),
        description: "右键操作写入的个人词库名称",
        status: Status::Active,
        restart_required: true,
    },
    OptionSpec {
        path: "reload.enabled",
        section: "reload",
        kind: OptionKind::Bool,
        default: DefaultValue::Bool(true),
        description: "配置文件或词典变化后，在下次按键/激活时热重载",
        status: Status::Active,
        restart_required: false,
    },
    OptionSpec {
        path: "composition.max_candidates",
        section: "composition",
        kind: OptionKind::Integer { min: 1, max: 1024 },
        default: DefaultValue::Integer(256),
        description: "格解码产生的候选数量上限；按 candidates.page_size 翻页，调大可翻更长的候选列表",
        status: Status::Active,
        restart_required: false,
    },
    OptionSpec {
        path: "composition.language_weight",
        section: "composition",
        kind: OptionKind::Float {
            min: 0.0,
            max: 10.0,
        },
        default: DefaultValue::Float(1.0),
        description: "语言权重先验的强度",
        status: Status::Active,
        restart_required: false,
    },
    OptionSpec {
        path: "composition.switch_penalty",
        section: "composition",
        kind: OptionKind::Float {
            min: 0.0,
            max: 10.0,
        },
        default: DefaultValue::Float(0.15),
        description: "同一段组字内切换语言的代价；越大越倾向单一语言",
        status: Status::Active,
        restart_required: false,
    },
    OptionSpec {
        path: "composition.partial_penalty",
        section: "composition",
        kind: OptionKind::Float {
            min: 0.0,
            max: 10.0,
        },
        default: DefaultValue::Float(0.75),
        description: "末尾仍是半成品的额外代价",
        status: Status::Active,
        restart_required: false,
    },
    OptionSpec {
        path: "composition.prior_weight",
        section: "composition",
        kind: OptionKind::Float {
            min: 0.0,
            max: 10.0,
        },
        default: DefaultValue::Float(1.0),
        description: "学习型逐字节语言先验的权重；0 表示关闭",
        status: Status::Active,
        restart_required: false,
    },
    OptionSpec {
        path: "composition.span_evidence_weight",
        section: "composition",
        kind: OptionKind::Float {
            min: 0.0,
            max: 10.0,
        },
        default: DefaultValue::Float(1.0),
        description: "音节表/词典片段证据的权重；0 表示关闭",
        status: Status::Active,
        restart_required: false,
    },
    OptionSpec {
        path: "candidates.page_size",
        section: "candidates",
        kind: OptionKind::Integer { min: 1, max: 10 },
        default: DefaultValue::Integer(5),
        description: "候选窗口每页显示数量",
        status: Status::Active,
        restart_required: false,
    },
    OptionSpec {
        path: "candidates.font",
        section: "candidates",
        kind: OptionKind::Text,
        default: DefaultValue::Text(""),
        description: "中文字体路径（也是其他文字的兜底）；留空使用随应用安装的 MiSans Medium，缺字回退到落尘无衬",
        status: Status::Active,
        restart_required: true,
    },
    OptionSpec {
        path: "candidates.japanese_font",
        section: "candidates",
        kind: OptionKind::Text,
        default: DefaultValue::Text(""),
        description: "日文字体路径；留空使用随应用安装的 Noto Sans CJK JP，缺字回退到落尘无衬",
        status: Status::Active,
        restart_required: true,
    },
    OptionSpec {
        path: "popup.theme",
        section: "popup",
        kind: OptionKind::Enum {
            values: POPUP_THEMES,
        },
        default: DefaultValue::Text("auto"),
        description: "深色/浅色主题：auto 跟随桌面，或强制 light / dark",
        status: Status::Active,
        restart_required: false,
    },
    OptionSpec {
        path: "popup.char_width",
        section: "popup",
        kind: OptionKind::Integer { min: 6, max: 32 },
        default: DefaultValue::Integer(12),
        description: "候选窗口字符步进宽度（像素）",
        status: Status::Active,
        restart_required: false,
    },
    OptionSpec {
        path: "popup.line_height",
        section: "popup",
        kind: OptionKind::Integer { min: 12, max: 64 },
        default: DefaultValue::Integer(22),
        description: "候选行高（像素）",
        status: Status::Active,
        restart_required: false,
    },
    OptionSpec {
        path: "popup.max_width",
        section: "popup",
        kind: OptionKind::Integer {
            min: 120,
            max: 2048,
        },
        default: DefaultValue::Integer(640),
        description: "候选窗口最大宽度（像素）",
        status: Status::Active,
        restart_required: false,
    },
    OptionSpec {
        path: "popup.padding",
        section: "popup",
        kind: OptionKind::Integer { min: 0, max: 32 },
        default: DefaultValue::Integer(8),
        description: "候选窗口内边距（像素）",
        status: Status::Active,
        restart_required: false,
    },
    OptionSpec {
        path: "popup.corner_radius",
        section: "popup",
        kind: OptionKind::Integer { min: 0, max: 32 },
        default: DefaultValue::Integer(16),
        description: "Material 3 候选面板圆角半径（像素）",
        status: Status::Active,
        restart_required: false,
    },
    OptionSpec {
        path: "popup.background",
        section: "popup",
        kind: OptionKind::Color,
        default: DefaultValue::Text("0x00000000"),
        description: "候选窗口背景色覆盖，0xAARRGGBB；0 跟随主题",
        status: Status::Active,
        restart_required: false,
    },
    OptionSpec {
        path: "popup.border",
        section: "popup",
        kind: OptionKind::Color,
        default: DefaultValue::Text("0x00000000"),
        description: "候选窗口边框色覆盖，0xAARRGGBB；0 跟随主题",
        status: Status::Active,
        restart_required: false,
    },
    OptionSpec {
        path: "popup.selected",
        section: "popup",
        kind: OptionKind::Color,
        default: DefaultValue::Text("0x00000000"),
        description: "选中行背景色覆盖，0xAARRGGBB；0 跟随主题",
        status: Status::Active,
        restart_required: false,
    },
    OptionSpec {
        path: "popup.text",
        section: "popup",
        kind: OptionKind::Color,
        default: DefaultValue::Text("0x00000000"),
        description: "候选文本颜色覆盖，0xAARRGGBB；0 跟随主题",
        status: Status::Active,
        restart_required: false,
    },
    OptionSpec {
        path: "debug.verbose",
        section: "debug",
        kind: OptionKind::Bool,
        default: DefaultValue::Bool(false),
        description: "把按键、候选、提交信息打印到 stderr",
        status: Status::Active,
        restart_required: true,
    },
    OptionSpec {
        path: "debug.demo",
        section: "debug",
        kind: OptionKind::Bool,
        default: DefaultValue::Bool(false),
        description: "激活时注入示例组字，用于协议自检",
        status: Status::Active,
        restart_required: true,
    },
];

pub fn option_specs() -> &'static [OptionSpec] {
    OPTION_SPECS
}

pub fn find_spec(path: &str) -> Option<&'static OptionSpec> {
    OPTION_SPECS.iter().find(|spec| spec.path == path)
}

/// Machine-readable schema for a settings UI.
pub fn schema_json() -> String {
    let mut out = String::new();
    out.push_str("{\n");
    let _ = writeln!(out, "  \"schema_version\": {SCHEMA_VERSION},");
    out.push_str("  \"options\": [\n");
    for (index, spec) in OPTION_SPECS.iter().enumerate() {
        out.push_str("    {\n");
        let _ = writeln!(out, "      \"path\": \"{}\",", spec.path);
        let _ = writeln!(out, "      \"section\": \"{}\",", spec.section);
        let _ = writeln!(out, "      \"type\": \"{}\",", spec.kind.name());
        let _ = writeln!(out, "      \"default\": {},", json_default(spec.default));
        let _ = writeln!(
            out,
            "      \"description\": \"{}\",",
            json_escape(spec.description)
        );
        let _ = writeln!(
            out,
            "      \"status\": \"{}\",",
            match spec.status {
                Status::Active => "active",
                Status::Reserved => "reserved",
            }
        );
        let _ = writeln!(out, "      \"restart_required\": {}", spec.restart_required);
        let constraints = json_constraints(spec.kind);
        if !constraints.is_empty() {
            out.push_str("      ,\"constraints\": ");
            out.push_str(&constraints);
            out.push('\n');
        }
        out.push_str("    }");
        if index + 1 < OPTION_SPECS.len() {
            out.push(',');
        }
        out.push('\n');
    }
    out.push_str("  ]\n}\n");
    out
}

/// Human-readable table for `docs/config.md`.
pub fn schema_markdown() -> String {
    let mut out = String::new();
    out.push_str("# Miuni 配置项\n\n");
    let _ = writeln!(
        out,
        "由 `miuni-config` 生成（schema v{SCHEMA_VERSION}）。路径即配置文件与前端使用的键。\n"
    );

    let sections = [
        "profiles",
        "slots",
        "modes",
        "anti_mistouch",
        "zh",
        "ja",
        "user_dict",
        "composition",
        "candidates",
        "popup",
        "reload",
        "debug",
    ];
    for section in sections {
        let _ = writeln!(out, "## {section}\n");
        out.push_str("| 路径 | 类型 | 默认值 | 状态 | 需重启 | 说明 |\n");
        out.push_str("| --- | --- | --- | --- | --- | --- |\n");
        for spec in OPTION_SPECS.iter().filter(|spec| spec.section == section) {
            let _ = writeln!(
                out,
                "| `{}` | {} | `{}` | {} | {} | {} |",
                spec.path,
                kind_label(spec.kind),
                default_label(spec.default),
                match spec.status {
                    Status::Active => "已生效",
                    Status::Reserved => "预留",
                },
                if spec.restart_required { "是" } else { "否" },
                spec.description
            );
        }
        out.push('\n');
    }

    out.push_str("## 配置文件\n\n");
    out.push_str(
        "默认路径：`$MIUNI_CONFIG`，否则 `$XDG_CONFIG_HOME/miuni/config.toml`，\
         否则 `~/.config/miuni/config.toml`。用 `--config PATH` 指定文件，\
         `--no-config` 忽略配置文件。\n\n",
    );
    out.push_str("优先级：内置默认值 < 配置文件 < 命令行。\n\n");
    out.push_str(
        r#"```toml
schema_version = 6

[slots]
bindings = ["shift-tap=cycle"]
shift_tap = "forward"

[profiles]
bindings = ["ctrl+space=cycle"]

[profiles.1]
kind = "1+1+1"
languages = ["zh:1.0", "ja:0.8", "en:1.2"]

[profiles.2]
kind = "2+1"
languages = ["zh:1.0", "en:1.2", "ja:0.8"]

[profiles.3]
kind = "mixed"
languages = ["zh:1.0", "ja:0.8", "en:1.2"]

[modes.u]
enabled = true
trigger = "enter+u"
cjk_only = true

[modes.v]
enabled = true
trigger = "enter+v"
symbols = true

[reload]
enabled = true

[candidates]
font = ""               # 留空 = 随应用安装的 MiSans Medium（缺字回退落尘无衬）
japanese_font = ""      # 留空 = 随应用安装的 Noto Sans CJK JP（缺字回退落尘无衬）

[zh]
schemes = ["pinyin"]
traditional = true

[zh.pinyin]
double_pinyin = true
double_pinyin_scheme = "ziranma"
# 留空 = 随应用安装的 MIT + 万象拼音词库；非空时合并覆盖
dictionary = ""

[zh.wubi]
version = "98"
# 留空 = 随应用安装的水杉输入法 98 五笔词库；非空时替换
table = "~/miuni/wubi-98.tsv"

[ja]
katakana_on_shift = true
kyujitai = true
# 留空 = 随应用安装的全量 Mozc 词库；非空时替换
dictionary = ""

[ja.romaji]
standard = "hepburn"

[user_dict]
enabled = true
dir = "~/miuni/dicts"
default = "personal"

[popup]
background = "0xff20242c"
selected = "0xff3b82f6"
```
"#,
    );
    out.push_str(
        "\n未知键、未知 section、类型错误和未知枚举值会让启动失败；数值超出范围只报警告。\
         路径字段（`candidates.font`、`candidates.japanese_font`、`zh.pinyin.dictionary`、\
         `zh.wubi.table`、`ja.dictionary`）支持 `~/`。\n\n",
    );

    out.push_str("## 触发布局\n\n");
    out.push_str("`profiles.bindings` 和 `slots.bindings` 都使用 `trigger=action`：\n\n");
    out.push_str("- trigger: `shift-tap`，或 `ctrl+space` / `alt+1` 这类精确修饰键和弦\n");
    out.push_str("- action: `cycle`、`toggle:N,M`、`activate:N`\n");
    out.push_str("- `profiles.bindings` 默认 `ctrl+space=cycle`，在模式 1/2/3 之间切换；`slots.bindings` 负责 1+1+1 / 2+1 模式内部的槽位切换，1+1 与 mixed 模式下忽略。\n");
    out
}

fn kind_label(kind: OptionKind) -> String {
    match kind {
        OptionKind::Bool => "bool".to_owned(),
        OptionKind::Integer { min, max } => format!("int {min}..{max}"),
        OptionKind::Float { min, max } => format!("float {min}..{max}"),
        OptionKind::Enum { values } => format!("enum({})", values.join("|")),
        OptionKind::StringList => "string[]".to_owned(),
        OptionKind::Text => "string".to_owned(),
        OptionKind::Color => "color 0xAARRGGBB".to_owned(),
    }
}

fn default_label(value: DefaultValue) -> String {
    match value {
        DefaultValue::Bool(value) => value.to_string(),
        DefaultValue::Integer(value) => value.to_string(),
        DefaultValue::Float(value) => value.to_string(),
        DefaultValue::Text(value) => value.to_owned(),
        DefaultValue::List(values) => values.join(","),
    }
}

fn shift_tap_name(mode: ShiftTapMode) -> &'static str {
    match mode {
        ShiftTapMode::Forward => "forward",
        ShiftTapMode::Swallow => "swallow",
    }
}

fn json_default(value: DefaultValue) -> String {
    match value {
        DefaultValue::Bool(value) => value.to_string(),
        DefaultValue::Integer(value) => value.to_string(),
        DefaultValue::Float(value) => value.to_string(),
        DefaultValue::Text(value) => format!("\"{}\"", json_escape(value)),
        DefaultValue::List(values) => json_string_array(values),
    }
}

fn json_constraints(kind: OptionKind) -> String {
    match kind {
        OptionKind::Integer { min, max } => format!("{{\"min\": {min}, \"max\": {max}}}"),
        OptionKind::Float { min, max } => format!("{{\"min\": {min}, \"max\": {max}}}"),
        OptionKind::Enum { values } => {
            format!("{{\"values\": {}}}", json_string_array(values))
        }
        _ => String::new(),
    }
}

fn json_string_array<I, S>(values: I) -> String
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let items: Vec<String> = values
        .into_iter()
        .map(|value| format!("\"{}\"", json_escape(value.as_ref())))
        .collect();
    format!("[{}]", items.join(", "))
}

fn json_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if (ch as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", ch as u32);
            }
            ch => out.push(ch),
        }
    }
    out
}

/// Escape a string for a TOML basic string. TOML accepts the same `\uXXXX`
/// escapes as JSON, so the rules match [`json_escape`].
fn toml_escape(text: &str) -> String {
    json_escape(text)
}

fn toml_string_array<I, S>(values: I) -> String
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let items: Vec<String> = values
        .into_iter()
        .map(|value| format!("\"{}\"", toml_escape(value.as_ref())))
        .collect();
    format!("[{}]", items.join(", "))
}

/// TOML distinguishes integers from floats. Always emit a decimal point so a
/// value such as `1.0` parses back as a float.
fn toml_float(value: f32) -> String {
    if !value.is_finite() {
        return "0.0".to_owned();
    }
    let text = value.to_string();
    if text.contains(['.', 'e', 'E']) {
        text
    } else {
        format!("{text}.0")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid() {
        let config = Config::default();
        assert!(config.anti_mistouch.enabled);
        let issues = config.validate();
        assert!(issues.is_empty(), "{issues:?}");
    }

    #[test]
    fn every_section_is_covered_by_specs() {
        for section in [
            "profiles",
            "slots",
            "modes",
            "anti_mistouch",
            "zh",
            "ja",
            "user_dict",
            "composition",
            "candidates",
            "popup",
            "reload",
            "debug",
        ] {
            assert!(
                option_specs().iter().any(|spec| spec.section == section),
                "no spec for section {section}"
            );
        }
    }

    #[test]
    fn specs_use_unique_paths() {
        let mut paths: Vec<_> = option_specs().iter().map(|spec| spec.path).collect();
        paths.sort_unstable();
        let before = paths.len();
        paths.dedup();
        assert_eq!(before, paths.len(), "duplicate option path");
    }

    #[test]
    fn schema_json_lists_every_option() {
        let schema = schema_json();
        for spec in option_specs() {
            assert!(
                schema.contains(&format!("\"path\": \"{}\"", spec.path)),
                "missing {} in schema",
                spec.path
            );
        }
    }

    #[test]
    fn markdown_lists_every_option() {
        let markdown = schema_markdown();
        for spec in option_specs() {
            assert!(
                markdown.contains(spec.path),
                "missing {} in markdown",
                spec.path
            );
        }
    }

    #[test]
    fn effective_json_contains_current_values() {
        let mut config = Config::default();
        config.slots.shift_tap = ShiftTapMode::Swallow;
        config.candidates.font = "/tmp/zh.ttf".to_owned();
        config.candidates.japanese_font = "/tmp/ja.ttf".to_owned();
        config.popup.char_width = 14;
        config.zh.pinyin.double_pinyin = true;
        config.zh.schemes = vec!["pinyin".to_owned(), "wubi".to_owned()];
        config.zh.traditional = true;
        config.ja.romaji_standard = "kunrei".to_owned();
        config.ja.kyujitai = true;
        let json = config.to_json();
        assert!(json.contains("\"shift_tap\": \"swallow\""));
        assert!(json.contains("\"char_width\": 14"));
        assert!(json.contains("\"font\": \"/tmp/zh.ttf\""));
        assert!(json.contains("\"japanese_font\": \"/tmp/ja.ttf\""));
        assert!(json.contains("\"schema_version\": 6"));
        assert!(json.contains("\"profiles\""));
        assert!(json.contains("\"ctrl+space=cycle\""));
        assert!(json.contains("\"double_pinyin\": true"));
        assert!(json.contains("\"schemes\": [\"pinyin\", \"wubi\"]"));
        assert!(json.contains("\"traditional\": true"));
        assert!(json.contains("\"standard\": \"kunrei\""));
        assert!(json.contains("\"kyujitai\": true"));
        assert!(json.contains("\"anti_mistouch\": {\n    \"enabled\": true"));
    }

    #[test]
    fn invalid_chinese_and_japanese_options_are_reported() {
        let mut config = Config::default();
        config.zh.schemes = vec!["nope".to_owned()];
        config.zh.pinyin.double_pinyin_scheme = "xiaohé".to_owned();
        config.zh.wubi.version = "86".to_owned();
        config.ja.romaji_standard = "wade-giles".to_owned();

        let paths: Vec<_> = config
            .validate()
            .into_iter()
            .map(|issue| issue.path)
            .collect();
        assert!(paths.contains(&"zh.schemes"));
        assert!(paths.contains(&"zh.pinyin.double_pinyin_scheme"));
        assert!(paths.contains(&"zh.wubi.version"));
        assert!(paths.contains(&"ja.romaji.standard"));
    }

    #[test]
    fn invalid_values_are_reported() {
        let mut config = Config::default();
        config.composition.max_candidates = 0;
        config.popup.char_width = 2;
        config.slots.bindings = vec!["nope".to_owned()];
        config.profiles.bindings = vec!["nope".to_owned()];
        config.profiles.profiles[1].kind = "1+1".to_owned();
        config.profiles.profiles[1].languages = vec!["zh".to_owned(), "zh".to_owned()];

        let issues = config.validate();
        let paths: Vec<_> = issues.iter().map(|issue| issue.path).collect();
        assert!(paths.contains(&"composition.max_candidates"));
        assert!(paths.contains(&"popup.char_width"));
        assert!(paths.contains(&"slots.bindings"));
        assert!(paths.contains(&"profiles.bindings"));
        assert!(paths.contains(&"profiles.2.languages"));
    }

    #[test]
    fn json_escaping_handles_quotes_and_controls() {
        assert_eq!(json_escape("a\"b\\c\n"), "a\\\"b\\\\c\\n");
    }

    #[test]
    fn parses_a_full_config_file() {
        let text = r##"
schema_version = 6

[slots]
bindings = ["shift-tap=cycle", "alt+1=activate:1"]
shift_tap = "swallow"

[profiles]
bindings = ["ctrl+space=cycle", "alt+1=activate:1"]

[profiles.1]
kind = "1+1"
languages = ["ja:1.0", "zh:0.8"]

[profiles.2]
kind = "2+1"
languages = ["zh:1.0", "en:0.8", "ja:1.2"]

[profiles.3]
kind = "mixed"
languages = ["zh:1.0", "ja:0.8", "en:1.2"]

[modes.u]
enabled = true
trigger = "alt+u"
cjk_only = false

[modes.v]
enabled = false
trigger = "ctrl+v"
symbols = true

[reload]
enabled = true

[composition]
max_candidates = 12
language_weight = 2.5
switch_penalty = 0.3
partial_penalty = 1.0
prior_weight = 0.0
span_evidence_weight = 0.5

[candidates]
page_size = 7
font = "/tmp/font.ttf"
japanese_font = "/tmp/ja-font.ttf"

[popup]
char_width = 14
line_height = 26
max_width = 800
padding = 10
background = "0x11223344"
border = "#556677"
selected = 0x8899aabb
text = 0xfff3f4f6

[zh]
schemes = ["pinyin", "wubi"]
traditional = true

[zh.pinyin]
double_pinyin = true
double_pinyin_scheme = "ziranma"
dictionary = "~/zh.tsv"

[zh.wubi]
version = "98"
table = "~/wubi.tsv"

[ja]
katakana_on_shift = false
kyujitai = true
dictionary = "~/ja-mozc.tsv"

[ja.romaji]
standard = "kunrei"

[user_dict]
enabled = true
dir = "~/miuni/dicts"
default = "工作"

[debug]
verbose = true
demo = false
"##;
        let config = Config::from_toml(text).expect("valid config");

        assert_eq!(config.profiles.bindings.len(), 2);
        assert_eq!(config.profiles.profiles[0].kind, "1+1");
        assert_eq!(config.profiles.profiles[0].languages, ["ja:1.0", "zh:0.8"]);
        assert_eq!(config.profiles.profiles[1].kind, "2+1");
        assert_eq!(config.profiles.profiles[2].kind, "mixed");
        assert_eq!(config.slots.bindings.len(), 2);
        assert_eq!(config.slots.shift_tap, ShiftTapMode::Swallow);
        assert_eq!(config.composition.max_candidates, 12);
        assert_eq!(config.composition.language_weight, 2.5);
        assert_eq!(config.candidates.page_size, 7);
        assert_eq!(config.candidates.font, "/tmp/font.ttf");
        assert_eq!(config.candidates.japanese_font, "/tmp/ja-font.ttf");
        assert_eq!(config.popup.background, 0x1122_3344);
        assert_eq!(config.popup.border, 0xff55_6677);
        assert_eq!(config.popup.selected, 0x8899_aabb);
        assert_eq!(config.zh.schemes, ["pinyin", "wubi"]);
        assert!(config.zh.pinyin.double_pinyin);
        assert!(config.zh.traditional);
        assert_eq!(config.zh.wubi.version, "98");
        assert!(!config.ja.katakana_on_shift);
        assert!(config.ja.kyujitai);
        assert_eq!(config.ja.romaji_standard, "kunrei");
        assert_eq!(config.ja.dictionary, "~/ja-mozc.tsv");
        assert!(config.user_dict.enabled);
        assert_eq!(config.user_dict.dir, "~/miuni/dicts");
        assert_eq!(config.user_dict.default, "工作");
        assert_eq!(config.modes.u.trigger, "alt+u");
        assert!(!config.modes.u.cjk_only);
        assert!(!config.modes.v.enabled);
        assert!(config.reload.enabled);
        assert!(config.debug.verbose);
    }

    #[test]
    fn default_profiles_cover_three_modes() {
        let config = Config::default();
        assert_eq!(config.profiles.bindings, ["ctrl+space=cycle"]);
        assert_eq!(config.profile_kind(0), Ok(ProfileKind::Slots));
        assert_eq!(config.profile_kind(1), Ok(ProfileKind::PairPlusOne));
        assert_eq!(config.profile_kind(2), Ok(ProfileKind::Mixed));
        let pair = config.profile_assembly(1, 0).expect("2+1 pair");
        assert_eq!(
            pair.languages().collect::<Vec<_>>(),
            vec![LanguageId::ZH, LanguageId::EN]
        );
        assert_eq!(pair.weight_of(LanguageId::EN), Some(1.2));
        let single = config.profile_assembly(1, 1).expect("2+1 single");
        assert_eq!(single.languages().collect::<Vec<_>>(), vec![LanguageId::JA]);
    }

    #[test]
    fn profile_kinds_build_expected_assemblies() {
        let mut config = Config::default();
        config.profiles.profiles[0] = ProfileConfig {
            kind: "1+1".to_owned(),
            languages: vec!["zh:2.0".to_owned(), "en:0.5".to_owned()],
        };
        let pair = config.profile_assembly(0, 0).expect("1+1");
        assert_eq!(pair.len(), 2);
        assert_eq!(pair.weight_of(LanguageId::ZH), Some(2.0));
        assert_eq!(pair.weight_of(LanguageId::EN), Some(0.5));

        config.profiles.profiles[2] = ProfileConfig {
            kind: "mixed".to_owned(),
            languages: vec![
                "zh:1.0".to_owned(),
                "ja:0.8".to_owned(),
                "en:1.2".to_owned(),
            ],
        };
        let mixed = config.profile_assembly(2, 0).expect("mixed");
        assert_eq!(mixed.len(), 3);
        assert_eq!(mixed.weight_of(LanguageId::EN), Some(1.2));

        config.profiles.profiles[1].kind = "1+1+1".to_owned();
        config.profiles.profiles[1].languages =
            vec!["zh".to_owned(), "ja".to_owned(), "en".to_owned()];
        let slot = config.profile_assembly(1, 2).expect("slot 3");
        assert_eq!(slot.languages().collect::<Vec<_>>(), vec![LanguageId::EN]);
    }

    #[test]
    fn profiles_reject_wrong_counts_duplicates_and_bad_weights() {
        let mut config = Config::default();
        config.profiles.profiles[0] = ProfileConfig {
            kind: "1+1".to_owned(),
            languages: vec!["zh".to_owned()],
        };
        assert!(config.profile_slots(0).is_err());
        config.profiles.profiles[0].languages = vec!["zh".to_owned(), "zh".to_owned()];
        assert!(config.profile_slots(0).is_err());

        config.profiles.profiles[1] = ProfileConfig {
            kind: "2+1".to_owned(),
            languages: vec!["zh:0".to_owned(), "en".to_owned(), "ja".to_owned()],
        };
        assert!(config.profile_slots(1).is_err());

        config.profiles.profiles[2].languages = vec!["xx:1.0".to_owned()];
        assert!(config.profile_slots(2).is_err());
        let paths: Vec<_> = config
            .validate()
            .into_iter()
            .map(|issue| issue.path)
            .collect();
        assert!(paths.contains(&"profiles.1.languages"));
        assert!(paths.contains(&"profiles.2.languages"));
        assert!(paths.contains(&"profiles.3.languages"));
    }

    #[test]
    fn invalid_mode_triggers_are_reported() {
        let mut config = Config::default();
        config.modes.u.trigger = "nope+u".to_owned();
        config.modes.v.trigger = "shift-tap".to_owned();
        let paths: Vec<_> = config
            .validate()
            .into_iter()
            .map(|issue| issue.path)
            .collect();
        assert!(paths.contains(&"modes.u.trigger"));
        assert!(paths.contains(&"modes.v.trigger"));

        let mut config = Config::default();
        config.modes.v.trigger = "enter+u".to_owned();
        let paths: Vec<_> = config
            .validate()
            .into_iter()
            .map(|issue| issue.path)
            .collect();
        assert!(paths.contains(&"modes.v.trigger"));
    }

    #[test]
    fn default_mode_triggers_are_enter_chords() {
        let config = Config::default();
        assert_eq!(config.modes.u.trigger, "enter+u");
        assert_eq!(config.modes.v.trigger, "enter+v");
        assert!(config.validate().is_empty());
    }

    #[test]
    fn config_file_rejects_an_invalid_mode_trigger() {
        let issues = Config::from_toml(
            r#"
[modes.u]
trigger = "shift-tap"
"#,
        )
        .expect_err("invalid trigger");
        assert_eq!(issues[0].path, "modes.u.trigger");
    }

    #[test]
    fn rejects_an_unsupported_schema_version() {
        let issues = Config::from_toml("schema_version = 99\n").expect_err("bad version");
        assert_eq!(issues[0].path, "schema_version");
        assert!(issues[0].message.contains("expected 6"));
    }

    #[test]
    fn partial_config_keeps_defaults() {
        let config = Config::from_toml(
            r#"
[zh.pinyin]
double_pinyin = true

[ja]
katakana_on_shift = false
"#,
        )
        .expect("valid config");

        assert!(config.zh.pinyin.double_pinyin);
        assert!(!config.ja.katakana_on_shift);
        assert_eq!(config.profiles, Config::default().profiles);
        assert_eq!(config.zh.schemes, ["pinyin"]);
        assert_eq!(config.zh.pinyin.double_pinyin_scheme, "ziranma");
    }

    #[test]
    fn reports_unknown_sections_options_and_types() {
        let issues = Config::from_toml(
            r#"
[slots]
langauges = ["zh"]

[nope]
value = 1

[composition]
max_candidates = "many"

[ja.romaji]
standard = "wade-giles"

[popup]
background = "not-a-colour"
"#,
        )
        .expect_err("invalid config");

        let messages: Vec<_> = issues
            .iter()
            .map(|issue| (issue.path.as_str(), issue.message.as_str()))
            .collect();
        assert!(messages.iter().any(|(path, _)| *path == "slots.langauges"));
        assert!(messages.iter().any(|(path, _)| *path == "nope"));
        assert!(
            messages
                .iter()
                .any(|(path, message)| *path == "composition.max_candidates"
                    && message.contains("integer"))
        );
        assert!(
            messages
                .iter()
                .any(|(path, message)| *path == "ja.romaji.standard"
                    && message.contains("unknown value"))
        );
        assert!(
            messages
                .iter()
                .any(|(path, message)| *path == "popup.background" && message.contains("colour"))
        );
    }

    #[test]
    fn colour_accepts_short_and_long_hex() {
        let config = Config::from_toml(
            r##"
[popup]
background = "20242c"
border = "#3a404bff"
"##,
        )
        .expect("valid colours");
        assert_eq!(config.popup.background, 0xff20_242c);
        assert_eq!(config.popup.border, 0x3a40_4bff);
    }

    #[test]
    fn load_file_reads_from_disk() {
        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("config.toml");
        std::fs::write(&path, "[zh.pinyin]\ndouble_pinyin = true\n").expect("write");
        let config = Config::load_file(&path).expect("load");
        assert!(config.zh.pinyin.double_pinyin);
    }

    #[test]
    fn load_file_reports_a_missing_file() {
        let path = std::env::temp_dir().join("miuni-does-not-exist.toml");
        assert!(matches!(
            Config::load_file(&path),
            Err(ConfigFileError::Io { .. })
        ));
    }

    #[test]
    fn to_toml_round_trips_every_option() {
        let mut config = Config::default();
        config.profiles.bindings =
            vec!["ctrl+space=cycle".to_owned(), "alt+1=activate:1".to_owned()];
        config.profiles.profiles[0] = ProfileConfig {
            kind: "1+1".to_owned(),
            languages: vec!["ja".to_owned(), "zh".to_owned()],
        };
        config.profiles.profiles[1] = ProfileConfig {
            kind: "2+1".to_owned(),
            languages: vec![
                "zh:1.0".to_owned(),
                "en:0.8".to_owned(),
                "ja:1.2".to_owned(),
            ],
        };
        config.profiles.profiles[2] = ProfileConfig {
            kind: "mixed".to_owned(),
            languages: vec![
                "zh:1.0".to_owned(),
                "ja:0.8".to_owned(),
                "en:1.2".to_owned(),
            ],
        };
        config.slots.bindings = vec!["shift-tap=cycle".to_owned(), "alt+2=toggle:0,2".to_owned()];
        config.slots.shift_tap = ShiftTapMode::Swallow;
        config.modes.u.trigger = "alt+u".to_owned();
        config.modes.u.cjk_only = false;
        config.modes.v.enabled = false;
        config.reload.enabled = false;
        config.anti_mistouch.enabled = false;
        config.composition.max_candidates = 12;
        config.composition.language_weight = 2.5;
        config.composition.switch_penalty = 0.3;
        config.candidates.font = "/tmp/带 空格 \"font\".ttf".to_owned();
        config.candidates.page_size = 7;
        config.popup.background = 0x1122_3344;
        config.zh.schemes = vec!["pinyin".to_owned(), "wubi".to_owned()];
        config.zh.traditional = true;
        config.zh.pinyin.double_pinyin = true;
        config.zh.pinyin.dictionary = "~/zh-wanxiang.tsv".to_owned();
        config.ja.romaji_standard = "kunrei".to_owned();
        config.ja.kyujitai = true;
        config.user_dict.default = "工作".to_owned();
        config.debug.verbose = true;

        let text = config.to_toml();
        let parsed = Config::from_toml(&text).expect("serialized config parses");
        assert_eq!(parsed, config);
        assert!(text.contains("language_weight = 2.5"));
        assert!(text.contains("language_weight") && text.contains("1.0"));
    }

    #[test]
    fn to_toml_writes_floats_with_a_decimal_point() {
        let text = Config::default().to_toml();
        assert!(text.contains("language_weight = 1.0"));
        assert!(text.contains("switch_penalty = 0.15"));
        assert!(!text.contains("language_weight = 1\n"));
    }

    #[test]
    fn to_toml_escapes_strings() {
        let mut config = Config::default();
        config.ja.dictionary = "a\"b\\c\n.tsv".to_owned();
        let text = config.to_toml();
        assert!(text.contains(r#"dictionary = "a\"b\\c\n.tsv""#));
        let parsed = Config::from_toml(&text).expect("escaped config parses");
        assert_eq!(parsed.ja.dictionary, "a\"b\\c\n.tsv");
    }
}

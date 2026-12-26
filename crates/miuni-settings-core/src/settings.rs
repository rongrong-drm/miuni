//! The single source of truth behind the settings UI.
//!
//! Wraps [`miuni_config::Config`] with load/save state, validation and a
//! typed get/set interface addressed by dotted option paths. No GTK here, so
//! the whole model is unit-testable.

use std::fs;
use std::path::{Path, PathBuf};

use miuni_config::{Config, ConfigIssue, Issue, Status, find_spec, option_specs};
use miuni_core::{ShiftTapMode, SlotBindings};

use super::value::{Value, coerce, default_value, format_color, parse_color};

/// A loaded configuration file plus its save baseline.
#[derive(Clone, Debug)]
pub struct SettingsModel {
    path: PathBuf,
    config: Config,
    baseline: Config,
    load_issues: Vec<ConfigIssue>,
    exists: bool,
}

impl SettingsModel {
    /// Load `path`, keeping defaults for anything the file does not set.
    ///
    /// A malformed value is reported in [`Self::load_issues`] but does not
    /// discard the rest of the file; the user can fix it in the UI and save.
    pub fn load(path: PathBuf) -> Self {
        let mut config = Config::default();
        let mut load_issues = Vec::new();
        let mut exists = false;
        match fs::read_to_string(&path) {
            Ok(text) => {
                exists = true;
                if let Err(issues) = config.apply_toml(&text) {
                    load_issues = issues;
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => load_issues.push(ConfigIssue {
                path: "<file>".to_owned(),
                message: error.to_string(),
            }),
        }
        Self {
            baseline: config.clone(),
            config,
            load_issues,
            exists,
            path,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn file_exists(&self) -> bool {
        self.exists
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn is_dirty(&self) -> bool {
        self.config != self.baseline
    }

    pub fn load_issues(&self) -> &[ConfigIssue] {
        &self.load_issues
    }

    pub fn validate(&self) -> Vec<Issue> {
        self.config.validate()
    }

    /// Read one option as a typed value.
    pub fn get(&self, path: &str) -> Option<Value> {
        let config = &self.config;
        Some(match path {
            "profiles.bindings" => Value::List(config.profiles.bindings.clone()),
            "profiles.1.kind" => Value::Text(config.profiles.profiles[0].kind.clone()),
            "profiles.1.languages" => Value::List(config.profiles.profiles[0].languages.clone()),
            "profiles.2.kind" => Value::Text(config.profiles.profiles[1].kind.clone()),
            "profiles.2.languages" => Value::List(config.profiles.profiles[1].languages.clone()),
            "profiles.3.kind" => Value::Text(config.profiles.profiles[2].kind.clone()),
            "profiles.3.languages" => Value::List(config.profiles.profiles[2].languages.clone()),
            "slots.bindings" => Value::List(config.slots.bindings.clone()),
            "slots.shift_tap" => Value::Text(match config.slots.shift_tap {
                ShiftTapMode::Forward => "forward".to_owned(),
                ShiftTapMode::Swallow => "swallow".to_owned(),
            }),
            "modes.u.enabled" => Value::Bool(config.modes.u.enabled),
            "modes.u.trigger" => Value::Text(config.modes.u.trigger.clone()),
            "modes.u.cjk_only" => Value::Bool(config.modes.u.cjk_only),
            "modes.v.enabled" => Value::Bool(config.modes.v.enabled),
            "modes.v.trigger" => Value::Text(config.modes.v.trigger.clone()),
            "modes.v.symbols" => Value::Bool(config.modes.v.symbols),
            "anti_mistouch.enabled" => Value::Bool(config.anti_mistouch.enabled),
            "reload.enabled" => Value::Bool(config.reload.enabled),
            "composition.max_candidates" => {
                Value::Integer(i64::try_from(config.composition.max_candidates).ok()?)
            }
            "composition.language_weight" => {
                Value::Float(f64::from(config.composition.language_weight))
            }
            "composition.switch_penalty" => {
                Value::Float(f64::from(config.composition.switch_penalty))
            }
            "composition.partial_penalty" => {
                Value::Float(f64::from(config.composition.partial_penalty))
            }
            "composition.prior_weight" => Value::Float(f64::from(config.composition.prior_weight)),
            "composition.span_evidence_weight" => {
                Value::Float(f64::from(config.composition.span_evidence_weight))
            }
            "candidates.page_size" => {
                Value::Integer(i64::try_from(config.candidates.page_size).ok()?)
            }
            "candidates.font" => Value::Text(config.candidates.font.clone()),
            "candidates.japanese_font" => Value::Text(config.candidates.japanese_font.clone()),
            "popup.theme" => Value::Text(config.popup.theme.clone()),
            "popup.char_width" => Value::Integer(i64::from(config.popup.char_width)),
            "popup.line_height" => Value::Integer(i64::from(config.popup.line_height)),
            "popup.max_width" => Value::Integer(i64::from(config.popup.max_width)),
            "popup.padding" => Value::Integer(i64::from(config.popup.padding)),
            "popup.corner_radius" => Value::Integer(i64::from(config.popup.corner_radius)),
            "popup.background" => Value::Text(format_color(config.popup.background)),
            "popup.border" => Value::Text(format_color(config.popup.border)),
            "popup.selected" => Value::Text(format_color(config.popup.selected)),
            "popup.text" => Value::Text(format_color(config.popup.text)),
            "zh.schemes" => Value::List(config.zh.schemes.clone()),
            "zh.traditional" => Value::Bool(config.zh.traditional),
            "zh.pinyin.double_pinyin" => Value::Bool(config.zh.pinyin.double_pinyin),
            "zh.pinyin.double_pinyin_scheme" => {
                Value::Text(config.zh.pinyin.double_pinyin_scheme.clone())
            }
            "zh.pinyin.dictionary" => Value::Text(config.zh.pinyin.dictionary.clone()),
            "zh.wubi.version" => Value::Text(config.zh.wubi.version.clone()),
            "zh.wubi.table" => Value::Text(config.zh.wubi.table.clone()),
            "ja.katakana_on_shift" => Value::Bool(config.ja.katakana_on_shift),
            "ja.kyujitai" => Value::Bool(config.ja.kyujitai),
            "ja.dictionary" => Value::Text(config.ja.dictionary.clone()),
            "ja.romaji.standard" => Value::Text(config.ja.romaji_standard.clone()),
            "user_dict.enabled" => Value::Bool(config.user_dict.enabled),
            "user_dict.dir" => Value::Text(config.user_dict.dir.clone()),
            "user_dict.default" => Value::Text(config.user_dict.default.clone()),
            "debug.verbose" => Value::Bool(config.debug.verbose),
            "debug.demo" => Value::Bool(config.debug.demo),
            _ => return None,
        })
    }

    /// Write one option after type/range/enum checking.
    ///
    /// Semantic checks that the config crate performs on load (bindings,
    /// languages, triggers, mixed members) are also enforced; on failure the
    /// previous configuration is restored and the message is returned.
    pub fn set(&mut self, path: &str, value: Value) -> Result<(), String> {
        let spec = find_spec(path).ok_or_else(|| format!("unknown option {path}"))?;
        let value = coerce(spec, value).map_err(|error| error.to_string())?;
        let snapshot = self.config.clone();
        self.apply(path, value)?;
        if let Some(issue) = self
            .config
            .validate()
            .into_iter()
            .find(|issue| issue.path == path)
        {
            self.config = snapshot;
            return Err(issue.message);
        }
        if let Some(rest) = path.strip_prefix("profiles.") {
            if rest == "bindings" {
                if let Err(error) = SlotBindings::parse(&self.config.profiles.bindings) {
                    self.config = snapshot;
                    return Err(error.to_string());
                }
            } else if let Some((number, field)) = rest.split_once('.')
                && matches!(field, "kind" | "languages")
            {
                if let Ok(number) = number.parse::<usize>() {
                    if let Some(index) = number.checked_sub(1) {
                        if index < self.config.profiles.profiles.len() {
                            let valid = if field == "kind" {
                                self.config.profile_kind(index).map(|_| ())
                            } else {
                                self.config
                                    .profile_kind(index)
                                    .and_then(|_| self.config.profile_slots(index).map(|_| ()))
                            };
                            if let Err(message) = valid {
                                self.config = snapshot;
                                return Err(message);
                            }
                        }
                    }
                }
            }
        }
        if (path == "modes.u.trigger" || path == "modes.v.trigger")
            && self
                .config
                .validate()
                .iter()
                .any(|issue| issue.path == "modes.v.trigger" || issue.path == "modes.u.trigger")
        {
            // Duplicate trigger: both triggers are invalid together.
            let before_had_trigger_issue = snapshot
                .validate()
                .iter()
                .any(|issue| issue.path == "modes.v.trigger" || issue.path == "modes.u.trigger");
            if !before_had_trigger_issue {
                self.config = snapshot;
                return Err("U 模式与 V 模式不能使用同一个触发键".to_owned());
            }
        }
        Ok(())
    }

    fn apply(&mut self, path: &str, value: Value) -> Result<(), String> {
        let config = &mut self.config;
        match (path, value) {
            ("profiles.bindings", Value::List(values)) => {
                SlotBindings::parse(&values).map_err(|error| error.to_string())?;
                config.profiles.bindings = values;
            }
            ("profiles.1.kind", Value::Text(text)) => config.profiles.profiles[0].kind = text,
            ("profiles.1.languages", Value::List(values)) => {
                config.profiles.profiles[0].languages = values
            }
            ("profiles.2.kind", Value::Text(text)) => config.profiles.profiles[1].kind = text,
            ("profiles.2.languages", Value::List(values)) => {
                config.profiles.profiles[1].languages = values
            }
            ("profiles.3.kind", Value::Text(text)) => config.profiles.profiles[2].kind = text,
            ("profiles.3.languages", Value::List(values)) => {
                config.profiles.profiles[2].languages = values
            }
            ("slots.bindings", Value::List(values)) => {
                SlotBindings::parse(&values).map_err(|error| error.to_string())?;
                config.slots.bindings = values;
            }
            ("slots.shift_tap", Value::Text(text)) => {
                config.slots.shift_tap =
                    ShiftTapMode::parse(&text).ok_or_else(|| "未知的 Shift 处理方式".to_owned())?;
            }
            ("modes.u.enabled", Value::Bool(value)) => config.modes.u.enabled = value,
            ("modes.u.trigger", Value::Text(text)) => config.modes.u.trigger = text,
            ("modes.u.cjk_only", Value::Bool(value)) => config.modes.u.cjk_only = value,
            ("modes.v.enabled", Value::Bool(value)) => config.modes.v.enabled = value,
            ("modes.v.trigger", Value::Text(text)) => config.modes.v.trigger = text,
            ("modes.v.symbols", Value::Bool(value)) => config.modes.v.symbols = value,
            ("anti_mistouch.enabled", Value::Bool(value)) => {
                config.anti_mistouch.enabled = value;
            }
            ("reload.enabled", Value::Bool(value)) => config.reload.enabled = value,
            ("composition.max_candidates", Value::Integer(value)) => {
                config.composition.max_candidates = usize::try_from(value).map_err(|_| "负数")?;
            }
            ("composition.language_weight", Value::Float(value)) => {
                config.composition.language_weight = value as f32;
            }
            ("composition.switch_penalty", Value::Float(value)) => {
                config.composition.switch_penalty = value as f32;
            }
            ("composition.partial_penalty", Value::Float(value)) => {
                config.composition.partial_penalty = value as f32;
            }
            ("composition.prior_weight", Value::Float(value)) => {
                config.composition.prior_weight = value as f32;
            }
            ("composition.span_evidence_weight", Value::Float(value)) => {
                config.composition.span_evidence_weight = value as f32;
            }
            ("candidates.page_size", Value::Integer(value)) => {
                config.candidates.page_size = usize::try_from(value).map_err(|_| "负数")?;
            }
            ("candidates.font", Value::Text(text)) => config.candidates.font = text,
            ("candidates.japanese_font", Value::Text(text)) => {
                config.candidates.japanese_font = text;
            }
            ("popup.theme", Value::Text(text)) => config.popup.theme = text,
            ("popup.char_width", Value::Integer(value)) => {
                config.popup.char_width = i32::try_from(value).map_err(|_| "超出范围")?;
            }
            ("popup.line_height", Value::Integer(value)) => {
                config.popup.line_height = i32::try_from(value).map_err(|_| "超出范围")?;
            }
            ("popup.max_width", Value::Integer(value)) => {
                config.popup.max_width = i32::try_from(value).map_err(|_| "超出范围")?;
            }
            ("popup.padding", Value::Integer(value)) => {
                config.popup.padding = i32::try_from(value).map_err(|_| "超出范围")?;
            }
            ("popup.corner_radius", Value::Integer(value)) => {
                config.popup.corner_radius = i32::try_from(value).map_err(|_| "超出范围")?;
            }
            ("popup.background", Value::Text(text)) => {
                config.popup.background = parse_color(&text).ok_or("颜色格式错误")?;
            }
            ("popup.border", Value::Text(text)) => {
                config.popup.border = parse_color(&text).ok_or("颜色格式错误")?;
            }
            ("popup.selected", Value::Text(text)) => {
                config.popup.selected = parse_color(&text).ok_or("颜色格式错误")?;
            }
            ("popup.text", Value::Text(text)) => {
                config.popup.text = parse_color(&text).ok_or("颜色格式错误")?;
            }
            ("zh.schemes", Value::List(values)) => config.zh.schemes = values,
            ("zh.traditional", Value::Bool(value)) => config.zh.traditional = value,
            ("zh.pinyin.double_pinyin", Value::Bool(value)) => {
                config.zh.pinyin.double_pinyin = value;
            }
            ("zh.pinyin.double_pinyin_scheme", Value::Text(text)) => {
                config.zh.pinyin.double_pinyin_scheme = text;
            }
            ("zh.pinyin.dictionary", Value::Text(text)) => {
                config.zh.pinyin.dictionary = text;
            }
            ("zh.wubi.version", Value::Text(text)) => config.zh.wubi.version = text,
            ("zh.wubi.table", Value::Text(text)) => config.zh.wubi.table = text,
            ("ja.katakana_on_shift", Value::Bool(value)) => config.ja.katakana_on_shift = value,
            ("ja.kyujitai", Value::Bool(value)) => config.ja.kyujitai = value,
            ("ja.dictionary", Value::Text(text)) => config.ja.dictionary = text,
            ("ja.romaji.standard", Value::Text(text)) => config.ja.romaji_standard = text,
            ("user_dict.enabled", Value::Bool(value)) => config.user_dict.enabled = value,
            ("user_dict.dir", Value::Text(text)) => config.user_dict.dir = text,
            ("user_dict.default", Value::Text(text)) => config.user_dict.default = text,
            ("debug.verbose", Value::Bool(value)) => config.debug.verbose = value,
            ("debug.demo", Value::Bool(value)) => config.debug.demo = value,
            (path, value) => {
                return Err(format!(
                    "option {path} does not accept a {} value",
                    value.type_name()
                ));
            }
        }
        Ok(())
    }

    pub fn to_toml(&self) -> String {
        self.config.to_toml()
    }

    /// Forget the dirty state after a successful write.
    pub fn mark_saved(&mut self) {
        self.baseline = self.config.clone();
        self.exists = true;
        self.load_issues.clear();
    }

    /// Re-read the file from disk, discarding edits.
    pub fn reload(&mut self) -> (bool, Vec<ConfigIssue>) {
        let reloaded = Self::load(self.path.clone());
        let issues = reloaded.load_issues().to_vec();
        let exists = reloaded.file_exists();
        *self = reloaded;
        (exists, issues)
    }

    pub fn replace_config(&mut self, config: Config) {
        self.config = config;
    }

    pub fn reset_to_defaults(&mut self) {
        self.config = Config::default();
    }

    pub fn restore(&mut self, config: Config) {
        self.config = config;
    }

    pub fn snapshot(&self) -> Config {
        self.config.clone()
    }

    /// Options that are declared but not yet honoured by the daemon.
    pub fn reserved_options(&self) -> impl Iterator<Item = &'static str> {
        option_specs()
            .iter()
            .filter(|spec| spec.status == Status::Reserved)
            .map(|spec| spec.path)
    }

    /// All values as typed getters, used by the UI's initial refresh.
    pub fn all_values(&self) -> Vec<(&'static str, Value)> {
        option_specs()
            .iter()
            .filter_map(|spec| self.get(spec.path).map(|value| (spec.path, value)))
            .collect()
    }

    pub fn default_for(path: &str) -> Option<Value> {
        find_spec(path).map(default_value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model() -> (tempfile::TempDir, SettingsModel) {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.toml");
        (dir, SettingsModel::load(path))
    }

    #[test]
    fn missing_file_starts_from_defaults() {
        let (_dir, model) = model();
        assert!(!model.file_exists());
        assert!(!model.is_dirty());
        assert_eq!(
            model.get("zh.schemes"),
            Some(Value::List(vec!["pinyin".to_owned()]))
        );
    }

    #[test]
    fn setting_a_value_marks_dirty_and_serializes() {
        let (_dir, mut model) = model();
        model
            .set("zh.pinyin.double_pinyin", Value::Bool(true))
            .expect("set");
        model
            .set("popup.background", Value::Text("#112233".to_owned()))
            .expect("set colour");
        assert!(model.is_dirty());
        let text = model.to_toml();
        assert!(text.contains("double_pinyin = true"));
        assert!(text.contains("background = \"0xff112233\""));
        let parsed = Config::from_toml(&text).expect("round trip");
        assert!(parsed.zh.pinyin.double_pinyin);
    }

    #[test]
    fn invalid_values_are_rejected_and_do_not_dirty_the_model() {
        let (_dir, mut model) = model();
        let snapshot = model.snapshot();
        assert!(
            model
                .set("composition.max_candidates", Value::Integer(2048))
                .is_err()
        );
        assert!(
            model
                .set("slots.shift_tap", Value::Text("nope".to_owned()))
                .is_err()
        );
        assert!(
            model
                .set("slots.bindings", Value::List(vec!["nope".to_owned()]))
                .is_err()
        );
        assert_eq!(model.snapshot(), snapshot);
        assert!(!model.is_dirty());
    }

    #[test]
    fn editing_profiles_validates_kind_and_languages() {
        let (_dir, mut model) = model();
        assert!(
            model
                .set(
                    "profiles.1.languages",
                    Value::List(vec!["zh".to_owned(), "ja".to_owned()])
                )
                .is_err()
        );
        model
            .set(
                "profiles.1.languages",
                Value::List(vec!["zh".to_owned(), "ja".to_owned(), "en".to_owned()]),
            )
            .expect("three slots");
        model
            .set("profiles.2.kind", Value::Text("1+1".to_owned()))
            .expect("pair");
        assert!(
            model
                .set("profiles.2.languages", Value::List(vec!["zh".to_owned()]))
                .is_err()
        );
        model
            .set(
                "profiles.2.languages",
                Value::List(vec!["zh".to_owned(), "en".to_owned()]),
            )
            .expect("two distinct languages");
    }

    #[test]
    fn duplicate_mode_triggers_are_rejected() {
        let (_dir, mut model) = model();
        model
            .set("modes.u.trigger", Value::Text("alt+u".to_owned()))
            .expect("u");
        model
            .set("modes.v.trigger", Value::Text("alt+v".to_owned()))
            .expect("v");
        assert!(
            model
                .set("modes.v.trigger", Value::Text("alt+u".to_owned()))
                .is_err()
        );
    }

    #[test]
    fn profile_switching_bindings_validate() {
        let (_dir, mut model) = model();
        model
            .set(
                "profiles.bindings",
                Value::List(vec!["ctrl+space=cycle".to_owned()]),
            )
            .expect("mode binding");
        assert!(
            model
                .set("profiles.bindings", Value::List(vec!["nope".to_owned()]))
                .is_err()
        );
    }

    #[test]
    fn reload_discards_edits() {
        let (dir, mut model) = model();
        let path = dir.path().join("config.toml");
        fs::write(&path, "[zh]\ntraditional = true\n").expect("write");
        let (exists, issues) = model.reload();
        assert!(exists);
        assert!(issues.is_empty());
        assert!(model.config().zh.traditional);
        assert!(!model.is_dirty());
    }

    #[test]
    fn mark_saved_resets_dirty() {
        let (_dir, mut model) = model();
        model.set("ja.kyujitai", Value::Bool(true)).expect("set");
        assert!(model.is_dirty());
        model.mark_saved();
        assert!(!model.is_dirty());
    }

    #[test]
    fn every_option_is_readable() {
        let (_dir, model) = model();
        for spec in option_specs() {
            assert!(
                model.get(spec.path).is_some(),
                "no getter for {}",
                spec.path
            );
        }
    }
}

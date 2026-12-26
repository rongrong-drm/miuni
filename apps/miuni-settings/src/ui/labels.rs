//! Localized labels for options and pages.
//!
//! Every user-visible string goes through gettext. Option descriptions come
//! from `miuni-config`, the single source of truth for the schema.

use adw::prelude::*;
use gettextrs::gettext;

use miuni_config::{Status, find_spec};

pub fn option_title(path: &str) -> String {
    let title = match path {
        "profiles.bindings" => "模式切换按键",
        "profiles.1.kind" => "模式 1 · 结构",
        "profiles.1.languages" => "模式 1 · 语言权重",
        "profiles.2.kind" => "模式 2 · 结构",
        "profiles.2.languages" => "模式 2 · 语言权重",
        "profiles.3.kind" => "模式 3 · 结构",
        "profiles.3.languages" => "模式 3 · 语言权重",
        "slots.bindings" => "内部槽位切换按键",
        "slots.shift_tap" => "Shift 单击",
        "modes.u.enabled" => "启用 U 模式",
        "modes.u.trigger" => "U 模式触发键",
        "modes.u.cjk_only" => "仅限 CJK 表意文字",
        "modes.v.enabled" => "启用 V 模式",
        "modes.v.trigger" => "V 模式触发键",
        "modes.v.symbols" => "数字符号组",
        "anti_mistouch.enabled" => "防误触",
        "reload.enabled" => "自动热重载",
        "composition.max_candidates" => "候选上限",
        "composition.language_weight" => "语言权重",
        "composition.switch_penalty" => "切换代价",
        "composition.partial_penalty" => "半成品代价",
        "composition.prior_weight" => "先验权重",
        "composition.span_evidence_weight" => "片段证据",
        "candidates.page_size" => "每页候选数",
        "candidates.font" => "中文字体",
        "candidates.japanese_font" => "日文字体",
        "popup.theme" => "候选窗主题",
        "popup.char_width" => "字符宽度",
        "popup.line_height" => "行高",
        "popup.max_width" => "最大宽度",
        "popup.padding" => "内边距",
        "popup.corner_radius" => "圆角半径",
        "popup.background" => "背景色",
        "popup.border" => "边框色",
        "popup.selected" => "选中背景色",
        "popup.text" => "文本颜色",
        "zh.schemes" => "中文方案",
        "zh.traditional" => "繁体中文",
        "zh.pinyin.double_pinyin" => "双拼",
        "zh.pinyin.double_pinyin_scheme" => "双拼方案",
        "zh.pinyin.dictionary" => "拼音词库",
        "zh.wubi.version" => "五笔版本",
        "zh.wubi.table" => "五笔码表",
        "ja.katakana_on_shift" => "Shift 输出片假名",
        "ja.kyujitai" => "旧字体",
        "ja.dictionary" => "日语词典",
        "ja.romaji.standard" => "罗马字标准",
        "user_dict.enabled" => "启用个人词库",
        "user_dict.dir" => "词库根目录",
        "user_dict.default" => "默认写入词库",
        "debug.verbose" => "详细日志",
        "debug.demo" => "演示组字",
        other => other,
    };
    gettext(title)
}

pub fn option_subtitle(path: &str) -> String {
    let Some(spec) = find_spec(path) else {
        return String::new();
    };
    let description = gettext(spec.description);
    if spec.status == Status::Reserved {
        format!("{description}{}", gettext("（预留：尚未被守护进程读取）"))
    } else {
        description
    }
}

/// Set the title/subtitle/tooltip of a preference row from the schema.
pub fn apply_row(widget: &impl IsA<gtk::Widget>, path: &str) {
    let widget = widget.upcast_ref::<gtk::Widget>();
    if let Some(row) = widget.downcast_ref::<adw::PreferencesRow>() {
        row.set_title(&option_title(path));
        let description = option_subtitle(path);
        row.set_tooltip_text((!description.is_empty()).then_some(description.as_str()));
    }
    if let Some(row) = widget.downcast_ref::<adw::ActionRow>() {
        // Schema descriptions stay available as tooltips; visible rows use
        // concise titles plus their controls/status badges.
        row.set_subtitle("");
    }
}

pub fn language_name(code: &str) -> String {
    gettext(match code {
        "zh" => "中文",
        "ja" => "日文",
        "en" => "英文",
        "ko" => "韩文",
        other => other,
    })
}

pub fn shift_tap_name(value: &str) -> String {
    gettext(match value {
        "forward" => "立即转发",
        "swallow" => "吞掉单击",
        other => other,
    })
}

pub fn assembly_mode_name(value: &str) -> String {
    gettext(match value {
        "1+1" => "1+1 混合",
        "slots" | "1+1+1" => "1+1+1 槽位",
        "2+1" => "2+1 混合 + 单槽",
        "mixed" => "3 语言混合",
        other => other,
    })
}

pub fn double_pinyin_name(value: &str) -> String {
    gettext(match value {
        "ziranma" => "自然码",
        other => other,
    })
}

pub fn wubi_version_name(value: &str) -> String {
    gettext(match value {
        "98" => "五笔 98",
        other => other,
    })
}

pub fn romaji_name(value: &str) -> String {
    gettext(match value {
        "hepburn" => "平文式",
        "kunrei" => "训令式",
        "nihon" => "日本式",
        other => other,
    })
}

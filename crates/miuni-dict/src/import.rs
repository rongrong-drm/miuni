//! Dictionary importers for the formats Miuni recommends:
//!
//! * Rime-style `*.dict.yaml` for Chinese (used by Wanxiang and Shuishan data),
//! * Mozc `dictionary*.txt` for Japanese (the bundled Japanese source),
//! * Miuni's own generic TSV.
//!
//! Importers only convert and filter; they never download anything. Users
//! choose their own data and are responsible for its licence.

use std::fmt;
use std::path::Path;

use crate::Dictionary;

/// Source format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportFormat {
    /// Rime dictionary: `text<TAB>code[<TAB>weight]` after a YAML header.
    Rime,
    /// Mozc OSS dictionary: `reading<TAB>lid<TAB>rid<TAB>cost<TAB>surface`.
    Mozc,
    /// Miuni TSV: `code<TAB>surface<TAB>weight`.
    GenericTsv,
}

impl ImportFormat {
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "rime" | "rime-dict" | "dict-yaml" => Some(Self::Rime),
            "mozc" | "mozc-tsv" | "dictionary" => Some(Self::Mozc),
            "generic" | "generic-tsv" | "tsv" => Some(Self::GenericTsv),
            _ => None,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Rime => "rime",
            Self::Mozc => "mozc",
            Self::GenericTsv => "generic-tsv",
        }
    }

    /// Default format for a language: Rime-style YAML for Chinese, Mozc for Japanese.
    pub fn default_for_language(language: &str) -> Option<Self> {
        match language.trim().to_ascii_lowercase().as_str() {
            "zh" | "zh-cn" | "chs" | "chinese" => Some(Self::Rime),
            "ja" | "jp" | "japanese" => Some(Self::Mozc),
            _ => None,
        }
    }
}

/// Which surfaces to keep.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportFilter {
    /// CJK unified ideographs only (Chinese).
    Chinese,
    /// Unified ideographs, hiragana and katakana (Japanese).
    Japanese,
    /// Keep every non-empty surface.
    None,
}

impl ImportFilter {
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "zh" | "chinese" | "unified" => Some(Self::Chinese),
            "ja" | "japanese" | "kana" => Some(Self::Japanese),
            "none" | "all" => Some(Self::None),
            _ => None,
        }
    }

    pub fn default_for_language(language: &str) -> Option<Self> {
        match language.trim().to_ascii_lowercase().as_str() {
            "zh" | "zh-cn" | "chs" | "chinese" => Some(Self::Chinese),
            "ja" | "jp" | "japanese" => Some(Self::Japanese),
            _ => None,
        }
    }
}

/// Why an import failed. Line numbers are 1-based.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportError {
    Io(String),
    Line { line: usize, message: String },
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(message) => f.write_str(message),
            Self::Line { line, message } => write!(f, "line {line}: {message}"),
        }
    }
}

impl std::error::Error for ImportError {}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImportReport {
    /// Rows kept after filtering.
    pub rows: usize,
    /// Lines skipped because of the filter, bad codes or bad weights.
    pub skipped: usize,
}

/// Import a file.
pub fn import_file(
    path: impl AsRef<Path>,
    format: ImportFormat,
    filter: ImportFilter,
) -> Result<(Dictionary, ImportReport), ImportError> {
    let path = path.as_ref();
    let text = std::fs::read_to_string(path)
        .map_err(|error| ImportError::Io(format!("{}: {error}", path.display())))?;
    import_text(&text, format, filter)
}

/// Import a string.
pub fn import_text(
    text: &str,
    format: ImportFormat,
    filter: ImportFilter,
) -> Result<(Dictionary, ImportReport), ImportError> {
    let mut report = ImportReport::default();
    let mut dictionary = match format {
        ImportFormat::Rime => import_rime(text, &mut report)?,
        ImportFormat::Mozc => import_mozc(text, &mut report)?,
        ImportFormat::GenericTsv => {
            Dictionary::parse_tsv(text).map_err(|error| ImportError::Line {
                line: 0,
                message: error.to_string(),
            })?
        }
    };

    let before = dictionary.len();
    match filter {
        ImportFilter::Chinese => {
            dictionary.retain_unified_ideographs();
        }
        ImportFilter::Japanese => {
            dictionary.retain_japanese_text();
        }
        ImportFilter::None => {}
    }
    report.skipped += before - dictionary.len();
    report.rows = dictionary.len();
    Ok((dictionary, report))
}

fn import_rime(text: &str, report: &mut ImportReport) -> Result<Dictionary, ImportError> {
    let mut text_col = 0;
    let mut code_col = 1;
    let mut weight_col = 2;
    let mut in_columns = false;
    let mut columns: Vec<String> = Vec::new();

    let mut rows = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let line = index + 1;
        let line_text = raw.trim_end_matches('\r');
        if line_text.starts_with('#') || line_text.starts_with("---") {
            continue;
        }

        if in_columns {
            let item = line_text.trim().trim_start_matches('-').trim();
            if item.is_empty() || line_text.starts_with(|ch: char| !ch.is_whitespace() && ch != '-')
            {
                in_columns = false;
            } else {
                columns.push(item.to_ascii_lowercase());
                continue;
            }
        }
        if let Some(rest) = line_text.trim().strip_prefix("columns:") {
            in_columns = true;
            let rest = rest.trim();
            if rest.starts_with('[') && rest.ends_with(']') {
                columns = rest[1..rest.len() - 1]
                    .split(',')
                    .map(|item| item.trim().to_ascii_lowercase())
                    .filter(|item| !item.is_empty())
                    .collect();
                in_columns = false;
            }
            if !columns.is_empty() {
                apply_columns(&columns, &mut text_col, &mut code_col, &mut weight_col);
            }
            continue;
        }
        if line_text == "..." || line_text.starts_with("name:") || line_text.starts_with("version:")
        {
            if !columns.is_empty() {
                apply_columns(&columns, &mut text_col, &mut code_col, &mut weight_col);
            }
            continue;
        }

        let fields: Vec<&str> = line_text.split('\t').collect();
        if fields.len() < 2 {
            continue;
        }
        let Some(surface) = fields.get(text_col).map(|field| field.trim()) else {
            report.skipped += 1;
            continue;
        };
        let Some(code_field) = fields.get(code_col) else {
            report.skipped += 1;
            continue;
        };
        let Some(code) = normalize_code(code_field) else {
            report.skipped += 1;
            continue;
        };
        if surface.is_empty() {
            report.skipped += 1;
            continue;
        }
        let weight = match fields
            .get(weight_col)
            .map(|field| parse_weight(field))
            .transpose()
        {
            Ok(weight) => weight.unwrap_or(0),
            Err(message) => return Err(ImportError::Line { line, message }),
        };
        rows.push((code, surface.to_owned(), weight));
    }

    Ok(Dictionary::from_rows(rows))
}

fn apply_columns(
    columns: &[String],
    text_col: &mut usize,
    code_col: &mut usize,
    weight_col: &mut usize,
) {
    for (index, name) in columns.iter().enumerate() {
        match name.as_str() {
            "text" | "word" | "surface" => *text_col = index,
            "code" | "pinyin" | "reading" => *code_col = index,
            "weight" | "frequency" | "freq" => *weight_col = index,
            _ => {}
        }
    }
}

fn import_mozc(text: &str, report: &mut ImportReport) -> Result<Dictionary, ImportError> {
    let mut rows = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let line = index + 1;
        let line_text = raw.trim_end_matches('\r');
        if line_text.trim().is_empty() || line_text.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = line_text.split('\t').collect();
        if fields.len() < 5 {
            report.skipped += 1;
            continue;
        }
        let Some(reading) = normalize_reading(fields[0]) else {
            report.skipped += 1;
            continue;
        };
        let surface = fields.last().map(|field| field.trim()).unwrap_or_default();
        if surface.is_empty() {
            report.skipped += 1;
            continue;
        }
        let cost = match fields[3].trim().parse::<i64>() {
            Ok(cost) => cost.max(0) as u64,
            Err(_) => {
                return Err(ImportError::Line {
                    line,
                    message: format!("expected an integer cost, got {:?}", fields[3]),
                });
            }
        };
        // Mozc: lower cost is better; Miuni: higher weight is better.
        let weight = 1_000_000u64.saturating_sub(cost);
        rows.push((reading, surface.to_owned(), weight));
    }
    Ok(Dictionary::from_rows(rows))
}

/// Rime codes may be pinyin with spaces and tone marks, or wubi letters.
fn normalize_code(field: &str) -> Option<String> {
    let mut code = String::new();
    for ch in field.trim().chars() {
        if ch.is_whitespace() || ch == '\'' || ch == '’' {
            continue;
        }
        let ch = ch.to_ascii_lowercase();
        let mapped = match ch {
            'ā' | 'á' | 'ǎ' | 'à' | 'â' => 'a',
            'ē' | 'é' | 'ě' | 'è' | 'ê' => 'e',
            'ī' | 'í' | 'ǐ' | 'ì' => 'i',
            'ō' | 'ó' | 'ǒ' | 'ò' => 'o',
            'ū' | 'ú' | 'ǔ' | 'ù' => 'u',
            'ǖ' | 'ǘ' | 'ǚ' | 'ǜ' | 'ü' => 'v',
            'ń' | 'ň' | 'ǹ' => 'n',
            'ḿ' => 'm',
            other => other,
        };
        if mapped.is_ascii_alphanumeric()
            || miuni_cjk::is_kana(mapped)
            || matches!(mapped, 'ー' | '・')
        {
            code.push(mapped);
        } else {
            return None;
        }
    }
    (!code.is_empty()).then_some(code)
}

fn normalize_reading(field: &str) -> Option<String> {
    let mut reading = String::new();
    for ch in field.trim().chars() {
        let ch = to_hiragana(ch);
        if miuni_cjk::is_kana(ch) || matches!(ch, 'ー' | '・') {
            reading.push(ch);
        } else if !ch.is_whitespace() {
            return None;
        }
    }
    (!reading.is_empty()).then_some(reading)
}

fn to_hiragana(ch: char) -> char {
    match ch as u32 {
        0x30A1..=0x30F6 => char::from_u32(ch as u32 - 0x60).unwrap_or(ch),
        _ => ch,
    }
}

fn parse_weight(field: &str) -> Result<u64, String> {
    let field = field.trim();
    if field.is_empty() {
        return Ok(0);
    }
    let (number, percent) = match field.strip_suffix('%') {
        Some(number) => (number.trim(), true),
        None => (field, false),
    };
    if let Ok(value) = number.parse::<u64>() {
        return Ok(if percent { value * 100 } else { value });
    }
    match number.parse::<f64>() {
        Ok(value) if value.is_finite() && value >= 0.0 => {
            let scale = if percent { 100.0 } else { 1000.0 };
            Ok((value * scale).round() as u64)
        }
        _ => Err(format!("expected a non-negative weight, got {field:?}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_rime_pinyin() {
        let text = r#"# Rime dictionary
---
name: test
sort: by_weight
columns:
  - text
  - code
  - weight
...
中国	zhong guo	100
你好	ni hao	50
测试	ce shi
"#;
        let (dictionary, report) =
            import_text(text, ImportFormat::Rime, ImportFilter::Chinese).expect("import");
        assert_eq!(report.rows, 3);
        assert_eq!(
            dictionary.exact("zhongguo").first().unwrap().surface,
            "中国"
        );
        assert_eq!(dictionary.exact("nihao").first().unwrap().weight, 50);
        assert_eq!(dictionary.exact("ceshi").first().unwrap().weight, 0);
    }

    #[test]
    fn imports_rime_with_inline_columns_and_tone_marks() {
        let text = "columns: [code, text, weight]\nzhōng guó\t中国\t10\n";
        let (dictionary, _) =
            import_text(text, ImportFormat::Rime, ImportFilter::Chinese).expect("import");
        assert_eq!(
            dictionary.exact("zhongguo").first().unwrap().surface,
            "中国"
        );
    }

    #[test]
    fn imports_mozc_with_cost_as_weight() {
        let text = "かに\t1\t1\t100\t蟹\nかに\t1\t1\t500\tカニ\nabc\t1\t1\t1\tA\n";
        let (dictionary, report) =
            import_text(text, ImportFormat::Mozc, ImportFilter::Japanese).expect("import");
        assert_eq!(dictionary.exact("かに").first().unwrap().surface, "蟹");
        assert!(
            dictionary.exact("かに").first().unwrap().weight
                > dictionary.exact("かに").get(1).unwrap().weight
        );
        assert_eq!(report.rows, 2);
        assert!(report.skipped >= 1);
    }

    #[test]
    fn generic_tsv_and_filters() {
        let text = "wo\t我\t10\nwo\tA\t1\n".to_owned();
        let (dictionary, report) =
            import_text(&text, ImportFormat::GenericTsv, ImportFilter::Chinese).expect("import");
        assert_eq!(dictionary.len(), 1);
        assert_eq!(report.skipped, 1);
    }

    #[test]
    fn defaults_are_rime_for_chinese_and_mozc_for_japanese() {
        assert_eq!(
            ImportFormat::default_for_language("zh"),
            Some(ImportFormat::Rime)
        );
        assert_eq!(
            ImportFormat::default_for_language("ja"),
            Some(ImportFormat::Mozc)
        );
        assert_eq!(
            ImportFilter::default_for_language("zh"),
            Some(ImportFilter::Chinese)
        );
        assert_eq!(
            ImportFilter::default_for_language("ja"),
            Some(ImportFilter::Japanese)
        );
    }

    #[test]
    fn rime_columns_can_be_reordered() {
        let text = "columns: [text, pinyin, weight]\n中国\tzhong guo\t1\n";
        let (dictionary, _) =
            import_text(text, ImportFormat::Rime, ImportFilter::Chinese).expect("import");
        assert_eq!(
            dictionary.exact("zhongguo").first().unwrap().surface,
            "中国"
        );
    }
}

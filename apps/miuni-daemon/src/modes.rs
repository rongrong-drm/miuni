//! U mode (Unicode code points) and V mode (numbers/dates/symbols).
//!
//! The daemon only owns mode state and key routing; these functions are pure
//! conversions so they can be tested without Wayland or a keymap.

use miuni_cjk::is_unified_ideograph;

/// U mode: parse 1–6 hex digits into one character.
///
/// `cjk_only` keeps the mode focused on the CJK Unified Ideographs standard.
/// Invalid or disallowed code points produce no candidate.
pub fn u_candidates(buffer: &str, cjk_only: bool) -> Vec<String> {
    let buffer = buffer.trim();
    if buffer.is_empty() || !buffer.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Vec::new();
    }
    let significant = buffer.trim_start_matches('0');
    let significant = if significant.is_empty() {
        "0"
    } else {
        significant
    };
    if significant.len() > 6 {
        return Vec::new();
    }
    let Ok(value) = u32::from_str_radix(significant, 16) else {
        return Vec::new();
    };
    let Some(ch) = char::from_u32(value) else {
        return Vec::new();
    };
    if ch.is_control() {
        return Vec::new();
    }
    if cjk_only && !is_unified_ideograph(ch) {
        return Vec::new();
    }
    vec![ch.to_string()]
}

/// V mode: numbers, dates, times and symbol groups.
pub fn v_candidates(buffer: &str, symbols: bool) -> Vec<String> {
    let buffer = buffer.trim();
    if buffer.is_empty() {
        return Vec::new();
    }

    if symbols && buffer.len() == 1 {
        if let Some(group) = symbol_group(buffer) {
            return group.iter().map(|symbol| (*symbol).to_owned()).collect();
        }
    }

    if let Some(date) = chinese_date(buffer) {
        return vec![date];
    }
    if let Some(time) = chinese_time(buffer) {
        return vec![time];
    }
    if let Some(numbers) = chinese_numeric(buffer) {
        return numbers;
    }

    Vec::new()
}

fn symbol_group(buffer: &str) -> Option<&'static [&'static str]> {
    Some(match buffer {
        "1" => &["、", "。", "，", "．", "？", "！", "…", "—", "～", "·"],
        "2" => &["①", "②", "③", "④", "⑤", "⑥", "⑦", "⑧", "⑨", "⑩"],
        "3" => &["＋", "－", "×", "÷", "＝", "≠", "≈", "≤", "≥"],
        "4" => &["℃", "＄", "￥", "％", "‰", "°", "′", "″"],
        "5" => &["←", "↑", "→", "↓", "↔", "↕", "⇐", "⇒"],
        "6" => &["α", "β", "γ", "δ", "ε", "ζ", "η", "θ"],
        "7" => &["А", "Б", "В", "Г", "Д", "Е", "Ж", "З"],
        "8" => &["ā", "á", "ǎ", "à", "ē", "é", "ě", "è"],
        "9" => &["┌", "┬", "┐", "├", "┼", "┤", "└", "┴", "┘"],
        _ => return None,
    })
}

/// `2026-12-13`, `2026/12/13` or `2026.12.13`.
fn chinese_date(buffer: &str) -> Option<String> {
    let parts: Vec<&str> = buffer.split(['-', '/', '.']).collect();
    if parts.len() != 3 || parts[0].len() != 4 {
        return None;
    }
    if !parts
        .iter()
        .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let year: u32 = parts[0].parse().ok()?;
    let month: u32 = parts[1].parse().ok()?;
    let day: u32 = parts[2].parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    Some(format!(
        "{}年{}月{}日",
        year_digits(year),
        chinese_number(month as u64, false),
        chinese_number(day as u64, false)
    ))
}

/// `12:30` or `12:30:45`.
fn chinese_time(buffer: &str) -> Option<String> {
    let parts: Vec<&str> = buffer.split(':').collect();
    if !(2..=3).contains(&parts.len()) {
        return None;
    }
    if !parts
        .iter()
        .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let hour: u32 = parts[0].parse().ok()?;
    let minute: u32 = parts[1].parse().ok()?;
    let second: u32 = parts.get(2).map_or(Ok(0), |value| value.parse()).ok()?;
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }

    let mut out = chinese_number(hour as u64, false);
    out.push('点');
    if minute == 0 {
        out.push('整');
    } else {
        if minute < 10 {
            out.push('零');
        }
        out.push_str(&chinese_number(minute as u64, false));
        out.push('分');
    }
    if second != 0 {
        out.push_str(&chinese_number(second as u64, false));
        out.push('秒');
    }
    Some(out)
}

fn chinese_numeric(buffer: &str) -> Option<Vec<String>> {
    let negative = buffer.starts_with('-');
    let body = if negative { &buffer[1..] } else { buffer };
    if body.is_empty() {
        return None;
    }
    let (integer, fraction) = match body.split_once('.') {
        Some((integer, fraction)) => (integer, Some(fraction)),
        None => (body, None),
    };
    if integer.is_empty() || !integer.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if integer.len() > 12 {
        return None;
    }
    if let Some(fraction) = fraction {
        if fraction.is_empty() || !fraction.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
    }

    let value: u64 = integer.parse().ok()?;
    let mut lower = chinese_number(value, false);
    let mut upper = chinese_number(value, true);
    if negative {
        lower.insert(0, '负');
        upper.insert(0, '负');
    }
    if let Some(fraction) = fraction {
        lower.push('点');
        upper.push('点');
        for byte in fraction.bytes() {
            let digit = (byte - b'0') as usize;
            lower.push_str(LOWER_DIGITS[digit]);
            upper.push_str(UPPER_DIGITS[digit]);
        }
        return Some(vec![lower]);
    }
    if negative {
        return Some(vec![lower]);
    }
    if lower == upper {
        Some(vec![lower])
    } else {
        Some(vec![lower, upper])
    }
}

const LOWER_DIGITS: [&str; 10] = ["零", "一", "二", "三", "四", "五", "六", "七", "八", "九"];
const UPPER_DIGITS: [&str; 10] = ["零", "壹", "贰", "叁", "肆", "伍", "陆", "柒", "捌", "玖"];
const LOWER_UNITS: [&str; 4] = ["千", "百", "十", ""];
const UPPER_UNITS: [&str; 4] = ["仟", "佰", "拾", ""];
const BIG_UNITS: [&str; 4] = ["", "万", "亿", "兆"];

fn digits(upper: bool) -> &'static [&'static str; 10] {
    if upper { &UPPER_DIGITS } else { &LOWER_DIGITS }
}

fn units(upper: bool) -> &'static [&'static str; 4] {
    if upper { &UPPER_UNITS } else { &LOWER_UNITS }
}

fn year_digits(year: u32) -> String {
    year.to_string()
        .bytes()
        .map(|byte| {
            let digit = (byte - b'0') as usize;
            if digit == 0 {
                "〇"
            } else {
                LOWER_DIGITS[digit]
            }
        })
        .collect()
}

/// Convert 0..=9999_9999_9999 to Chinese numerals.
fn chinese_number(value: u64, upper: bool) -> String {
    if value == 0 {
        return digits(upper)[0].to_owned();
    }

    let mut groups = Vec::new();
    let mut rest = value;
    while rest > 0 {
        groups.push((rest % 10_000) as u32);
        rest /= 10_000;
    }
    if groups.len() > BIG_UNITS.len() {
        return value.to_string();
    }

    let digits = digits(upper);
    let units = units(upper);
    let mut out = String::new();
    let mut zero_pending = false;
    for index in (0..groups.len()).rev() {
        let group = groups[index];
        if group == 0 {
            if !out.is_empty() {
                zero_pending = true;
            }
            continue;
        }
        if !out.is_empty() && (zero_pending || group < 1000) {
            out.push_str(digits[0]);
        }
        zero_pending = false;

        let mut started = false;
        for (position, unit) in units.iter().enumerate() {
            let divisor = 10u32.pow(3 - position as u32);
            let digit = (group / divisor) % 10;
            if digit == 0 {
                if started {
                    zero_pending = true;
                }
                continue;
            }
            if zero_pending && started {
                out.push_str(digits[0]);
            }
            zero_pending = false;
            out.push_str(digits[digit as usize]);
            out.push_str(unit);
            started = true;
        }
        out.push_str(BIG_UNITS[index]);
    }

    if !upper {
        if let Some(rest) = out.strip_prefix("一十") {
            out = format!("十{rest}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn u_mode_accepts_cjk_and_respects_filter() {
        assert_eq!(u_candidates("4e00", true), ["一"]);
        assert_eq!(u_candidates("0004e00", true), ["一"]);
        assert_eq!(u_candidates("9fff", true), ["鿿"]);
        assert!(u_candidates("1f600", true).is_empty());
        assert_eq!(u_candidates("1f600", false), ["😀"]);
        assert!(u_candidates("110000", false).is_empty());
        assert!(u_candidates("xyz", false).is_empty());
    }

    #[test]
    fn chinese_integers_handle_zeros_and_units() {
        assert_eq!(chinese_number(0, false), "零");
        assert_eq!(chinese_number(10, false), "十");
        assert_eq!(chinese_number(11, false), "十一");
        assert_eq!(chinese_number(110, false), "一百一十");
        assert_eq!(chinese_number(1001, false), "一千零一");
        assert_eq!(chinese_number(1010, false), "一千零一十");
        assert_eq!(chinese_number(10_001, false), "一万零一");
        assert_eq!(chinese_number(1_0001_0000, false), "一亿零一万");
        assert_eq!(chinese_number(123, true), "壹佰贰拾叁");
    }

    #[test]
    fn v_mode_numbers_dates_and_times() {
        assert_eq!(v_candidates("123", false), ["一百二十三", "壹佰贰拾叁"]);
        assert_eq!(v_candidates("123.45", false), ["一百二十三点四五"]);
        assert_eq!(v_candidates("-5", false), ["负五"]);
        assert_eq!(
            v_candidates("2026-12-13", false),
            ["二〇二六年十二月十三日"]
        );
        assert_eq!(v_candidates("12:30", false), ["十二点三十分"]);
        assert_eq!(v_candidates("12:05", false), ["十二点零五分"]);
        assert_eq!(v_candidates("12:00", false), ["十二点整"]);
        assert!(v_candidates("13:99", false).is_empty());
    }

    #[test]
    fn v_mode_symbol_groups() {
        let symbols = v_candidates("1", true);
        assert!(symbols.contains(&"、".to_owned()));
        assert!(symbols.contains(&"！".to_owned()));
        assert!(!v_candidates("1", false).contains(&"、".to_owned()));
    }
}

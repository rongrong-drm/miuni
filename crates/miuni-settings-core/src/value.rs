//! Values exchanged between the settings UI and the configuration model.
//!
//! This module has no GTK dependency and is unit-tested on its own.

use miuni_config::{DefaultValue, OptionKind, OptionSpec};
use thiserror::Error;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Bool(bool),
    Integer(i64),
    Float(f64),
    Text(String),
    List(Vec<String>),
}

impl Value {
    pub fn as_bool(&self) -> Result<bool, ValueError> {
        match self {
            Self::Bool(value) => Ok(*value),
            _ => Err(ValueError::WrongType("bool")),
        }
    }

    pub fn as_integer(&self) -> Result<i64, ValueError> {
        match self {
            Self::Integer(value) => Ok(*value),
            _ => Err(ValueError::WrongType("integer")),
        }
    }

    pub fn as_float(&self) -> Result<f64, ValueError> {
        match self {
            Self::Float(value) => Ok(*value),
            _ => Err(ValueError::WrongType("float")),
        }
    }

    pub fn as_text(&self) -> Result<&str, ValueError> {
        match self {
            Self::Text(value) => Ok(value),
            _ => Err(ValueError::WrongType("text")),
        }
    }

    pub fn as_list(&self) -> Result<&[String], ValueError> {
        match self {
            Self::List(values) => Ok(values),
            _ => Err(ValueError::WrongType("list")),
        }
    }

    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Bool(_) => "bool",
            Self::Integer(_) => "integer",
            Self::Float(_) => "float",
            Self::Text(_) => "text",
            Self::List(_) => "list",
        }
    }
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum ValueError {
    #[error("expected {0}")]
    WrongType(&'static str),
    #[error("value must be between {min} and {max}")]
    Range { min: String, max: String },
    #[error("unknown value {value:?}; expected one of {allowed}")]
    Enum { value: String, allowed: String },
    #[error("empty lists are not allowed")]
    EmptyList,
    #[error("invalid colour {0:?}; expected 0xAARRGGBB")]
    Color(String),
}

/// Check a value against the schema entry for `spec`.
///
/// Colours are normalized to the `0xAARRGGBB` form the configuration file uses.
pub fn coerce(spec: &OptionSpec, value: Value) -> Result<Value, ValueError> {
    match spec.kind {
        OptionKind::Bool => value.as_bool().map(Value::Bool),
        OptionKind::Integer { min, max } => {
            let value = value.as_integer()?;
            if (min..=max).contains(&value) {
                Ok(Value::Integer(value))
            } else {
                Err(ValueError::Range {
                    min: min.to_string(),
                    max: max.to_string(),
                })
            }
        }
        OptionKind::Float { min, max } => {
            let value = value.as_float()?;
            if value.is_finite() && (min..=max).contains(&value) {
                Ok(Value::Float(value))
            } else {
                Err(ValueError::Range {
                    min: min.to_string(),
                    max: max.to_string(),
                })
            }
        }
        OptionKind::Enum { values } => {
            let text = value.as_text()?.to_owned();
            if values.contains(&text.as_str()) {
                Ok(Value::Text(text))
            } else {
                Err(ValueError::Enum {
                    value: text,
                    allowed: values.join(", "),
                })
            }
        }
        OptionKind::StringList => {
            let values = value.as_list()?.to_vec();
            if values.is_empty() {
                return Err(ValueError::EmptyList);
            }
            Ok(Value::List(values))
        }
        OptionKind::Text => value.as_text().map(|text| Value::Text(text.to_owned())),
        OptionKind::Color => {
            let text = value.as_text()?;
            let color = parse_color(text).ok_or_else(|| ValueError::Color(text.to_owned()))?;
            Ok(Value::Text(format_color(color)))
        }
    }
}

/// The default value declared in the schema.
pub fn default_value(spec: &OptionSpec) -> Value {
    match spec.default {
        DefaultValue::Bool(value) => Value::Bool(value),
        DefaultValue::Integer(value) => Value::Integer(value),
        DefaultValue::Float(value) => Value::Float(value),
        DefaultValue::Text(value) => Value::Text(value.to_owned()),
        DefaultValue::List(values) => Value::List(values.iter().map(|v| (*v).to_owned()).collect()),
    }
}

/// Parse `0xAARRGGBB`, `#RRGGBBAA`-free hex forms accepted by `miuni-config`:
/// 6 hex digits are opaque (`0xffRRGGBB`), 8 digits are `0xAARRGGBB`.
pub fn parse_color(text: &str) -> Option<u32> {
    let trimmed = text.trim();
    let digits = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .or_else(|| trimmed.strip_prefix('#'))
        .unwrap_or(trimmed);
    let value = u32::from_str_radix(digits, 16).ok()?;
    match digits.len() {
        6 => Some(0xff00_0000 | value),
        8 => Some(value),
        _ => None,
    }
}

pub fn format_color(color: u32) -> String {
    format!("0x{color:08x}")
}

/// Convert a GDK colour (components in 0..=1) to `0xAARRGGBB`.
pub fn rgba_to_color(red: f32, green: f32, blue: f32, alpha: f32) -> u32 {
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u32;
    (channel(alpha) << 24) | (channel(red) << 16) | (channel(green) << 8) | channel(blue)
}

pub fn color_to_rgba(color: u32) -> (f32, f32, f32, f32) {
    let alpha = ((color >> 24) & 0xff) as f32 / 255.0;
    let red = ((color >> 16) & 0xff) as f32 / 255.0;
    let green = ((color >> 8) & 0xff) as f32 / 255.0;
    let blue = (color & 0xff) as f32 / 255.0;
    (red, green, blue, alpha)
}

#[cfg(test)]
mod tests {
    use super::*;
    use miuni_config::find_spec;

    #[test]
    fn parses_short_and_long_colours() {
        assert_eq!(parse_color("20242c"), Some(0xff20_242c));
        assert_eq!(parse_color("#3a404bff"), Some(0x3a40_4bff));
        assert_eq!(parse_color("0xFF20242C"), Some(0xff20_242c));
        assert_eq!(parse_color("nope"), None);
    }

    #[test]
    fn rgba_round_trips() {
        let color = rgba_to_color(1.0, 0.5, 0.0, 1.0);
        let (r, g, b, a) = color_to_rgba(color);
        assert!((r - 1.0).abs() < 0.01);
        assert!((g - 0.5).abs() < 0.01);
        assert!(b.abs() < 0.01);
        assert!((a - 1.0).abs() < 0.01);
    }

    #[test]
    fn coerce_rejects_out_of_range_integers() {
        let spec = find_spec("composition.max_candidates").expect("spec");
        assert!(coerce(spec, Value::Integer(2048)).is_err());
        assert_eq!(
            coerce(spec, Value::Integer(256)).unwrap(),
            Value::Integer(256)
        );
    }

    #[test]
    fn coerce_normalizes_colours() {
        let spec = find_spec("popup.background").expect("spec");
        assert_eq!(
            coerce(spec, Value::Text("#11223344".to_owned())).unwrap(),
            Value::Text("0x11223344".to_owned())
        );
    }

    #[test]
    fn coerce_rejects_unknown_enums() {
        let spec = find_spec("ja.romaji.standard").expect("spec");
        assert!(coerce(spec, Value::Text("wade-giles".to_owned())).is_err());
    }
}

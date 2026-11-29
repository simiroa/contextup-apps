//! Turning what someone typed ("2.84 lb", "1 TB", "5000만 화소") into the spec's stored value.

use serde_json::{json, Value};

use super::error::{Error, Result};
use super::model::{Spec, SpecType};

const MAX_TEXT: usize = 500;

/// Unit families: every name with how many base units it is.
const FAMILIES: &[&[(&str, f64)]] = &[
    // mass, base gram
    &[("g", 1.0), ("kg", 1000.0), ("lb", 453.59237), ("lbs", 453.59237), ("pound", 453.59237), ("pounds", 453.59237), ("oz", 28.349523125), ("그램", 1.0), ("킬로", 1000.0), ("킬로그램", 1000.0)],
    // length, base millimetre
    &[("mm", 1.0), ("cm", 10.0), ("in", 25.4), ("inch", 25.4), ("inches", 25.4), ("\"", 25.4), ("″", 25.4), ("인치", 25.4)],
    // storage, base gigabyte (binary steps, as products are sold)
    &[("gb", 1.0), ("tb", 1024.0), ("mb", 1.0 / 1024.0), ("기가", 1.0), ("테라", 1024.0)],
    // long time, base minute
    &[("min", 1.0), ("mins", 1.0), ("minute", 1.0), ("minutes", 1.0), ("h", 60.0), ("hr", 60.0), ("hrs", 60.0), ("hour", 60.0), ("hours", 60.0), ("시간", 60.0), ("분", 1.0)],
    // short time, base millisecond
    &[("ms", 1.0), ("s", 1000.0), ("sec", 1000.0)],
    // battery charge, base mAh
    &[("mah", 1.0), ("ah", 1000.0)],
    &[("wh", 1.0)],
    // frequency, base hertz
    &[("hz", 1.0), ("khz", 1e3), ("mhz", 1e6), ("ghz", 1e9), ("헤르츠", 1.0)],
    &[("nits", 1.0), ("nit", 1.0), ("cd/m2", 1.0), ("cd/m²", 1.0), ("니트", 1.0)],
    &[("w", 1.0), ("watt", 1.0), ("watts", 1.0), ("kw", 1000.0), ("와트", 1.0)],
    // pixels, base megapixel
    &[("mp", 1.0), ("megapixel", 1.0), ("megapixels", 1.0), ("만화소", 0.01), ("백만화소", 1.0)],
    &[("usd", 1.0), ("$", 1.0), ("dollar", 1.0), ("dollars", 1.0), ("달러", 1.0), ("불", 1.0)],
    &[("%", 1.0), ("percent", 1.0), ("퍼센트", 1.0)],
    &[("fps", 1.0)],
    &[("shots", 1.0), ("shot", 1.0), ("장", 1.0), ("컷", 1.0)],
    &[("stops", 1.0), ("stop", 1.0), ("스톱", 1.0)],
    &[("x", 1.0), ("×", 1.0), ("배", 1.0)],
];

/// Spellings people use for the same unit name.
pub fn canonical_unit(unit: &str) -> String {
    match unit.trim() {
        "$" => "USD".into(),
        "hr" | "hrs" | "hours" => "h".into(),
        "inch" | "inches" | "\"" => "in".into(),
        other => other.to_string(),
    }
}

fn key(unit: &str) -> String {
    unit.to_lowercase().replace(' ', "").trim_end_matches('.').to_string()
}

fn factor(unit: &str, canonical: &str) -> Option<f64> {
    let (typed, target) = (key(unit), key(canonical));
    if typed.is_empty() || typed == target {
        return Some(1.0);
    }
    for family in FAMILIES {
        let find = |name: &str| family.iter().find(|(n, _)| *n == name).map(|(_, f)| *f);
        if let (Some(from), Some(to)) = (find(&typed), find(&target)) {
            return Some(from / to);
        }
    }
    // Counts ("3개") have no unit of their own.
    if target.is_empty() && matches!(typed.as_str(), "개" | "ea" | "pcs") {
        return Some(1.0);
    }
    None
}

/// "1,299" is thousands, "1,5" is a decimal comma.
fn number_value(text: &str) -> Option<f64> {
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => (-1.0, rest),
        None => (1.0, text),
    };
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ',') {
        return None;
    }
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    if fraction.contains(['.', ',']) {
        return None;
    }
    let clean = if whole.contains(',') {
        let parts: Vec<&str> = whole.split(',').collect();
        let thousands = parts[0].len() <= 3 && !parts[0].is_empty() && parts[1..].iter().all(|p| p.len() == 3);
        if thousands {
            format!("{}.{fraction}", parts.concat())
        } else if parts.len() == 2 && fraction.is_empty() && !digits.contains('.') && (1..=2).contains(&parts[1].len()) {
            format!("{}.{}", parts[0], parts[1])
        } else {
            return None;
        }
    } else {
        digits.to_string()
    };
    clean.trim_end_matches('.').parse::<f64>().ok().filter(|v| v.is_finite()).map(|v| v * sign)
}

/// A number typed with or without a unit, in the canonical unit of the spec.
pub fn parse_number(input: &str, canonical: &str) -> Result<f64> {
    let mut text = input.trim();
    if key(canonical) == "usd" {
        text = text.strip_prefix("US$").or_else(|| text.strip_prefix('$')).unwrap_or(text).trim_start();
    }
    let end = text
        .char_indices()
        .find(|(i, c)| !(c.is_ascii_digit() || matches!(c, '.' | ',') || (*i == 0 && *c == '-')))
        .map_or(text.len(), |(i, _)| i);
    let (number, unit) = text.split_at(end);
    let value = number_value(number).ok_or_else(|| Error::new("not_a_number", input.trim()))?;
    let unit = unit.trim();
    let factor = factor(unit, canonical).ok_or_else(|| Error::new("unknown_unit", unit))?;
    // Conversions leave long tails (2.84 lb = 1.28820… kg); three decimals are plenty.
    Ok((value * factor * 1000.0).round() / 1000.0)
}

fn squash(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace() && *c != '-').collect::<String>().to_lowercase()
}

/// The stored value for what was typed into this spec.
pub fn parse_value(spec: &Spec, input: &str) -> Result<Value> {
    let text = input.trim();
    match spec.kind {
        SpecType::Number => Ok(json!(parse_number(text, &spec.unit)?)),
        SpecType::Bool => match text.to_lowercase().as_str() {
            "yes" | "y" | "true" | "1" | "o" | "예" | "네" | "있음" => Ok(Value::Bool(true)),
            "no" | "n" | "false" | "0" | "x" | "아니오" | "아니요" | "없음" => Ok(Value::Bool(false)),
            _ => Err(Error::new("not_yes_no", text)),
        },
        SpecType::Choice => {
            let wanted = squash(text);
            spec.options
                .iter()
                .find(|o| match o {
                    super::model::ChoiceOption::Plain(s) => squash(s) == wanted,
                    super::model::ChoiceOption::Full { value, label } => {
                        squash(value) == wanted
                            || match label {
                                super::model::Label::Plain(s) => squash(s) == wanted,
                                super::model::Label::Localized { en, ko } => squash(en) == wanted || squash(ko) == wanted,
                            }
                    }
                })
                .map(|o| json!(o.value()))
                .ok_or_else(|| Error::new("unknown_option", text))
        }
        SpecType::Text => {
            if text.chars().count() > MAX_TEXT {
                return Err(Error::new("too_long", MAX_TEXT.to_string()));
            }
            Ok(json!(text))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::model::{ChoiceOption, Label};

    fn spec(kind: SpecType, unit: &str, options: &[&str]) -> Spec {
        Spec {
            id: "s".into(),
            group: "g".into(),
            label: Label::both("S"),
            kind,
            unit: unit.into(),
            scale: Some([0.0, 1.0]),
            options: options.iter().map(|o| ChoiceOption::Plain(o.to_string())).collect(),
            better: None,
        }
    }

    #[test]
    fn converts_other_units_into_the_spec_unit() {
        assert_eq!(parse_number("2.84 lb", "kg").unwrap(), 1.288);
        assert_eq!(parse_number("1290g", "kg").unwrap(), 1.29);
        assert_eq!(parse_number("1.29", "kg").unwrap(), 1.29);
        assert_eq!(parse_number("1 TB", "GB").unwrap(), 1024.0);
        assert_eq!(parse_number("512gb", "GB").unwrap(), 512.0);
        assert_eq!(parse_number("14\"", "in").unwrap(), 14.0);
        assert_eq!(parse_number("35.56 cm", "in").unwrap(), 14.0);
        assert_eq!(parse_number("90 min", "h").unwrap(), 1.5);
        assert_eq!(parse_number("14시간", "h").unwrap(), 14.0);
        assert_eq!(parse_number("5000만 화소", "MP").unwrap(), 50.0);
        assert_eq!(parse_number("5 Ah", "mAh").unwrap(), 5000.0);
    }

    #[test]
    fn reads_prices_and_separators() {
        assert_eq!(parse_number("$1,299", "USD").unwrap(), 1299.0);
        assert_eq!(parse_number("1299 USD", "USD").unwrap(), 1299.0);
        assert_eq!(parse_number("1,299,000", "USD").unwrap(), 1_299_000.0);
        assert_eq!(parse_number("1,5 kg", "kg").unwrap(), 1.5);
        assert_eq!(parse_number("3", "").unwrap(), 3.0);
    }

    #[test]
    fn refuses_what_it_cannot_read() {
        for (input, unit) in [("about 12", "h"), ("dddd", "USD"), ("", "kg"), ("1.2.3", "kg"), ("12,34,5", "kg")] {
            assert_eq!(parse_number(input, unit).unwrap_err().code, "not_a_number", "{input:?}");
        }
        assert_eq!(parse_number("12 kg", "GB").unwrap_err().code, "unknown_unit");
        // Won is not dollars: refuse rather than store a wrong price.
        assert_eq!(parse_number("1590000원", "USD").unwrap_err().code, "unknown_unit");
    }

    #[test]
    fn matches_choices_and_yes_no() {
        let wifi = spec(SpecType::Choice, "", &["Wi-Fi 5", "Wi-Fi 6", "Wi-Fi 6E"]);
        assert_eq!(parse_value(&wifi, "wifi 6e").unwrap(), json!("Wi-Fi 6E"));
        assert_eq!(parse_value(&wifi, "Wi-Fi 9").unwrap_err().code, "unknown_option");
        let tb = spec(SpecType::Bool, "", &[]);
        assert_eq!(parse_value(&tb, "있음").unwrap(), json!(true));
        assert_eq!(parse_value(&tb, "No").unwrap(), json!(false));
        assert_eq!(parse_value(&tb, "maybe").unwrap_err().code, "not_yes_no");
    }
}

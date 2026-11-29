//! Turning what someone typed ("2.84 lb", "1 TB", "5000만 화소", "159만원") into the spec's
//! stored value.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::error::{Error, Result};
use super::model::{Amount, Product, Spec, SpecType};

const MAX_TEXT: usize = 500;

/// Won per dollar until the user sets their own.
pub const DEFAULT_KRW_PER_USD: f64 = 1400.0;
/// The rates the settings accept: a typo such as 14000 or 140 is refused, not used.
pub const KRW_PER_USD_RANGE: std::ops::RangeInclusive<f64> = 100.0..=10_000.0;

/// The currency prices are typed and shown in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Currency {
    #[serde(rename = "USD")]
    Usd,
    #[serde(rename = "KRW")]
    Krw,
}

impl Currency {
    pub fn code(self) -> &'static str {
        match self {
            Currency::Usd => "USD",
            Currency::Krw => "KRW",
        }
    }
}

/// How prices are read: the currency of a bare number, and the rate that turns won into the
/// dollars every template price scale is in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Money {
    pub currency: Currency,
    pub krw_per_usd: f64,
}

impl Default for Money {
    fn default() -> Self {
        Money { currency: Currency::Usd, krw_per_usd: DEFAULT_KRW_PER_USD }
    }
}

/// Price specs are stored in dollars; that is the unit their scales are written in.
pub fn is_price(spec: &Spec) -> bool {
    spec.kind == SpecType::Number && key(&spec.unit) == "usd"
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Unit families: every name with how many base units it is.
const FAMILIES: &[&[(&str, f64)]] = &[
    // mass, base gram
    &[("g", 1.0), ("kg", 1000.0), ("lb", 453.59237), ("lbs", 453.59237), ("pound", 453.59237), ("pounds", 453.59237), ("oz", 28.349523125), ("그램", 1.0), ("킬로", 1000.0), ("킬로그램", 1000.0)],
    // length, base millimetre
    &[("mm", 1.0), ("cm", 10.0), ("in", 25.4), ("inch", 25.4), ("inches", 25.4), ("\"", 25.4), ("″", 25.4), ("”", 25.4), ("인치", 25.4)],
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

/// Every unit name that converts into `canonical`, for finding one in running text.
pub fn spellings(canonical: &str) -> Vec<&'static str> {
    let target = key(canonical);
    FAMILIES.iter().find(|family| family.iter().any(|(name, _)| *name == target)).map(|family| family.iter().map(|(name, _)| *name).collect()).unwrap_or_default()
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

const DOLLAR_PREFIXES: &[&str] = &["us$", "usd", "$"];
const WON_PREFIXES: &[&str] = &["krw", "₩", "￦"];
const DOLLAR_SUFFIXES: &[&str] = &["usd", "dollars", "dollar", "달러", "불"];
const WON_SUFFIXES: &[&str] = &["krw", "won", "원"];
/// Korean counting words: "159만", "1억 2,000만", "3천".
const COUNTING_WORDS: &[(char, f64)] = &[('억', 1e8), ('만', 1e4), ('천', 1e3)];

/// A price as typed: the amount and its currency. A bare number is in `default`; counting
/// words without a currency mean won.
fn parse_amount(input: &str, default: Currency) -> Result<(f64, Currency)> {
    let raw = input.trim();
    let mut text = raw.to_lowercase();
    let mut said = None;
    let mut mark = |currency: Currency| -> Result<()> {
        match said {
            Some(other) if other != currency => Err(Error::new("unknown_unit", raw)),
            _ => {
                said = Some(currency);
                Ok(())
            }
        }
    };
    for (prefixes, currency) in [(DOLLAR_PREFIXES, Currency::Usd), (WON_PREFIXES, Currency::Krw)] {
        if let Some(rest) = prefixes.iter().find_map(|p| text.strip_prefix(p)) {
            text = rest.trim_start().to_string();
            mark(currency)?;
        }
    }
    for (suffixes, currency) in [(DOLLAR_SUFFIXES, Currency::Usd), (WON_SUFFIXES, Currency::Krw)] {
        if let Some(rest) = suffixes.iter().find_map(|s| text.strip_suffix(s)) {
            text = rest.trim_end().to_string();
            mark(currency)?;
        }
    }

    let mut total = 0.0;
    let mut counted = false;
    let mut rest = text.trim();
    if rest.is_empty() {
        return Err(Error::new("not_a_number", raw));
    }
    while !rest.is_empty() {
        let end = rest.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ',')).unwrap_or(rest.len());
        if end == 0 {
            return Err(Error::new(if total == 0.0 && !counted { "not_a_number" } else { "unknown_unit" }, rest));
        }
        let number = number_value(&rest[..end]).ok_or_else(|| Error::new("not_a_number", raw))?;
        rest = rest[end..].trim_start();
        match COUNTING_WORDS.iter().find(|(word, _)| rest.starts_with(*word)) {
            Some((word, size)) => {
                total += number * size;
                counted = true;
                rest = rest[word.len_utf8()..].trim_start();
            }
            None if rest.is_empty() => total += number,
            None => return Err(Error::new("unknown_unit", rest)),
        }
    }
    let currency = said.unwrap_or(if counted { Currency::Krw } else { default });
    Ok((total, currency))
}

/// A price for a dollar spec: dollars as typed, or won converted at the library's rate with the
/// won amount kept beside it.
pub fn parse_price(input: &str, money: &Money) -> Result<(f64, Option<Amount>)> {
    match parse_amount(input, money.currency)? {
        (dollars, Currency::Usd) => Ok((round2(dollars), None)),
        (won, Currency::Krw) => Ok((round2(won / money.krw_per_usd), Some(Amount { value: won, currency: Currency::Krw.code().into() }))),
    }
}

/// The stored value and, for a price typed in won, the amount as typed.
pub fn parse_spec(spec: &Spec, input: &str, money: &Money) -> Result<(Value, Option<Amount>)> {
    if is_price(spec) {
        let (dollars, amount) = parse_price(input, money)?;
        return Ok((json!(dollars), amount));
    }
    Ok((parse_value(spec, input)?, None))
}

/// Prices typed in won follow the current rate: their dollar value is worked out again on every
/// read, so changing the rate needs no rewrite of the library.
pub fn reprice(product: &mut Product, money: &Money) {
    for stored in product.specs.values_mut() {
        if let Some(amount) = &stored.amount {
            if amount.currency == Currency::Krw.code() && amount.value.is_finite() {
                stored.value = Some(json!(round2(amount.value / money.krw_per_usd)));
            }
        }
    }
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
        // Won is not dollars here (the importer's path): refuse rather than store a wrong price.
        // Prices typed in the app go through parse_price, which knows the rate.
        assert_eq!(parse_number("1590000원", "USD").unwrap_err().code, "unknown_unit");
    }

    #[test]
    fn reads_prices_in_won_and_dollars() {
        use Currency::{Krw, Usd};
        for (input, default, amount, currency) in [
            ("1,590,000원", Usd, 1_590_000.0, Krw),
            ("₩1,590,000", Usd, 1_590_000.0, Krw),
            ("KRW 1590000", Usd, 1_590_000.0, Krw),
            ("159만원", Usd, 1_590_000.0, Krw),
            ("159만 9천 원", Usd, 1_599_000.0, Krw),
            ("1억 2,000만", Usd, 120_000_000.0, Krw),
            ("1.5만", Usd, 15_000.0, Krw),
            ("1590000", Krw, 1_590_000.0, Krw),
            ("1299", Usd, 1299.0, Usd),
            ("$1,299", Krw, 1299.0, Usd),
            ("US$ 1,299.50", Krw, 1299.5, Usd),
            ("1299 달러", Krw, 1299.0, Usd),
            ("1299 USD", Krw, 1299.0, Usd),
        ] {
            assert_eq!(parse_amount(input, default).unwrap(), (amount, currency), "{input:?}");
        }
        for input in ["", "원", "about 12", "-5"] {
            assert_eq!(parse_amount(input, Krw).unwrap_err().code, "not_a_number", "{input:?}");
        }
        for input in ["$100원", "12 kg", "159만 kg"] {
            assert_eq!(parse_amount(input, Krw).unwrap_err().code, "unknown_unit", "{input:?}");
        }

        let money = Money { currency: Krw, krw_per_usd: 1400.0 };
        let (dollars, amount) = parse_price("1,590,000", &money).unwrap();
        assert_eq!(dollars, 1135.71);
        assert_eq!(amount, Some(Amount { value: 1_590_000.0, currency: "KRW".into() }));
        assert_eq!(parse_price("$1,299", &money).unwrap(), (1299.0, None));

        // Only dollar specs are prices; a user template that counts in won keeps its plain unit.
        let price = spec(SpecType::Number, "USD", &[]);
        assert_eq!(parse_spec(&price, "159만원", &money).unwrap().0, json!(1135.71));
        let won_spec = spec(SpecType::Number, "원", &[]);
        assert_eq!(parse_spec(&won_spec, "1590000", &money).unwrap(), (json!(1_590_000.0), None));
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

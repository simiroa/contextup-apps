//! Reading spec values from a screenshot with a vision model in Ollama.
//!
//! The model only proposes. It converts units on its own, drops them, and can invent a whole
//! page, so a number is taken from the words it quoted rather than from its answer, every
//! proposal is checked here, and nothing is stored until the user accepts it
//! (`Library::apply_capture`). The only server ever contacted is the Ollama one.

use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde::ser::{SerializeMap, Serializer};
use serde::Serialize;
use serde_json::{json, Map, Value};

use super::error::{Error, Result};
use super::model::{Amount, ChoiceOption, Label, Spec, SpecType, Template};
use super::store::{read_picture, Library};
use super::units::{self, Money};

/// This computer's Ollama. Not "localhost": that tries ::1 first, where Ollama does not listen
/// by default, and Windows takes two seconds to find out.
pub const DEFAULT_URL: &str = "http://127.0.0.1:11434";

/// "Ollama is not running" has to show up quickly.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
/// A large model loading for the first time and reading a long page takes minutes.
const REPLY_TIMEOUT: Duration = Duration::from_secs(600);
const MAX_REPLY: usize = 200_000;
const MAX_STREAM: u64 = 8 * 1024 * 1024;
const MAX_QUOTE: usize = 200;
/// A model's own confidence is nearly always close to 1, whether it is right or not. A reading
/// stays below the 0.85 from which a value's chip looks sure.
const SURE_AT_MOST: f64 = 0.8;
const DOUBTFUL_AT_MOST: f64 = 0.5;

// ---------------------------------------------------------------- what the page asks for

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct VisionModel {
    pub name: String,
    /// Billions of parameters, 0 when Ollama does not say.
    pub size: f64,
}

#[derive(Debug, Serialize)]
pub struct Models {
    pub models: Vec<VisionModel>,
    pub chosen: Option<String>,
}

/// One value the model found, after the checks.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Reading {
    pub spec: String,
    /// The words in the capture the value was read from.
    pub quote: String,
    /// What the unit converter is given, e.g. "2.84 lb".
    pub input: String,
    /// The value in the spec's unit; none when it cannot be applied.
    pub value: Option<Value>,
    /// A price read in won: `value` is it in dollars at the current rate.
    pub amount: Option<Amount>,
    pub error: Option<Error>,
    /// Which check failed, when the user should look twice: "unit_assumed", "not_in_quote"
    /// or "differs".
    pub warning: Option<&'static str>,
    pub confidence: f64,
}

#[derive(Debug, Serialize)]
pub struct Capture {
    pub readings: Vec<Reading>,
    /// The picture as a data: URL, to check the readings against.
    pub image: String,
    pub model: String,
    pub seconds: u64,
}

/// The installed models that can look at pictures, and the one to offer first.
pub fn models(library: &Library) -> Result<Models> {
    let settings = library.settings();
    let models = Ollama::new(&settings.ollama_url)?.vision_models()?;
    let chosen = preferred(&models, &settings.capture_model).map(str::to_string);
    Ok(Models { models, chosen })
}

/// Read one capture for one product. Nothing about the product changes.
pub fn read(library: &Library, product_id: &str, path: &Path, model: &str, cancel: &AtomicBool) -> Result<Capture> {
    let template = library.template(&library.product(product_id)?.template)?;
    let (bytes, mime) = read_picture(path)?;
    let ollama = Ollama::new(&library.settings().ollama_url)?;
    let started = Instant::now();
    let reply = ollama.chat(model, &template, &bytes, cancel)?;
    let readings = parse_reply(&template, &reply, &library.settings().money())?;
    // Remembering the choice is a convenience; failing to does not lose the readings.
    if let Err(e) = library.remember_capture_model(model) {
        log::warn!("could not remember the model: {e}");
    }
    Ok(Capture {
        readings,
        image: format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(&bytes)),
        model: model.to_string(),
        seconds: started.elapsed().as_secs(),
    })
}

/// The saved model if it is still installed, else the largest one not made for translating.
pub fn preferred<'a>(models: &'a [VisionModel], saved: &str) -> Option<&'a str> {
    if let Some(found) = models.iter().find(|m| m.name == saved) {
        return Some(&found.name);
    }
    models
        .iter()
        .max_by(|a, b| {
            let general = |m: &VisionModel| !m.name.contains("translate");
            general(a).cmp(&general(b)).then(a.size.total_cmp(&b.size))
        })
        .map(|m| m.name.as_str())
}

// ---------------------------------------------------------------- the Ollama client

pub struct Ollama {
    base: String,
    agent: ureq::Agent,
}

impl Ollama {
    /// `url` empty means the default. Only plain http: this is for an Ollama of one's own.
    pub fn new(url: &str) -> Result<Self> {
        let url = url.trim();
        let base = if url.is_empty() { DEFAULT_URL } else { url }.trim_end_matches('/').to_string();
        if !base.starts_with("http://") {
            return Err(Error::new("ollama_url", base));
        }
        let config = ureq::Agent::config_builder()
            // No proxy and no redirects: the picture goes to this address and nowhere else.
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .timeout_global(Some(REPLY_TIMEOUT))
            .build();
        Ok(Self { base, agent: ureq::Agent::new_with_config(config) })
    }

    fn failure(&self, error: ureq::Error) -> Error {
        match error {
            ureq::Error::Timeout(ureq::Timeout::Connect) => Error::new("ollama_off", &self.base),
            ureq::Error::Timeout(_) => Error::new("ollama_timeout", &self.base),
            ureq::Error::ConnectionFailed | ureq::Error::HostNotFound => Error::new("ollama_off", &self.base),
            ureq::Error::Io(e) if matches!(e.kind(), std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::TimedOut | std::io::ErrorKind::HostUnreachable | std::io::ErrorKind::NetworkUnreachable) => {
                Error::new("ollama_off", &self.base)
            }
            other => Error::new("ollama_error", other.to_string()),
        }
    }

    fn json(&self, response: ureq::http::Response<ureq::Body>) -> Result<Value> {
        let status = response.status().as_u16();
        let mut text = String::new();
        response
            .into_body()
            .into_reader()
            .take(MAX_STREAM)
            .read_to_string(&mut text)
            .map_err(|e| Error::new("ollama_error", e.to_string()))?;
        if status != 200 {
            return Err(refusal(status, &text));
        }
        // Something else answering on the port is not Ollama.
        serde_json::from_str(&text).map_err(|_| Error::new("ollama_error", format!("{}: {}", self.base, clip(&text))))
    }

    pub fn vision_models(&self) -> Result<Vec<VisionModel>> {
        let response = self.agent.get(format!("{}/api/tags", self.base)).call().map_err(|e| self.failure(e))?;
        let tags = self.json(response)?;
        let listed = tags["models"].as_array().ok_or_else(|| Error::new("ollama_error", &self.base))?;
        let mut found = Vec::new();
        for model in listed {
            let Some(name) = model["name"].as_str() else { continue };
            let capabilities = match model.get("capabilities") {
                Some(c) => c.clone(),
                // Older servers only say it per model.
                None => {
                    let response = self
                        .agent
                        .post(format!("{}/api/show", self.base))
                        .header("Content-Type", "application/json")
                        .send(json!({ "model": name }).to_string())
                        .map_err(|e| self.failure(e))?;
                    self.json(response)?["capabilities"].clone()
                }
            };
            if capabilities.as_array().is_some_and(|c| c.iter().any(|v| v == "vision")) {
                let size = model["details"]["parameter_size"].as_str().map_or(0.0, billions);
                found.push(VisionModel { name: name.to_string(), size });
            }
        }
        found.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(found)
    }

    /// Ask about one picture; the reply is the model's text. It is streamed so that `cancel`
    /// can drop the connection, which makes Ollama stop working on it.
    pub fn chat(&self, model: &str, template: &Template, image: &[u8], cancel: &AtomicBool) -> Result<String> {
        let body = request(model, template, image)?;
        let response = self
            .agent
            .post(format!("{}/api/chat", self.base))
            .header("Content-Type", "application/json")
            .send(body)
            .map_err(|e| self.failure(e))?;
        let status = response.status().as_u16();
        if status != 200 {
            let mut text = String::new();
            let _ = response.into_body().into_reader().take(MAX_STREAM).read_to_string(&mut text);
            return Err(refusal(status, &text));
        }
        let mut content = String::new();
        for line in BufReader::new(response.into_body().into_reader().take(MAX_STREAM)).lines() {
            if cancel.load(Ordering::SeqCst) {
                return Err(Error::new("cancelled", ""));
            }
            let line = line.map_err(|e| match e.kind() {
                std::io::ErrorKind::TimedOut => Error::new("ollama_timeout", &self.base),
                _ => Error::new("ollama_error", e.to_string()),
            })?;
            if line.trim().is_empty() {
                continue;
            }
            let chunk: Value = serde_json::from_str(&line).map_err(|_| Error::new("bad_reply", clip(&line)))?;
            if let Some(error) = chunk["error"].as_str() {
                return Err(Error::new("ollama_error", error));
            }
            content.push_str(chunk["message"]["content"].as_str().unwrap_or(""));
            if content.len() > MAX_REPLY {
                return Err(Error::new("bad_reply", "too long"));
            }
            if chunk["done"] == true {
                return if cancel.load(Ordering::SeqCst) { Err(Error::new("cancelled", "")) } else { Ok(content) };
            }
        }
        Err(Error::new("bad_reply", "the reply ended early"))
    }
}

/// Ollama says why in the body: {"error": "model 'x' not found"}.
fn refusal(status: u16, body: &str) -> Error {
    let reason = serde_json::from_str::<Value>(body).ok().and_then(|v| v["error"].as_str().map(str::to_string));
    match reason {
        Some(reason) if status == 404 && reason.contains("not found") => Error::new("model_missing", reason),
        Some(reason) => Error::new("ollama_error", reason),
        None => Error::new("ollama_error", format!("HTTP {status}")),
    }
}

fn billions(text: &str) -> f64 {
    let text = text.trim();
    let (number, scale) = match text.char_indices().last() {
        Some((i, 'B' | 'b')) => (&text[..i], 1.0),
        Some((i, 'M' | 'm')) => (&text[..i], 0.001),
        _ => (text, 0.0),
    };
    number.parse::<f64>().unwrap_or(0.0) * scale
}

// ---------------------------------------------------------------- the question

fn both(label: &Label) -> String {
    match label {
        Label::Localized { en, ko } if !ko.is_empty() => format!("{en} / {ko}"),
        other => other.en().to_string(),
    }
}

pub fn prompt(template: &Template) -> String {
    let specs: String = template
        .specs
        .iter()
        .map(|s| {
            let kind = match s.kind {
                SpecType::Number if units::is_price(s) => "the price as printed, with its currency sign or word".to_string(),
                SpecType::Number if s.unit.is_empty() => "a plain count".to_string(),
                SpecType::Number => format!("a number with its unit as printed, stored in {}", s.unit),
                SpecType::Bool => "yes or no".to_string(),
                SpecType::Choice => format!("one of: {}", s.options.iter().map(ChoiceOption::value).collect::<Vec<_>>().join(" | ")),
                SpecType::Text => "text".to_string(),
            };
            format!("- {}: {} ({kind})\n", s.id, both(&s.label))
        })
        .collect();
    format!(
        "The image is a screenshot of a web page that sells or reviews one product ({name}).\n\
         Transcribe the specifications of that product that are written in the image.\n\n\
         Specs:\n{specs}\n\
         Answer with a JSON object that has one entry per spec id you can find, each with:\n\
         - \"quote\": the characters from the image that state this value, copied exactly, with the unit\n\
         - \"value\": only this spec's value. For a number: the digits followed by the unit exactly as printed, \
         for example \"850 g\" or \"27인치\" - never convert, never drop the unit, never a whole line\n\
         - \"confidence\": 0 to 1\n\
         Leave out every spec that is not written in the image. Never guess or use outside knowledge. \
         Ignore other products shown on the page.",
        name = both(&template.name),
    )
}

/// The JSON schema of the answer. Written with structs so the order stays: the model reads the
/// quote off the picture before it states the value.
#[derive(Serialize)]
struct Schema<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    properties: Entries<'a>,
}

struct Entries<'a>(&'a [Spec]);

impl Serialize for Entries<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for spec in self.0 {
            let allowed = match spec.kind {
                SpecType::Bool => Some(vec!["yes", "no"]),
                SpecType::Choice => Some(spec.options.iter().map(ChoiceOption::value).collect()),
                _ => None,
            };
            let entry = Entry {
                kind: "object",
                properties: Fields { quote: Plain { kind: "string" }, value: Limited { kind: "string", allowed }, confidence: Plain { kind: "number" } },
                required: ["quote", "value", "confidence"],
            };
            map.serialize_entry(&spec.id, &entry)?;
        }
        map.end()
    }
}

#[derive(Serialize)]
struct Entry<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    properties: Fields<'a>,
    required: [&'static str; 3],
}

#[derive(Serialize)]
struct Fields<'a> {
    quote: Plain,
    value: Limited<'a>,
    confidence: Plain,
}

#[derive(Serialize)]
struct Plain {
    #[serde(rename = "type")]
    kind: &'static str,
}

#[derive(Serialize)]
struct Limited<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    #[serde(rename = "enum", skip_serializing_if = "Option::is_none")]
    allowed: Option<Vec<&'a str>>,
}

#[derive(Serialize)]
struct Message {
    role: &'static str,
    content: String,
    images: [String; 1],
}

#[derive(Serialize)]
struct Chat<'a> {
    model: &'a str,
    messages: [Message; 1],
    stream: bool,
    /// Thinking models otherwise spend minutes and may leave the answer empty.
    think: bool,
    format: Schema<'a>,
    options: Value,
}

fn request(model: &str, template: &Template, image: &[u8]) -> Result<String> {
    let chat = Chat {
        model,
        messages: [Message { role: "user", content: prompt(template), images: [base64::engine::general_purpose::STANDARD.encode(image)] }],
        stream: true,
        think: false,
        format: Schema { kind: "object", properties: Entries(&template.specs) },
        // Room for a long page: its picture alone can be thousands of tokens.
        options: json!({ "temperature": 0, "num_ctx": 16384, "num_predict": 4096 }),
    };
    Ok(serde_json::to_string(&chat)?)
}

// ---------------------------------------------------------------- the answer

/// The first JSON object in a reply that may be wrapped in thoughts, fences or chatter.
fn object_in(reply: &str) -> Option<Map<String, Value>> {
    let text = reply.rfind("</think>").map_or(reply, |i| &reply[i + "</think>".len()..]);
    text.match_indices('{').take(40).find_map(|(i, _)| match serde_json::Deserializer::from_str(&text[i..]).into_iter::<Value>().next() {
        Some(Ok(Value::Object(map))) => Some(map),
        _ => None,
    })
}

fn clip(text: &str) -> String {
    text.trim().chars().take(MAX_QUOTE).collect()
}

fn scalar(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => if *b { "yes" } else { "no" }.to_string(),
        Some(Value::Array(items)) => items.iter().map(|v| scalar(Some(v))).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", "),
        _ => String::new(),
    }
}

fn confidence_of(value: Option<&Value>) -> f64 {
    let number = match value {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => s.trim().trim_end_matches('%').trim().parse().ok(),
        _ => None,
    };
    match number.filter(|n: &f64| n.is_finite()) {
        Some(n) if n > 1.0 => (n / 100.0).min(1.0),
        Some(n) => n.max(0.0),
        None => DOUBTFUL_AT_MOST,
    }
}

/// What a model writes when it has nothing to say, although told to leave the spec out.
fn says_nothing(text: &str) -> bool {
    matches!(text.to_lowercase().as_str(), "" | "-" | "n/a" | "na" | "null" | "unknown" | "not stated" | "not specified" | "not visible" | "not found")
}

/// Check a model's reply against the template. The order is the template's. `money` says how
/// a price without a currency is read, and the rate for won.
pub fn parse_reply(template: &Template, reply: &str, money: &Money) -> Result<Vec<Reading>> {
    let bad = || Error::new("bad_reply", clip(reply));
    let object = object_in(reply).ok_or_else(bad)?;
    if object.is_empty() {
        return Ok(Vec::new());
    }
    // The asked shape is {spec: entry}; {"specs": [{"id": …}]} is the usual other one.
    let wrapped = if template.spec("specs").is_none() { object.get("specs") } else { None };
    let entries: Vec<(&str, &Value)> = match wrapped {
        Some(Value::Array(items)) if items.is_empty() => return Ok(Vec::new()),
        Some(Value::Array(items)) => items.iter().filter_map(|item| Some((item.get("id")?.as_str()?, item))).collect(),
        Some(Value::Object(map)) => map.iter().map(|(k, v)| (k.as_str(), v)).collect(),
        _ => object.iter().map(|(k, v)| (k.as_str(), v)).collect(),
    };
    if !entries.iter().any(|(id, _)| template.spec(id).is_some()) {
        return Err(bad());
    }
    let mut readings: Vec<Reading> = Vec::new();
    for spec in &template.specs {
        let best = entries
            .iter()
            .filter(|(id, _)| *id == spec.id)
            .filter_map(|(_, entry)| reading(spec, entry, money))
            // The first of two equally sure ones.
            .reduce(|best, next| if next.confidence > best.confidence { next } else { best });
        readings.extend(best);
    }
    Ok(readings)
}

fn reading(spec: &Spec, entry: &Value, money: &Money) -> Option<Reading> {
    let (quote, mut value, confidence) = match entry {
        Value::Object(map) => (
            clip(&scalar(map.get("quote").or_else(|| map.get("text")))),
            scalar(map.get("value")),
            confidence_of(map.get("confidence")),
        ),
        other => (String::new(), scalar(Some(other)), DOUBTFUL_AT_MOST),
    };
    if says_nothing(&value) {
        return None;
    }
    value = value.chars().take(500).collect();
    let mut reading = Reading { spec: spec.id.clone(), quote, input: value.clone(), value: None, amount: None, error: None, warning: None, confidence };
    match interpret(spec, &reading.quote, &value, money) {
        Ok((input, warning)) => match units::parse_spec(spec, &input, money) {
            Ok((parsed, amount)) => {
                reading.value = Some(parsed);
                reading.amount = amount;
                reading.input = input;
                reading.warning = warning;
            }
            Err(e) => reading.error = Some(e),
        },
        Err(e) => reading.error = Some(e),
    }
    reading.confidence = confidence.min(if reading.warning.is_some() { DOUBTFUL_AT_MOST } else { SURE_AT_MOST });
    Some(reading)
}

/// The text to hand to the converter, and what the user should look at twice.
fn interpret(spec: &Spec, quote: &str, value: &str, money: &Money) -> Result<(String, Option<&'static str>)> {
    let seen = |what: &str| (quote.is_empty() || !mentions(quote, what)).then_some("not_in_quote");
    match spec.kind {
        SpecType::Number if units::is_price(spec) => price(quote, value, money),
        SpecType::Number => number(spec, quote, value),
        SpecType::Bool => units::parse_value(spec, value).map(|v| (if v == true { "yes" } else { "no" }.to_string(), None)),
        SpecType::Choice => {
            let chosen = match units::parse_value(spec, value) {
                Ok(v) => v.as_str().unwrap_or_default().to_string(),
                Err(e) => option_in(spec, value).ok_or(e)?,
            };
            let named = spec.options.iter().find(|o| o.value() == chosen).is_some_and(|o| names(o).iter().any(|n| mentions(quote, n)));
            Ok((chosen, (!named).then_some("not_in_quote")))
        }
        SpecType::Text => Ok((value.to_string(), seen(value))),
    }
}

fn names(option: &ChoiceOption) -> Vec<&str> {
    match option {
        ChoiceOption::Plain(s) => vec![s],
        ChoiceOption::Full { value, label: Label::Plain(s) } => vec![value, s],
        ChoiceOption::Full { value, label: Label::Localized { en, ko } } => [value, en, ko].into_iter().map(String::as_str).filter(|s| !s.is_empty()).collect(),
    }
}

/// Whether `text` names `wanted` as a word of its own, however it is spaced or hyphenated.
fn mentions(text: &str, wanted: &str) -> bool {
    let counts = |c: &char| !c.is_whitespace() && *c != '-';
    let text: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
    let wanted: Vec<char> = wanted.chars().filter(counts).flat_map(char::to_lowercase).collect();
    !wanted.is_empty()
        && (0..text.len()).any(|start| {
            if start > 0 && text[start - 1].is_ascii_alphanumeric() && wanted[0].is_ascii_alphanumeric() {
                return false;
            }
            let mut at = start;
            for c in &wanted {
                while at > start && text.get(at).is_some_and(|t| !counts(t)) {
                    at += 1;
                }
                if text.get(at) != Some(c) {
                    return false;
                }
                at += 1;
            }
            !text.get(at).is_some_and(|t| t.is_ascii_alphanumeric() && wanted[wanted.len() - 1].is_ascii_alphanumeric())
        })
}

/// The one option named inside a longer text ("3K" in "2880 x 1800 (3K) OLED").
fn option_in(spec: &Spec, text: &str) -> Option<String> {
    let found: Vec<(usize, &str)> = spec
        .options
        .iter()
        .filter_map(|o| names(o).into_iter().filter(|n| mentions(text, n)).map(|n| n.chars().count()).max().map(|len| (len, o.value())))
        .collect();
    let longest = found.iter().map(|(len, _)| *len).max()?;
    let mut best = found.iter().filter(|(len, _)| *len == longest);
    let first = best.next()?;
    best.next().is_none().then(|| first.1.to_string())
}

// ---------------------------------------------------------------- numbers

/// A number written somewhere in a text.
struct Written<'a> {
    /// Where it starts, in bytes.
    start: usize,
    number: &'a str,
    /// The text right after it, leading spaces removed.
    after: &'a str,
}

impl Written<'_> {
    fn amount(&self) -> Option<f64> {
        units::parse_number(self.number, "").ok()
    }

    /// The letters that follow it: its unit, if it has one.
    fn word(&self) -> &str {
        let end = self.after.find(|c: char| !(c.is_alphabetic() || matches!(c, '%' | '"' | '″' | '”'))).unwrap_or(self.after.len());
        &self.after[..end]
    }

    /// The text for the converter, when what is written with it converts into `unit`.
    fn in_unit(&self, unit: &str) -> Option<String> {
        let mut spellings = units::spellings(unit);
        spellings.push(unit);
        // "mins" before "min", "만화소" before "mp".
        spellings.sort_by_key(|s| std::cmp::Reverse(s.chars().count()));
        spellings.into_iter().find(|s| starts_with_unit(self.after, s)).map(|s| format!("{} {s}", self.number))
    }
}

/// Whether `text` begins with this unit. Korean unit names may be written with spaces.
fn starts_with_unit(text: &str, unit: &str) -> bool {
    let mut chars = text.chars().peekable();
    for wanted in unit.chars() {
        if !wanted.is_ascii() {
            while chars.peek() == Some(&' ') {
                chars.next();
            }
        }
        if !chars.next().is_some_and(|c| c.to_lowercase().eq(wanted.to_lowercase())) {
            return false;
        }
    }
    // "g" is not the start of "GHz", nor "s" of "stops".
    !(unit.ends_with(|c: char| c.is_ascii_alphabetic()) && chars.peek().is_some_and(char::is_ascii_alphanumeric))
}

fn written(text: &str) -> Vec<Written<'_>> {
    let bytes = text.as_bytes();
    let digit = |i: usize| bytes.get(i).is_some_and(u8::is_ascii_digit);
    let mut found = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        // The digits of "LPDDR5X" are part of a name, not a quantity.
        if !digit(i) || (i > 0 && bytes[i - 1].is_ascii_alphabetic()) {
            i += 1;
            while digit(i) && i > 0 && digit(i - 1) {
                i += 1;
            }
            continue;
        }
        let mut end = i + 1;
        while digit(end) || (matches!(bytes.get(end), Some(b',' | b'.')) && digit(end + 1)) {
            end += 1;
        }
        let mut after = text[end..].trim_start_matches([' ', '\u{a0}']);
        // "14-inch" is 14 inches; "14-16" stays a range.
        if let Some(rest) = after.strip_prefix('-').filter(|r| r.starts_with(char::is_alphabetic)) {
            after = rest;
        }
        found.push(Written { start: i, number: &text[i..end], after });
        i = end;
    }
    found
}

/// The money this is written in, when it is neither won nor dollars.
fn other_currency(text: &str) -> Option<&'static str> {
    for (sign, name) in [('€', "€"), ('£', "£"), ('¥', "¥"), ('￥', "¥")] {
        if text.contains(sign) {
            return Some(name);
        }
    }
    if let Some(code) = ["EUR", "GBP", "JPY", "CNY"].into_iter().find(|code| written(text).iter().any(|w| starts_with_unit(w.after, code)) || mentions(text, code)) {
        return Some(code);
    }
    written(text).iter().find_map(|w| ["엔", "위안"].into_iter().find(|unit| w.after.starts_with(unit)))
}

/// One price as written, "₩1,590,000" or "159만 9천원".
struct Price<'a> {
    text: &'a str,
    /// It says which money it is in.
    marked: bool,
}

fn prices(text: &str) -> Vec<Price<'_>> {
    // Only ascii changes case, so positions stay the same.
    let lower = text.to_ascii_lowercase();
    let counting = |c: &char| matches!(c, '억' | '만' | '천');
    let mut found = Vec::new();
    let mut taken = 0;
    for w in written(text) {
        if w.start < taken || w.after.starts_with('%') {
            continue;
        }
        let head = lower[..w.start].trim_end();
        let sign = ["us$", "usd", "krw", "$", "₩", "￦"].into_iter().find(|s| head.ends_with(s) && head.len() >= taken + s.len());
        let begin = sign.map_or(w.start, |s| head.len() - s.len());
        let mut end = w.start + w.number.len();
        let mut marked = sign.is_some();
        // "1억 2,000만", "159만 9천"
        while let Some(word) = text[end..].trim_start().chars().next().filter(counting) {
            end = text.len() - text[end..].trim_start().len() + word.len_utf8();
            marked = true;
            let rest = text[end..].trim_start();
            let after_digits = rest.trim_start_matches(|c: char| c.is_ascii_digit() || c == ',' || c == '.');
            if after_digits.len() == rest.len() || !after_digits.trim_start().starts_with(|c: char| counting(&c)) {
                break;
            }
            end = text.len() - after_digits.len();
        }
        let tail = lower[end..].trim_start();
        if let Some(word) = ["dollars", "dollar", "usd", "krw", "won", "달러", "원", "불"].into_iter().find(|w| tail.starts_with(w)) {
            end = text.len() - tail.len() + word.len();
            marked = true;
        }
        taken = end;
        found.push(Price { text: &text[begin..end], marked });
    }
    found
}

/// A price spec: won or dollars, taken from the quote. The result names its currency, so a
/// later change of the currency setting does not change what it means.
fn price(quote: &str, value: &str, money: &Money) -> Result<(String, Option<&'static str>)> {
    let read = |p: &Price| units::parse_price(p.text, money).ok();
    // The number as it stands, in whatever money it is.
    let face = |(dollars, amount): &(f64, Option<Amount>)| amount.as_ref().map_or(*dollars, |a| a.value);
    let written_out = |(dollars, amount): &(f64, Option<Amount>)| amount.as_ref().map_or_else(|| format!("${dollars}"), |a| format!("{}원", a.value));

    let stated = prices(value);
    let said = stated.iter().find(|p| p.marked).or_else(|| stated.first()).and_then(|p| Some((p.marked, read(p)?)));
    let quoted = prices(quote);

    let marked: Vec<(f64, Option<Amount>)> = quoted.iter().filter(|p| p.marked).filter_map(read).collect();
    if !marked.is_empty() {
        let agrees = |q: &&(f64, Option<Amount>)| {
            said.as_ref().is_some_and(|(has_money, s)| if *has_money { (s.0 - q.0).abs() <= q.0 * 0.02 } else { face(s) == face(q) })
        };
        let picked = marked.iter().find(agrees);
        return Ok((written_out(picked.unwrap_or(&marked[0])), picked.is_none().then_some("differs")));
    }
    if let Some(currency) = other_currency(quote).or_else(|| other_currency(value)) {
        return Err(Error::new("other_currency", currency));
    }
    // The quote names no money: the model's reading of it, to be looked at.
    let (has_money, said) = said.ok_or_else(|| Error::new("not_a_number", value))?;
    let quoted_it = quoted.iter().filter_map(read).any(|q| face(&q) == face(&said));
    let warning = if quoted_it && !has_money { "unit_assumed" } else { "not_in_quote" };
    Ok((written_out(&said), Some(warning)))
}

/// A number spec. The quote is what the capture says; the model's value is only its reading.
fn number(spec: &Spec, quote: &str, value: &str) -> Result<(String, Option<&'static str>)> {
    let unit = spec.unit.as_str();
    let quoted = written(quote);
    let stated = written(value);
    let unreadable = || Error::new("not_a_number", value);

    // A count has no unit to find, and a long line has too many numbers to pick one from.
    if unit.is_empty() {
        let count = units::parse_number(value, "")?;
        // A stated count stands alone. One that matches a number among several was counted up,
        // or is part of a name: the 4 of "Thunderbolt 4 x 2, HDMI 2.1".
        let stated = quoted.len() == 1 && quoted[0].amount() == Some(count);
        return Ok((value.to_string(), (!stated).then_some("not_in_quote")));
    }

    let convert = |input: &str| units::parse_number(input, unit).ok();
    let from_quote: Vec<(&Written, String)> = quoted.iter().filter_map(|w| Some((w, w.in_unit(unit)?))).collect();

    // The model's own number: the one it gave a fitting unit, else its first.
    let said = stated.iter().find(|w| w.in_unit(unit).is_some()).or_else(|| stated.first());
    let said_converted = said.and_then(|w| w.in_unit(unit)).and_then(|input| convert(&input));
    let agrees = |w: &Written, input: &str| {
        said.is_some_and(|s| s.amount() == w.amount())
            || matches!((said_converted, convert(input)), (Some(a), Some(b)) if (a - b).abs() <= b.abs() * 0.02)
    };

    if !from_quote.is_empty() {
        let picked = from_quote.iter().find(|(w, input)| agrees(w, input));
        let (_, input) = picked.unwrap_or(&from_quote[0]);
        return Ok((input.clone(), picked.is_none().then_some("differs")));
    }

    let said = said.ok_or_else(unreadable)?;
    let same_number: Vec<&Written> = quoted.iter().filter(|w| w.amount() == said.amount()).collect();
    // The capture states it in something else ("72Wh" where hours are asked): do not relabel it.
    if let Some(w) = same_number.iter().find(|w| !w.word().is_empty()) {
        return Err(Error::new("unknown_unit", w.word()));
    }
    if let Some(input) = said.in_unit(unit) {
        return Ok((input, Some("not_in_quote")));
    }
    if !said.word().is_empty() {
        return Err(Error::new("unknown_unit", said.word()));
    }
    let warning = if same_number.is_empty() { "not_in_quote" } else { "unit_assumed" };
    Ok((said.number.to_string(), Some(warning)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::templates::builtins;
    use crate::library::testing::temp_dir;
    use std::io::Write;
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use crate::library::units::Currency;

    /// Parsed with dollars as the setting, 1,400 won to the dollar.
    fn parse(template: &Template, reply: &str) -> Result<Vec<Reading>> {
        parse_reply(template, reply, &Money::default())
    }

    fn won(readings: &[Reading]) -> Option<f64> {
        by_spec(readings, "price").amount.as_ref().map(|a| a.value)
    }

    fn template(id: &str) -> Template {
        builtins().into_iter().find(|t| t.id == id).unwrap()
    }

    fn by_spec<'a>(readings: &'a [Reading], spec: &str) -> &'a Reading {
        readings.iter().find(|r| r.spec == spec).unwrap_or_else(|| panic!("no reading for {spec}"))
    }

    fn value(readings: &[Reading], spec: &str) -> Value {
        by_spec(readings, spec).value.clone().unwrap_or_else(|| panic!("{spec}: {:?}", by_spec(readings, spec).error))
    }

    fn code(readings: &[Reading], spec: &str) -> &'static str {
        let reading = by_spec(readings, spec);
        assert!(reading.value.is_none(), "{spec}: {:?}", reading.value);
        reading.error.as_ref().unwrap().code
    }

    // The two fixtures are what qwen3.5:9b and qwen3.5:4b answered about a Korean test page
    // that says 2.84 lb, 16GB, Wi-Fi 6E and ₩1,590,000.
    #[test]
    fn reads_a_models_reply_into_the_template_units() {
        let readings = parse(&template("laptop"), include_str!("../../tests/fixtures/capture_reply_9b.json")).unwrap();
        assert_eq!(value(&readings, "size"), json!(14.0));
        assert_eq!(value(&readings, "res"), json!("3K"));
        assert_eq!(value(&readings, "bright"), json!(400.0));
        assert_eq!(value(&readings, "refresh"), json!(120.0));
        assert_eq!(value(&readings, "cpu"), json!("Intel Core Ultra 7 258V"));
        assert_eq!(value(&readings, "memory"), json!(16.0));
        assert_eq!(value(&readings, "storage"), json!(512.0));
        assert_eq!(value(&readings, "battery"), json!(18.0));
        assert_eq!(value(&readings, "weight"), json!(1.288));
        assert_eq!(value(&readings, "wifi"), json!("Wi-Fi 6E"));
        assert_eq!(value(&readings, "tb"), json!(true));
        // A count it made up is flagged; won are kept beside their dollar value.
        assert_eq!(by_spec(&readings, "ports").warning, Some("not_in_quote"));
        assert_eq!(by_spec(&readings, "ports").confidence, 0.5);
        assert_eq!((value(&readings, "price"), won(&readings)), (json!(1135.71), Some(1_590_000.0)));
        assert_eq!(by_spec(&readings, "price").input, "1590000원");
        assert_eq!(by_spec(&readings, "price").warning, None);
        // In the template's order, and never as sure as the model claims.
        let ids: Vec<&str> = readings.iter().map(|r| r.spec.as_str()).collect();
        assert_eq!(&ids[..3], ["size", "res", "bright"]);
        assert!(readings.iter().all(|r| r.confidence <= SURE_AT_MOST));
        assert_eq!(by_spec(&readings, "size").confidence, 0.8);
        assert_eq!(by_spec(&readings, "size").warning, None);
    }

    #[test]
    fn trusts_the_quote_over_the_models_own_conversion() {
        let readings = parse(&template("laptop"), include_str!("../../tests/fixtures/capture_reply_4b.json")).unwrap();
        // It said "1.3 kg" and "$1,080"; the page says "2.84 lb" and won.
        assert_eq!(value(&readings, "weight"), json!(1.288));
        assert_eq!(by_spec(&readings, "weight").input, "2.84 lb");
        assert_eq!((value(&readings, "price"), won(&readings)), (json!(1135.71), Some(1_590_000.0)));
        assert_eq!(by_spec(&readings, "price").warning, Some("differs"));
        assert_eq!(value(&readings, "size"), json!(14.0));
        // "4" is right, but only by counting: the quote's 4 is "Thunderbolt 4".
        assert_eq!((value(&readings, "ports"), by_spec(&readings, "ports").warning), (json!(4.0), Some("not_in_quote")));
    }

    #[test]
    fn reads_the_other_reply_shape_with_whole_lines_as_values() {
        let reply = r#"```json
        {"specs": [
          {"id": "size", "text": "화면 크기", "value": "14인치 (35.6cm)", "confidence": 0.99},
          {"id": "res", "text": "디스플레이", "value": "2880 x 1800 (3K) OLED, 400니트, 주사율 120Hz", "confidence": 99},
          {"id": "bright", "text": "디스플레이", "value": "2880 x 1800 (3K) OLED, 400니트, 주사율 120Hz", "confidence": "90%"},
          {"id": "battery", "text": "배터리", "value": "72Wh, 동영상 재생 최대 18시간"},
          {"id": "memory", "value": 16, "confidence": 0.2},
          {"id": "memory", "value": "32GB", "text": "32GB", "confidence": 0.8},
          {"id": "colour", "value": "red"},
          {"id": "gpu", "value": "N/A"},
          {"id": "tb", "value": true}
        ]}
        ```"#;
        let readings = parse(&template("laptop"), reply).unwrap();
        assert_eq!(value(&readings, "size"), json!(14.0));
        assert_eq!(by_spec(&readings, "size").warning, Some("not_in_quote"));
        assert_eq!(value(&readings, "res"), json!("3K"));
        assert_eq!(value(&readings, "bright"), json!(400.0));
        assert_eq!(value(&readings, "battery"), json!(18.0));
        assert_eq!(value(&readings, "memory"), json!(32.0), "the surer of two");
        assert_eq!(value(&readings, "tb"), json!(true));
        assert!(!readings.iter().any(|r| r.spec == "gpu" || r.spec == "colour"));
    }

    #[test]
    fn does_not_relabel_a_number_stated_in_something_else() {
        let reply = r#"{
          "battery": {"quote": "72Wh", "value": "72 h", "confidence": 1},
          "weight": {"quote": "2.84 근", "value": "2.84 kg", "confidence": 1},
          "storage": {"quote": "저장 공간 1", "value": "1", "confidence": 1},
          "size": {"quote": "14-inch class", "value": "14 inch", "confidence": 1},
          "refresh": {"quote": "up to 120 Hz or 60Hz", "value": "165 Hz", "confidence": 1},
          "price": {"quote": "€1,299", "value": "$1,299", "confidence": 1},
          "wifi": {"quote": "무선 지원", "value": "Wi-Fi 9", "confidence": 1},
          "tb": {"quote": "USB4", "value": "maybe", "confidence": 1},
          "memory": {"quote": "LPDDR5X", "value": "plenty", "confidence": 1}
        }"#;
        let readings = parse(&template("laptop"), reply).unwrap();
        assert_eq!(code(&readings, "battery"), "unknown_unit");
        assert_eq!(code(&readings, "weight"), "unknown_unit");
        assert_eq!(by_spec(&readings, "storage").warning, Some("unit_assumed"));
        assert_eq!(value(&readings, "size"), json!(14.0));
        assert_eq!(by_spec(&readings, "size").warning, None, "\"14-inch\" states the unit");
        assert_eq!(value(&readings, "refresh"), json!(120.0));
        assert_eq!(by_spec(&readings, "refresh").warning, Some("differs"));
        assert_eq!(code(&readings, "price"), "other_currency");
        assert_eq!(code(&readings, "wifi"), "unknown_option");
        assert_eq!(code(&readings, "tb"), "not_yes_no");
        assert_eq!(code(&readings, "memory"), "not_a_number");
    }

    #[test]
    fn reads_won_and_dollar_prices_as_pages_write_them() {
        let laptop = template("laptop");
        let read = |quote: &str, value: &str, currency| {
            let reply = json!({"price": {"quote": quote, "value": value, "confidence": 1}}).to_string();
            let readings = parse_reply(&laptop, &reply, &Money { currency, krw_per_usd: 1400.0 }).unwrap();
            let price = by_spec(&readings, "price").clone();
            (price.input, price.warning, price.error.map(|e| e.code))
        };
        let fine = |input: &str| (input.to_string(), None, None);
        use Currency::{Krw, Usd};
        assert_eq!(read("159만원", "159만원", Usd), fine("1590000원"));
        assert_eq!(read("판매가 159만 9천 원", "1599000", Usd), fine("1599000원"));
        assert_eq!(read("20% 1,590,000원 (무이자 12개월 월 132,500원)", "1,590,000", Usd), fine("1590000원"));
        assert_eq!(read("₩1,790,000 ₩1,590,000", "₩1,590,000", Usd), fine("1590000원"));
        assert_eq!(read("USD 1,299.50", "$1,299.50", Krw), fine("$1299.5"));
        // No money named: the setting's, and said so.
        assert_eq!(read("1,590,000", "1590000", Krw), ("1590000원".into(), Some("unit_assumed"), None));
        assert_eq!(read("1,299", "1299", Usd), ("$1299".into(), Some("unit_assumed"), None));
        assert_eq!(read("가격", "$1,299", Krw), ("$1299".into(), Some("not_in_quote"), None));
        assert_eq!(read("1,299 EUR", "1299", Krw).2, Some("other_currency"));
        assert_eq!(read("12,800엔", "12800", Krw).2, Some("other_currency"));
        assert_eq!(read("가격 문의", "문의", Krw).2, Some("not_a_number"));
    }

    #[test]
    fn reads_units_and_prices_as_pages_write_them() {
        let phone = r#"{
          "battery": {"quote": "5,000mAh 대용량", "value": "5000", "confidence": 1},
          "main_mp": {"quote": "5000만 화소 카메라", "value": "5000만 화소", "confidence": 1},
          "size": {"quote": "6.7” OLED", "value": "6.7”", "confidence": 1},
          "price": {"quote": "$1,299 (₩1,790,000)", "value": "$1,299", "confidence": 1},
          "water": {"quote": "IP68 방수", "value": "IP68", "confidence": 1}
        }"#;
        let readings = parse(&template("phone"), phone).unwrap();
        assert_eq!(value(&readings, "battery"), json!(5000.0));
        assert_eq!(value(&readings, "main_mp"), json!(50.0));
        assert_eq!(value(&readings, "size"), json!(6.7));
        assert_eq!(value(&readings, "price"), json!(1299.0));
        assert_eq!(value(&readings, "water"), json!("IP68"));
        assert!(readings.iter().all(|r| r.warning.is_none()), "{readings:?}");
        let camera = parse(&template("camera"), r#"{"af_points": {"quote": "759-point AF", "value": "759", "confidence": 1}}"#).unwrap();
        assert_eq!((value(&camera, "af_points"), by_spec(&camera, "af_points").warning), (json!(759.0), None));
        assert!(mentions("HDR 400 인증", "HDR400"));
        assert!(!mentions("Wi-Fi 6E (802.11ax)", "Wi-Fi 6"));
    }

    #[test]
    fn junk_is_refused_with_one_clear_code() {
        let laptop = template("laptop");
        for junk in ["", "I cannot see the image.", "{", "[1, 2]", r#"{"error": "no image"}"#, r#"{"weight": "#, r#"{"specs": [{"name": "weight"}]}"#] {
            assert_eq!(parse(&laptop, junk).unwrap_err().code, "bad_reply", "{junk:?}");
        }
        assert!(parse(&laptop, "{}").unwrap().is_empty(), "nothing found is not an error");
        assert!(parse(&laptop, r#"{"specs": []}"#).unwrap().is_empty());
        let wrapped = "<think>maybe {\"weight\": 9}</think>\nHere you go:\n{\"weight\": \"1.2 kg\"}\nHope this helps!";
        assert_eq!(value(&parse(&laptop, wrapped).unwrap(), "weight"), json!(1.2));
    }

    #[test]
    fn asks_for_every_spec_in_order_and_limits_choices() {
        let laptop = template("laptop");
        let question = prompt(&laptop);
        assert!(question.contains("- weight: Weight / 무게 (a number with its unit as printed, stored in kg)"), "{question}");
        assert!(question.contains("one of: Wi-Fi 5 | Wi-Fi 6 | Wi-Fi 6E | Wi-Fi 7"));
        let body = request("m", &laptop, b"png").unwrap();
        let at = |what: &str| body.find(what).unwrap_or_else(|| panic!("{what}"));
        assert!(at(r#""size":{"type":"object""#) < at(r#""price":{"type":"object""#));
        assert!(body.contains(r#""quote":{"type":"string"},"value":{"type":"string","enum":["yes","no"]}"#));
        assert!(body.contains(r#""think":false"#) && body.contains(r#""images":["cG5n"]"#));
    }

    #[test]
    fn offers_the_saved_model_else_the_largest_general_one() {
        let model = |name: &str, size| VisionModel { name: name.into(), size };
        let models = [model("qwen3.5:4b", 4.7), model("translategemma:12b", 12.2), model("qwen3.5:9b", 9.7)];
        assert_eq!(preferred(&models, ""), Some("qwen3.5:9b"));
        assert_eq!(preferred(&models, "qwen3.5:4b"), Some("qwen3.5:4b"));
        assert_eq!(preferred(&models, "removed:1b"), Some("qwen3.5:9b"));
        assert_eq!(preferred(&models[1..2], ""), Some("translategemma:12b"));
        assert_eq!(preferred(&[], "x"), None);
        assert_eq!((billions("9.7B"), billions("?")), (9.7, 0.0));
        assert!((billions("475.29M") - 0.47529).abs() < 1e-9);
    }

    // ------------------------------------------------------------ against a stand-in server

    /// Serves the given (status, body) replies to one connection each and keeps the requests.
    fn server(replies: Vec<(u16, String)>) -> (u16, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        std::thread::spawn(move || {
            for (status, body) in replies {
                let Ok((stream, _)) = listener.accept() else { return };
                let mut reader = BufReader::new(stream);
                let mut head = String::new();
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = n.trim().parse().unwrap_or(0);
                    }
                    head.push_str(&line);
                }
                let mut sent = vec![0; length];
                let _ = reader.read_exact(&mut sent);
                log.lock().unwrap().push(head + &String::from_utf8_lossy(&sent));
                let reply = format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = reader.get_mut().write_all(reply.as_bytes());
            }
        });
        (port, seen)
    }

    fn client(port: u16) -> Ollama {
        Ollama::new(&format!("http://127.0.0.1:{port}")).unwrap()
    }

    fn chunks(parts: &[&str]) -> String {
        let mut body: String = parts.iter().map(|p| format!("{}\n", json!({"message": {"content": p}, "done": false}))).collect();
        body.push_str(&format!("{}\n", json!({"message": {"content": ""}, "done": true})));
        body
    }

    #[test]
    fn says_clearly_when_ollama_is_not_there_or_answers_badly() {
        let laptop = template("laptop");
        let no = AtomicBool::new(false);
        let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        assert_eq!(client(closed).vision_models().unwrap_err().code, "ollama_off");
        assert_eq!(client(closed).chat("m", &laptop, b"x", &no).unwrap_err().code, "ollama_off");

        let (port, _) = server(vec![
            (404, r#"{"error":"model 'm' not found"}"#.into()),
            (500, r#"{"error":"out of memory"}"#.into()),
            (200, "<html>something else</html>".into()),
            (200, chunks(&["{\"weight\""])[..20].to_string()),
            (200, "{\"error\":\"runner crashed\"}\n".into()),
        ]);
        let chat = || client(port).chat("m", &laptop, b"x", &no).unwrap_err();
        assert_eq!(chat().code, "model_missing");
        assert_eq!(chat(), Error::new("ollama_error", "out of memory"));
        assert_eq!(chat().code, "bad_reply");
        assert_eq!(chat().code, "bad_reply");
        assert_eq!(chat(), Error::new("ollama_error", "runner crashed"));

        assert_eq!(Ollama::new("https://example.com").err().unwrap().code, "ollama_url");
    }

    #[test]
    fn joins_the_streamed_reply_and_stops_when_cancelled() {
        let laptop = template("laptop");
        let (port, seen) = server(vec![(200, chunks(&["{\"weight\":", "\"1.2 kg\"}"])), (200, chunks(&["a", "b"]))]);
        // Someone may set "localhost", which can resolve to ::1 first.
        let local = Ollama::new(&format!("http://localhost:{port}/")).unwrap();
        assert_eq!(local.chat("m", &laptop, b"x", &AtomicBool::new(false)).unwrap(), "{\"weight\":\"1.2 kg\"}");
        assert_eq!(client(port).chat("m", &laptop, b"x", &AtomicBool::new(true)).unwrap_err().code, "cancelled");
        assert!(seen.lock().unwrap()[0].starts_with("POST /api/chat "));
    }

    #[test]
    fn lists_only_models_that_can_see() {
        let tags = r#"{"models":[
          {"name":"seer:9b","details":{"parameter_size":"9.7B"},"capabilities":["completion","vision"]},
          {"name":"talker:8b","capabilities":["completion"]},
          {"name":"old:4b","details":{"parameter_size":"4B"}}]}"#;
        let (port, seen) = server(vec![(200, tags.into()), (200, r#"{"capabilities":["vision"]}"#.into())]);
        let models = client(port).vision_models().unwrap();
        let names: Vec<&str> = models.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["old:4b", "seer:9b"]);
        assert!(seen.lock().unwrap()[1].starts_with("POST /api/show "));
    }

    /// Against the Ollama on this computer:
    /// `VERSUSUP_CAPTURE=<picture> [VERSUSUP_MODEL=<name>] cargo test -p versus_up real_capture -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_capture() {
        // Without a picture (a laptop page) there is nothing to do: other ignored tests are run
        // with their own variables.
        let Ok(shot) = std::env::var("VERSUSUP_CAPTURE") else { return };
        let dir = temp_dir("real-capture");
        let library = Library::open(&dir).unwrap();
        let product = library.create_product("laptop", "A").unwrap();
        let offered = models(&library).unwrap();
        let model = std::env::var("VERSUSUP_MODEL").ok().or(offered.chosen).expect("no vision model installed");
        let capture = read(&library, &product.id, Path::new(&shot), &model, &AtomicBool::new(false)).unwrap();
        println!("{model}: {} values in {} s (installed: {:?})", capture.readings.len(), capture.seconds, offered.models);
        for r in &capture.readings {
            let value = r.value.as_ref().map_or(String::new(), Value::to_string);
            println!("  {:10} {value:28} won={:?} warning={:?} error={:?} <- {:?}", r.spec, r.amount.as_ref().map(|a| a.value), r.warning, r.error.as_ref().map(|e| e.code), r.quote);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_reading_changes_nothing_and_remembers_the_model() {
        let dir = temp_dir("capture");
        let library = Library::open(&dir).unwrap();
        let product = library.create_product("laptop", "A").unwrap();
        let (port, _) = server(vec![(200, chunks(&[r#"{"weight":{"quote":"2.84 lb","value":"2.84 lb","confidence":1}}"#]))]);
        std::fs::write(dir.join("settings.json"), json!({"ollama_url": format!("http://127.0.0.1:{port}")}).to_string()).unwrap();
        let shot = dir.join("shot.png");
        std::fs::write(&shot, b"\x89PNG fake").unwrap();

        let capture = read(&library, &product.id, &shot, "seer:9b", &AtomicBool::new(false)).unwrap();
        assert_eq!(capture.readings.len(), 1);
        assert!(capture.image.starts_with("data:image/png;base64,"));
        assert!(library.product(&product.id).unwrap().specs.is_empty());
        assert_eq!(library.settings().capture_model, "seer:9b");
        assert!(library.settings().ollama_url.starts_with("http://127.0.0.1:"), "remembering the model keeps the address");
        assert_eq!(read(&library, &product.id, &dir.join("page.pdf"), "m", &AtomicBool::new(false)).unwrap_err().code, "not_an_image");
        let _ = std::fs::remove_dir_all(dir);
    }
}

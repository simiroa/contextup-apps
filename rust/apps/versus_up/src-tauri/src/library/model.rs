//! What the library keeps on disk: templates, products and comparisons, all plain JSON.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Usage id of the sliders the user makes per comparison; a template may not use it.
pub const MY_USAGE: &str = "mine";
pub const MAX_COMPARED: usize = 4;
pub const SCHEMA: u32 = 1;

fn schema_default() -> u32 {
    SCHEMA
}

/// A display text: one string, or one per language.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum Label {
    Plain(String),
    Localized {
        en: String,
        #[serde(default)]
        ko: String,
    },
}

impl Label {
    pub fn both(text: &str) -> Self {
        Label::Plain(text.to_string())
    }

    pub fn en(&self) -> &str {
        match self {
            Label::Plain(s) => s,
            Label::Localized { en, .. } => en,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.en().trim().is_empty()
    }
}

impl Default for Label {
    fn default() -> Self {
        Label::Plain(String::new())
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SpecType {
    /// Stored in the spec's unit and scored on its absolute scale.
    Number,
    /// Yes or no.
    Bool,
    /// One of the options, listed from worst to best.
    Choice,
    /// Shown, never scored.
    Text,
}

/// A choice: either the text itself, or a stored value with its own label.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum ChoiceOption {
    Plain(String),
    Full { value: String, label: Label },
}

impl ChoiceOption {
    pub fn value(&self) -> &str {
        match self {
            ChoiceOption::Plain(s) => s,
            ChoiceOption::Full { value, .. } => value,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Spec {
    pub id: String,
    pub group: String,
    pub label: Label,
    #[serde(rename = "type")]
    pub kind: SpecType,
    /// The unit a number is stored in ("kg", "GB", "USD", …).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub unit: String,
    /// `[worst, best]`: worst scores 0, best scores 10. Reversed numbers mean "less is better".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<ChoiceOption>,
    /// For yes/no: false when "no" is the better answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub better: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Group {
    pub id: String,
    pub label: Label,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Usage {
    pub id: String,
    pub label: Label,
    pub weights: BTreeMap<String, f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Template {
    #[serde(default = "schema_default")]
    pub schema: u32,
    pub id: String,
    pub name: Label,
    /// laptop, camera, phone, monitor, headphones; anything else gets a generic icon.
    #[serde(default)]
    pub icon: String,
    /// The spec shown as the price in headings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price_spec: Option<String>,
    /// The specs offered as "My criteria" sliders.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub my_specs: Vec<String>,
    pub groups: Vec<Group>,
    pub specs: Vec<Spec>,
    #[serde(default)]
    pub usages: Vec<Usage>,
    #[serde(skip_deserializing, default)]
    pub builtin: bool,
}

impl Template {
    pub fn spec(&self, id: &str) -> Option<&Spec> {
        self.specs.iter().find(|s| s.id == id)
    }
}

/// Where a value came from.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    #[default]
    You,
    Capture,
    Ai,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct SpecValue {
    /// A number, a yes/no, or a text. Null when the original text could not be read: the spec
    /// then counts as missing, but what was written is not lost.
    #[serde(default)]
    pub value: Option<Value>,
    #[serde(default)]
    pub source: Source,
    #[serde(default = "one")]
    pub confidence: f64,
    /// The text as it was typed or read, before unit conversion.
    #[serde(default)]
    pub original: String,
    /// A price typed in another currency than the spec's (won into a dollar spec). `value` is
    /// it converted at the library's rate, worked out again whenever the product is read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<Amount>,
}

fn one() -> f64 {
    1.0
}

/// An amount of money in its own currency ("KRW").
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Amount {
    pub value: f64,
    pub currency: String,
}

/// A sentence someone wrote: a verdict, a pro or a con.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Remark {
    pub text: String,
    #[serde(default)]
    pub source: Source,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Product {
    pub schema: u32,
    /// The file name without .json; the field in the file is ignored.
    pub id: String,
    pub name: String,
    pub template: String,
    /// A file name inside library/images.
    pub image: Option<String>,
    pub specs: BTreeMap<String, SpecValue>,
    pub verdict: Option<Remark>,
    pub pros: Vec<Remark>,
    pub cons: Vec<Remark>,
    pub notes: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Comparison {
    pub schema: u32,
    pub id: String,
    pub name: String,
    pub template: String,
    /// Up to four product ids.
    pub products: Vec<String>,
    /// The usage the page is scored for ("mine" for the sliders).
    pub usage: String,
    /// Slider levels 0–5 of "My criteria".
    pub my_weights: BTreeMap<String, u8>,
    pub created_at: String,
    pub updated_at: String,
}

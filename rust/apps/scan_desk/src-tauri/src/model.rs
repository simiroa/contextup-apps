//! What a batch of pages is, as it is saved and as the window sees it.

use std::path::PathBuf;

use doc_imaging::geometry::Quad;
use serde::{Deserialize, Serialize};

pub const FULL: Quad = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];

/// An error the window can show: `kind` picks the sentence, `detail` is what the system said.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Problem {
    pub kind: String,
    pub detail: String,
}

impl Problem {
    pub fn new(kind: &str, detail: impl ToString) -> Self {
        Self { kind: kind.into(), detail: detail.to_string() }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Split {
    #[default]
    Auto,
    One,
    Two,
}

/// How one picture is made into page pictures before reading.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Fix {
    /// Read the picture as it is: no corner correction.
    pub raw: bool,
    /// Normalized corners on the turned picture.
    pub corners: Quad,
    pub quarter_turns: u8,
    pub grayscale: bool,
    pub split: Split,
    /// Where a two-page spread is cut, 0..1 across the corrected picture.
    pub split_x: f64,
    /// The right-hand page comes first (vertical writing).
    pub right_first: bool,
}

impl Default for Fix {
    fn default() -> Self {
        Self { raw: true, corners: FULL, quarter_turns: 0, grayscale: false, split: Split::Auto, split_x: 0.5, right_first: false }
    }
}

/// What looking at the picture suggested. The user's `Fix` wins over this.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Seen {
    pub corners_found: bool,
    /// The corners found took in only one side of the picture, so nothing was cut off.
    pub one_side: bool,
    /// Two pages side by side.
    pub two: bool,
    /// Wide enough to be two pages, but not sure.
    pub maybe_two: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    #[default]
    Waiting,
    Reading,
    Done,
    Failed,
}

/// One document: one page, or one side of a spread.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Part {
    pub file: String,
    /// "looped", "truncated", "empty", "differs".
    pub flags: Vec<String>,
    /// A second reading was kept for comparison.
    pub other: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Page {
    pub id: u32,
    pub source: PathBuf,
    /// 0-based page of a PDF.
    pub pdf_page: Option<u32>,
    /// The thumbnail was made and the picture looked at.
    pub prepared: bool,
    pub seen: Seen,
    pub fix: Fix,
    pub status: Status,
    pub parts: Vec<Part>,
    /// "no_corners", "maybe_two".
    pub flags: Vec<String>,
    pub reviewed: bool,
    pub error: Option<Problem>,
    pub seconds: f64,
    /// Counts changes to `fix`, so a reading made with an older one is dropped.
    pub revision: u32,
}

impl Page {
    pub fn splits(&self) -> bool {
        match self.fix.split {
            Split::One => false,
            Split::Two => true,
            Split::Auto => self.seen.two,
        }
    }

    /// The window applies the same rule.
    #[cfg(test)]
    pub fn needs_check(&self) -> bool {
        self.status == Status::Done && !self.reviewed && (!self.flags.is_empty() || self.parts.iter().any(|p| !p.flags.is_empty()))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Job {
    pub id: String,
    pub name: String,
    /// Where the Markdown files go.
    pub output: PathBuf,
    pub next_page: u32,
    pub pages: Vec<Page>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "lowercase")]
pub enum EngineKind {
    #[default]
    Ollama,
    /// A local server that speaks the OpenAI chat API (LM Studio, llama.cpp, vLLM).
    Openai,
    /// The OCR built into Windows.
    Windows,
    /// PaddleOCR on the processor, inside this app (models downloaded on request).
    Ppocr,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Engine {
    pub kind: EngineKind,
    /// A model name; for Windows OCR, a language tag.
    pub model: String,
    /// Empty means the usual address.
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub engine: Engine,
    /// Reads every page again and marks the pages where the two disagree.
    pub second: Option<Engine>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_users_split_choice_wins() {
        let mut page = Page { seen: Seen { two: true, ..Default::default() }, ..Default::default() };
        assert!(page.splits());
        page.fix.split = Split::One;
        assert!(!page.splits());
    }
}

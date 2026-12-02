//! Errors the UI words itself (by `code`), with the English detail from the reader behind them.

use std::fmt::Display;

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    /// The file cannot be read or decoded.
    Read,
    Cmyk,
    Duotone,
    /// Lab, multichannel, indexed or bitmap PSD.
    ColorMode,
    /// 32 bits per channel.
    Depth32,
    /// Nothing to trace: no layer was chosen, or the picture is fully transparent.
    Empty,
    NoLayers,
    NoOutputs,
    Write,
    /// A newer preview request replaced this one.
    Stale,
}

#[derive(Debug, Clone, Serialize)]
pub struct Error {
    pub code: Code,
    pub detail: String,
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn new(code: Code) -> Self {
        Self { code, detail: String::new() }
    }

    pub fn read(detail: impl Display) -> Self {
        Self { code: Code::Read, detail: detail.to_string() }
    }

    pub fn write(detail: impl Display) -> Self {
        Self { code: Code::Write, detail: detail.to_string() }
    }
}

impl Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.detail.is_empty() {
            true => write!(f, "{:?}", self.code),
            false => write!(f, "{:?}: {}", self.code, self.detail),
        }
    }
}

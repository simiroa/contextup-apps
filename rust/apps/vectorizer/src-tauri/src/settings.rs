//! The choices worth remembering between runs.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::export::Options;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub options: Options,
    /// Where results go; empty means next to each source.
    pub output_dir: String,
    /// Use `output_dir` (else next to the source).
    pub custom_output: bool,
}

fn file(data_dir: &Path) -> std::path::PathBuf {
    data_dir.join("settings.json")
}

pub fn load(data_dir: &Path) -> Settings {
    let mut settings: Settings =
        std::fs::read_to_string(file(data_dir)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    settings.options.trace = settings.options.trace.clamped();
    settings
}

pub fn save(data_dir: &Path, settings: &Settings) -> std::io::Result<()> {
    let tmp = file(data_dir).with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(settings)?)?;
    std::fs::rename(tmp, file(data_dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_settings_come_back_and_bad_files_fall_back() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load(dir.path()).options.svg_layers);
        let mut settings = Settings { custom_output: true, output_dir: "D:\\out".into(), ..Settings::default() };
        settings.options.svg_layers = false;
        settings.options.trace.color_precision = 99;
        save(dir.path(), &settings).unwrap();
        let loaded = load(dir.path());
        assert!(loaded.custom_output && !loaded.options.svg_layers);
        assert_eq!((loaded.output_dir.as_str(), loaded.options.trace.color_precision), ("D:\\out", 8));
        std::fs::write(dir.path().join("settings.json"), "{ not json").unwrap();
        assert!(load(dir.path()).options.svg_layers);
        // A file from 1.0.0 still has the removed options; they are ignored.
        std::fs::write(dir.path().join("settings.json"), r#"{"options":{"png_layers":true,"rig":true,"svg_layers":false}}"#).unwrap();
        assert!(!load(dir.path()).options.svg_layers);
    }
}

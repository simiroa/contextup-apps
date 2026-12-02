//! `settings.json` in the app's data folder.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::document::Format;
use crate::session::{write_atomic, Options};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub model: String,
    pub task: String,
    pub language: String,
    /// Used only by a GPU build.
    pub use_gpu: bool,
    pub output_formats: Vec<Format>,
    /// Empty: next to each recording.
    pub output_dir: String,
    /// 1.0.3 opened the output folder after a successful run.
    pub open_folder_after_run: bool,
    pub save_session: bool,
    /// Empty: http://127.0.0.1:11434.
    pub ollama_url: String,
    pub ollama_model: String,
}

impl Default for Settings {
    fn default() -> Self {
        let options = Options::default();
        Self {
            model: options.model,
            task: options.task,
            language: options.language,
            use_gpu: true,
            output_formats: options.output_formats,
            output_dir: String::new(),
            open_folder_after_run: true,
            save_session: true,
            ollama_url: String::new(),
            ollama_model: String::new(),
        }
    }
}

impl Settings {
    pub fn output_folder(&self) -> Option<PathBuf> {
        let dir = self.output_dir.trim();
        (!dir.is_empty()).then(|| PathBuf::from(dir))
    }
}

fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("settings.json")
}

pub fn load(data_dir: &Path) -> Settings {
    std::fs::read_to_string(file(data_dir))
        .ok()
        .and_then(|text| serde_json::from_str(text.trim_start_matches('\u{feff}')).ok())
        .unwrap_or_default()
}

pub fn save(data_dir: &Path, settings: &Settings) -> std::io::Result<()> {
    write_atomic(&file(data_dir), &serde_json::to_vec_pretty(settings)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_or_broken_settings_give_the_defaults() {
        let dir = std::env::temp_dir().join(format!("subtitle-qc-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(load(&dir), Settings::default());
        std::fs::write(dir.join("settings.json"), "nope").unwrap();
        assert_eq!(load(&dir), Settings::default());
        std::fs::write(dir.join("settings.json"), r#"{"model":"tiny","output_formats":["srt","vtt"]}"#).unwrap();
        let loaded = load(&dir);
        assert_eq!((loaded.model.as_str(), loaded.output_formats.len(), loaded.open_folder_after_run), ("tiny", 2, true));
        save(&dir, &loaded).unwrap();
        assert_eq!(load(&dir), loaded);
        let _ = std::fs::remove_dir_all(dir);
    }
}

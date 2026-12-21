//! One recording's subtitle document and its `<name>.subtitle_qc_session.json` beside the source,
//! in the 1.0.3 layout so existing sessions keep opening.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::document::{self, Format, Issue, Segment};

pub const SESSION_SUFFIX: &str = ".subtitle_qc_session.json";
const BROKEN_SUFFIX: &str = ".broken";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    #[default]
    Queued,
    Generating,
    ReviewReady,
    Approved,
    NeedsRetry,
    Failed,
    /// The recording is silent: nothing to write.
    NoSpeech,
}

impl Status {
    fn parse(text: &str) -> Status {
        serde_json::from_value(Value::String(text.to_string())).unwrap_or_default()
    }

    fn name(self) -> String {
        serde_json::to_value(self).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub provider: String,
    pub model: String,
    /// "transcribe" or "translate" (into English).
    pub task: String,
    /// "cpu"; 1.0.3 sessions may say "cuda". Kept so old sessions keep their options.
    pub device: String,
    /// "Auto" or a language code.
    pub language: String,
    pub output_formats: Vec<Format>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            provider: "whisper".into(),
            model: String::new(),
            task: "transcribe".into(),
            device: "cpu".into(),
            language: "Auto".into(),
            output_formats: vec![Format::Txt],
        }
    }
}

impl Options {
    fn from_value(value: &Value) -> Options {
        let mut options = Options::default();
        let text = |key: &str, fallback: &str| value[key].as_str().unwrap_or(fallback).to_string();
        options.provider = text("provider", &options.provider);
        options.model = text("model", &options.model);
        options.task = text("task", &options.task);
        options.device = text("device", &options.device);
        options.language = text("language", &options.language);
        let formats: Vec<Format> = value["output_formats"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_str).filter_map(Format::from_ext).collect())
            .unwrap_or_default();
        if !formats.is_empty() {
            options.output_formats = formats;
        }
        options
    }
}

#[derive(Debug, Clone, Default)]
pub struct Document {
    pub segments: Vec<Segment>,
    pub language: String,
    pub language_probability: f64,
    pub options: Options,
    /// Files this app wrote, by extension. Only these are ever overwritten.
    pub output_paths: BTreeMap<String, Vec<PathBuf>>,
    pub file_prefix: String,
    pub dirty: bool,
    pub status: Status,
    pub offset_ms: i64,
    /// `ai_summary`, `meeting_notes`, … kept as they are.
    pub metadata: Map<String, Value>,
}

impl Document {
    pub fn new(asset: &Path) -> Self {
        Self { file_prefix: stem(asset), ..Default::default() }
    }

    pub fn approved(&self) -> bool {
        self.status == Status::Approved
    }

    pub fn summary(&self) -> &str {
        self.metadata.get("ai_summary").and_then(Value::as_str).unwrap_or("")
    }

    pub fn set_summary(&mut self, summary: &str) {
        self.metadata.insert("ai_summary".into(), Value::String(summary.trim().to_string()));
    }

    /// Re-flag the segments after any change.
    pub fn analyze(&mut self) -> (Vec<Issue>, &'static str) {
        let issues = document::analyze(&mut self.segments);
        let confidence = document::confidence(issues.len(), self.language_probability);
        (issues, confidence)
    }

    /// The segments were edited: they need review again.
    pub fn edited(&mut self) {
        self.dirty = true;
        self.status = Status::ReviewReady;
    }
}

pub fn stem(asset: &Path) -> String {
    asset.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "subtitle".into())
}

fn file_name(path: &Path) -> String {
    path.file_name().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Where this recording's session lives. `<stem>.…` as before; `<name.ext>.…` when another
/// recording with the same stem (meeting.mp4 and meeting.wav) already has that one.
pub fn session_path(asset: &Path) -> PathBuf {
    let folder = asset.parent().unwrap_or_else(|| Path::new("."));
    let shared = folder.join(format!("{}{SESSION_SUFFIX}", stem(asset)));
    let own = folder.join(format!("{}{SESSION_SUFFIX}", asset.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()));
    if own.is_file() {
        return own;
    }
    let belongs_elsewhere = read_json(&shared)
        .and_then(|v| v["asset_path"].as_str().map(|p| file_name(Path::new(p))))
        .is_some_and(|name| !name.is_empty() && name != file_name(asset));
    if belongs_elsewhere {
        own
    } else {
        shared
    }
}

fn read_json(path: &Path) -> Option<Value> {
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
}

/// `Ok(None)` without a session; `Err` when one exists but cannot be read.
pub fn load(asset: &Path) -> Result<Option<Document>, String> {
    let path = session_path(asset);
    if !path.is_file() {
        return Ok(None);
    }
    let payload = read_json(&path).filter(Value::is_object).ok_or_else(|| path.display().to_string())?;
    let review = &payload["review"];
    let generated = &payload["generated"];
    let mut segments: Vec<Segment> = generated["segments"]
        .as_array()
        .map(|a| a.iter().filter_map(|s| serde_json::from_value(s.clone()).ok()).collect())
        .unwrap_or_default();
    document::normalize(&mut segments);
    let output_paths = generated["output_paths"]
        .as_object()
        .map(|o| {
            o.iter()
                .map(|(k, v)| (k.clone(), v.as_array().map(|a| a.iter().filter_map(Value::as_str).map(PathBuf::from).collect()).unwrap_or_default()))
                .collect()
        })
        .unwrap_or_default();
    let mut status = Status::parse(review["status"].as_str().unwrap_or(""));
    if review["approved"].as_bool() == Some(true) {
        status = Status::Approved;
    }
    if status == Status::Generating {
        // The app closed mid-run.
        status = if segments.is_empty() { Status::Queued } else { Status::ReviewReady };
    }
    let mut document = Document {
        segments,
        language: generated["generated_language"].as_str().unwrap_or("").to_string(),
        language_probability: generated["language_probability"].as_f64().unwrap_or(0.0),
        options: Options::from_value(&payload["generation_options"]),
        output_paths,
        file_prefix: payload["file_prefix"].as_str().filter(|s| !s.is_empty()).map(str::to_string).unwrap_or_else(|| stem(asset)),
        dirty: generated["dirty"].as_bool().unwrap_or(false),
        status,
        offset_ms: review["offset_ms"].as_i64().unwrap_or(0),
        metadata: payload["metadata"].as_object().cloned().unwrap_or_default(),
    };
    document.analyze();
    Ok(Some(document))
}

pub fn to_json(asset: &Path, document: &Document) -> Value {
    let (issues, confidence) = {
        let mut copy = document.clone();
        copy.analyze()
    };
    let formats: Vec<&str> = document.options.output_formats.iter().map(|f| f.ext()).collect();
    json!({
        "schema_version": "1.0",
        "app_id": "subtitle_qc",
        "asset_path": asset,
        "file_prefix": document.file_prefix,
        "updated_at": humantime::format_rfc3339_seconds(SystemTime::now()).to_string(),
        "generation_options": {
            "provider": document.options.provider,
            "model": document.options.model,
            "task": document.options.task,
            "device": document.options.device,
            "language": document.options.language,
            "output_formats": formats,
        },
        "review": {
            "status": document.status.name(),
            "approved": document.approved(),
            "offset_ms": document.offset_ms,
            "issues": issues.iter().map(|i| format!("[{}] {}", i.segment, i.flag.replace('_', " "))).collect::<Vec<_>>(),
            "confidence_summary": confidence,
        },
        "generated": {
            "generated_language": document.language,
            "language_probability": document.language_probability,
            "generated_formats": formats,
            "segments": document.segments,
            "output_paths": document.output_paths,
            "dirty": document.dirty,
        },
        "metadata": document.metadata,
    })
}

/// Write the session. A session that could not be read is kept aside first, never overwritten.
pub fn save(asset: &Path, document: &Document) -> std::io::Result<PathBuf> {
    let path = session_path(asset);
    if path.is_file() && read_json(&path).filter(Value::is_object).is_none() {
        let mut aside = path.clone().into_os_string();
        aside.push(BROKEN_SUFFIX);
        fs::rename(&path, aside)?;
    }
    let text = serde_json::to_string_pretty(&to_json(asset, document))?;
    write_atomic(&path, text.as_bytes())?;
    Ok(path)
}

/// Write through a temporary file so a crash never leaves half a file.
pub fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let mut temp = path.to_path_buf().into_os_string();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    let result = (|| {
        let mut file = fs::File::create(&temp)?;
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("subtitle-qc-session-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn reads_a_1_0_3_session() {
        let dir = folder("old");
        let asset = dir.join("meeting.mp4");
        let old = json!({
            "schema_version": "1.0", "app_id": "subtitle_qc", "asset_path": "D:\\elsewhere\\meeting.mp4", "file_prefix": "meeting",
            "generation_options": {"provider": "whisper", "model": "small", "task": "transcribe", "device": "cuda", "language": "ko", "output_formats": ["txt"]},
            "review": {"status": "review_ready", "approved": false, "offset_ms": 250, "issues": []},
            "generated": {"generated_language": "ko", "language_probability": 0.97, "dirty": false,
                "segments": [{"segment_id": 0, "start": 0.0, "end": 2.0, "text": "안녕하세요", "is_generated": true, "review_flags": []}],
                "output_paths": {"txt": ["D:\\elsewhere\\meeting.ko.txt"]}},
            "metadata": {"ai_summary": "요약", "meeting_notes": {"decisions": "d"}}
        });
        fs::write(session_path(&asset), old.to_string()).unwrap();
        let document = load(&asset).unwrap().unwrap();
        assert_eq!(document.status, Status::ReviewReady);
        assert_eq!((document.language.as_str(), document.offset_ms, document.summary()), ("ko", 250, "요약"));
        assert_eq!(document.segments[0].text, "안녕하세요");
        assert_eq!(document.options.device, "cuda");
        assert_eq!(document.options.output_formats, [Format::Txt]);

        save(&asset, &document).unwrap();
        let again = load(&asset).unwrap().unwrap();
        assert_eq!(again.segments, document.segments);
        assert_eq!(again.metadata["meeting_notes"]["decisions"], "d");
        assert_eq!(again.output_paths["txt"], [PathBuf::from("D:\\elsewhere\\meeting.ko.txt")]);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn same_stem_recordings_do_not_share_a_session() {
        let dir = folder("stem");
        let video = dir.join("talk.mp4");
        let audio = dir.join("talk.wav");
        let mut document = Document::new(&video);
        document.status = Status::Approved;
        let first = save(&video, &document).unwrap();
        assert_eq!(first.file_name().unwrap(), "talk.subtitle_qc_session.json");
        let second = session_path(&audio);
        assert_eq!(second.file_name().unwrap(), "talk.wav.subtitle_qc_session.json");
        assert!(load(&audio).unwrap().is_none());
        save(&audio, &Document::new(&audio)).unwrap();
        assert_eq!(load(&video).unwrap().unwrap().status, Status::Approved);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_broken_session_is_kept_aside() {
        let dir = folder("broken");
        let asset = dir.join("a.wav");
        let path = session_path(&asset);
        fs::write(&path, "{ not json").unwrap();
        assert!(load(&asset).is_err());
        save(&asset, &Document::new(&asset)).unwrap();
        let aside = dir.join("a.subtitle_qc_session.json.broken");
        assert_eq!(fs::read_to_string(aside).unwrap(), "{ not json");
        assert!(load(&asset).unwrap().is_some());
        let _ = fs::remove_dir_all(dir);
    }
}

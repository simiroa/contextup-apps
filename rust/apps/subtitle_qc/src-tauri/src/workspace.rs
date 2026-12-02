//! The open recordings and everything done to them. No window code, so tests drive it directly.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::asr::{self, Engine};
use crate::document::{self, Format, Issue, Segment};
use crate::error::{Error, Result};
use crate::export::{self, SaveKind};
use crate::session::{self, Document, Options, Status};
use crate::{media, models, ollama};

#[derive(Debug, Clone, Serialize)]
pub struct View {
    pub path: PathBuf,
    pub name: String,
    pub folder: PathBuf,
    pub audio: bool,
    /// The web view can try the file itself; otherwise it needs a preview.
    pub direct: bool,
    pub status: Status,
    pub confidence: &'static str,
    pub issues: Vec<Issue>,
    pub segments: Vec<Segment>,
    /// The transcript as the text editor shows it.
    pub text: String,
    pub language: String,
    pub language_probability: f64,
    pub summary: String,
    pub offset_ms: i64,
    /// Changed since the files were written.
    pub dirty: bool,
    /// Subtitle files this app wrote that still exist.
    pub outputs: Vec<PathBuf>,
    /// An unreadable session file, or one that could not be written.
    pub session_problem: Option<SessionProblem>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SessionProblem {
    /// "unreadable" or "not_saved".
    pub kind: &'static str,
    pub detail: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Edit {
    Text { index: usize, value: String },
    Start { index: usize, value: String },
    End { index: usize, value: String },
    Split { index: usize },
    /// Join with the next one.
    Merge { index: usize },
    Delete { index: usize },
    /// A new empty line at `at` seconds.
    Insert { at: f64 },
    /// The whole transcript from the text editor.
    Transcript { text: String },
    Offset { ms: i64 },
    Approve,
    NeedsReview,
    Summary { text: String },
}

#[derive(Debug, Clone, Deserialize)]
pub struct GenerateRequest {
    pub path: PathBuf,
    pub options: Options,
    /// None: next to the recording.
    pub output_dir: Option<PathBuf>,
    pub save_session: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase", tag = "stage")]
pub enum Stage {
    Download { done: u64, total: u64 },
    Decode,
    Transcribe { fraction: f64 },
    Save,
}

#[derive(Debug, Clone, Serialize)]
pub struct Outcome {
    pub view: View,
    pub written: Vec<PathBuf>,
    /// The subtitle files could not be written (the transcript is still there).
    pub write_error: Option<String>,
    pub fell_back_to_cpu: bool,
}

struct Entry {
    document: Document,
    /// Save the session after changes.
    save_session: bool,
    problem: Option<SessionProblem>,
}

/// Where the app keeps things and finds ffmpeg.
#[derive(Debug, Clone)]
pub struct Paths {
    pub models: PathBuf,
    pub previews: PathBuf,
    pub ffmpeg: Option<PathBuf>,
}

pub struct Workspace {
    pub paths: Paths,
    entries: Mutex<HashMap<PathBuf, Entry>>,
    engine: Engine,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// The supported files among `paths`, looking one level into folders.
pub fn collect(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    for path in paths {
        let mut inside: Vec<PathBuf> = if path.is_dir() {
            std::fs::read_dir(path).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default()
        } else {
            vec![path.clone()]
        };
        inside.sort();
        for file in inside {
            if file.is_file() && media::is_supported(&file) && !found.contains(&file) {
                found.push(file);
            }
        }
    }
    found
}

fn view_of(path: &Path, entry: &Entry) -> View {
    let mut document = entry.document.clone();
    let (issues, confidence) = document.analyze();
    let mut outputs: Vec<PathBuf> = document.output_paths.values().flatten().filter(|p| p.is_file()).cloned().collect();
    outputs.sort();
    View {
        path: path.to_path_buf(),
        name: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        folder: path.parent().map(Path::to_path_buf).unwrap_or_default(),
        audio: media::is_audio(path),
        direct: media::plays_directly(path),
        status: document.status,
        confidence,
        issues,
        text: document::to_text(&document.segments),
        summary: document.summary().to_string(),
        segments: document.segments,
        language: document.language,
        language_probability: document.language_probability,
        offset_ms: document.offset_ms,
        dirty: document.dirty,
        outputs,
        session_problem: entry.problem.clone(),
    }
}

fn persist(path: &Path, entry: &mut Entry) {
    if !entry.save_session {
        return;
    }
    match session::save(path, &entry.document) {
        Ok(_) => {
            if entry.problem.as_ref().is_some_and(|p| p.kind == "not_saved") {
                entry.problem = None;
            }
        }
        Err(e) => {
            log::warn!("session not saved for {}: {e}", path.display());
            entry.problem = Some(SessionProblem { kind: "not_saved", detail: e.to_string() });
        }
    }
}

fn load_entry(path: &Path, save_session: bool) -> Entry {
    match session::load(path) {
        Ok(Some(document)) => Entry { document, save_session, problem: None },
        Ok(None) => Entry { document: Document::new(path), save_session, problem: None },
        Err(detail) => Entry {
            document: Document::new(path),
            save_session,
            problem: Some(SessionProblem { kind: "unreadable", detail }),
        },
    }
}

fn at(segments: &[Segment], index: usize) -> Result<()> {
    if index < segments.len() {
        Ok(())
    } else {
        Err(Error::new("no_segment", index.to_string()))
    }
}

fn apply(document: &mut Document, edit: Edit) -> Result<()> {
    match edit {
        Edit::Text { index, value } => {
            at(&document.segments, index)?;
            let segment = &mut document.segments[index];
            if segment.text == value {
                return Ok(());
            }
            segment.text = value.replace(['\r', '\n'], " ").trim().to_string();
            segment.is_generated = false;
        }
        Edit::Start { index, value } | Edit::End { index, value } if document.segments.get(index).is_none() => {
            return Err(Error::new("no_segment", value));
        }
        Edit::Start { index, value } => {
            let time = document::parse_timestamp(&value).ok_or_else(|| Error::new("bad_time", value))?;
            let segment = &mut document.segments[index];
            if (segment.start - time).abs() < 0.0005 {
                return Ok(()); // unchanged: an approved transcript stays approved
            }
            segment.start = time;
            if segment.end < segment.start {
                std::mem::swap(&mut segment.start, &mut segment.end);
            }
        }
        Edit::End { index, value } => {
            let time = document::parse_timestamp(&value).ok_or_else(|| Error::new("bad_time", value))?;
            let segment = &mut document.segments[index];
            if (segment.end - time).abs() < 0.0005 {
                return Ok(());
            }
            segment.end = time;
            if segment.end < segment.start {
                std::mem::swap(&mut segment.start, &mut segment.end);
            }
        }
        Edit::Split { index } => {
            if !document::split(&mut document.segments, index) {
                return Err(Error::new("cannot_split", ""));
            }
        }
        Edit::Merge { index } => {
            if !document::merge(&mut document.segments, index) {
                return Err(Error::new("cannot_merge", ""));
            }
        }
        Edit::Delete { index } => {
            at(&document.segments, index)?;
            document.segments.remove(index);
            document::renumber(&mut document.segments);
        }
        Edit::Insert { at: time } => {
            let time = if time.is_finite() { time.max(0.0) } else { 0.0 };
            let index = document.segments.iter().position(|s| s.start > time).unwrap_or(document.segments.len());
            document.segments.insert(index, Segment::new(time, time + 2.0, "", false));
            document::renumber(&mut document.segments);
        }
        Edit::Transcript { text } => {
            let mut segments = document::parse_text(&text);
            if segments.is_empty() {
                return Err(Error::new("empty_transcript", ""));
            }
            document::carry_over(&document.segments, &mut segments);
            if document::to_text(&segments) == document::to_text(&document.segments) {
                return Ok(());
            }
            document.segments = segments;
        }
        Edit::Offset { ms } => {
            if document.offset_ms == ms {
                return Ok(());
            }
            document.offset_ms = ms.clamp(-3_600_000, 3_600_000);
        }
        Edit::Approve => {
            document.status = Status::Approved;
            document.dirty = false;
            return Ok(());
        }
        Edit::NeedsReview => {
            document.status = Status::NeedsRetry;
            document.dirty = true;
            return Ok(());
        }
        Edit::Summary { text } => {
            document.set_summary(&text);
            return Ok(());
        }
    }
    document.edited();
    Ok(())
}

impl Workspace {
    pub fn new(paths: Paths) -> Self {
        Self { paths, entries: Mutex::new(HashMap::new()), engine: Engine::default() }
    }

    fn ffmpeg(&self) -> Result<PathBuf> {
        self.paths.ffmpeg.clone().ok_or_else(|| Error::new("no_ffmpeg", ""))
    }

    /// Add a recording (loading its session) or return what is open already.
    pub fn open(&self, path: &Path, save_session: bool) -> Result<View> {
        if !path.is_file() {
            return Err(Error::new("missing_file", path.display().to_string()));
        }
        if !media::is_supported(path) {
            return Err(Error::new("unsupported", path.display().to_string()));
        }
        let mut entries = lock(&self.entries);
        let entry = entries.entry(path.to_path_buf()).or_insert_with(|| load_entry(path, save_session));
        entry.save_session = save_session;
        Ok(view_of(path, entry))
    }

    pub fn close(&self, path: &Path) {
        lock(&self.entries).remove(path);
    }

    fn with<T>(&self, path: &Path, act: impl FnOnce(&mut Entry) -> Result<T>) -> Result<T> {
        let mut entries = lock(&self.entries);
        let entry = entries.get_mut(path).ok_or_else(|| Error::new("not_open", path.display().to_string()))?;
        act(entry)
    }

    pub fn view(&self, path: &Path) -> Result<View> {
        self.with(path, |entry| Ok(view_of(path, entry)))
    }

    pub fn edit(&self, path: &Path, edit: Edit) -> Result<View> {
        self.with(path, |entry| {
            let mut document = entry.document.clone();
            apply(&mut document, edit)?;
            document.analyze();
            entry.document = document;
            persist(path, entry);
            Ok(view_of(path, entry))
        })
    }

    /// Write the chosen formats now (after review).
    pub fn export(&self, path: &Path, output_dir: Option<&Path>, formats: &[Format]) -> Result<(View, Vec<PathBuf>)> {
        let folder = output_dir.map(Path::to_path_buf).or_else(|| path.parent().map(Path::to_path_buf)).unwrap_or_default();
        self.with(path, |entry| {
            let written = export::subtitles(path, &mut entry.document, &folder, formats)?;
            if entry.document.status != Status::Approved {
                entry.document.dirty = false;
            }
            persist(path, entry);
            Ok((view_of(path, entry), written))
        })
    }

    pub fn save_as(&self, path: &Path, kind: SaveKind, target: &Path) -> Result<()> {
        let text = self.with(path, |entry| export::content(path, &entry.document, kind))?;
        session::write_atomic(target, text.as_bytes()).map_err(|e| Error::new("write_failed", e.to_string()))
    }

    /// Recognize speech in one recording. Blocking; `progress` is called from this thread and
    /// from whisper.cpp's.
    pub fn generate(
        &self,
        request: &GenerateRequest,
        cancel: Arc<AtomicBool>,
        progress: Arc<dyn Fn(Stage) + Send + Sync>,
    ) -> Result<Outcome> {
        let path = request.path.as_path();
        self.open(path, request.save_session)?;
        let result = self.recognize(request, cancel, progress.clone());
        let (transcript, mut options) = match result {
            Ok(done) => done,
            Err(error) => {
                if !error.is_cancelled() {
                    log::warn!("{}: {error}", path.display());
                    // A transcript from before stays; only an empty entry shows the failure.
                    let _ = self.with(path, |entry| {
                        if entry.document.segments.is_empty() {
                            entry.document.status = Status::Failed;
                        }
                        Ok(())
                    });
                }
                return Err(error);
            }
        };
        progress(Stage::Save);
        if transcript.fell_back_to_cpu {
            options.device = "cpu".into();
        }
        self.with(path, |entry| {
            let previous = &entry.document;
            let mut metadata = serde_json::Map::new();
            if let Some(notes) = previous.metadata.get("meeting_notes") {
                metadata.insert("meeting_notes".into(), notes.clone());
            }
            for (key, value) in [("provider", &options.provider), ("task", &options.task), ("model", &options.model), ("device", &options.device)] {
                metadata.insert(key.into(), Value::String(value.clone()));
            }
            metadata.insert("generated_at".into(), Value::String(humantime::format_rfc3339_seconds(std::time::SystemTime::now()).to_string()));
            let mut document = Document {
                status: if transcript.segments.is_empty() { Status::NoSpeech } else { Status::ReviewReady },
                segments: transcript.segments.clone(),
                language: transcript.language.clone(),
                language_probability: transcript.language_probability,
                options: options.clone(),
                output_paths: previous.output_paths.clone(),
                file_prefix: previous.file_prefix.clone(),
                dirty: false,
                offset_ms: previous.offset_ms,
                metadata,
            };
            document.analyze();
            let mut written = Vec::new();
            let mut write_error = None;
            if !document.segments.is_empty() {
                let folder = request.output_dir.clone().or_else(|| path.parent().map(Path::to_path_buf)).unwrap_or_default();
                match export::subtitles(path, &mut document, &folder, &options.output_formats) {
                    Ok(files) => written = files,
                    Err(e) => write_error = Some(e.detail),
                }
            }
            entry.document = document;
            persist(path, entry);
            Ok(Outcome {
                view: view_of(path, entry),
                written,
                write_error,
                fell_back_to_cpu: transcript.fell_back_to_cpu,
            })
        })
    }

    fn recognize(
        &self,
        request: &GenerateRequest,
        cancel: Arc<AtomicBool>,
        progress: Arc<dyn Fn(Stage) + Send + Sync>,
    ) -> Result<(asr::Transcript, Options)> {
        let options = request.options.clone();
        if options.model.is_empty() {
            return Err(Error::new("no_model", ""));
        }
        let model = models::find(&options.model).ok_or_else(|| Error::new("unknown_model", &options.model))?;
        let ffmpeg = self.ffmpeg()?;
        // Look at the sound first: a silent or broken file needs no model download.
        progress(Stage::Decode);
        let samples = media::decode(&ffmpeg, &request.path, &cancel)?;
        let language = Some(options.language.trim().to_string()).filter(|l| !l.is_empty() && !l.eq_ignore_ascii_case("auto"));
        if media::is_silent(&samples) {
            log::info!("{}: silent", request.path.display());
            let transcript = asr::Transcript { language: language.unwrap_or_default(), ..Default::default() };
            return Ok((transcript, options));
        }
        let report = progress.clone();
        let model_path = models::ensure(&model, &self.paths.models, &cancel, &move |done, total| report(Stage::Download { done, total }))?;
        progress(Stage::Transcribe { fraction: 0.0 });
        let report = progress.clone();
        let asked = asr::Request {
            model: model_path,
            language,
            translate: options.task == "translate",
            gpu: options.device == "cuda",
        };
        let transcript = self.engine.transcribe(&asked, &samples, cancel.clone(), move |fraction| report(Stage::Transcribe { fraction }))?;
        if cancel.load(Ordering::SeqCst) {
            return Err(Error::cancelled());
        }
        Ok((transcript, options))
    }

    /// Summarize the transcript with Ollama and keep the result in the session.
    pub fn summarize(&self, path: &Path, url: &str, model: &str, cancel: &AtomicBool, partial: &mut dyn FnMut(&str)) -> Result<View> {
        let transcript = self.with(path, |entry| {
            Ok(entry.document.segments.iter().map(|s| s.text.as_str()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n"))
        })?;
        let summary = ollama::Ollama::new(url)?.summarize(model, &transcript, cancel, partial)?;
        self.with(path, |entry| {
            entry.document.set_summary(&summary);
            entry.document.metadata.insert("ai_summary_model".into(), Value::String(model.to_string()));
            entry.document.metadata.insert("ai_summary_instruction".into(), Value::String(ollama::SUMMARY_INSTRUCTION.to_string()));
            persist(path, entry);
            Ok(view_of(path, entry))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("subtitle-qc-workspace-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn workspace(dir: &Path) -> Workspace {
        Workspace::new(Paths {
            models: dir.join("models"),
            previews: dir.join("previews"),
            ffmpeg: ctx_app::find_on_path("ffmpeg.exe"),
        })
    }

    #[test]
    fn collects_supported_files_from_folders() {
        let dir = scratch("collect");
        for name in ["b.wav", "a.MP4", "notes.txt"] {
            fs::write(dir.join(name), b"x").unwrap();
        }
        fs::create_dir(dir.join("sub")).unwrap();
        fs::write(dir.join("sub").join("deep.mp3"), b"x").unwrap();
        let found = collect(&[dir.clone(), dir.join("b.wav"), dir.join("missing.mp4"), dir.join("notes.txt")]);
        assert_eq!(found, [dir.join("a.MP4"), dir.join("b.wav")]);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn edits_are_saved_and_come_back() {
        let dir = scratch("edit");
        let audio = dir.join("talk.wav");
        fs::write(&audio, b"x").unwrap();
        let app = workspace(&dir);
        let opened = app.open(&audio, true).unwrap();
        assert_eq!((opened.status, opened.segments.len(), opened.confidence), (Status::Queued, 0, "pending"));

        let view = app.edit(&audio, Edit::Transcript { text: "[00:00:01.000-00:00:03.000] hello there friend\n[00:00:03.000-00:00:05.000] bye".into() }).unwrap();
        assert_eq!((view.status, view.segments.len(), view.dirty), (Status::ReviewReady, 2, true));
        let view = app.edit(&audio, Edit::Split { index: 0 }).unwrap();
        assert_eq!(view.segments.len(), 3);
        let view = app.edit(&audio, Edit::Merge { index: 0 }).unwrap();
        assert_eq!(view.segments[0].text, "hello there friend");
        let view = app.edit(&audio, Edit::End { index: 1, value: "00:00:03.200".into() }).unwrap();
        assert_eq!(view.segments[1].end, 3.2);
        assert!(view.issues.iter().any(|i| i.segment == 2 && i.flag == "too_short"));
        assert_eq!(app.edit(&audio, Edit::Start { index: 0, value: "soon".into() }).unwrap_err().code, "bad_time");
        assert_eq!(app.edit(&audio, Edit::Start { index: 9, value: "1".into() }).unwrap_err().code, "no_segment");
        assert_eq!(app.edit(&audio, Edit::Merge { index: 1 }).unwrap_err().code, "cannot_merge");
        assert_eq!(app.edit(&audio, Edit::Transcript { text: " \n ".into() }).unwrap_err().code, "empty_transcript");
        app.edit(&audio, Edit::Approve).unwrap();
        let same = app.edit(&audio, Edit::End { index: 1, value: "00:00:03.200".into() }).unwrap();
        assert_eq!(same.status, Status::Approved, "the same value changes nothing");
        let view = app.edit(&audio, Edit::Insert { at: 0.0 }).unwrap();
        assert_eq!(view.segments.len(), 3);
        assert_eq!(view.segments[0].text, "");
        let view = app.edit(&audio, Edit::Delete { index: 0 }).unwrap();
        assert_eq!(view.segments.len(), 2);
        app.edit(&audio, Edit::Offset { ms: -500 }).unwrap();
        app.edit(&audio, Edit::Summary { text: " ok ".into() }).unwrap();
        let approved = app.edit(&audio, Edit::Approve).unwrap();
        assert_eq!((approved.status, approved.dirty), (Status::Approved, false));

        // A new window reads the same document from the session.
        let again = workspace(&dir).open(&audio, true).unwrap();
        assert_eq!((again.status, again.offset_ms, again.summary.as_str()), (Status::Approved, -500, "ok"));
        assert_eq!(again.segments, approved.segments);

        let (view, written) = app.export(&audio, None, &[Format::Srt]).unwrap();
        assert_eq!(written, [dir.join("talk.und.srt")]);
        assert_eq!(view.outputs, written);
        assert!(fs::read_to_string(&written[0]).unwrap().starts_with("1\n00:00:00,500 --> "));
        app.save_as(&audio, SaveKind::Markdown, &dir.join("notes.md")).unwrap();
        assert!(fs::read_to_string(dir.join("notes.md")).unwrap().contains("## Ollama Summary\nok"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn without_session_saving_nothing_is_written() {
        let dir = scratch("nosave");
        let audio = dir.join("a.mp3");
        fs::write(&audio, b"x").unwrap();
        let app = workspace(&dir);
        app.open(&audio, false).unwrap();
        app.edit(&audio, Edit::Transcript { text: "x".into() }).unwrap();
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        assert_eq!(app.open(&dir.join("gone.mp3"), true).unwrap_err().code, "missing_file");
        assert_eq!(app.edit(&dir.join("gone.mp3"), Edit::Approve).unwrap_err().code, "not_open");
        let _ = fs::remove_dir_all(dir);
    }

    /// The 1.0.3 hang: a silent recording must end as "no speech", without a model.
    #[test]
    fn a_silent_recording_ends_as_no_speech() {
        let Some(ffmpeg) = ctx_app::find_on_path("ffmpeg.exe") else {
            eprintln!("skipped: no ffmpeg on PATH");
            return;
        };
        let dir = scratch("silent");
        let audio = dir.join("quiet.wav");
        let made = std::process::Command::new(&ffmpeg)
            .args(["-v", "error", "-f", "lavfi", "-i", "anullsrc=r=16000:cl=mono", "-t", "3"])
            .arg(&audio)
            .status()
            .unwrap();
        assert!(made.success());
        let app = workspace(&dir);
        let request = GenerateRequest {
            path: audio.clone(),
            options: Options { model: "tiny".into(), language: "Auto".into(), ..Default::default() },
            output_dir: None,
            save_session: true,
        };
        let outcome = app.generate(&request, Arc::new(AtomicBool::new(false)), Arc::new(|_| {})).unwrap();
        assert_eq!((outcome.view.status, outcome.view.segments.len(), outcome.written.len()), (Status::NoSpeech, 0, 0));
        assert!(!dir.join("models").exists(), "no model is fetched for silence");
        assert_eq!(workspace(&dir).open(&audio, true).unwrap().status, Status::NoSpeech);
        let _ = fs::remove_dir_all(dir);
    }

    /// Real recognition. `SUBTITLE_QC_MODELS` is a folder holding ggml-tiny-q5_1.bin,
    /// `SUBTITLE_QC_MEDIA` a recording with speech (a copy is used).
    #[cfg(feature = "asr")]
    #[test]
    #[ignore]
    fn real_whisper_transcribes_and_cancels() {
        let models = PathBuf::from(std::env::var_os("SUBTITLE_QC_MODELS").expect("SUBTITLE_QC_MODELS"));
        let media = PathBuf::from(std::env::var_os("SUBTITLE_QC_MEDIA").expect("SUBTITLE_QC_MEDIA"));
        assert!(models.join("ggml-tiny-q5_1.bin").is_file(), "never download in a test");
        let dir = scratch("real");
        let copy = dir.join(media.file_name().unwrap());
        fs::copy(&media, &copy).unwrap();
        let app = Workspace::new(Paths { models, previews: dir.join("previews"), ffmpeg: ctx_app::find_on_path("ffmpeg.exe") });
        let request = GenerateRequest {
            path: copy.clone(),
            options: Options { model: "tiny".into(), output_formats: Format::ALL.to_vec(), ..Default::default() },
            output_dir: None,
            save_session: true,
        };
        let stages = Arc::new(Mutex::new(Vec::new()));
        let seen = stages.clone();
        let outcome = app
            .generate(&request, Arc::new(AtomicBool::new(false)), Arc::new(move |s| seen.lock().unwrap().push(s)))
            .unwrap();
        eprintln!("{} ({:.2}): {:?}", outcome.view.language, outcome.view.language_probability, outcome.view.segments);
        assert_eq!(outcome.view.status, Status::ReviewReady);
        assert!(!outcome.view.segments.is_empty() && outcome.written.len() == 3);
        assert!(outcome.view.segments.windows(2).all(|w| w[0].start <= w[1].start));
        assert!(stages.lock().unwrap().iter().any(|s| matches!(s, Stage::Transcribe { fraction } if *fraction > 0.0)));

        // Cancel at the first progress report of a second run: it must stop, not finish.
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let stopped = app.generate(
            &request,
            cancel,
            Arc::new(move |s| {
                if matches!(s, Stage::Transcribe { .. }) {
                    flag.store(true, Ordering::SeqCst);
                }
            }),
        );
        assert!(stopped.unwrap_err().is_cancelled());
        assert_eq!(app.view(&copy).unwrap().segments, outcome.view.segments, "the first transcript stays");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_failure_marks_an_empty_entry_and_keeps_a_transcript() {
        let dir = scratch("fail");
        let broken = dir.join("broken.mp4");
        fs::write(&broken, b"not a video").unwrap();
        let app = workspace(&dir);
        let options = Options { model: "tiny".into(), ..Default::default() };
        let request = GenerateRequest { path: broken.clone(), options, output_dir: None, save_session: false };
        let run = || app.generate(&request, Arc::new(AtomicBool::new(false)), Arc::new(|_| {})).unwrap_err();
        let first = run();
        assert!(first.code == "decode_failed" || first.code == "no_ffmpeg", "{first:?}");
        assert_eq!(app.view(&broken).unwrap().status, Status::Failed);
        app.edit(&broken, Edit::Transcript { text: "typed by hand".into() }).unwrap();
        run();
        let view = app.view(&broken).unwrap();
        assert_eq!((view.status, view.segments.len()), (Status::ReviewReady, 1));
        let cancelled = app.generate(&request, Arc::new(AtomicBool::new(true)), Arc::new(|_| {}));
        assert!(cancelled.is_err());
        let blank = GenerateRequest { path: broken.clone(), options: Options::default(), output_dir: None, save_session: false };
        let unpicked = app.generate(&blank, Arc::new(AtomicBool::new(false)), Arc::new(|_| {})).unwrap_err();
        assert_eq!(unpicked.code, "no_model", "no model is preselected");
        let _ = fs::remove_dir_all(dir);
    }
}

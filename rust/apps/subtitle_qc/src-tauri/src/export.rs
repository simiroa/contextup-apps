//! Writing subtitle files and notes.

use std::path::{Path, PathBuf};

use crate::document::{self, Format};
use crate::error::{Error, Result};
use crate::session::{write_atomic, Document};

fn same_file(a: &Path, b: &Path) -> bool {
    a.as_os_str().to_string_lossy().eq_ignore_ascii_case(&b.as_os_str().to_string_lossy())
}

/// `<stem>.<lang>.<ext>`; a file this app did not write is never replaced.
fn target(folder: &Path, stem: &str, language: &str, format: Format, ours: &[PathBuf]) -> PathBuf {
    let name = |n: u32| {
        let count = if n == 0 { String::new() } else { format!(" ({n})") };
        folder.join(format!("{stem}.{language}{count}.{}", format.ext()))
    };
    (0..).map(name).find(|p| !p.exists() || ours.iter().any(|o| same_file(o, p))).expect("an unused name")
}

fn language_tag(document: &Document) -> &str {
    if document.options.task == "translate" {
        "en"
    } else if document.language.is_empty() {
        "und"
    } else {
        &document.language
    }
}

/// Write `formats` of the segments (offset applied) into `folder`, and remember the files.
pub fn subtitles(asset: &Path, document: &mut Document, folder: &Path, formats: &[Format]) -> Result<Vec<PathBuf>> {
    if document.segments.is_empty() {
        return Err(Error::new("empty_transcript", ""));
    }
    let failed = |e: std::io::Error| Error::new("write_failed", e.to_string());
    std::fs::create_dir_all(folder).map_err(failed)?;
    let stem = crate::session::stem(asset);
    let language = language_tag(document).to_string();
    let mut written = Vec::new();
    for &format in formats {
        let ours = document.output_paths.get(format.ext()).cloned().unwrap_or_default();
        let path = target(folder, &stem, &language, format, &ours);
        write_atomic(&path, document::render(&document.segments, format, document.offset_ms).as_bytes()).map_err(failed)?;
        let list = document.output_paths.entry(format.ext().to_string()).or_default();
        if !list.iter().any(|p| same_file(p, &path)) {
            list.push(path.clone());
        }
        written.push(path);
    }
    Ok(written)
}

/// The meeting notes file, as 1.0.3 saved it: summary, then any notes, then the transcript.
pub fn meeting_markdown(asset: &Path, document: &Document) -> String {
    let dash = |s: &str| if s.trim().is_empty() { "-".to_string() } else { s.trim().to_string() };
    let mut parts = vec![format!("# {}", crate::session::stem(asset)), format!("## Ollama Summary\n{}", dash(document.summary()))];
    if let Some(notes) = document.metadata.get("meeting_notes").and_then(|v| v.as_object()) {
        for (key, title) in [("summary", "Summary"), ("decisions", "Decisions"), ("actions", "Action Items"), ("follow_up", "Follow-up")] {
            if let Some(text) = notes.get(key).and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
                parts.push(format!("## {title}\n{}", text.trim()));
            }
        }
    }
    parts.push(format!("## Transcript\n{}", dash(&document::to_text(&document.segments))));
    parts.join("\n\n") + "\n"
}

#[derive(Debug, Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SaveKind {
    Srt,
    Vtt,
    Txt,
    /// The transcript as the text editor shows it.
    Transcript,
    Markdown,
    Summary,
}

pub fn content(asset: &Path, document: &Document, kind: SaveKind) -> Result<String> {
    let render = |f| document::render(&document.segments, f, document.offset_ms);
    let text = match kind {
        SaveKind::Srt => render(Format::Srt),
        SaveKind::Vtt => render(Format::Vtt),
        SaveKind::Txt => render(Format::Txt),
        SaveKind::Transcript => document::to_text(&document.segments),
        SaveKind::Markdown => meeting_markdown(asset, document),
        SaveKind::Summary => document.summary().to_string(),
    };
    let empty = match kind {
        SaveKind::Summary => document.summary().is_empty(),
        SaveKind::Markdown => document.segments.is_empty() && document.summary().is_empty(),
        _ => document.segments.is_empty(),
    };
    if empty {
        return Err(Error::new("empty_transcript", ""));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Segment;

    #[test]
    fn never_replaces_a_file_it_did_not_write() {
        let dir = std::env::temp_dir().join(format!("subtitle-qc-export-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let asset = dir.join("talk.mp4");
        let theirs = dir.join("talk.ko.srt");
        std::fs::write(&theirs, "hand made").unwrap();

        let mut document = Document::new(&asset);
        document.language = "ko".into();
        document.segments = vec![Segment::new(0.0, 1.0, "안녕", true)];
        let first = subtitles(&asset, &mut document, &dir, &[Format::Srt, Format::Txt]).unwrap();
        assert_eq!(first, [dir.join("talk.ko (1).srt"), dir.join("talk.ko.txt")]);
        assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "hand made");

        // Exporting again after an edit replaces what this app wrote, no new copies.
        document.segments[0].text = "고침".into();
        let again = subtitles(&asset, &mut document, &dir, &[Format::Srt, Format::Txt]).unwrap();
        assert_eq!(again, first);
        assert!(std::fs::read_to_string(&again[0]).unwrap().contains("고침"));
        assert_eq!(document.output_paths["srt"].len(), 1);

        document.options.task = "translate".into();
        let english = subtitles(&asset, &mut document, &dir, &[Format::Vtt]).unwrap();
        assert_eq!(english, [dir.join("talk.en.vtt")]);
        document.segments.clear();
        assert_eq!(subtitles(&asset, &mut document, &dir, &[Format::Vtt]).unwrap_err().code, "empty_transcript");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn notes_markdown_has_summary_notes_and_transcript() {
        let asset = Path::new("C:\\x\\weekly.m4a");
        let mut document = Document::new(asset);
        assert_eq!(content(asset, &document, SaveKind::Markdown).unwrap_err().code, "empty_transcript");
        document.segments = vec![Segment::new(1.0, 2.0, "hello", true)];
        document.set_summary("- point");
        document.metadata.insert("meeting_notes".into(), serde_json::json!({"decisions": "ship it", "actions": ""}));
        assert_eq!(
            content(asset, &document, SaveKind::Markdown).unwrap(),
            "# weekly\n\n## Ollama Summary\n- point\n\n## Decisions\nship it\n\n## Transcript\n[00:00:01.000-00:00:02.000] hello\n"
        );
        assert_eq!(content(asset, &document, SaveKind::Summary).unwrap(), "- point");
    }
}

//! Subtitle segments: timestamps, the text editor format, review flags and the export formats.
//! Ported from the 1.0.3 `subtitle_qc_document_logic.py`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Segment {
    #[serde(default)]
    pub segment_id: usize,
    #[serde(default)]
    pub start: f64,
    #[serde(default)]
    pub end: f64,
    #[serde(default)]
    pub text: String,
    #[serde(default = "yes")]
    pub is_generated: bool,
    #[serde(default)]
    pub review_flags: Vec<String>,
}

fn yes() -> bool {
    true
}

impl Segment {
    pub fn new(start: f64, end: f64, text: impl Into<String>, is_generated: bool) -> Self {
        Self { segment_id: 0, start, end, text: text.into(), is_generated, review_flags: Vec::new() }
    }
}

/// Trim texts, drop empty ones, put every pair in order and number them.
pub fn normalize(segments: &mut Vec<Segment>) {
    segments.retain_mut(|s| {
        s.text = s.text.trim().to_string();
        if !s.start.is_finite() || s.start < 0.0 {
            s.start = 0.0;
        }
        if !s.end.is_finite() || s.end < 0.0 {
            s.end = 0.0;
        }
        if s.end < s.start {
            std::mem::swap(&mut s.start, &mut s.end);
        }
        !s.text.is_empty()
    });
    renumber(segments);
}

pub fn renumber(segments: &mut [Segment]) {
    for (i, s) in segments.iter_mut().enumerate() {
        s.segment_id = i;
    }
}

fn millis(seconds: f64) -> u64 {
    if seconds.is_finite() && seconds > 0.0 {
        (seconds * 1000.0).round() as u64
    } else {
        0
    }
}

/// `00:01:02,345` (SRT) or `00:01:02.345` (VTT and the editor).
pub fn format_timestamp(seconds: f64, separator: char) -> String {
    let ms = millis(seconds);
    format!("{:02}:{:02}:{:02}{separator}{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

/// `H:MM:SS`, `H:MM:SS.mmm` (or with a comma), `MM:SS(.mmm)`, or plain seconds.
pub fn parse_timestamp(value: &str) -> Option<f64> {
    let value = value.trim().replace(',', ".");
    if value.is_empty() {
        return None;
    }
    let parts: Vec<&str> = value.split(':').collect();
    if parts.len() > 3 {
        return None;
    }
    let mut total = 0.0;
    for (i, part) in parts.iter().enumerate() {
        let last = i + 1 == parts.len();
        // Only the last part (seconds) may have decimals; none may be signed or exponential.
        let valid = !part.is_empty()
            && part.chars().all(|c| c.is_ascii_digit() || (last && c == '.'))
            && part.chars().filter(|&c| c == '.').count() <= 1;
        if !valid {
            return None;
        }
        total = total * 60.0 + part.parse::<f64>().ok()?;
    }
    Some(total)
}

/// One editor line per segment, `[start-end] text`; without any times, just the texts.
pub fn to_text(segments: &[Segment]) -> String {
    let timed = segments.iter().any(|s| s.end > s.start);
    segments
        .iter()
        .map(|s| {
            let text = s.text.replace(['\r', '\n'], " ");
            if timed {
                format!("[{}-{}] {text}", format_timestamp(s.start, '.'), format_timestamp(s.end, '.'))
            } else {
                text
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// A leading `[time]` or `[start-end]` marker, if the line has one.
fn marker(line: &str) -> Option<(f64, f64, &str)> {
    let rest = line.strip_prefix('[')?;
    let close = rest.find(']')?;
    let (inside, body) = (&rest[..close], &rest[close + 1..]);
    let (start, end) = match inside.split_once('-') {
        Some((a, b)) => (a, Some(b)),
        None => (inside, None),
    };
    // A marker is a time: "[1]" or "[music]" stay part of the text. 1.0.3 also wrote
    // "[0003.200-0007.000]" (seconds), which is accepted here.
    let looks_like_time = |t: &str| t.contains(':') || (t.contains('.') && end.is_some());
    if !looks_like_time(start.trim()) {
        return None;
    }
    let start = parse_timestamp(start)?;
    let end = match end {
        Some(e) => parse_timestamp(e)?,
        None => start,
    };
    Some((start.min(end), start.max(end), body.trim()))
}

/// Read the editor text back. Lines without a marker keep zero times, as before.
pub fn parse_text(text: &str) -> Vec<Segment> {
    let mut segments = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        match marker(line) {
            Some((start, end, body)) => {
                if !body.is_empty() {
                    segments.push(Segment::new(start, end, body, false));
                }
            }
            None => segments.push(Segment::new(0.0, 0.0, line, false)),
        }
    }
    renumber(&mut segments);
    segments
}

/// Keep what the editor text cannot say (`is_generated`) for lines that did not change.
pub fn carry_over(old: &[Segment], new: &mut [Segment]) {
    let close = |a: f64, b: f64| (a - b).abs() < 0.001;
    for segment in new {
        if old.iter().any(|o| o.is_generated && o.text == segment.text && close(o.start, segment.start) && close(o.end, segment.end)) {
            segment.is_generated = true;
        }
    }
}

pub const SHORTEST_SECONDS: f64 = 0.7;
pub const LONGEST_SECONDS: f64 = 8.0;
pub const DENSEST_CHARS_PER_SECOND: f64 = 24.0;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Issue {
    /// 1-based segment number, as the editor shows it.
    pub segment: usize,
    pub flag: String,
}

/// Flag each segment and return all issues.
pub fn analyze(segments: &mut [Segment]) -> Vec<Issue> {
    let mut issues = Vec::new();
    let mut previous_end: f64 = -1.0;
    for (i, segment) in segments.iter_mut().enumerate() {
        let text = segment.text.trim();
        let duration = (segment.end - segment.start).max(0.0);
        let mut flags = Vec::new();
        if text.is_empty() {
            flags.push("empty_text");
        }
        if duration < SHORTEST_SECONDS {
            flags.push("too_short");
        }
        if duration > LONGEST_SECONDS {
            flags.push("too_long");
        }
        if previous_end >= 0.0 && segment.start < previous_end - 0.0005 {
            flags.push("overlap");
        }
        let letters = text.chars().filter(|c| !c.is_whitespace()).count();
        if letters as f64 / duration.max(0.01) > DENSEST_CHARS_PER_SECOND {
            flags.push("dense_text");
        }
        issues.extend(flags.iter().map(|f| Issue { segment: i + 1, flag: (*f).to_string() }));
        segment.review_flags = flags.into_iter().map(str::to_string).collect();
        previous_end = previous_end.max(segment.end);
    }
    issues
}

/// "low", "medium", "high" or "pending", as 1.0.3 summed up a document.
pub fn confidence(issue_count: usize, language_probability: f64) -> &'static str {
    if issue_count > 4 {
        "low"
    } else if issue_count > 0 {
        "medium"
    } else if language_probability >= 0.8 {
        "high"
    } else if language_probability > 0.0 {
        "medium"
    } else {
        "pending"
    }
}

/// The two halves of a segment: split the time in the middle and the text at the middle word.
pub fn split(segments: &mut Vec<Segment>, index: usize) -> bool {
    let Some(segment) = segments.get(index) else { return false };
    let middle = ((segment.start + segment.end) / 2.0 * 1000.0).round() / 1000.0;
    if middle <= segment.start || middle >= segment.end {
        return false;
    }
    let words: Vec<&str> = segment.text.split_whitespace().collect();
    // One word (or a language without spaces): both halves keep it, to be edited.
    let (first, second) = if words.len() < 2 {
        (segment.text.clone(), segment.text.clone())
    } else {
        let half = words.len().div_ceil(2);
        (words[..half].join(" "), words[half..].join(" "))
    };
    let left = Segment::new(segment.start, middle, first, false);
    let right = Segment::new(middle, segment.end, second, false);
    segments.splice(index..=index, [left, right]);
    renumber(segments);
    true
}

/// Join a segment with the one after it.
pub fn merge(segments: &mut Vec<Segment>, index: usize) -> bool {
    if index + 1 >= segments.len() {
        return false;
    }
    let next = segments.remove(index + 1);
    let current = &mut segments[index];
    current.start = current.start.min(next.start);
    current.end = current.end.max(next.end);
    current.text = format!("{} {}", current.text, next.text).trim().to_string();
    current.is_generated = false;
    renumber(segments);
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Srt,
    Vtt,
    Txt,
}

impl Format {
    pub const ALL: [Format; 3] = [Format::Srt, Format::Vtt, Format::Txt];

    pub fn ext(self) -> &'static str {
        match self {
            Format::Srt => "srt",
            Format::Vtt => "vtt",
            Format::Txt => "txt",
        }
    }

    pub fn from_ext(ext: &str) -> Option<Format> {
        Format::ALL.into_iter().find(|f| f.ext().eq_ignore_ascii_case(ext.trim()))
    }
}

/// The file contents. `offset_ms` moves every cue (later when positive), never below zero.
pub fn render(segments: &[Segment], format: Format, offset_ms: i64) -> String {
    let offset = offset_ms as f64 / 1000.0;
    let moved = |t: f64| (t + offset).max(0.0);
    let line = |s: &Segment| s.text.replace("\r\n", "\n");
    let mut out = String::new();
    match format {
        Format::Srt => {
            for (i, s) in segments.iter().enumerate() {
                out.push_str(&format!(
                    "{}\n{} --> {}\n{}\n\n",
                    i + 1,
                    format_timestamp(moved(s.start), ','),
                    format_timestamp(moved(s.end), ','),
                    line(s)
                ));
            }
        }
        Format::Vtt => {
            out.push_str("WEBVTT\n\n");
            for s in segments {
                out.push_str(&format!("{} --> {}\n{}\n\n", format_timestamp(moved(s.start), '.'), format_timestamp(moved(s.end), '.'), line(s)));
            }
        }
        Format::Txt => {
            for s in segments {
                out.push_str(&line(s));
                out.push('\n');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(start: f64, end: f64, text: &str) -> Segment {
        Segment::new(start, end, text, true)
    }

    #[test]
    fn timestamps_format_and_parse() {
        assert_eq!(format_timestamp(3723.4567, ','), "01:02:03,457");
        assert_eq!(format_timestamp(1.001, '.'), "00:00:01.001");
        assert_eq!(format_timestamp(-1.0, '.'), "00:00:00.000");
        assert_eq!(parse_timestamp("01:02:03,457"), Some(3723.457));
        assert_eq!(parse_timestamp("2:05"), Some(125.0));
        assert_eq!(parse_timestamp("7.5"), Some(7.5));
        for bad in ["", "a:00", "1:2:3:4", "-1", "1e3", "1.5:00", "1..2"] {
            assert_eq!(parse_timestamp(bad), None, "{bad}");
        }
    }

    #[test]
    fn editor_text_round_trips_with_times() {
        let segments = vec![seg(1.0, 3.25, "Hello"), seg(3.25, 7.0, "둘째 줄")];
        let text = to_text(&segments);
        assert_eq!(text, "[00:00:01.000-00:00:03.250] Hello\n[00:00:03.250-00:00:07.000] 둘째 줄");
        let mut back = parse_text(&text);
        carry_over(&segments, &mut back);
        renumber(&mut back);
        assert_eq!(back.iter().map(|s| (s.start, s.end, s.text.clone(), s.is_generated)).collect::<Vec<_>>(), vec![
            (1.0, 3.25, "Hello".to_string(), true),
            (3.25, 7.0, "둘째 줄".to_string(), true),
        ]);
    }

    #[test]
    fn editor_text_accepts_hand_written_and_old_markers() {
        let back = parse_text("[00:12:34] start only\n[0003.200-0007.000] old seconds form\n[music] not a time\n[1] neither\n\nplain\n[00:00:01]\n");
        let got: Vec<(f64, f64, &str)> = back.iter().map(|s| (s.start, s.end, s.text.as_str())).collect();
        assert_eq!(got, vec![
            (754.0, 754.0, "start only"),
            (3.2, 7.0, "old seconds form"),
            (0.0, 0.0, "[music] not a time"),
            (0.0, 0.0, "[1] neither"),
            (0.0, 0.0, "plain"),
        ]);
        // Untimed documents show as plain text.
        assert_eq!(to_text(&parse_text("a\nb")), "a\nb");
    }

    #[test]
    fn analysis_flags_what_1_0_3_flagged() {
        let mut segments = vec![
            seg(0.0, 0.5, "short"),
            seg(0.4, 10.0, "overlaps and is long"),
            seg(10.0, 11.0, "abcdefghijklmnopqrstuvwxyz0123456789"),
            seg(11.0, 13.0, ""),
            seg(13.0, 15.0, "fine"),
        ];
        let issues = analyze(&mut segments);
        assert_eq!(segments[0].review_flags, ["too_short"]);
        assert_eq!(segments[1].review_flags, ["too_long", "overlap"]);
        assert_eq!(segments[2].review_flags, ["dense_text"]);
        assert_eq!(segments[3].review_flags, ["empty_text"]);
        assert!(segments[4].review_flags.is_empty());
        assert_eq!(issues.len(), 5);
        assert_eq!(confidence(issues.len(), 0.99), "low");
        assert_eq!(confidence(1, 0.99), "medium");
        assert_eq!(confidence(0, 0.99), "high");
        assert_eq!(confidence(0, 0.5), "medium");
        assert_eq!(confidence(0, 0.0), "pending");
    }

    #[test]
    fn split_and_merge() {
        let mut segments = vec![seg(0.0, 4.0, "one two three"), seg(4.0, 6.0, "four")];
        assert!(split(&mut segments, 0));
        assert_eq!(segments.len(), 3);
        assert_eq!((segments[0].text.as_str(), segments[0].end), ("one two", 2.0));
        assert_eq!((segments[1].text.as_str(), segments[1].start, segments[1].segment_id), ("three", 2.0, 1));
        assert!(merge(&mut segments, 1));
        assert_eq!((segments[1].text.as_str(), segments[1].start, segments[1].end), ("three four", 2.0, 6.0));
        assert!(!merge(&mut segments, 1), "nothing after the last one");
        assert!(!split(&mut segments, 5));
        let mut point = vec![seg(1.0, 1.0, "x")];
        assert!(!split(&mut point, 0));
    }

    #[test]
    fn export_formats() {
        let segments = vec![seg(1.0, 2.5, "Hello"), seg(3.0, 4.0, "World")];
        assert_eq!(
            render(&segments, Format::Srt, 0),
            "1\n00:00:01,000 --> 00:00:02,500\nHello\n\n2\n00:00:03,000 --> 00:00:04,000\nWorld\n\n"
        );
        assert_eq!(render(&segments, Format::Vtt, 500), "WEBVTT\n\n00:00:01.500 --> 00:00:03.000\nHello\n\n00:00:03.500 --> 00:00:04.500\nWorld\n\n");
        assert_eq!(render(&segments, Format::Vtt, -2000), "WEBVTT\n\n00:00:00.000 --> 00:00:00.500\nHello\n\n00:00:01.000 --> 00:00:02.000\nWorld\n\n");
        assert_eq!(render(&segments, Format::Txt, 0), "Hello\nWorld\n");
        assert_eq!(Format::from_ext("SRT"), Some(Format::Srt));
        assert_eq!(Format::from_ext("md"), None);
    }

    #[test]
    fn normalize_drops_empty_and_orders_times() {
        let mut segments = vec![seg(5.0, 1.0, "  swapped "), seg(f64::NAN, -2.0, "bad times"), seg(1.0, 2.0, "   ")];
        normalize(&mut segments);
        assert_eq!(segments.len(), 2);
        assert_eq!((segments[0].start, segments[0].end, segments[0].text.as_str()), (1.0, 5.0, "swapped"));
        assert_eq!((segments[1].start, segments[1].end, segments[1].segment_id), (0.0, 0.0, 1));
    }
}

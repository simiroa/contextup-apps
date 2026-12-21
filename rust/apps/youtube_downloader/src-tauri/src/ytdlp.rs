//! Running yt-dlp: inspecting a link and downloading one queue item.

use std::collections::HashMap;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};

use crate::engine::EngineState;

/// Progress lines carry this prefix so they can be told apart from yt-dlp's other output.
pub const PROGRESS_PREFIX: &str = "[ctxprogress]";
const ANALYZE_TIMEOUT: Duration = Duration::from_secs(180);

/// The format choices, in the order the UI shows them, and the yt-dlp options behind them.
pub const QUALITIES: [&str; 6] = [
    "Best Video+Audio",
    "4K (2160p)",
    "1080p",
    "720p",
    "Audio Only (MP3)",
    "Audio Only (M4A)",
];

fn format_args(quality: &str) -> Vec<String> {
    let video = |f: &str| vec!["-f".to_string(), f.to_string()];
    let audio = |codec: &str| ["-f", "bestaudio/best", "-x", "--audio-format", codec].map(String::from).to_vec();
    match quality {
        "4K (2160p)" => video("bestvideo[height<=2160]+bestaudio/best[height<=2160]"),
        "1080p" => video("bestvideo[height<=1080]+bestaudio/best[height<=1080]"),
        "720p" => video("bestvideo[height<=720]+bestaudio/best[height<=720]"),
        "Audio Only (MP3)" => audio("mp3"),
        "Audio Only (M4A)" => audio("m4a"),
        _ => video("bestvideo+bestaudio/best"),
    }
}

/// What the analysis found, as the UI shows it.
#[derive(Debug, Clone, Serialize, Default)]
pub struct VideoInfo {
    pub title: String,
    pub uploader: String,
    pub duration: String,
    pub extractor: String,
    pub thumbnail: String,
    pub webpage_url: String,
    /// Entries in a playlist link (analysed flat, so this is quick).
    pub playlist_count: Option<usize>,
}

/// One queue item, as the UI sends it.
#[derive(Debug, Clone, Deserialize)]
pub struct DownloadRequest {
    pub id: u32,
    pub url: String,
    pub quality: String,
    pub subs: bool,
    pub dir: PathBuf,
}

/// Options every run shares: the executable, no user config, Deno and ffmpeg when present.
fn base_command(engine: &EngineState, ffmpeg: Option<&Path>) -> Result<std::process::Command> {
    let exe = engine.ytdlp.as_ref().ok_or_else(|| anyhow!("yt-dlp is not available."))?;
    let mut cmd = ctx_app::hidden_command(exe);
    cmd.args(["--ignore-config", "--no-warnings"]);
    if let Some(deno) = &engine.deno {
        let mut arg = OsString::from("deno:");
        arg.push(deno);
        cmd.arg("--js-runtimes").arg(arg);
    }
    if let Some(ffmpeg) = ffmpeg {
        cmd.arg("--ffmpeg-location").arg(ffmpeg);
    }
    cmd.env("PYTHONIOENCODING", "utf-8").env("PYTHONUTF8", "1");
    Ok(cmd)
}

/// yt-dlp options for one queue item (without the executable and shared options).
pub fn download_args(req: &DownloadRequest) -> Vec<String> {
    let mut args = vec![
        "--newline".to_string(),
        "--progress-template".to_string(),
        format!("download:{PROGRESS_PREFIX}%(progress._percent_str)s"),
        "-o".to_string(),
        // The id keeps two videos with the same title apart (yt-dlp's own default name).
        req.dir.join("%(title)s [%(id)s].%(ext)s").to_string_lossy().into_owned(),
    ];
    args.extend(format_args(&req.quality));
    if req.subs {
        // Uploaded subtitles first; auto-generated ones when there are none.
        args.extend(["--write-subs", "--write-auto-subs", "--sub-langs", "en.*,ko.*"].map(String::from));
    }
    args
}

/// "  42.5%" → 0.425
pub fn parse_percent(text: &str) -> Option<f64> {
    text.trim().trim_end_matches('%').trim().parse::<f64>().ok().map(|p| (p / 100.0).clamp(0.0, 1.0))
}

/// The last line starting with "ERROR:", else the last line.
pub fn error_line(output: &str) -> String {
    let lines: Vec<&str> = output.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    lines.iter().rev().find(|l| l.starts_with("ERROR:")).or(lines.last()).map(|s| s.to_string()).unwrap_or_default()
}

fn text_field(v: &serde_json::Value, keys: &[&str]) -> String {
    keys.iter().find_map(|k| v.get(*k).and_then(|x| x.as_str())).unwrap_or("").to_string()
}

pub fn parse_info(json: &str) -> Result<VideoInfo> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|_| anyhow!("yt-dlp returned output that is not JSON."))?;
    Ok(VideoInfo {
        title: text_field(&v, &["title"]),
        uploader: text_field(&v, &["uploader", "channel"]),
        duration: text_field(&v, &["duration_string"]),
        extractor: text_field(&v, &["extractor_key", "extractor"]),
        thumbnail: text_field(&v, &["thumbnail"]),
        webpage_url: text_field(&v, &["webpage_url", "original_url"]),
        playlist_count: v.get("entries").and_then(|e| e.as_array()).map(Vec::len),
    })
}

/// `--dump-single-json --flat-playlist`: quick even for a playlist link.
pub fn analyze(engine: &EngineState, ffmpeg: Option<&Path>, url: &str) -> Result<VideoInfo> {
    let mut child = base_command(engine, ffmpeg)?
        .args(["--dump-single-json", "--flat-playlist", "--", url])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    // Read both pipes on threads so a full pipe never stalls yt-dlp.
    let out = read_all(child.stdout.take());
    let err = read_all(child.stderr.take());
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() > ANALYZE_TIMEOUT {
            let _ = child.kill();
            bail!("yt-dlp did not answer within {} seconds.", ANALYZE_TIMEOUT.as_secs());
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let (stdout, stderr) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
    if !status.success() {
        let line = error_line(&stderr);
        bail!(if line.is_empty() { format!("yt-dlp exited with {status}") } else { line });
    }
    let mut info = parse_info(&stdout)?;
    if info.webpage_url.is_empty() {
        info.webpage_url = url.to_string();
    }
    Ok(info)
}

fn read_all<R: Read + Send + 'static>(pipe: Option<R>) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut text = String::new();
        if let Some(mut pipe) = pipe {
            let mut bytes = Vec::new();
            let _ = pipe.read_to_end(&mut bytes);
            text = String::from_utf8_lossy(&bytes).into_owned();
        }
        text
    })
}

/// Running downloads by queue id, so Cancel can stop one.
#[derive(Default)]
pub struct Running(Mutex<HashMap<u32, u32>>);

impl Running {
    /// Stop a download and the ffmpeg it may have started. Taking the id out of the map is how
    /// `download` learns the exit was a cancel, not a failure.
    pub fn cancel(&self, id: u32) -> bool {
        let pid = self.0.lock().unwrap().remove(&id);
        match pid {
            Some(pid) => {
                let _ = ctx_app::hidden_command("taskkill").args(["/PID", &pid.to_string(), "/T", "/F"]).status();
                true
            }
            None => false,
        }
    }

    /// Stop everything: the window is closing, and yt-dlp must not outlive it.
    pub fn cancel_all(&self) {
        let ids: Vec<u32> = self.0.lock().unwrap().keys().copied().collect();
        for id in ids {
            self.cancel(id);
        }
    }
}

pub enum Outcome {
    Done,
    Cancelled,
}

fn file_names(dir: &Path) -> std::collections::HashSet<std::ffi::OsString> {
    std::fs::read_dir(dir).map(|it| it.filter_map(|e| e.ok()).map(|e| e.file_name()).collect()).unwrap_or_default()
}

/// yt-dlp's leftovers from a cancelled download: `*.part`, `*.part-FragN`, `*.ytdl`, `*.temp.*`.
fn is_partial(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".part") || lower.contains(".part-frag") || lower.ends_with(".ytdl") || lower.contains(".temp.")
}

/// Remove the partial files this download created; files that were there before stay. A killed
/// process can hold its file for a moment, so this retries for up to two seconds.
fn remove_new_partials(dir: &Path, before: &std::collections::HashSet<std::ffi::OsString>) {
    for _ in 0..10 {
        let mut left = false;
        for name in file_names(dir).difference(before) {
            if name.to_str().is_some_and(is_partial) && std::fs::remove_file(dir.join(name)).is_err() {
                left = true;
            }
        }
        if !left {
            return;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Download one item, calling `on_progress` with 0..1 as yt-dlp reports it.
pub fn download(
    engine: &EngineState,
    ffmpeg: Option<&Path>,
    req: &DownloadRequest,
    running: &Running,
    on_progress: &dyn Fn(f64),
) -> Result<Outcome> {
    std::fs::create_dir_all(&req.dir)?;
    let before = file_names(&req.dir);
    let mut child: Child = base_command(engine, ffmpeg)?
        .args(download_args(req))
        .arg("--")
        .arg(&req.url)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    running.0.lock().unwrap().insert(req.id, child.id());
    let err = read_all(child.stderr.take());
    let mut errors: Vec<String> = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        for line in BufReader::new(stdout).lines().map_while(|l| l.ok()) {
            let line = line.trim();
            if let Some(rest) = line.strip_prefix(PROGRESS_PREFIX) {
                if let Some(p) = parse_percent(rest) {
                    on_progress(p);
                }
            } else if line.starts_with("ERROR:") {
                errors.push(line.to_string());
            }
        }
    }
    let status = child.wait()?;
    let cancelled = running.0.lock().unwrap().remove(&req.id).is_none();
    let stderr = err.join().unwrap_or_default();
    if status.success() {
        return Ok(Outcome::Done);
    }
    if cancelled {
        remove_new_partials(&req.dir, &before);
        return Ok(Outcome::Cancelled);
    }
    let line = errors.last().cloned().unwrap_or_else(|| error_line(&stderr));
    bail!(if line.is_empty() { format!("yt-dlp exited with {status}") } else { line })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(quality: &str, subs: bool) -> DownloadRequest {
        DownloadRequest { id: 1, url: "https://example.com/v".into(), quality: quality.into(), subs, dir: PathBuf::from(r"C:\Out") }
    }

    #[test]
    fn download_args_match_the_python_version() {
        let args = download_args(&req("1080p", false));
        assert_eq!(args[0], "--newline");
        assert_eq!(args[2], "download:[ctxprogress]%(progress._percent_str)s");
        assert_eq!(args[4], r"C:\Out\%(title)s [%(id)s].%(ext)s");
        assert_eq!(&args[5..], ["-f", "bestvideo[height<=1080]+bestaudio/best[height<=1080]"]);

        let mp3 = download_args(&req("Audio Only (MP3)", true));
        assert!(mp3.windows(5).any(|w| w == ["-f", "bestaudio/best", "-x", "--audio-format", "mp3"]));
        assert!(mp3.ends_with(&["--write-subs", "--write-auto-subs", "--sub-langs", "en.*,ko.*"].map(String::from)));

        assert!(download_args(&req("unknown", false)).ends_with(&["-f".into(), "bestvideo+bestaudio/best".into()]));
        for q in QUALITIES {
            assert!(format_args(q).len() >= 2, "{q}");
        }
    }

    #[test]
    fn parses_progress_and_errors() {
        assert_eq!(parse_percent("  42.5%"), Some(0.425));
        assert_eq!(parse_percent("100.0%"), Some(1.0));
        assert_eq!(parse_percent("N/A"), None);
        assert_eq!(error_line("a\nERROR: first\nb\nERROR: second\nc"), "ERROR: second");
        assert_eq!(error_line("just this"), "just this");
    }

    /// A small public sample clip; yt-dlp's generic extractor downloads direct links.
    const SAMPLE: &str = "https://www.w3schools.com/html/mov_bbb.mp4";

    fn real_engine() -> EngineState {
        let root = std::env::var("CTX_ROOT").expect("set CTX_ROOT to a hub folder whose Externals has yt-dlp");
        crate::engine::Engine::new(PathBuf::from(root).join("Externals")).ensure(&|_| {}).unwrap()
    }

    #[test]
    #[ignore = "network and a real yt-dlp: CTX_ROOT=<hub> cargo test -- --ignored"]
    fn analyzes_and_downloads_with_progress() {
        let engine = real_engine();
        let info = analyze(&engine, None, SAMPLE).unwrap();
        assert!(!info.title.is_empty());
        let dir = std::env::temp_dir().join("ydl-it-download");
        let _ = std::fs::remove_dir_all(&dir);
        let req = DownloadRequest { id: 7, url: SAMPLE.into(), quality: QUALITIES[0].into(), subs: false, dir: dir.clone() };
        let seen = Mutex::new(Vec::new());
        let outcome = download(&engine, None, &req, &Running::default(), &|p| seen.lock().unwrap().push(p)).unwrap();
        assert!(matches!(outcome, Outcome::Done));
        let files: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).collect();
        assert_eq!(files.len(), 1, "{files:?}");
        assert!(files[0].metadata().unwrap().len() > 100_000);
        assert!(seen.lock().unwrap().iter().any(|p| *p >= 0.99), "progress seen: {:?}", seen.lock().unwrap());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    #[ignore = "network and a real yt-dlp: CTX_ROOT=<hub> cargo test -- --ignored"]
    fn cancel_stops_a_running_download() {
        let engine = real_engine();
        let dir = std::env::temp_dir().join("ydl-it-cancel");
        let _ = std::fs::remove_dir_all(&dir);
        // Big enough (10 MB) that the download is still running when the cancel lands.
        let url = "https://test-videos.co.uk/vids/bigbuckbunny/mp4/h264/1080/Big_Buck_Bunny_1080_10s_10MB.mp4";
        let req = DownloadRequest { id: 8, url: url.into(), quality: QUALITIES[0].into(), subs: false, dir: dir.clone() };
        let running = Running::default();
        // Cancel as soon as the first progress line arrives.
        let outcome = download(&engine, None, &req, &running, &|_| {
            running.cancel(8);
        });
        assert!(matches!(outcome, Ok(Outcome::Cancelled)), "expected a cancel, got {:?}", outcome.map(|_| ()));
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name()).collect();
        assert!(left.iter().all(|n| !is_partial(&n.to_string_lossy())), "partial files left: {left:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    #[ignore = "network and a real yt-dlp: CTX_ROOT=<hub> cargo test -- --ignored"]
    fn analyzes_a_youtube_link_with_deno() {
        // Metadata only, nothing is downloaded. YouTube is the path that needs Deno.
        let engine = real_engine();
        assert!(engine.deno.is_some(), "Deno is missing from Externals");
        let info = analyze(&engine, None, "https://www.youtube.com/watch?v=jNQXAC9IVRw").unwrap();
        assert_eq!(info.extractor, "Youtube");
        assert!(!info.title.is_empty() && !info.duration.is_empty() && info.thumbnail.starts_with("https://"), "{info:?}");
    }

    #[test]
    fn recognises_partial_files() {
        for name in ["clip.mp4.part", "clip.f137.mp4.part-Frag3", "clip.mp4.ytdl", "clip.temp.mp4"] {
            assert!(is_partial(name), "{name}");
        }
        for name in ["clip.mp4", "clip.en.vtt", "partner.mp3"] {
            assert!(!is_partial(name), "{name}");
        }
    }

    #[test]
    fn parses_video_and_playlist_info() {
        let video = parse_info(r#"{"title":"T","uploader":"U","duration_string":"3:04","extractor_key":"Youtube","thumbnail":"https://i/t.jpg","webpage_url":"https://w"}"#).unwrap();
        assert_eq!((video.title.as_str(), video.duration.as_str(), video.playlist_count), ("T", "3:04", None));
        let list = parse_info(r#"{"title":"L","channel":"C","entries":[{},{},{}]}"#).unwrap();
        assert_eq!((list.uploader.as_str(), list.playlist_count), ("C", Some(3)));
        assert!(parse_info("not json").is_err());
    }
}

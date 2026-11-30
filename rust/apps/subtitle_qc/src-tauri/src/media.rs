//! ffmpeg: decoding the sound for whisper, and a playable preview for containers the web view
//! cannot show.

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, SystemTime};

use ctx_app::HubEnv;
use sha2::{Digest, Sha256};

use crate::error::{Error, Result};

pub const SUPPORTED: [&str; 10] = ["mp4", "mov", "avi", "mkv", "webm", "mp3", "wav", "m4a", "flac", "ogg"];
const AUDIO: [&str; 5] = ["mp3", "wav", "m4a", "flac", "ogg"];
/// What the web view plays as it is; the others get a preview. A file in this list can still
/// hold a codec it cannot decode, and then the UI asks for a preview too.
const PLAYABLE: [&str; 7] = ["mp4", "webm", "mp3", "wav", "m4a", "flac", "ogg"];
pub const SAMPLE_RATE: usize = 16_000;
/// Decoding stops here (twelve hours): the samples alone would be 2.7 GB.
const MAX_SAMPLES: usize = SAMPLE_RATE * 60 * 60 * 12;
/// Peaks below -60 dBFS are digital silence: nothing to transcribe.
const SILENCE_PEAK: f32 = 0.001;
const PREVIEW_KEEP: Duration = Duration::from_secs(14 * 24 * 3600);
const PREVIEW_MAX_BYTES: u64 = 4 * 1024 * 1024 * 1024;

fn extension(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

pub fn is_supported(path: &Path) -> bool {
    SUPPORTED.contains(&extension(path).as_str())
}

pub fn is_audio(path: &Path) -> bool {
    AUDIO.contains(&extension(path).as_str())
}

pub fn plays_directly(path: &Path) -> bool {
    PLAYABLE.contains(&extension(path).as_str())
}

/// `FFMPEG_PATH` (a file or a folder) when it works, else ffmpeg on PATH.
pub fn ffmpeg(env: &HubEnv) -> Result<PathBuf> {
    env.ffmpeg_location()
        .map(|p| if p.is_dir() { p.join("ffmpeg.exe") } else { p })
        .filter(|p| p.is_file())
        .or_else(|| ctx_app::find_on_path("ffmpeg.exe"))
        .ok_or_else(|| Error::new("no_ffmpeg", ""))
}

fn command(ffmpeg: &Path) -> Command {
    let mut command = ctx_app::hidden_command(ffmpeg);
    command.args(["-nostdin", "-hide_banner"]).stdin(Stdio::null());
    command
}

/// Read stderr on the side so a chatty ffmpeg cannot block; keeps the last lines.
fn collect_stderr(stderr: ChildStderr) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut tail = Vec::new();
        for line in BufReader::new(stderr).split(b'\n') {
            let Ok(line) = line else { break };
            tail.push(String::from_utf8_lossy(&line).trim().to_string());
            if tail.len() > 20 {
                tail.remove(0);
            }
        }
        tail.retain(|l| !l.is_empty());
        tail.last().cloned().unwrap_or_default()
    })
}

/// End ffmpeg and anything it started: a package manager's `ffmpeg.exe` can be a small shim
/// that runs the real one, which would otherwise carry on.
fn stop(child: &mut Child) {
    #[cfg(windows)]
    if matches!(child.try_wait(), Ok(None)) {
        let _ = ctx_app::hidden_command("taskkill.exe")
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// The first audio track as 16 kHz mono samples.
pub fn decode(ffmpeg: &Path, media: &Path, cancel: &AtomicBool) -> Result<Vec<f32>> {
    if !media.is_file() {
        return Err(Error::new("missing_file", media.display().to_string()));
    }
    let mut child = command(ffmpeg)
        .args(["-v", "error", "-i"])
        .arg(media)
        .args(["-map", "0:a:0", "-ac", "1", "-ar", "16000", "-f", "f32le", "-"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| Error::new("no_ffmpeg", e.to_string()))?;
    let errors = collect_stderr(child.stderr.take().expect("piped"));
    let mut stdout = child.stdout.take().expect("piped");
    let mut samples: Vec<f32> = Vec::new();
    let mut buffer = vec![0u8; 1 << 18];
    let mut held = 0;
    loop {
        if cancel.load(Ordering::SeqCst) {
            stop(&mut child);
            return Err(Error::cancelled());
        }
        let n = match stdout.read(&mut buffer[held..]) {
            Ok(0) => break,
            Ok(n) => held + n,
            Err(e) => {
                stop(&mut child);
                return Err(Error::new("decode_failed", e.to_string()));
            }
        };
        let whole = n - n % 4;
        samples.extend(buffer[..whole].chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])));
        buffer.copy_within(whole..n, 0);
        held = n - whole;
        if samples.len() > MAX_SAMPLES {
            stop(&mut child);
            return Err(Error::new("too_long", ""));
        }
    }
    let status = child.wait().map_err(|e| Error::new("decode_failed", e.to_string()))?;
    let message = errors.join().unwrap_or_default();
    if !status.success() {
        if message.contains("matches no streams") {
            return Err(Error::new("no_audio", ""));
        }
        return Err(Error::new("decode_failed", message));
    }
    Ok(samples)
}

pub fn is_silent(samples: &[f32]) -> bool {
    !samples.iter().any(|s| s.abs() >= SILENCE_PEAK)
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Probe {
    pub seconds: f64,
    pub video_codec: String,
    pub audio_codec: String,
}

/// What `ffmpeg -i` says about a file (ffprobe is not always there).
pub fn parse_probe(text: &str) -> Probe {
    let mut probe = Probe::default();
    for line in text.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("Duration:") {
            let value = rest.split(',').next().unwrap_or("").trim();
            probe.seconds = crate::document::parse_timestamp(value).unwrap_or(0.0);
        } else if line.starts_with("Stream #") {
            for (kind, slot) in [("Video:", &mut probe.video_codec), ("Audio:", &mut probe.audio_codec)] {
                if let Some((_, after)) = line.split_once(kind) {
                    // A cover picture in an audio file is not its video.
                    if slot.is_empty() && !line.contains("(attached pic)") {
                        *slot = after.split_whitespace().next().unwrap_or("").trim_end_matches(',').to_string();
                    }
                }
            }
        }
    }
    probe
}

pub fn probe(ffmpeg: &Path, media: &Path) -> Result<Probe> {
    let output = command(ffmpeg).arg("-i").arg(media).output().map_err(|e| Error::new("no_ffmpeg", e.to_string()))?;
    // ffmpeg exits with an error here (no output file); the description is on stderr.
    let probe = parse_probe(&String::from_utf8_lossy(&output.stderr));
    if probe.video_codec.is_empty() && probe.audio_codec.is_empty() {
        return Err(Error::new("decode_failed", media.display().to_string()));
    }
    Ok(probe)
}

/// One preview per file version.
fn preview_name(media: &Path, audio_only: bool) -> String {
    let meta = std::fs::metadata(media).ok();
    let size = meta.as_ref().map_or(0, |m| m.len());
    let modified = meta
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    let digest = Sha256::digest(format!("{}|{size}|{modified}", media.display().to_string().to_lowercase()));
    let key: String = digest.iter().take(12).map(|b| format!("{b:02x}")).collect();
    format!("{key}.{}", if audio_only { "m4a" } else { "mp4" })
}

/// ffmpeg arguments for a preview: copy what the web view already plays, encode the rest.
fn preview_args(probe: &Probe) -> Vec<&'static str> {
    let video = !probe.video_codec.is_empty();
    let mut args: Vec<&'static str> = Vec::new();
    if video {
        args.extend(["-map", "0:v:0"]);
        if probe.video_codec == "h264" {
            args.extend(["-c:v", "copy"]);
        } else {
            args.extend([
                "-c:v", "libx264", "-preset", "veryfast", "-crf", "26", "-pix_fmt", "yuv420p",
                "-vf", "scale=w='min(1280,iw)':h='min(720,ih)':force_original_aspect_ratio=decrease:force_divisible_by=2",
            ]);
        }
    } else {
        args.push("-vn");
    }
    if !probe.audio_codec.is_empty() {
        args.extend(["-map", "0:a:0"]);
        if probe.audio_codec == "aac" {
            args.extend(["-c:a", "copy"]);
        } else {
            args.extend(["-c:a", "aac", "-b:a", "128k", "-ac", "2"]);
        }
    }
    args.extend(["-movflags", "+faststart"]);
    args
}

/// Make (or reuse) a preview of `media` in `cache`. `progress` gets 0..1.
pub fn preview(ffmpeg: &Path, media: &Path, cache: &Path, cancel: &AtomicBool, progress: &dyn Fn(f64)) -> Result<PathBuf> {
    let found = probe(ffmpeg, media)?;
    let audio_only = found.video_codec.is_empty();
    let target = cache.join(preview_name(media, audio_only));
    if target.is_file() {
        return Ok(target);
    }
    std::fs::create_dir_all(cache).map_err(|e| Error::new("preview_failed", e.to_string()))?;
    let part = target.with_extension(format!("{}.part.{}", std::process::id(), if audio_only { "m4a" } else { "mp4" }));
    let mut args = preview_args(&found);
    let mut result = run_preview(ffmpeg, media, &part, &args, found.seconds, cancel, progress);
    // Copying fails for some streams (odd timestamps); encode them instead.
    if matches!(&result, Err(e) if !e.is_cancelled()) && args.contains(&"copy") {
        let encode = Probe { video_codec: if audio_only { String::new() } else { "other".into() }, audio_codec: if found.audio_codec.is_empty() { String::new() } else { "other".into() }, ..found.clone() };
        args = preview_args(&encode);
        result = run_preview(ffmpeg, media, &part, &args, found.seconds, cancel, progress);
    }
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
        result?;
    }
    std::fs::rename(&part, &target).map_err(|e| Error::new("preview_failed", e.to_string()))?;
    Ok(target)
}

fn run_preview(ffmpeg: &Path, media: &Path, part: &Path, args: &[&str], seconds: f64, cancel: &AtomicBool, progress: &dyn Fn(f64)) -> Result<()> {
    let mut child = command(ffmpeg)
        .args(["-v", "error", "-y", "-i"])
        .arg(media)
        .args(args)
        .args(["-progress", "pipe:1", "-nostats"])
        .arg(part)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| Error::new("no_ffmpeg", e.to_string()))?;
    let errors = collect_stderr(child.stderr.take().expect("piped"));
    // ffmpeg writes progress about twice a second, so cancel is seen quickly.
    for line in BufReader::new(child.stdout.take().expect("piped")).lines() {
        if cancel.load(Ordering::SeqCst) {
            stop(&mut child);
            return Err(Error::cancelled());
        }
        let Ok(line) = line else { break };
        if let Some(micros) = line.strip_prefix("out_time_us=").and_then(|v| v.trim().parse::<f64>().ok()) {
            if seconds > 0.0 {
                progress((micros / 1e6 / seconds).clamp(0.0, 1.0));
            }
        }
    }
    let status = child.wait().map_err(|e| Error::new("preview_failed", e.to_string()))?;
    let message = errors.join().unwrap_or_default();
    if cancel.load(Ordering::SeqCst) {
        return Err(Error::cancelled());
    }
    if !status.success() {
        return Err(Error::new("preview_failed", message));
    }
    Ok(())
}

/// Drop old previews and keep the cache under a size limit. Only files this app made.
pub fn trim_cache(cache: &Path) {
    let Ok(entries) = std::fs::read_dir(cache) else { return };
    let now = SystemTime::now();
    let mut files: Vec<(SystemTime, u64, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            let name = e.file_name().to_string_lossy().into_owned();
            let ours = name.split('.').next().is_some_and(|k| k.len() == 24 && k.chars().all(|c| c.is_ascii_hexdigit()));
            (meta.is_file() && ours).then(|| (meta.modified().unwrap_or(now), meta.len(), e.path()))
        })
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    let mut total = 0;
    for (modified, size, path) in files {
        total += size;
        let old = now.duration_since(modified).is_ok_and(|age| age > PREVIEW_KEEP);
        if old || total > PREVIEW_MAX_BYTES {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_ten_input_types() {
        for name in ["a.MP4", "b.mov", "c.avi", "d.mkv", "e.webm", "f.mp3", "g.wav", "h.m4a", "i.flac", "j.ogg"] {
            assert!(is_supported(Path::new(name)), "{name}");
        }
        assert!(!is_supported(Path::new("a.txt")));
        assert!(!is_supported(Path::new("noext")));
        assert!(plays_directly(Path::new("x.webm")) && plays_directly(Path::new("x.wav")));
        assert!(!plays_directly(Path::new("x.mkv")) && !plays_directly(Path::new("x.avi")) && !plays_directly(Path::new("x.mov")));
        assert!(is_audio(Path::new("x.ogg")) && !is_audio(Path::new("x.webm")));
    }

    #[test]
    fn reads_ffmpegs_description() {
        let text = "Input #0, matroska,webm, from 'a.mkv':\n  Duration: 00:01:05.50, start: 0.000000, bitrate: 1000 kb/s\n  Stream #0:0(eng): Video: h264 (High), yuv420p(progressive), 1280x720\n  Stream #0:1: Audio: ac3, 48000 Hz, stereo\n";
        assert_eq!(parse_probe(text), Probe { seconds: 65.5, video_codec: "h264".into(), audio_codec: "ac3".into() });
        let mp3 = "  Duration: N/A\n  Stream #0:0: Audio: mp3, 44100 Hz\n  Stream #0:1: Video: mjpeg (Baseline), 600x600 (attached pic)\n";
        assert_eq!(parse_probe(mp3), Probe { seconds: 0.0, video_codec: String::new(), audio_codec: "mp3".into() });
    }

    #[test]
    fn copies_what_plays_and_encodes_the_rest() {
        let h264_ac3 = preview_args(&Probe { seconds: 1.0, video_codec: "h264".into(), audio_codec: "ac3".into() });
        assert!(h264_ac3.windows(2).any(|w| w == ["-c:v", "copy"]));
        assert!(h264_ac3.windows(2).any(|w| w == ["-c:a", "aac"]));
        let mpeg4_aac = preview_args(&Probe { seconds: 1.0, video_codec: "mpeg4".into(), audio_codec: "aac".into() });
        assert!(mpeg4_aac.windows(2).any(|w| w == ["-c:v", "libx264"]));
        assert!(mpeg4_aac.windows(2).any(|w| w == ["-c:a", "copy"]));
        let audio_only = preview_args(&Probe { seconds: 1.0, video_codec: String::new(), audio_codec: "wmav2".into() });
        assert!(audio_only.contains(&"-vn") && !audio_only.contains(&"-c:v"));
    }

    #[test]
    fn silence_is_only_near_digital_zero() {
        assert!(is_silent(&[]));
        assert!(is_silent(&[0.0; 100]));
        assert!(is_silent(&[0.0005, -0.0009]));
        assert!(!is_silent(&[0.0, -0.01]));
    }

    #[test]
    fn trimming_leaves_foreign_files_alone() {
        let dir = std::env::temp_dir().join(format!("subtitle-qc-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ours = dir.join("0123456789abcdef01234567.mp4");
        let other = dir.join("my-video.mp4");
        std::fs::write(&ours, b"x").unwrap();
        std::fs::write(&other, b"x").unwrap();
        let old = SystemTime::now() - PREVIEW_KEEP - Duration::from_secs(60);
        for path in [&ours, &other] {
            std::fs::File::options().write(true).open(path).unwrap().set_modified(old).unwrap();
        }
        trim_cache(&dir);
        assert!(!ours.exists());
        assert!(other.exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}

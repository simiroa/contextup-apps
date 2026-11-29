//! The hub contract for native (exe) ContextUp apps.
//!
//! The hub starts an `.exe` entry point directly, without a Python environment, and passes
//! everything through environment variables (hub `AppLaunchContext.cs`). This crate reads
//! them once and gives every app the same answers:
//!
//! - where to keep data (`CTX_APP_DATA_DIR`; the app folder itself is a per-update copy, so
//!   nothing may be written there),
//! - where the hub keeps shared tools (`<CTX_ROOT>/Externals`, on PATH for every app),
//! - how to log (`CTXLOG1` JSON lines on stderr when the hub captures them; any other stderr
//!   line is recorded as an error),
//! - how to start a child process without a console window.
//!
//! Outside the hub (a developer running the exe by hand) every value has a fallback under
//! `%LOCALAPPDATA%\ContextUp`.

use std::ffi::OsStr;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::SystemTime;

/// Values the hub sets for an app it launches. All optional except the app id.
#[derive(Debug, Clone, Default)]
pub struct HubEnv {
    pub app_id: String,
    /// `CTX_ROOT`: the hub install folder.
    pub root: Option<PathBuf>,
    /// `CTX_APP_ROOT`: the folder holding the exe (a copy made for this app version).
    pub app_root: Option<PathBuf>,
    /// `CTX_APP_DATA_DIR`: per-app data folder that survives updates (marketplace installs).
    pub app_data_dir: Option<PathBuf>,
    /// `CTX_MODEL_CACHE_DIR`: shared model cache for marketplace apps.
    pub model_cache_dir: Option<PathBuf>,
    /// `CTX_THEME`, `CTX_LANG` as the hub passes them (for example "dark", "ko").
    pub theme: Option<String>,
    pub lang: Option<String>,
    /// `CTX_OPERATION_ID`: one id per launch, echoed in every log line.
    pub operation_id: Option<String>,
    /// `CTX_LOG_SINK`: "host-stderr-json-v1" when the hub parses CTXLOG1 lines.
    pub log_sink: Option<String>,
    /// `FFMPEG_PATH`: the hub's ffmpeg (file or folder), when it found one.
    pub ffmpeg_path: Option<PathBuf>,
    /// `CTX_SELF_TEST=1`: start, check, and exit 0 without opening a window.
    pub self_test: bool,
}

pub const LOG_SINK: &str = "host-stderr-json-v1";
pub const LOG_PREFIX: &str = "CTXLOG1 ";
pub const MAX_LOG_MESSAGE: usize = 4096;
/// `CREATE_NO_WINDOW`: child console programs run without flashing a window.
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|v| v.trim().trim_matches('"').to_string()).filter(|v| !v.is_empty())
}

fn dir_var(name: &str) -> Option<PathBuf> {
    var(name).map(PathBuf::from)
}

impl HubEnv {
    /// Read the environment. `default_app_id` is used when the app runs outside the hub.
    pub fn from_env(default_app_id: &str) -> Self {
        Self {
            app_id: var("CTX_APP_ID").unwrap_or_else(|| default_app_id.to_string()),
            root: dir_var("CTX_ROOT"),
            app_root: dir_var("CTX_APP_ROOT"),
            app_data_dir: dir_var("CTX_APP_DATA_DIR"),
            model_cache_dir: dir_var("CTX_MODEL_CACHE_DIR"),
            theme: var("CTX_THEME"),
            lang: var("CTX_LANG"),
            operation_id: var("CTX_OPERATION_ID"),
            log_sink: var("CTX_LOG_SINK"),
            ffmpeg_path: dir_var("FFMPEG_PATH"),
            self_test: var("CTX_SELF_TEST").as_deref() == Some("1"),
        }
    }

    fn local_fallback() -> PathBuf {
        dir_var("LOCALAPPDATA")
            .or_else(|| dir_var("USERPROFILE"))
            .unwrap_or_else(std::env::temp_dir)
            .join("ContextUp")
    }

    /// Where the app keeps settings and data. Created on first call.
    pub fn data_dir(&self) -> PathBuf {
        let dir = self
            .app_data_dir
            .clone()
            .unwrap_or_else(|| Self::local_fallback().join("app_data").join(&self.app_id));
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    /// `<hub root>/Externals`: the hub's shared tool folder (yt-dlp, deno, 7-Zip, …).
    pub fn externals_dir(&self) -> PathBuf {
        match &self.root {
            Some(root) if root.is_dir() => root.join("Externals"),
            _ => Self::local_fallback().join("Externals"),
        }
    }

    /// The hub's ffmpeg when it set one, otherwise ffmpeg.exe found on PATH.
    pub fn ffmpeg_location(&self) -> Option<PathBuf> {
        if let Some(path) = &self.ffmpeg_path {
            if path.exists() {
                return Some(path.clone());
            }
        }
        find_on_path("ffmpeg.exe")
    }

    /// Dark unless the hub asked for light.
    pub fn is_light_theme(&self) -> bool {
        matches!(self.theme.as_deref(), Some(t) if t.eq_ignore_ascii_case("light"))
    }
}

/// The first `name` in a PATH folder.
pub fn find_on_path(name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths).map(|dir| dir.join(name)).find(|p| p.is_file())
}

/// A command for a console program that must not show a window, with a clean environment:
/// the hub's Python variables would only confuse a child process.
pub fn hidden_command(program: impl AsRef<OsStr>) -> Command {
    let mut cmd = Command::new(program);
    for name in ["PYTHONPATH", "PYTHONHOME", "VIRTUAL_ENV"] {
        cmd.env_remove(name);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// The app's manual.md: it ships next to the exe (the market folder's manual is copied into the
/// zip root). Empty when it is missing, which hides the manual button.
pub fn manual_text(env: &HubEnv) -> String {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(root) = &env.app_root {
        dirs.push(root.clone());
    }
    if let Some(exe_dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) {
        dirs.push(exe_dir);
    }
    dirs.iter()
        .map(|d| d.join("manual.md"))
        .find_map(|p| std::fs::read_to_string(p).ok())
        .unwrap_or_default()
}

/// Open a folder in Explorer.
pub fn reveal_folder(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(path)?;
    Command::new("explorer.exe").arg(path).spawn().map(|_| ())
}

// ------------------------------------------------------------------------- logging

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct WireRecord<'a> {
    version: u8,
    timestamp: String,
    level: &'a str,
    app_id: &'a str,
    operation_id: &'a str,
    message: String,
}

/// One CTXLOG1 line, exactly as the hub's `SystemAppLogProtocol.TryParse` accepts it:
/// camelCase keys, version 1, an upper-case level, non-empty ids and message, one line,
/// at most 4096 characters of message.
pub fn format_ctxlog(level: log::Level, app_id: &str, operation_id: &str, message: &str, at: SystemTime) -> String {
    let level = match level {
        log::Level::Error => "ERROR",
        log::Level::Warn => "WARNING",
        log::Level::Info => "INFO",
        log::Level::Debug | log::Level::Trace => "DEBUG",
    };
    let mut text: String = message.replace(['\r', '\n'], " ");
    if text.trim().is_empty() {
        text = "(empty)".into();
    }
    if text.chars().count() > MAX_LOG_MESSAGE {
        text = text.chars().take(MAX_LOG_MESSAGE).collect();
    }
    let record = WireRecord {
        version: 1,
        timestamp: humantime::format_rfc3339_millis(at).to_string(),
        level,
        app_id: if app_id.is_empty() { "unknown" } else { app_id },
        operation_id: if operation_id.is_empty() { "direct" } else { operation_id },
        message: text,
    };
    format!("{LOG_PREFIX}{}", serde_json::to_string(&record).unwrap_or_default())
}

struct StderrLogger {
    app_id: String,
    operation_id: Option<String>,
    structured: bool,
}

impl log::Log for StderrLogger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Info || cfg!(debug_assertions)
    }

    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let message = record.args().to_string();
        let line = match (&self.operation_id, self.structured) {
            (Some(op), true) => format_ctxlog(record.level(), &self.app_id, op, &message, SystemTime::now()),
            _ => format!("[{}] {}", record.level(), message),
        };
        let _ = writeln!(std::io::stderr().lock(), "{line}");
    }

    fn flush(&self) {
        let _ = std::io::stderr().flush();
    }
}

static LOGGER: OnceLock<StderrLogger> = OnceLock::new();

/// Send `log` records to stderr: CTXLOG1 lines when the hub captures them, plain text otherwise.
pub fn init_logging(env: &HubEnv) {
    let logger = LOGGER.get_or_init(|| StderrLogger {
        app_id: env.app_id.clone(),
        operation_id: env.operation_id.clone(),
        structured: env.log_sink.as_deref() == Some(LOG_SINK),
    });
    if log::set_logger(logger).is_ok() {
        log::set_max_level(if cfg!(debug_assertions) { log::LevelFilter::Debug } else { log::LevelFilter::Info });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn ctxlog_matches_the_hub_wire_format() {
        let at = UNIX_EPOCH + Duration::from_millis(1_790_000_000_123);
        let line = format_ctxlog(log::Level::Warn, "youtube_downloader", "abc123", "line one\nline two", at);
        assert!(line.starts_with("CTXLOG1 {"));
        let json: serde_json::Value = serde_json::from_str(&line["CTXLOG1 ".len()..]).unwrap();
        assert_eq!(json["version"], 1);
        assert_eq!(json["level"], "WARNING");
        assert_eq!(json["appId"], "youtube_downloader");
        assert_eq!(json["operationId"], "abc123");
        assert_eq!(json["message"], "line one line two");
        assert_eq!(json["timestamp"], "2026-09-21T14:13:20.123Z");
        assert!(!line.contains('\n'));
    }

    #[test]
    fn ctxlog_never_sends_an_empty_or_oversized_message() {
        let empty = format_ctxlog(log::Level::Info, "", "", "  ", SystemTime::now());
        let json: serde_json::Value = serde_json::from_str(&empty[LOG_PREFIX.len()..]).unwrap();
        assert_eq!(json["message"], "(empty)");
        assert_eq!(json["appId"], "unknown");
        assert_eq!(json["operationId"], "direct");

        let long = "é".repeat(MAX_LOG_MESSAGE + 10);
        let line = format_ctxlog(log::Level::Error, "a", "b", &long, SystemTime::now());
        let json: serde_json::Value = serde_json::from_str(&line[LOG_PREFIX.len()..]).unwrap();
        assert_eq!(json["message"].as_str().unwrap().chars().count(), MAX_LOG_MESSAGE);
    }

    #[test]
    fn data_dir_prefers_the_hub_folder() {
        let tmp = std::env::temp_dir().join("ctx-app-test-data");
        let env = HubEnv { app_id: "x".into(), app_data_dir: Some(tmp.clone()), ..Default::default() };
        assert_eq!(env.data_dir(), tmp);
        assert!(tmp.is_dir());
        let _ = std::fs::remove_dir_all(tmp);
    }
}

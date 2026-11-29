//! yt-dlp and Deno as standalone executables in the hub's Externals folder.
//!
//! Same rules as the Python version this replaces:
//! - both come from their official GitHub releases and are installed only when they match the
//!   SHA-256 published in the same release;
//! - yt-dlp updates itself (`yt-dlp -U`, which verifies its own download) at most once a day,
//!   and a failed check (offline) never blocks downloads;
//! - Deno is optional: other sites work without it, YouTube needs it.
//!
//! New: a partial download (`*.part`) is removed on every error path.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, Context, Result};
use serde::Serialize;
use sha2::{Digest, Sha256};

const USER_AGENT: &str = "ContextUp-VideoDownloader/2.0";
const YTDLP_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe";
const YTDLP_SUMS_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/SHA2-256SUMS";
const DENO_URL: &str = "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-pc-windows-msvc.zip";
const DENO_SUM_URL: &str = "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-pc-windows-msvc.zip.sha256sum";
const UPDATE_INTERVAL: Duration = Duration::from_secs(24 * 3600);

/// What the UI needs to know after preparing.
#[derive(Debug, Clone, Default, Serialize)]
pub struct EngineState {
    pub ytdlp: Option<PathBuf>,
    pub deno: Option<PathBuf>,
    pub version: String,
    pub message: String,
    pub error: String,
}

pub struct Engine {
    externals: PathBuf,
    state: Mutex<Option<EngineState>>,
}

/// Removes the file when dropped unless it was kept: no `.part` file survives an error.
struct TempFile(Option<PathBuf>);

impl TempFile {
    fn keep(&mut self) {
        self.0 = None;
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = fs::remove_file(path);
        }
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .user_agent(USER_AGENT)
        .build()
        .into()
}

fn fetch_text(url: &str) -> Result<String> {
    let mut resp = agent().get(url).call().with_context(|| format!("GET {url}"))?;
    Ok(resp.body_mut().read_to_string()?)
}

/// Download to `dest`, reporting progress, and return the file's SHA-256 (lower-case hex).
fn download(url: &str, dest: &Path, label: &str, progress: &dyn Fn(String)) -> Result<String> {
    let mut resp = agent().get(url).call().with_context(|| format!("GET {url}"))?;
    let total: u64 = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut reader = resp.body_mut().as_reader();
    let mut out = File::create(dest)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let (mut done, mut last) = (0u64, Instant::now());
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])?;
        hasher.update(&buf[..n]);
        done += n as u64;
        if total > 0 && last.elapsed() > Duration::from_millis(250) {
            last = Instant::now();
            progress(format!("Downloading {label}… {}%", done * 100 / total));
        }
    }
    out.flush()?;
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// The yt-dlp.exe line of the release's SHA2-256SUMS.
pub fn expected_ytdlp_sum(sums: &str) -> Result<String> {
    sums.lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let (hash, name) = (parts.next()?, parts.next()?);
            (parts.next().is_none() && name.trim_start_matches('*') == "yt-dlp.exe" && is_hex64(hash))
                .then(|| hash.to_ascii_lowercase())
        })
        .next()
        .ok_or_else(|| anyhow!("yt-dlp.exe is missing from the release's SHA2-256SUMS."))
}

/// Deno publishes PowerShell Get-FileHash output; take the one 64-hex digest in it.
pub fn expected_deno_sum(text: &str) -> Result<String> {
    let found: Vec<String> = text
        .split(|c: char| !c.is_ascii_hexdigit())
        .filter(|w| is_hex64(w))
        .map(str::to_ascii_lowercase)
        .collect();
    match found.as_slice() {
        [one] => Ok(one.clone()),
        _ => bail!("Could not read the checksum published for the Deno release."),
    }
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Engine {
    pub fn new(externals: PathBuf) -> Self {
        Self { externals, state: Mutex::new(None) }
    }

    pub fn ytdlp_path(&self) -> PathBuf {
        self.externals.join("yt-dlp").join("yt-dlp.exe")
    }

    pub fn deno_path(&self) -> PathBuf {
        self.externals.join("deno").join("deno.exe")
    }

    fn stamp_path(&self) -> PathBuf {
        self.externals.join("yt-dlp").join(".last-update-check")
    }

    fn write_stamp(&self) {
        let _ = fs::write(self.stamp_path(), now_secs().to_string());
    }

    fn update_due(&self) -> bool {
        match fs::read_to_string(self.stamp_path()).ok().and_then(|s| s.trim().parse::<u64>().ok()) {
            Some(last) => now_secs().saturating_sub(last) >= UPDATE_INTERVAL.as_secs(),
            None => true,
        }
    }

    fn install_ytdlp(&self, progress: &dyn Fn(String)) -> Result<PathBuf> {
        let target = self.ytdlp_path();
        fs::create_dir_all(target.parent().unwrap())?;
        let expected = expected_ytdlp_sum(&fetch_text(YTDLP_SUMS_URL)?)?;
        let part = target.with_extension("exe.part");
        let mut guard = TempFile(Some(part.clone()));
        let actual = download(YTDLP_URL, &part, "yt-dlp", progress)?;
        if actual != expected {
            bail!("The downloaded yt-dlp.exe does not match its published checksum; it was not installed.");
        }
        fs::rename(&part, &target)?;
        guard.keep();
        self.write_stamp();
        Ok(target)
    }

    fn install_deno(&self, progress: &dyn Fn(String)) -> Result<PathBuf> {
        let target = self.deno_path();
        fs::create_dir_all(target.parent().unwrap())?;
        let expected = expected_deno_sum(&fetch_text(DENO_SUM_URL)?)?;
        let zip_part = target.with_extension("zip.part");
        let _zip_guard = TempFile(Some(zip_part.clone()));
        let actual = download(DENO_URL, &zip_part, "Deno (needed for YouTube)", progress)?;
        if actual != expected {
            bail!("The downloaded Deno archive does not match its published checksum; it was not installed.");
        }
        let mut archive = zip::ZipArchive::new(File::open(&zip_part)?)?;
        let index = (0..archive.len())
            .find(|&i| {
                archive
                    .by_index(i)
                    .ok()
                    .and_then(|f| f.name().ok().map(|n| n.to_ascii_lowercase().ends_with("deno.exe")))
                    .unwrap_or(false)
            })
            .ok_or_else(|| anyhow!("deno.exe was not found in the Deno archive."))?;
        let exe_part = target.with_extension("exe.part");
        let mut exe_guard = TempFile(Some(exe_part.clone()));
        {
            let mut entry = archive.by_index(index)?;
            let mut out = File::create(&exe_part)?;
            std::io::copy(&mut entry, &mut out)?;
        }
        fs::rename(&exe_part, &target)?;
        exe_guard.keep();
        Ok(target)
    }

    fn self_update(&self, exe: &Path) -> Result<String> {
        let out = ctx_app::hidden_command(exe).arg("-U").output()?;
        self.write_stamp();
        let text = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        let last = text.lines().map(str::trim).filter(|l| !l.is_empty()).last().unwrap_or("").to_string();
        if !out.status.success() {
            bail!(if last.is_empty() { format!("yt-dlp -U exited with {}", out.status) } else { last });
        }
        Ok(if last.is_empty() { "yt-dlp is up to date".into() } else { last })
    }

    fn version(exe: &Path) -> String {
        ctx_app::hidden_command(exe)
            .arg("--version")
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default()
    }

    /// Install what is missing and, when `allow_update`, let yt-dlp update itself once a day.
    /// Runs once in the background at startup; analyze and download wait for it.
    pub fn prepare(&self, progress: &dyn Fn(String), allow_update: bool) -> EngineState {
        let mut slot = self.state.lock().unwrap();
        if let Some(state) = slot.as_ref() {
            if !allow_update && state.error.is_empty() && state.ytdlp.as_ref().is_some_and(|p| p.is_file()) {
                return state.clone(); // prepared while this call waited for the lock
            }
        }
        let mut state = EngineState::default();
        let mut exe = self.ytdlp_path();
        let ready = if !exe.is_file() {
            self.install_ytdlp(progress).map(|p| exe = p)
        } else {
            if allow_update && self.update_due() {
                progress("Checking for a yt-dlp update…".into());
                match self.self_update(&exe) {
                    Ok(msg) => state.message = msg,
                    Err(e) => state.message = format!("Update check skipped: {e}"),
                }
            }
            Ok(())
        };
        if let Err(e) = ready {
            state.error = format!("Could not install yt-dlp: {e}");
            log::error!("{}", state.error);
            *slot = Some(state.clone());
            return state;
        }
        state.ytdlp = Some(exe.clone());
        let deno = self.deno_path();
        if deno.is_file() {
            state.deno = Some(deno);
        } else {
            match self.install_deno(progress) {
                Ok(p) => state.deno = Some(p),
                Err(e) => {
                    state.message = format!("Deno could not be installed ({e}); YouTube downloads may fail.");
                    log::warn!("{}", state.message);
                }
            }
        }
        state.version = Self::version(&exe);
        log::info!("yt-dlp {} ready", state.version);
        *slot = Some(state.clone());
        state
    }

    /// The prepared state, preparing (without the update check) if that has not happened yet.
    pub fn ensure(&self, progress: &dyn Fn(String)) -> Result<EngineState> {
        if let Some(state) = self.state.lock().unwrap().as_ref() {
            if state.error.is_empty() && state.ytdlp.as_ref().is_some_and(|p| p.is_file()) {
                return Ok(state.clone());
            }
        }
        let state = self.prepare(progress, false);
        if !state.error.is_empty() || state.ytdlp.is_none() {
            bail!(if state.error.is_empty() { "yt-dlp is not available.".to_string() } else { state.error });
        }
        Ok(state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn reads_the_ytdlp_line_from_sums() {
        let sums = format!("{HASH}  yt-dlp\n{}  yt-dlp.exe\n{HASH}  yt-dlp_x86.exe\n", HASH.to_uppercase().replace('0', "f"));
        assert_eq!(expected_ytdlp_sum(&sums).unwrap(), HASH.replace('0', "f"));
        assert!(expected_ytdlp_sum("nothing here").is_err());
        assert_eq!(expected_ytdlp_sum(&format!("{HASH} *yt-dlp.exe")).unwrap(), HASH);
    }

    #[test]
    fn reads_the_one_digest_from_deno_get_filehash_output() {
        let text = format!("Algorithm : SHA256\r\nHash      : {}\r\nPath      : C:\\deno.zip\r\n", HASH.to_uppercase());
        assert_eq!(expected_deno_sum(&text).unwrap(), HASH);
        assert!(expected_deno_sum(&format!("{HASH} {HASH}")).is_err());
    }

    #[test]
    fn temp_file_is_removed_unless_kept() {
        let dir = std::env::temp_dir().join("ydl-engine-test");
        fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.part");
        fs::write(&a, b"x").unwrap();
        drop(TempFile(Some(a.clone())));
        assert!(!a.exists());
        let b = dir.join("b.part");
        fs::write(&b, b"x").unwrap();
        let mut keep = TempFile(Some(b.clone()));
        keep.keep();
        drop(keep);
        assert!(b.exists());
        let _ = fs::remove_dir_all(dir);
    }
}

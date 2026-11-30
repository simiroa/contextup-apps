//! The whisper.cpp (ggml) models: a fixed catalogue with pinned checksums, downloaded on first
//! use into the hub's model cache.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ctx_app::HubEnv;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::error::{Error, Result};

/// The Hugging Face revision the checksums belong to (ggerganov/whisper.cpp, MIT).
const REVISION: &str = "5359861c739e955e79d9a303bcbc70fb988958b1";
const BASE_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve";
const SUBFOLDER: &str = "whisper.cpp";
const USER_AGENT: &str = "ContextUp-SubtitleQC/2.0";

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Model {
    /// The name the UI and the session file use (faster-whisper's names, as before).
    pub id: &'static str,
    pub file: &'static str,
    pub size: u64,
    #[serde(skip)]
    pub sha256: &'static str,
}

pub const CATALOGUE: [Model; 5] = [
    Model { id: "tiny", file: "ggml-tiny-q5_1.bin", size: 32_152_673, sha256: "818710568da3ca15689e31a743197b520007872ff9576237bda97bd1b469c3d7" },
    Model { id: "base", file: "ggml-base-q5_1.bin", size: 59_707_625, sha256: "422f1ae452ade6f30a004d7e5c6a43195e4433bc370bf23fac9cc591f01a8898" },
    Model { id: "small", file: "ggml-small-q5_1.bin", size: 190_085_487, sha256: "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb" },
    Model { id: "medium", file: "ggml-medium-q5_0.bin", size: 539_212_467, sha256: "19fea4b380c3a618ec4723c3eef2eb785ffba0d0538cf43f8f235e7b3b34220f" },
    Model { id: "large-v3-turbo", file: "ggml-large-v3-turbo-q5_0.bin", size: 574_041_195, sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2" },
];

pub const DEFAULT_MODEL: &str = "small";

pub fn find(id: &str) -> Option<Model> {
    CATALOGUE.into_iter().find(|m| m.id == id)
}

/// `<CTX_MODEL_CACHE_DIR>/whisper.cpp`, or the app's data folder outside a marketplace install.
pub fn folder(env: &HubEnv) -> PathBuf {
    env.model_cache_dir.clone().unwrap_or_else(|| env.data_dir().join("models")).join(SUBFOLDER)
}

impl Model {
    pub fn path(&self, folder: &Path) -> PathBuf {
        folder.join(self.file)
    }

    /// Present with the right length. The checksum was checked when it was downloaded.
    pub fn installed(&self, folder: &Path) -> bool {
        fs::metadata(self.path(folder)).is_ok_and(|m| m.is_file() && m.len() == self.size)
    }

    pub fn url(&self) -> String {
        format!("{BASE_URL}/{REVISION}/{}", self.file)
    }
}

/// Delete partial files a closed window left behind (a day old, so a running download in
/// another window is left alone).
pub fn trim_partial(folder: &Path) {
    let Ok(entries) = fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let ours = name.starts_with("ggml-") && name.ends_with(".part");
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| t.elapsed().is_ok_and(|age| age > Duration::from_secs(24 * 3600)));
        if ours && old {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Removes the partial file unless the download was kept.
struct Part(Option<PathBuf>);

impl Drop for Part {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = fs::remove_file(path);
        }
    }
}

/// Download `model` into `folder` unless it is there already. `progress` gets (done, total).
pub fn ensure(model: &Model, folder: &Path, cancel: &AtomicBool, progress: &dyn Fn(u64, u64)) -> Result<PathBuf> {
    if model.installed(folder) {
        return Ok(model.path(folder));
    }
    download(&model.url(), model, folder, cancel, progress)
}

fn download(url: &str, model: &Model, folder: &Path, cancel: &AtomicBool, progress: &dyn Fn(u64, u64)) -> Result<PathBuf> {
    let target = model.path(folder);
    let failed = |e: &dyn std::fmt::Display| Error::new("download_failed", e.to_string());
    fs::create_dir_all(folder).map_err(|e| failed(&e))?;
    // A name of its own, so two windows downloading the same model do not write one file.
    let part = folder.join(format!("{}.{}.part", model.file, std::process::id()));
    let mut guard = Part(Some(part.clone()));

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        // Long enough for a large file on a slow line; a dead connection still ends.
        .timeout_recv_body(Some(Duration::from_secs(3 * 3600)))
        .user_agent(USER_AGENT)
        .build()
        .into();
    let mut response = agent.get(url).call().map_err(|e| failed(&e))?;
    let mut reader = response.body_mut().with_config().limit(model.size + 1).reader();
    let mut out = File::create(&part).map_err(|e| failed(&e))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 256 * 1024];
    let (mut done, mut reported) = (0u64, Instant::now());
    progress(0, model.size);
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(Error::cancelled());
        }
        let n = reader.read(&mut buffer).map_err(|e| failed(&e))?;
        if n == 0 {
            break;
        }
        out.write_all(&buffer[..n]).map_err(|e| failed(&e))?;
        hasher.update(&buffer[..n]);
        done += n as u64;
        if reported.elapsed() > Duration::from_millis(200) {
            reported = Instant::now();
            progress(done, model.size);
        }
    }
    out.flush().map_err(|e| failed(&e))?;
    drop(out);
    let digest: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if done != model.size || digest != model.sha256 {
        log::warn!("{}: got {done} bytes with SHA-256 {digest}", model.file);
        return Err(Error::new("checksum", model.file));
    }
    progress(done, model.size);
    if fs::rename(&part, &target).is_err() {
        // Another window finished first (or a wrong-sized file is in the way).
        if !model.installed(folder) {
            let _ = fs::remove_file(&target);
            fs::rename(&part, &target).map_err(|e| failed(&e))?;
        }
    }
    if part.exists() {
        let _ = fs::remove_file(&part);
    }
    guard.0 = None;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    /// One-shot local HTTP server.
    fn serve(body: Vec<u8>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/m.bin", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            while reader.read_line(&mut line).unwrap_or(0) > 0 && line != "\r\n" {
                line.clear();
            }
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        });
        url
    }

    fn folder_for(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("subtitle-qc-models-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    /// A pretend model whose content is "hello model".
    fn hello() -> Model {
        let digest: String = Sha256::digest(b"hello model").iter().map(|b| format!("{b:02x}")).collect();
        Model { id: "x", file: "x.bin", size: 11, sha256: Box::leak(digest.into_boxed_str()) }
    }

    #[test]
    fn downloads_checks_and_keeps_no_part_file() {
        let dir = folder_for("ok");
        let model = hello();
        let seen = RefCell::new(Vec::new());
        let path = download(&serve(b"hello model".to_vec()), &model, &dir, &AtomicBool::new(false), &|d, t| seen.borrow_mut().push((d, t))).unwrap();
        assert_eq!(fs::read(path).unwrap(), b"hello model");
        assert!(model.installed(&dir));
        assert_eq!(seen.borrow().last(), Some(&(11, 11)));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "no .part left");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_wrong_checksum_or_size_installs_nothing() {
        for body in [b"HELLO MODEL".to_vec(), b"hello".to_vec()] {
            let dir = folder_for("bad");
            let error = download(&serve(body), &hello(), &dir, &AtomicBool::new(false), &|_, _| {}).unwrap_err();
            assert!(error.code == "checksum" || error.code == "download_failed", "{error:?}");
            assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
            let _ = fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn cancel_stops_and_cleans_up() {
        let dir = folder_for("cancel");
        let cancel = AtomicBool::new(true);
        let error = download(&serve(b"hello model".to_vec()), &hello(), &dir, &cancel, &|_, _| {}).unwrap_err();
        assert_eq!(error.code, "cancelled");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_catalogue_is_well_formed() {
        for model in CATALOGUE {
            assert_eq!(model.sha256.len(), 64, "{}", model.id);
            assert!(model.sha256.chars().all(|c| c.is_ascii_hexdigit()), "{}", model.id);
            assert!(model.url().starts_with("https://huggingface.co/"));
        }
        assert!(find(DEFAULT_MODEL).is_some());
        assert!(find("CohereLabs/cohere-transcribe-03-2026").is_none());
    }
}

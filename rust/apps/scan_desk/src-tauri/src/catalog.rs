//! The reading engines the guide offers, and getting their files when the user asks. Nothing
//! is required and nothing downloads by itself. This is the only code that talks to the
//! internet, and it only fetches fixed, checksummed model files: no document data goes with it.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::model::{EngineKind, Problem};
use crate::ppocr;

/// One file with the address it comes from and the bytes it must be.
pub struct Remote {
    pub name: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub size: u64,
}

macro_rules! rapidocr {
    ($path:literal) => {
        concat!("https://www.modelscope.cn/models/RapidAI/RapidOCR/resolve/v3.10.0/onnx/", $path)
    };
}

/// PaddleOCR models (Apache-2.0) as published by RapidOCR 3.10.0, with its checksums.
pub const PPOCR_FILES: [Remote; 2] = [
    Remote {
        name: ppocr::DETECTOR,
        url: rapidocr!("PP-OCRv6/det/PP-OCRv6_det_small.onnx"),
        sha256: "090f04abcd9d9a7498bc4ebf677e4cb9bdce1fe4197ddb7e529f1ef44e1ff94f",
        size: 9_929_594,
    },
    Remote {
        name: ppocr::RECOGNIZER,
        url: rapidocr!("PP-OCRv5/rec/korean_PP-OCRv5_rec_mobile.onnx"),
        sha256: "cd6e2ea50f6943ca7271eb8c56a877a5a90720b7047fe9c41a2e541a25773c9b",
        size: 13_488_748,
    },
];

/// A choice in the guide.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub id: &'static str,
    pub kind: EngineKind,
    /// The Ollama model name; empty for the others.
    pub model: &'static str,
    /// Bytes to download; 0 when there is nothing to get.
    pub size: u64,
}

pub const CHOICES: [Choice; 5] = [
    Choice { id: "ppocr", kind: EngineKind::Ppocr, model: "", size: 23_418_342 },
    Choice { id: "paddleocr_vl", kind: EngineKind::Ollama, model: "hf.co/PaddlePaddle/PaddleOCR-VL-1.6-GGUF:latest", size: 1_800_000_000 },
    Choice { id: "qwen4b", kind: EngineKind::Ollama, model: "qwen3.5:4b", size: 3_400_000_000 },
    Choice { id: "qwen9b", kind: EngineKind::Ollama, model: "qwen3.5:9b", size: 6_600_000_000 },
    Choice { id: "windows", kind: EngineKind::Windows, model: "", size: 0 },
];

static FOLDER: OnceLock<PathBuf> = OnceLock::new();

/// Where downloaded model files live; set once at start.
pub fn set_folder(folder: PathBuf) {
    let _ = FOLDER.set(folder);
}

pub fn folder() -> PathBuf {
    FOLDER.get().cloned().unwrap_or_else(|| std::env::temp_dir().join("scan_desk_models"))
}

/// Every file is there with its full length. The checksum was verified when it arrived.
pub fn installed(folder: &Path, files: &[Remote]) -> bool {
    files.iter().all(|f| fs::metadata(folder.join(f.name)).is_ok_and(|m| m.len() == f.size))
}

pub fn remove(folder: &Path, files: &[Remote]) -> std::io::Result<()> {
    for file in files {
        match fs::remove_file(folder.join(file.name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

/// Download into `folder`. A file appears under its name only when its checksum matches;
/// a failure or a cancel leaves nothing behind.
pub fn fetch(folder: &Path, files: &[Remote], cancel: &AtomicBool, progress: impl Fn(u64, u64)) -> Result<(), Problem> {
    let file_problem = |e: std::io::Error| Problem::new("file", e);
    fs::create_dir_all(folder).map_err(file_problem)?;
    let total: u64 = files.iter().map(|f| f.size).sum();
    let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(20))).timeout_recv_response(Some(Duration::from_secs(60))).timeout_recv_body(Some(Duration::from_secs(15 * 60))).build());
    let mut done = 0;
    for file in files {
        let target = folder.join(file.name);
        if installed(folder, std::slice::from_ref(file)) {
            done += file.size;
            continue;
        }
        let part = target.with_extension("part");
        let result = (|| {
            let response = agent.get(file.url).call().map_err(|e| Problem::new("download", e))?;
            let mut body = response.into_body().into_reader().take(file.size + 1);
            let mut out = fs::File::create(&part).map_err(file_problem)?;
            let mut hash = Sha256::new();
            let mut buffer = vec![0; 64 * 1024];
            let mut length = 0;
            loop {
                if cancel.load(Ordering::SeqCst) {
                    return Err(Problem::new("cancelled", ""));
                }
                let n = body.read(&mut buffer).map_err(|e| Problem::new("download", e))?;
                if n == 0 {
                    break;
                }
                hash.update(&buffer[..n]);
                out.write_all(&buffer[..n]).map_err(file_problem)?;
                length += n as u64;
                progress(done + length.min(file.size), total);
            }
            let found: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
            if length != file.size || found != file.sha256 {
                return Err(Problem::new("checksum", file.name));
            }
            out.sync_all().map_err(file_problem)?;
            drop(out);
            fs::rename(&part, &target).map_err(file_problem)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&part);
        }
        result?;
        done += file.size;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn server(body: &'static [u8]) -> &'static str {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/m", listener.local_addr().unwrap().port());
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut request = [0; 4096];
                let _ = stream.read(&mut request);
                let _ = stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes());
                let _ = stream.write_all(body);
            }
        });
        Box::leak(url.into_boxed_str())
    }

    fn remote(url: &'static str, sha256: &'static str) -> Remote {
        Remote { name: "m.onnx", url, sha256, size: 5 }
    }

    // sha256 of "model"
    const MODEL: &str = "9372c470eeadd5ecd9c3c74c2b3cb633f8e2f2fad799250a0f70d652b6b825e4";

    #[test]
    fn a_file_is_kept_only_when_its_checksum_matches() {
        let dir = tempfile::tempdir().unwrap();
        let url = server(b"model");
        let wrong = fetch(dir.path(), &[remote(url, "00")], &AtomicBool::new(false), |_, _| {});
        assert_eq!(wrong.unwrap_err().kind, "checksum");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);

        let good = [remote(url, MODEL)];
        fetch(dir.path(), &good, &AtomicBool::new(false), |_, _| {}).unwrap();
        assert!(installed(dir.path(), &good));
        remove(dir.path(), &good).unwrap();
        assert!(!installed(dir.path(), &good));
    }

    #[test]
    fn a_cancelled_download_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let result = fetch(dir.path(), &[remote(server(b"model"), MODEL)], &AtomicBool::new(true), |_, _| {});
        assert_eq!(result.unwrap_err().kind, "cancelled");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}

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
use crate::{ppocr, structure};

/// One file with the address it comes from and the bytes it must be.
pub struct Remote {
    pub name: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub size: u64,
    /// The download is an archive: keep only this file from it.
    pub extract: Option<Member>,
}

/// One file inside a downloaded archive.
pub struct Member {
    pub path: &'static str,
    pub name: &'static str,
    pub sha256: &'static str,
    pub size: u64,
}

impl Remote {
    /// The name and length of the file that ends up in the folder.
    fn kept(&self) -> (&'static str, u64) {
        self.extract.as_ref().map_or((self.name, self.size), |m| (m.name, m.size))
    }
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
        extract: None,
    },
    Remote {
        name: ppocr::RECOGNIZER,
        url: rapidocr!("PP-OCRv5/rec/korean_PP-OCRv5_rec_mobile.onnx"),
        sha256: "cd6e2ea50f6943ca7271eb8c56a877a5a90720b7047fe9c41a2e541a25773c9b",
        size: 13_488_748,
        extract: None,
    },
];

/// The structure add-on: PP-DocLayoutV3 and SLANet+ (Apache-2.0) as published with oar-ocr,
/// and Microsoft's ONNX Runtime 1.31.1 (MIT) from its Python package on PyPI.
pub const STRUCTURE_FILES: [Remote; 4] = [
    Remote {
        name: structure::LAYOUT,
        url: "https://github.com/GreatV/oar-ocr/releases/download/v0.6.0/pp-doclayoutv3.onnx",
        sha256: "1a7ec3812d239ad14debb87e38273012558fea27ac10b44b61260e3a88358e39",
        size: 129_955_811,
        extract: None,
    },
    Remote {
        name: structure::TABLE,
        url: "https://github.com/GreatV/oar-ocr/releases/download/v0.3.0/slanet_plus.onnx",
        sha256: "3a96a71719247c5d94992fca31266b598c54740388de371f0c75077e2a9e0b55",
        size: 7_782_138,
        extract: None,
    },
    Remote {
        name: structure::TABLE_WORDS,
        url: "https://github.com/GreatV/oar-ocr/releases/download/v0.3.0/table_structure_dict_ch.txt",
        sha256: "68d344a84b726e043f390122240ff2b2ced2949b2a80ce9b61ae955054d190ef",
        size: 578,
        extract: None,
    },
    Remote {
        name: "onnxruntime.whl",
        url: "https://files.pythonhosted.org/packages/45/b2/793b4051d8dc6acb379ead9b72050f0ffa283ca49a6904add2e218b83e2e/onnxruntime-1.31.1-cp312-cp312-win_amd64.whl",
        sha256: "ae8a9a351efda685cc59a66226cdefaa37a126c1d66872ca23a2de9425326130",
        size: 14_888_466,
        extract: Some(Member {
            path: "onnxruntime/capi/onnxruntime.dll",
            name: structure::RUNTIME,
            sha256: "e45f61e50d8650885452be538a00bb14a715e46a1bc3691000ce947e89ed0306",
            size: 19_288_376,
        }),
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
    /// Adds to another choice instead of reading pages itself.
    pub addon: bool,
}

pub const CHOICES: [Choice; 6] = [
    Choice { id: "ppocr", kind: EngineKind::Ppocr, model: "", size: 23_418_342, addon: false },
    Choice { id: "structure", kind: EngineKind::Ppocr, model: "", size: 152_626_993, addon: true },
    Choice { id: "paddleocr_vl", kind: EngineKind::Ollama, model: "hf.co/PaddlePaddle/PaddleOCR-VL-1.6-GGUF:latest", size: 1_800_000_000, addon: false },
    Choice { id: "qwen4b", kind: EngineKind::Ollama, model: "qwen3.5:4b", size: 3_400_000_000, addon: false },
    Choice { id: "qwen9b", kind: EngineKind::Ollama, model: "qwen3.5:9b", size: 6_600_000_000, addon: false },
    Choice { id: "windows", kind: EngineKind::Windows, model: "", size: 0, addon: false },
];

/// The files of a choice this app downloads itself.
pub fn files(id: &str) -> Option<&'static [Remote]> {
    match id {
        "ppocr" => Some(&PPOCR_FILES),
        "structure" => Some(&STRUCTURE_FILES),
        _ => None,
    }
}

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
    files.iter().all(|f| fs::metadata(folder.join(f.kept().0)).is_ok_and(|m| m.len() == f.kept().1))
}

pub fn remove(folder: &Path, files: &[Remote]) -> std::io::Result<()> {
    for file in files {
        match fs::remove_file(folder.join(file.kept().0)) {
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
            match &file.extract {
                None => fs::rename(&part, &target).map_err(file_problem),
                Some(member) => extract(&part, member, &folder.join(member.name)),
            }
        })();
        // The archive itself is not kept.
        if result.is_err() || file.extract.is_some() {
            let _ = fs::remove_file(&part);
        }
        result?;
        done += file.size;
    }
    Ok(())
}

/// Take one file out of a verified archive, and verify it too.
fn extract(archive: &Path, member: &Member, target: &Path) -> Result<(), Problem> {
    let broken = |e: &dyn std::fmt::Display| Problem::new("download", e);
    let mut zip = zip::ZipArchive::new(fs::File::open(archive).map_err(|e| broken(&e))?).map_err(|e| broken(&e))?;
    let mut bytes = Vec::new();
    zip.by_name(member.path).map_err(|e| broken(&e))?.take(member.size + 1).read_to_end(&mut bytes).map_err(|e| broken(&e))?;
    let found: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    if bytes.len() as u64 != member.size || found != member.sha256 {
        return Err(Problem::new("checksum", member.name));
    }
    let part = target.with_extension("new");
    let written = fs::write(&part, &bytes).and_then(|()| fs::rename(&part, target));
    written.map_err(|e| {
        let _ = fs::remove_file(&part);
        Problem::new("file", e)
    })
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
        Remote { name: "m.onnx", url, sha256, size: 5, extract: None }
    }

    // sha256 of "model"
    const MODEL: &str = "9372c470eeadd5ecd9c3c74c2b3cb633f8e2f2fad799250a0f70d652b6b825e4";

    #[test]
    #[ignore]
    fn real_fetch() {
        let Ok(folder) = std::env::var("SCANDESK_FETCH") else { return };
        for files in [&PPOCR_FILES[..], &STRUCTURE_FILES[..]] {
            fetch(Path::new(&folder), files, &AtomicBool::new(false), |_, _| {}).unwrap();
            assert!(installed(Path::new(&folder), files));
        }
        assert_eq!(CHOICES[1].size, STRUCTURE_FILES.iter().map(|f| f.size).sum::<u64>());
    }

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
    fn only_the_wanted_file_of_an_archive_is_kept() {
        let mut archive = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        archive.start_file("a/model.dll", options).unwrap();
        archive.write_all(b"model").unwrap();
        archive.start_file("a/other", options).unwrap();
        let bytes: &'static [u8] = Box::leak(archive.finish().unwrap().into_inner().into_boxed_slice());
        let hash: &'static str = Box::leak(Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect::<String>().into_boxed_str());
        let wanted = |sha256| Remote {
            name: "a.whl",
            url: server(bytes),
            sha256: hash,
            size: bytes.len() as u64,
            extract: Some(Member { path: "a/model.dll", name: "model.dll", sha256, size: 5 }),
        };
        let dir = tempfile::tempdir().unwrap();
        let wrong = fetch(dir.path(), &[wanted("00")], &AtomicBool::new(false), |_, _| {});
        assert_eq!(wrong.unwrap_err().kind, "checksum");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        let good = [wanted(MODEL)];
        fetch(dir.path(), &good, &AtomicBool::new(false), |_, _| {}).unwrap();
        assert!(installed(dir.path(), &good));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1, "the archive is gone");
    }

    #[test]
    fn a_cancelled_download_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let result = fetch(dir.path(), &[remote(server(b"model"), MODEL)], &AtomicBool::new(true), |_, _| {});
        assert_eq!(result.unwrap_err().kind, "cancelled");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}

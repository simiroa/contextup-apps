//! The open picture and signature, and what the window's commands do with them. No Tauri here.

use std::fs;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ExtendedColorType, ImageEncoder, RgbImage, RgbaImage};
use serde::{Deserialize, Serialize};

use crate::imaging::{self, detect, geometry, load, signature, Edit};

/// Long side of the copies the window shows. The export always uses the full picture.
const PREVIEW_SIDE: u32 = 2400;

/// Why something failed; the window words `kind` in the hub's language.
#[derive(Debug, Serialize)]
pub struct Problem {
    pub kind: &'static str,
    pub detail: String,
}

impl Problem {
    fn new(kind: &'static str, detail: impl std::fmt::Display) -> Self {
        Self { kind, detail: detail.to_string() }
    }

    /// The picture or signature the request was about has since been replaced.
    fn stale() -> Self {
        Self::new("stale", "")
    }
}

pub struct Picture {
    pub id: u64,
    full: RgbImage,
    preview: RgbImage,
}

pub struct Signature {
    pub id: u64,
    image: RgbaImage,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PictureInfo {
    pub id: u64,
    pub name: String,
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub corners: geometry::Quad,
    /// False when the corners are only the 5% inset.
    pub found: bool,
    /// `<stem>_scanned.png` beside the picture, where the save dialog starts.
    pub default_output: String,
}

#[derive(Debug, Serialize)]
pub struct SignatureInfo {
    pub id: u64,
    pub name: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Serialize)]
pub struct Exported {
    pub path: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct Signing {
    pub id: u64,
    #[serde(flatten)]
    pub placement: signature::Placement,
}

#[derive(Default)]
pub struct Session {
    picture: Mutex<Option<Arc<Picture>>>,
    signature: Mutex<Option<Arc<Signature>>>,
    tickets: AtomicU64,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

pub fn default_output(path: &Path) -> PathBuf {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "scanned".into());
    path.with_file_name(format!("{stem}_scanned.png"))
}

fn jpeg(image: &RgbImage) -> Result<Vec<u8>, Problem> {
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, 92).encode_image(image).map_err(|e| Problem::new("unreadable", e))?;
    Ok(out)
}

impl Session {
    pub fn open(&self, path: &Path) -> Result<PictureInfo, Problem> {
        // Taken before the slow part, so a picture opened later always wins.
        let id = self.tickets.fetch_add(1, Ordering::SeqCst) + 1;
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let full = load::load_rgb(&path).map_err(|e| Problem::new("unreadable", format!("{e:#}")))?;
        let started = std::time::Instant::now();
        let found = detect::detect(&full);
        log::info!(
            "opened a {}x{} picture, page {} in {} ms",
            full.width(),
            full.height(),
            if found.found { "found" } else { "not found" },
            started.elapsed().as_millis()
        );
        let (w, h) = full.dimensions();
        let preview = if w.max(h) > PREVIEW_SIDE {
            let ratio = f64::from(PREVIEW_SIDE) / f64::from(w.max(h));
            let size = |v: u32| ((f64::from(v) * ratio).round() as u32).max(1);
            image::imageops::thumbnail(&full, size(w), size(h))
        } else {
            full.clone()
        };
        let info = PictureInfo {
            id,
            name: file_name(&path),
            path: path.to_string_lossy().into_owned(),
            width: w,
            height: h,
            corners: found.corners,
            found: found.found,
            default_output: default_output(&path).to_string_lossy().into_owned(),
        };
        let mut current = lock(&self.picture);
        if current.as_ref().is_some_and(|p| p.id > id) {
            return Err(Problem::stale());
        }
        *current = Some(Arc::new(Picture { id, full, preview }));
        Ok(info)
    }

    fn picture(&self, id: u64) -> Result<Arc<Picture>, Problem> {
        lock(&self.picture).clone().filter(|p| p.id == id).ok_or_else(Problem::stale)
    }

    fn signature(&self, id: u64) -> Result<Arc<Signature>, Problem> {
        lock(&self.signature).clone().filter(|s| s.id == id).ok_or_else(Problem::stale)
    }

    /// The picture as the window draws it: unturned, at preview size.
    pub fn picture_jpeg(&self, id: u64) -> Result<Vec<u8>, Problem> {
        jpeg(&self.picture(id)?.preview)
    }

    /// The corrected page at preview size, without a signature.
    pub fn page_jpeg(&self, id: u64, edit: &Edit) -> Result<Vec<u8>, Problem> {
        let picture = self.picture(id)?;
        jpeg(&imaging::page(&picture.preview, edit).map_err(|e| corner_problem(&e))?)
    }

    pub fn load_signature(&self, path: &Path) -> Result<SignatureInfo, Problem> {
        let image = load::load_rgba(path).map_err(|e| Problem::new("signature", format!("{e:#}")))?;
        let id = self.tickets.fetch_add(1, Ordering::SeqCst) + 1;
        let info = SignatureInfo { id, name: file_name(path), width: image.width(), height: image.height() };
        *lock(&self.signature) = Some(Arc::new(Signature { id, image }));
        Ok(info)
    }

    pub fn signature_png(&self, id: u64) -> Result<Vec<u8>, Problem> {
        let signature = self.signature(id)?;
        let mut out = Vec::new();
        PngEncoder::new_with_quality(&mut out, CompressionType::Fast, FilterType::Adaptive)
            .write_image(&signature.image, signature.image.width(), signature.image.height(), ExtendedColorType::Rgba8)
            .map_err(|e| Problem::new("signature", e))?;
        Ok(out)
    }

    /// Only the one named: a signature loaded meanwhile stays.
    pub fn remove_signature(&self, id: u64) {
        let mut current = lock(&self.signature);
        if current.as_ref().is_some_and(|s| s.id == id) {
            *current = None;
        }
    }

    /// Render at full resolution and write a PNG.
    pub fn export(&self, id: u64, edit: &Edit, signing: Option<Signing>, path: &Path) -> Result<Exported, Problem> {
        let picture = self.picture(id)?;
        let signed = match signing {
            Some(s) => Some((self.signature(s.id)?, s.placement)),
            None => None,
        };
        let started = std::time::Instant::now();
        let page = imaging::render(&picture.full, edit, signed.as_ref().map(|(s, placement)| (&s.image, placement)))
            .map_err(|e| corner_problem(&e))?;
        let path = png_path(path);
        // A grey page without a (coloured) signature needs one channel: a smaller file, a faster save.
        let written = if edit.grayscale && signed.is_none() {
            let grey: Vec<u8> = page.as_raw().chunks_exact(3).map(|p| p[0]).collect();
            write_png(&path, &grey, page.width(), page.height(), ExtendedColorType::L8)
        } else {
            write_png(&path, page.as_raw(), page.width(), page.height(), ExtendedColorType::Rgb8)
        };
        written.map_err(|e| Problem::new("write", e))?;
        log::info!("exported a {}x{} page in {} ms", page.width(), page.height(), started.elapsed().as_millis());
        Ok(Exported { path: path.to_string_lossy().into_owned(), width: page.width(), height: page.height() })
    }

}

fn corner_problem(error: &anyhow::Error) -> Problem {
    let kind = match error.to_string().as_str() {
        "crossed corners" => "crossed",
        _ => "small",
    };
    Problem::new(kind, error)
}

/// The output is always a PNG, so the name says so. A name the user did not see in the save
/// dialog never replaces an existing file.
fn png_path(path: &Path) -> PathBuf {
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("png")) {
        return path.to_path_buf();
    }
    let base = path.as_os_str().to_string_lossy().into_owned();
    let mut candidate = PathBuf::from(format!("{base}.png"));
    let mut n = 1;
    while candidate.exists() {
        candidate = PathBuf::from(format!("{base}_{n}.png"));
        n += 1;
    }
    candidate
}

/// Written beside the target and renamed over it, so a failure leaves the old file whole.
fn write_png(path: &Path, pixels: &[u8], width: u32, height: u32, color: ExtendedColorType) -> std::io::Result<()> {
    let name = format!(".{}.{}.part", file_name(path), std::process::id());
    let part = path.with_file_name(name);
    let written = (|| {
        let mut writer = BufWriter::new(fs::File::create(&part)?);
        PngEncoder::new_with_quality(&mut writer, CompressionType::Default, FilterType::Adaptive)
            .write_image(pixels, width, height, color)
            .map_err(std::io::Error::other)?;
        writer.flush()?;
        drop(writer);
        fs::rename(&part, path)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&part);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    fn photo(dir: &Path, name: &str) -> PathBuf {
        let path = dir.join(name);
        RgbImage::from_fn(600, 800, |x, y| {
            if (100..500).contains(&x) && (120..700).contains(&y) {
                Rgb([240, 240, 238])
            } else {
                Rgb([60, 50, 45])
            }
        })
        .save(&path)
        .unwrap();
        path
    }

    fn straight(info: &PictureInfo) -> Edit {
        Edit { quarter_turns: 0, corners: info.corners, grayscale: false }
    }

    #[test]
    fn open_and_export_beside_the_source() {
        let dir = tempfile::tempdir().unwrap();
        let session = Session::default();
        let info = session.open(&photo(dir.path(), "영수증 1.png")).unwrap();
        assert!(info.found);
        assert_eq!(PathBuf::from(&info.default_output), dir.path().join("영수증 1_scanned.png"));
        assert!(session.picture_jpeg(info.id).unwrap().starts_with(&[0xff, 0xd8]));
        assert!(session.page_jpeg(info.id, &straight(&info)).unwrap().starts_with(&[0xff, 0xd8]));

        let done = session.export(info.id, &straight(&info), None, Path::new(&info.default_output)).unwrap();
        let page = image::open(&done.path).unwrap().into_rgb8();
        assert_eq!(page.dimensions(), (done.width, done.height));
        assert!((i64::from(done.width) - 400).abs() <= 2 && (i64::from(done.height) - 580).abs() <= 2, "{done:?}");
        assert!(page.get_pixel(done.width / 2, done.height / 2).0[0] > 230);
        // Only the output was added: no temporary file stays behind.
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn a_signature_is_written_into_the_export() {
        let dir = tempfile::tempdir().unwrap();
        let session = Session::default();
        let info = session.open(&photo(dir.path(), "a.png")).unwrap();
        let sign = dir.path().join("sign.png");
        RgbaImage::from_pixel(100, 50, image::Rgba([200, 0, 0, 255])).save(&sign).unwrap();
        let loaded = session.load_signature(&sign).unwrap();
        assert!(session.signature_png(loaded.id).unwrap().starts_with(b"\x89PNG"));

        let signing = Signing { id: loaded.id, placement: signature::Placement { x: 0.5, y: 0.5, scale: 0.25, opacity: 100.0, blend: signature::Blend::Normal } };
        let edit = Edit { grayscale: true, ..straight(&info) };
        let done = session.export(info.id, &edit, Some(signing), &dir.path().join("signed")).unwrap();
        assert!(done.path.ends_with("signed.png"), "{}", done.path);
        let page = image::open(&done.path).unwrap().into_rgb8();
        // The signature keeps its colour on the grey page.
        assert_eq!(page.get_pixel(done.width / 2, done.height / 2).0, [200, 0, 0]);

        // Removing an older signature leaves the current one; removing the current one drops it.
        session.remove_signature(loaded.id + 1);
        assert!(session.signature_png(loaded.id).is_ok());
        session.remove_signature(loaded.id);
        assert_eq!(session.export(info.id, &edit, Some(signing), &dir.path().join("x.png")).unwrap_err().kind, "stale");
    }

    #[test]
    fn a_grey_page_without_a_signature_is_one_channel() {
        let dir = tempfile::tempdir().unwrap();
        let session = Session::default();
        let info = session.open(&photo(dir.path(), "a.png")).unwrap();
        let edit = Edit { grayscale: true, ..straight(&info) };
        let done = session.export(info.id, &edit, None, &dir.path().join("grey.png")).unwrap();
        assert_eq!(image::open(&done.path).unwrap().color(), image::ColorType::L8);
    }

    #[test]
    fn requests_about_a_replaced_picture_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let session = Session::default();
        let first = session.open(&photo(dir.path(), "a.png")).unwrap();
        let second = session.open(&photo(dir.path(), "b.png")).unwrap();
        assert_eq!(session.picture_jpeg(first.id).unwrap_err().kind, "stale");
        assert!(session.picture_jpeg(second.id).is_ok());
    }

    #[test]
    fn problems_name_their_kind() {
        let dir = tempfile::tempdir().unwrap();
        let session = Session::default();
        assert_eq!(session.open(&dir.path().join("missing.png")).unwrap_err().kind, "unreadable");
        let info = session.open(&photo(dir.path(), "a.png")).unwrap();
        let crossed = Edit { corners: [info.corners[1], info.corners[0], info.corners[2], info.corners[3]], ..straight(&info) };
        assert_eq!(session.page_jpeg(info.id, &crossed).unwrap_err().kind, "crossed");
        let flat = Edit { corners: [[0.1, 0.1], [0.9, 0.1], [0.9, 0.101], [0.1, 0.101]], ..straight(&info) };
        assert_eq!(session.page_jpeg(info.id, &flat).unwrap_err().kind, "small");
        let blocked = dir.path().join("no-such-folder").join("out.png");
        assert_eq!(session.export(info.id, &straight(&info), None, &blocked).unwrap_err().kind, "write");
    }

    #[test]
    fn a_made_up_name_does_not_replace_a_file() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("scan.jpg.png"), "keep").unwrap();
        assert_eq!(png_path(&dir.path().join("scan.jpg")), dir.path().join("scan.jpg_1.png"));
        assert_eq!(png_path(&dir.path().join("a.PNG")), dir.path().join("a.PNG"));
    }
}

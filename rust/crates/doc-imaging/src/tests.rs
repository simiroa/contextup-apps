//! Checks that need files: loading, and corner detection over a folder of photos.

use std::path::Path;

use image::metadata::Orientation;
use image::{Rgb, RgbImage, Rgba, RgbaImage};

use super::{detect, load};

#[test]
fn exif_orientation_is_applied() {
    // A 300x200 JPEG tagged "turn 90 degrees clockwise" shows as 200x300, as 1.0.3 did.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("세로 사진.jpg");
    let stored = RgbImage::from_fn(300, 200, |x, _| if x < 150 { Rgb([0, 0, 0]) } else { Rgb([255, 255, 255]) });
    let mut jpeg = Vec::new();
    stored.write_to(&mut std::io::Cursor::new(&mut jpeg), image::ImageFormat::Jpeg).unwrap();
    // Splice an EXIF APP1 block holding only the orientation tag in after the SOI marker.
    let mut exif = b"Exif\0\0II*\0\x08\0\0\0\x01\0".to_vec();
    exif.extend([0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0]);
    let mut tagged = jpeg[..2].to_vec();
    tagged.extend([0xff, 0xe1]);
    tagged.extend(u16::try_from(exif.len() + 2).unwrap().to_be_bytes());
    tagged.extend(exif);
    tagged.extend(&jpeg[2..]);
    std::fs::write(&path, tagged).unwrap();
    assert_eq!(Orientation::from_exif(6), Some(Orientation::Rotate90));

    let image = load::load_rgb(&path).unwrap();
    assert_eq!(image.dimensions(), (200, 300));
    // The left half of the stored picture is now the top.
    assert!(image.get_pixel(100, 20).0[0] < 30);
    assert!(image.get_pixel(100, 280).0[0] > 225);
}

#[test]
fn transparency_becomes_white_paper() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.PNG");
    let image = RgbaImage::from_fn(3, 1, |x, _| Rgba([0, 0, 0, [0, 128, 255][x as usize]]));
    image.save_with_format(&path, image::ImageFormat::Png).unwrap();
    assert_eq!(load::load_rgb(&path).unwrap().into_raw(), [255, 255, 255, 127, 127, 127, 0, 0, 0]);
}

#[test]
fn other_files_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("not-a-picture.png");
    std::fs::write(&path, b"hello").unwrap();
    assert!(load::load_rgb(&path).is_err());
    assert!(load::load_rgb(Path::new("Z:/no/such/file.png")).is_err());
}

/// Writes `rs_corners.json` (pixels) next to the photos listed in `truth.json`:
/// `DOCSCAN_PHOTOS=<folder> cargo test -p doc_scan --release detect_photos -- --ignored --nocapture`
#[test]
#[ignore]
fn detect_photos() {
    let dir = std::path::PathBuf::from(std::env::var("DOCSCAN_PHOTOS").expect("set DOCSCAN_PHOTOS"));
    let truth: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("truth.json")).unwrap()).unwrap();
    let mut out = serde_json::Map::new();
    for name in truth.as_object().unwrap().keys() {
        let image = load::load_rgb(&dir.join(name)).unwrap();
        let started = std::time::Instant::now();
        let found = detect::detect(&image);
        println!("{name}: {} in {:?}", if found.found { "found" } else { "not found" }, started.elapsed());
        let (w, h) = (f64::from(image.width()), f64::from(image.height()));
        let pixels: Vec<[f64; 2]> = found.corners.iter().map(|c| [c[0] * w, c[1] * h]).collect();
        out.insert(name.clone(), serde_json::json!(pixels));
    }
    std::fs::write(dir.join("rs_corners.json"), serde_json::to_string_pretty(&out).unwrap()).unwrap();
}

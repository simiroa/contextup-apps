//! From a source file to the picture the engine reads. Only one picture is open at a time.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Result};
use doc_imaging::{detect, geometry, load, warp, Edit};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::{self, FilterType};
use image::RgbImage;

use crate::model::{Fix, Page, Seen, FULL};
use crate::{spread, winrt};

/// What the engines read well; larger gains nothing and costs memory and time.
const READ_SIDE: u32 = 2000;
/// Smaller scans are enlarged: models read them clearly better.
const ENLARGE_BELOW: u32 = 1600;
const PDF_SIDE: u32 = 2400;

pub fn is_pdf(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

pub fn accepted(path: &Path) -> bool {
    is_pdf(path) || path.extension().and_then(|e| e.to_str()).is_some_and(|e| load::EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// "p2" before "p10".
pub fn natural_key(text: &str) -> Vec<(String, u64)> {
    let mut key = Vec::new();
    let mut chars = text.chars().peekable();
    while chars.peek().is_some() {
        let mut word = String::new();
        while let Some(c) = chars.peek().copied().filter(|c| !c.is_ascii_digit()) {
            word.extend(c.to_lowercase());
            chars.next();
        }
        let mut number = 0u64;
        while let Some(d) = chars.peek().and_then(|c| c.to_digit(10)) {
            number = number.saturating_mul(10).saturating_add(u64::from(d));
            chars.next();
        }
        key.push((word, number));
    }
    key
}

/// The pictures and PDFs behind the given files and folders, folders in name order.
pub fn expand(paths: &[PathBuf]) -> Vec<PathBuf> {
    fn walk(folder: &Path, depth: u32, found: &mut Vec<PathBuf>) {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()).collect();
        entries.sort_by_cached_key(|p| natural_key(&p.to_string_lossy()));
        for path in entries {
            if path.is_dir() {
                // A result folder of an earlier scan holds no pictures; links could loop.
                if depth < 4 {
                    walk(&path, depth + 1, found);
                }
            } else if accepted(&path) {
                found.push(path);
            }
        }
    }
    let mut found = Vec::new();
    for path in paths {
        if path.is_dir() {
            walk(path, 0, &mut found);
        } else if accepted(path) {
            found.push(path.clone());
        }
    }
    found
}

pub fn source(page: &Page) -> Result<RgbImage> {
    match page.pdf_page {
        Some(index) => Ok(image::load_from_memory(&winrt::pdf_page(&page.source, index, PDF_SIDE)?)?.into_rgb8()),
        None => load::load_rgb(&page.source),
    }
}

pub fn shrink(image: RgbImage, side: u32) -> RgbImage {
    let (w, h) = image.dimensions();
    if w.max(h) <= side {
        return image;
    }
    let ratio = f64::from(side) / f64::from(w.max(h));
    let size = |v: u32| ((f64::from(v) * ratio).round() as u32).max(1);
    imageops::resize(&image, size(w), size(h), FilterType::Triangle)
}

pub fn turned(image: RgbImage, quarter_turns: u8) -> RgbImage {
    match quarter_turns % 4 {
        1 => imageops::rotate90(&image),
        2 => imageops::rotate180(&image),
        3 => imageops::rotate270(&image),
        _ => image,
    }
}

/// One clockwise quarter turn of corners given on the turned picture.
pub fn turn_corners(c: geometry::Quad) -> geometry::Quad {
    let r = |[x, y]: [f64; 2]| [1.0 - y, x];
    [r(c[3]), r(c[0]), r(c[1]), r(c[2])]
}

/// The corrected picture, before any split.
pub fn corrected(image: RgbImage, fix: &Fix) -> Result<RgbImage> {
    if fix.raw {
        let mut out = turned(image, fix.quarter_turns);
        if fix.grayscale {
            warp::grayscale(&mut out);
        }
        return Ok(out);
    }
    doc_imaging::page(&image, &Edit { quarter_turns: fix.quarter_turns, corners: fix.corners, grayscale: fix.grayscale })
}

/// The page pictures to read, in reading order, ready for an engine.
pub fn parts(page: &Page) -> Result<Vec<RgbImage>> {
    let whole = corrected(source(page)?, &page.fix)?;
    let mut parts = if page.splits() {
        let cut = (page.fix.split_x.clamp(0.1, 0.9) * f64::from(whole.width())).round() as u32;
        if cut == 0 || cut >= whole.width() {
            return Err(anyhow!("bad split"));
        }
        let left = imageops::crop_imm(&whole, 0, 0, cut, whole.height()).to_image();
        let right = imageops::crop_imm(&whole, cut, 0, whole.width() - cut, whole.height()).to_image();
        if page.fix.right_first { vec![right, left] } else { vec![left, right] }
    } else {
        vec![whole]
    };
    for part in &mut parts {
        *part = for_reading(std::mem::take(part));
    }
    Ok(parts)
}

fn for_reading(image: RgbImage) -> RgbImage {
    let (w, h) = image.dimensions();
    let long = w.max(h);
    if long >= ENLARGE_BELOW {
        return shrink(image, READ_SIDE);
    }
    let ratio = (f64::from(READ_SIDE) / f64::from(long.max(1))).min(3.0);
    let size = |v: u32| ((f64::from(v) * ratio).round() as u32).max(1);
    imageops::resize(&image, size(w), size(h), FilterType::CatmullRom)
}

pub fn jpeg(image: &RgbImage, quality: u8) -> Result<Vec<u8>> {
    let mut out = Cursor::new(Vec::new());
    JpegEncoder::new_with_quality(&mut out, quality).encode_image(image)?;
    Ok(out.into_inner())
}

/// The guess about two pages, made again after the fix changed.
pub fn respread(page: &Page) -> Result<spread::Spread> {
    let whole = corrected(shrink(source(page)?, 900), &page.fix)?;
    Ok(spread::find(&imageops::grayscale(&whole)))
}

/// All four corners left of the middle, or all right of it.
fn one_side(corners: &geometry::Quad) -> bool {
    corners.iter().all(|c| c[0] < 0.55) || corners.iter().all(|c| c[0] > 0.45)
}

/// A first look at a picture: the suggested fix and what was seen.
pub fn look(image: RgbImage, from_pdf: bool) -> (Seen, Fix) {
    let mut seen = Seen { corners_found: true, ..Default::default() };
    let mut fix = Fix::default();
    if !from_pdf {
        let found = detect::detect(&image);
        seen.corners_found = found.found;
        // A scan that fills the frame needs no correction.
        let area = geometry::area(&found.corners).abs();
        // On an open book the detector can take one page for the whole sheet, and cropping to
        // it would silently lose the other.
        seen.one_side = found.found && area < 0.65 && one_side(&found.corners);
        if seen.one_side {
            fix.corners = found.corners;
        } else if found.found && area < 0.97 {
            fix.raw = false;
            fix.corners = found.corners;
        } else {
            fix.corners = if found.found { found.corners } else { FULL };
        }
    }
    if let Ok(page) = corrected(image, &fix) {
        let spread = spread::find(&imageops::grayscale(&shrink(page, 900)));
        seen.two = spread.two;
        seen.maybe_two = spread.maybe;
        fix.split_x = spread.x;
    }
    (seen, fix)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_open_book_is_never_cropped_to_one_of_its_pages() {
        let spread = RgbImage::from_fn(1200, 850, |x, y| {
            let paper = if x < 600 { 175 + (x / 10) as u8 } else { 170 + ((x - 600) / 10) as u8 };
            let written = y > 80 && y < 770 && y % 24 < 6 && (60..540).contains(&(x % 600)) && x % 11 < 6;
            image::Rgb([if written { 40 } else { paper }; 3])
        });
        let (seen, fix) = look(spread.clone(), false);
        let kept = corrected(spread, &fix).unwrap();
        assert!(kept.width() > 1100, "both pages stay: {seen:?} {fix:?} {}", kept.width());
        assert!(seen.two || seen.maybe_two || seen.one_side, "and it is noticed: {seen:?}");
    }

    #[test]
    fn files_are_taken_in_the_order_a_person_would() {
        let mut names = vec!["p10.png", "P2.png", "p1.png"];
        names.sort_by_cached_key(|n| natural_key(n));
        assert_eq!(names, ["p1.png", "P2.png", "p10.png"]);
    }

    #[test]
    fn a_folder_gives_its_pictures_and_pdfs() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["2.jpg", "10.pdf", "notes.txt", "1.PNG"] {
            std::fs::write(dir.path().join(name), "").unwrap();
        }
        let names: Vec<String> = expand(&[dir.path().into()]).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["1.PNG", "2.jpg", "10.pdf"]);
    }

    #[test]
    fn four_turns_bring_the_corners_back() {
        let corners = [[0.1, 0.2], [0.8, 0.1], [0.9, 0.7], [0.2, 0.9]];
        let once = turn_corners(corners);
        assert_eq!(once[1], [1.0 - 0.2, 0.1], "the old top-left is the new top-right");
        let back = turn_corners(turn_corners(turn_corners(once)));
        assert!((0..4).all(|i| (back[i][0] - corners[i][0]).abs() < 1e-9 && (back[i][1] - corners[i][1]).abs() < 1e-9));
    }

    #[test]
    fn a_spread_is_read_as_two_pages_in_the_chosen_order() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("spread.png");
        RgbImage::from_fn(400, 200, |x, _| image::Rgb(if x < 200 { [0, 0, 0] } else { [255, 255, 255] })).save(&path).unwrap();
        let mut page = Page { source: path, ..Default::default() };
        page.fix.split = crate::model::Split::Two;
        page.fix.right_first = true;
        let read = parts(&page).unwrap();
        assert_eq!(read.len(), 2);
        assert_eq!(read[0].get_pixel(10, 10).0, [255, 255, 255]);
        // A small half is enlarged, at most threefold.
        assert_eq!(read[0].dimensions(), (600, 600));
    }
}

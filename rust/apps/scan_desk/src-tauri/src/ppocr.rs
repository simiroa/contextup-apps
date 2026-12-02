//! PaddleOCR's text detector and Korean recognizer, run on the processor (pure Rust). It reads
//! characters rather than guessing sentences, so it rewrites far less than a language model, but
//! it gives plain lines: no headings and no tables.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};
use image::DynamicImage;
use pure_onnx_ocr::{DetLimitType, OcrEngine, OcrEngineBuilder};

pub const DETECTOR: &str = "PP-OCRv6_det_small.onnx";
pub const RECOGNIZER: &str = "korean_PP-OCRv5_rec_mobile.onnx";

/// The values that stop whole lines from being dropped on a dense page.
const SIDE: u32 = 2000;
const BOX_THRESHOLD: f32 = 0.3;

thread_local! {
    /// Loading takes a moment; one engine is kept by the thread that reads.
    static LOADED: RefCell<Option<(PathBuf, OcrEngine)>> = const { RefCell::new(None) };
}

fn varint(data: &[u8], at: &mut usize) -> Option<u64> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = *data.get(*at)?;
        *at += 1;
        value |= u64::from(byte & 0x7f) << shift;
        if byte < 0x80 {
            return Some(value);
        }
    }
    None
}

/// The fields of one protobuf message that hold bytes: (field number, content).
fn fields(data: &[u8]) -> impl Iterator<Item = (u64, &[u8])> {
    let mut at = 0;
    std::iter::from_fn(move || loop {
        let key = varint(data, &mut at)?;
        match key & 7 {
            0 => {
                varint(data, &mut at)?;
            }
            1 => at += 8,
            5 => at += 4,
            2 => {
                let length = usize::try_from(varint(data, &mut at)?).ok()?;
                let content = data.get(at..at.checked_add(length)?)?;
                at += length;
                return Some((key >> 3, content));
            }
            _ => return None,
        }
    })
}

/// The recognizer carries its character list in the ONNX metadata (`ModelProto` field 14).
fn dictionary(model: &[u8]) -> Option<String> {
    fields(model).filter(|(number, _)| *number == 14).find_map(|(_, entry)| {
        let key = fields(entry).find(|(n, _)| *n == 1)?.1;
        let value = fields(entry).find(|(n, _)| *n == 2)?.1;
        (key == b"character").then(|| String::from_utf8(value.to_vec()).ok())?
    })
}

fn load(folder: &Path) -> Result<OcrEngine> {
    let recognizer = std::fs::read(folder.join(RECOGNIZER)).context("recognizer missing")?;
    let characters = dictionary(&recognizer).context("the recognizer has no character list")?;
    OcrEngineBuilder::new()
        .det_model_path(folder.join(DETECTOR))
        .rec_model_bytes(recognizer)
        .dictionary_text(characters)
        .det_limit_type(DetLimitType::Max)
        .det_limit_side_len(SIDE)
        .det_box_threshold(BOX_THRESHOLD)
        .build()
        .map_err(|e| anyhow!("{e}"))
}

/// A line of text and where it sits.
#[derive(Debug, Clone)]
pub struct Line {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
    pub text: String,
}

/// Lines in reading order: columns left to right, vertical writing right to left.
pub fn order(lines: Vec<Line>) -> Vec<Line> {
    let long = |l: &&Line| l.text.chars().count() >= 3;
    let tall = lines.iter().filter(long).filter(|l| l.y1 - l.y0 >= 1.5 * (l.x1 - l.x0)).count();
    let counted = lines.iter().filter(long).count();
    let mut lines = lines;
    if counted > 0 && tall * 2 > counted {
        lines.sort_by(|a, b| (b.x0 + b.x1).total_cmp(&(a.x0 + a.x1)).then(a.y0.total_cmp(&b.y0)));
        return lines;
    }
    let width = lines.iter().map(|l| l.x1).fold(0.0, f64::max) - lines.iter().map(|l| l.x0).fold(f64::MAX, f64::min);
    cut(lines, width)
}

fn median_width(lines: &[Line]) -> f64 {
    let mut widths: Vec<f64> = lines.iter().map(|l| l.x1 - l.x0).collect();
    widths.sort_by(f64::total_cmp);
    widths.get(widths.len() / 2).copied().unwrap_or(0.0)
}

/// Split at an empty vertical strip if there are text columns on both sides, else at the first
/// empty horizontal strip (a title across both columns comes off first), else go row by row.
fn cut(mut lines: Vec<Line>, page_width: f64) -> Vec<Line> {
    if lines.len() < 2 {
        return lines;
    }
    lines.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    let mut right_edge = lines[0].x1;
    for i in 1..lines.len() {
        if lines[i].x0 > right_edge {
            let (left, right) = lines.split_at(i);
            // Narrow boxes side by side are the cells of a table, which reads row by row.
            let columns = left.len() >= 3 && right.len() >= 3 && median_width(left) > page_width * 0.25 && median_width(right) > page_width * 0.25;
            if columns {
                let right = lines.split_off(i);
                let mut ordered = cut(lines, page_width);
                ordered.extend(cut(right, page_width));
                return ordered;
            }
        }
        right_edge = right_edge.max(lines[i].x1);
    }
    lines.sort_by(|a, b| a.y0.total_cmp(&b.y0));
    let mut bottom = lines[0].y1;
    for i in 1..lines.len() {
        if lines[i].y0 > bottom {
            let below = lines.split_off(i);
            let mut ordered = rows(lines);
            ordered.extend(cut(below, page_width));
            return ordered;
        }
        bottom = bottom.max(lines[i].y1);
    }
    rows(lines)
}

/// Top to bottom, and left to right within a row.
fn rows(mut lines: Vec<Line>) -> Vec<Line> {
    lines.sort_by(|a, b| (a.y0 + a.y1).total_cmp(&(b.y0 + b.y1)));
    let mut start = 0;
    for i in 1..=lines.len() {
        if i == lines.len() || (lines[i].y0 + lines[i].y1) / 2.0 > lines[start].y1 {
            lines[start..i].sort_by(|a, b| a.x0.total_cmp(&b.x0));
            start = i;
        }
    }
    lines
}

/// The page as plain text in reading order.
pub fn plain(lines: Vec<Line>) -> String {
    order(lines).into_iter().map(|l| l.text).collect::<Vec<_>>().join("\n")
}

/// The lines of one page picture (PNG or JPEG), read with the models in `folder`.
pub fn lines(folder: &Path, picture: &[u8]) -> Result<Vec<Line>> {
    let image = DynamicImage::ImageRgb8(image::load_from_memory(picture)?.into_rgb8());
    LOADED.with_borrow_mut(|loaded| {
        if loaded.as_ref().is_none_or(|(at, _)| at != folder) {
            *loaded = Some((folder.to_path_buf(), load(folder)?));
        }
        let engine = &loaded.as_ref().expect("just loaded").1;
        let found = engine.run_from_image(&image).map_err(|e| anyhow!("{e}"))?;
        let lines = found
            .into_iter()
            .filter(|r| !r.text.trim().is_empty())
            .map(|r| {
                let mut line = Line { x0: f64::MAX, y0: f64::MAX, x1: 0.0, y1: 0.0, text: r.text };
                for c in r.bounding_box.exterior().coords() {
                    line.x0 = line.x0.min(c.x);
                    line.y0 = line.y0.min(c.y);
                    line.x1 = line.x1.max(c.x);
                    line.y1 = line.y1.max(c.y);
                }
                line
            })
            .collect();
        Ok(lines)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(x0: f64, y0: f64, w: f64, h: f64, text: &str) -> Line {
        Line { x0, y0, x1: x0 + w, y1: y0 + h, text: text.into() }
    }

    fn texts(lines: Vec<Line>) -> Vec<String> {
        order(lines).into_iter().map(|l| l.text).collect()
    }

    #[test]
    fn two_columns_are_read_one_after_the_other_under_their_title() {
        let mut lines = vec![line(400.0, 0.0, 300.0, 40.0, "title")];
        for row in 0..4 {
            let y = 100.0 + 40.0 * f64::from(row);
            lines.push(line(600.0, y + 3.0, 450.0, 30.0, &format!("right{row}")));
            lines.push(line(50.0, y, 450.0, 30.0, &format!("left{row}")));
        }
        assert_eq!(texts(lines), ["title", "left0", "left1", "left2", "left3", "right0", "right1", "right2", "right3"]);
    }

    #[test]
    fn a_table_is_read_row_by_row() {
        let lines = (0..3).flat_map(|r| (0..4).map(move |c| line(c as f64 * 270.0, r as f64 * 80.0, 90.0, 30.0, &format!("{r}{c}")))).collect();
        assert_eq!(texts(lines)[..5], ["00", "01", "02", "03", "10"]);
    }

    #[test]
    fn vertical_writing_goes_right_to_left() {
        let lines = vec![line(100.0, 0.0, 30.0, 300.0, "셋째 줄"), line(200.0, 0.0, 30.0, 300.0, "첫째 줄"), line(150.0, 0.0, 30.0, 300.0, "둘째 줄")];
        assert_eq!(texts(lines), ["첫째 줄", "둘째 줄", "셋째 줄"]);
    }

    #[test]
    fn the_character_list_is_found_in_the_metadata() {
        // field 14 { key: "character", value: "a\nb" }, after an unrelated varint field.
        let mut entry = vec![0x0a, 9];
        entry.extend(b"character");
        entry.extend([0x12, 3]);
        entry.extend(b"a\nb");
        let mut model = vec![0x08, 0x07, 0x72, entry.len() as u8];
        model.extend(entry);
        assert_eq!(dictionary(&model).as_deref(), Some("a\nb"));
        assert_eq!(dictionary(&[0x08, 0x07]), None);
    }

    /// `SCANDESK_PPOCR=<folder with the two models> cargo test --release -p scan_desk real_ppocr -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_ppocr() {
        let Ok(folder) = std::env::var("SCANDESK_PPOCR") else { return };
        let root = r"C:\Users\HG_maison\Documents\doc_extract_test";
        for name in ["synthetic/book_p1", "synthetic/dense_300dpi", "synthetic/wrongwords", "synthetic/twocolumn", "synthetic/table", "real/jindallae_p30", "real/jungdeung_p20"] {
            let picture = std::fs::read(format!("{root}/{name}.jpg")).unwrap();
            let started = std::time::Instant::now();
            let text = plain(lines(Path::new(&folder), &picture).unwrap());
            let seconds = started.elapsed().as_secs_f64();
            let out = format!("{root}/output/models/{}.rust.txt", name.split('/').next_back().unwrap());
            std::fs::write(out, &text).unwrap();
            println!("{name}: {seconds:.1}s {} chars", text.chars().count());
        }
    }
}

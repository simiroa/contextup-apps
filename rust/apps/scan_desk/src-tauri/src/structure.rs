//! Optional add-on: a layout model says where the titles, paragraphs and tables are, and a
//! table model where the cells are. The words are always the OCR's own lines; these models
//! only arrange them. Needs ONNX Runtime, loaded from the downloaded files when first used.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use anyhow::{anyhow, Result};
use image::RgbImage;
use oar_ocr::domain::tasks::layout_detection::LayoutDetectionConfig;
use oar_ocr::predictors::{LayoutDetectionPredictor, TableStructureRecognitionPredictor};

use crate::ppocr::{order, Line};

pub const LAYOUT: &str = "pp-doclayoutv3.onnx";
pub const TABLE: &str = "slanet_plus.onnx";
pub const TABLE_WORDS: &str = "table_structure_dict_ch.txt";
pub const RUNTIME: &str = "onnxruntime.dll";

struct Models {
    folder: PathBuf,
    layout: LayoutDetectionPredictor,
    table: TableStructureRecognitionPredictor,
}

thread_local! {
    static LOADED: RefCell<Option<Models>> = const { RefCell::new(None) };
}

/// ONNX Runtime can be loaded once per process.
static RUNTIME_LOADED: OnceLock<Result<(), String>> = OnceLock::new();

fn load(folder: &Path) -> Result<Models> {
    RUNTIME_LOADED
        // The full path: Windows has an older onnxruntime.dll of its own on the search path.
        .get_or_init(|| ort::init_from(folder.join(RUNTIME)).map(|_| ()).map_err(|e| e.to_string()))
        .as_ref()
        .map_err(|e| anyhow!("{e}"))?;
    let layout = LayoutDetectionPredictor::builder()
        .with_config(LayoutDetectionConfig::with_pp_doclayoutv3_defaults())
        .model_name("pp_doclayoutv3")
        .build(folder.join(LAYOUT))
        .map_err(|e| anyhow!("{e}"))?;
    let table = TableStructureRecognitionPredictor::builder()
        .dict_path(folder.join(TABLE_WORDS))
        .model_name("SLANet_plus")
        .build(folder.join(TABLE))
        .map_err(|e| anyhow!("{e}"))?;
    Ok(Models { folder: folder.to_path_buf(), layout, table })
}

/// A rectangle in picture pixels.
#[derive(Debug, Clone, Copy)]
pub struct Rect {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

impl Rect {
    fn around(points: impl Iterator<Item = (f64, f64)>) -> Self {
        points.fold(Self { x0: f64::MAX, y0: f64::MAX, x1: 0.0, y1: 0.0 }, |r, (x, y)| Self {
            x0: r.x0.min(x),
            y0: r.y0.min(y),
            x1: r.x1.max(x),
            y1: r.y1.max(y),
        })
    }

    fn area(&self) -> f64 {
        (self.x1 - self.x0).max(0.0) * (self.y1 - self.y0).max(0.0)
    }

    fn holds(&self, x: f64, y: f64) -> bool {
        x >= self.x0 && x <= self.x1 && y >= self.y0 && y <= self.y1
    }

    fn distance(&self, x: f64, y: f64) -> f64 {
        let dx = (self.x0 - x).max(0.0).max(x - self.x1);
        let dy = (self.y0 - y).max(0.0).max(y - self.y1);
        dx * dx + dy * dy
    }
}

fn middle(line: &Line) -> (f64, f64) {
    ((line.x0 + line.x1) / 2.0, (line.y0 + line.y1) / 2.0)
}

pub struct Region {
    pub kind: String,
    pub rect: Rect,
    /// For a table: its cells row by row.
    pub cells: Vec<Vec<Rect>>,
}

/// Cells per row from the table model's tags, paired with its cell boxes in the same order.
fn grid(tags: &[String], boxes: Vec<Rect>) -> Vec<Vec<Rect>> {
    let mut boxes = boxes.into_iter();
    let joined = tags.join("");
    joined
        .split("</tr>")
        .map(|row| (0..row.matches("</td>").count()).filter_map(|_| boxes.next()).collect::<Vec<_>>())
        .filter(|row| !row.is_empty())
        .collect()
}

fn table_markdown(cells: &[Vec<Rect>], lines: &[Line]) -> String {
    let mut text: Vec<Vec<Vec<Line>>> = cells.iter().map(|row| vec![Vec::new(); row.len()]).collect();
    for line in lines {
        let (x, y) = middle(line);
        let best = cells
            .iter()
            .enumerate()
            .flat_map(|(r, row)| row.iter().enumerate().map(move |(c, cell)| (r, c, cell.distance(x, y), cell.area())))
            .min_by(|a, b| a.2.total_cmp(&b.2).then(a.3.total_cmp(&b.3)));
        if let Some((r, c, ..)) = best {
            text[r][c].push(line.clone());
        }
    }
    let columns = text.iter().map(Vec::len).max().unwrap_or(0);
    let mut out = String::new();
    for (i, row) in text.into_iter().enumerate() {
        let mut words: Vec<String> = row.into_iter().map(|cell| order(cell).into_iter().map(|l| l.text).collect::<Vec<_>>().join(" ").replace('|', "\\|")).collect();
        words.resize(columns, String::new());
        out.push_str(&format!("| {} |\n", words.join(" | ")));
        if i == 0 {
            out.push_str(&format!("|{}\n", "---|".repeat(columns)));
        }
    }
    out.trim_end().to_string()
}

/// Markdown from the regions (in reading order) and the OCR lines. Every line comes out once:
/// one that no region holds is placed by where it sits.
pub fn assemble(regions: &[Region], lines: Vec<Line>) -> String {
    let mut inside: Vec<Vec<Line>> = regions.iter().map(|_| Vec::new()).collect();
    let mut loose = Vec::new();
    for line in lines {
        let (x, y) = middle(&line);
        // The smallest region holding it, so a title inside a larger block stays a title.
        match (0..regions.len()).filter(|&i| regions[i].rect.holds(x, y)).min_by(|&a, &b| regions[a].rect.area().total_cmp(&regions[b].rect.area())) {
            Some(i) => inside[i].push(line),
            None => loose.push(line),
        }
    }
    // (position in reading order, text); a loose line goes after the last region above it
    // that shares its column.
    let mut blocks: Vec<(usize, usize, String)> = Vec::new();
    for (i, (region, lines)) in regions.iter().zip(inside).enumerate() {
        if lines.is_empty() {
            continue;
        }
        let text = if region.kind == "table" && !region.cells.is_empty() {
            table_markdown(&region.cells, &lines)
        } else {
            let words = order(lines).into_iter().map(|l| l.text).collect::<Vec<_>>().join(" ");
            match region.kind.as_str() {
                "doc_title" => format!("# {words}"),
                "paragraph_title" => format!("## {words}"),
                _ => words,
            }
        };
        blocks.push((i + 1, 0, text));
    }
    for (n, line) in order(loose).into_iter().enumerate() {
        let after = (0..regions.len())
            .filter(|&i| regions[i].rect.y0 <= line.y0 && regions[i].rect.x0 < line.x1 && regions[i].rect.x1 > line.x0)
            .max_by(|&a, &b| regions[a].rect.y0.total_cmp(&regions[b].rect.y0))
            .map_or(0, |i| i + 1);
        blocks.push((after, n + 1, line.text));
    }
    blocks.sort_by_key(|b| (b.0, b.1));
    blocks.into_iter().map(|b| b.2).collect::<Vec<_>>().join("\n\n")
}

/// Arrange the lines of one page picture. `None` when the layout model sees nothing to arrange.
pub fn arrange(folder: &Path, picture: &RgbImage, lines: Vec<Line>) -> Result<Option<String>> {
    LOADED.with_borrow_mut(|loaded| {
        if loaded.as_ref().is_none_or(|m| m.folder != folder) {
            *loaded = Some(load(folder)?);
        }
        let models = loaded.as_ref().expect("just loaded");
        let found = models.layout.predict(vec![picture.clone()]).map_err(|e| anyhow!("{e}"))?;
        let mut regions = Vec::new();
        for element in found.elements.into_iter().next().unwrap_or_default() {
            let rect = Rect::around(element.bbox.points.iter().map(|p| (f64::from(p.x), f64::from(p.y))));
            let mut cells = Vec::new();
            if element.element_type == "table" {
                let x = (rect.x0.max(0.0) as u32).min(picture.width().saturating_sub(1));
                let y = (rect.y0.max(0.0) as u32).min(picture.height().saturating_sub(1));
                let crop = image::imageops::crop_imm(picture, x, y, (rect.x1 - rect.x0) as u32, (rect.y1 - rect.y0) as u32).to_image();
                let table = models.table.predict(vec![crop]).map_err(|e| anyhow!("{e}"))?;
                if let (Some(tags), Some(boxes)) = (table.structures.first(), table.bboxes.first()) {
                    let boxes = boxes
                        .iter()
                        .map(|quad| Rect::around(quad.chunks_exact(2).map(|p| (f64::from(p[0]) + f64::from(x), f64::from(p[1]) + f64::from(y)))))
                        .collect();
                    cells = grid(tags, boxes);
                }
            }
            regions.push(Region { kind: element.element_type, rect, cells });
        }
        Ok((!regions.is_empty()).then(|| assemble(&regions, lines)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Rect {
        Rect { x0, y0, x1, y1 }
    }

    fn line(x: f64, y: f64, text: &str) -> Line {
        Line { x0: x, y0: y, x1: x + 80.0, y1: y + 20.0, text: text.into() }
    }

    fn region(kind: &str, r: Rect) -> Region {
        Region { kind: kind.into(), rect: r, cells: Vec::new() }
    }

    #[test]
    fn the_regions_give_the_shape_and_every_line_comes_out() {
        let regions = [region("doc_title", rect(0.0, 0.0, 400.0, 40.0)), region("text", rect(0.0, 100.0, 180.0, 200.0)), region("text", rect(200.0, 100.0, 400.0, 200.0))];
        let lines = vec![line(210.0, 110.0, "오른쪽"), line(10.0, 110.0, "왼쪽 첫"), line(10.0, 150.0, "왼쪽 둘"), line(10.0, 10.0, "제목"), line(10.0, 60.0, "빠진 부제")];
        assert_eq!(assemble(&regions, lines), "# 제목\n\n빠진 부제\n\n왼쪽 첫 왼쪽 둘\n\n오른쪽");
    }

    #[test]
    fn a_table_is_filled_from_the_lines_in_its_cells() {
        let tags: Vec<String> = "<tr> <td></td> <td></td> </tr> <tr> <td></td> <td></td> </tr>".split(' ').map(String::from).collect();
        let boxes = vec![rect(0.0, 0.0, 100.0, 30.0), rect(100.0, 0.0, 200.0, 30.0), rect(0.0, 30.0, 100.0, 60.0), rect(100.0, 30.0, 200.0, 60.0)];
        let cells = grid(&tags, boxes);
        let found = table_markdown(&cells, &[line(110.0, 35.0, "94,838"), line(5.0, 5.0, "지점"), line(110.0, 5.0, "1분기"), line(5.0, 35.0, "서울")]);
        assert_eq!(found, "| 지점 | 1분기 |\n|---|---|\n| 서울 | 94,838 |");
    }

    /// The real models: `SCANDESK_PPOCR=<ocr folder> SCANDESK_STRUCTURE=<model folder>
    /// cargo test --release -p scan_desk real_structure -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_structure() {
        let (Ok(ocr), Ok(models)) = (std::env::var("SCANDESK_PPOCR"), std::env::var("SCANDESK_STRUCTURE")) else { return };
        let root = r"C:\Users\HG_maison\Documents\doc_extract_test";
        for name in ["synthetic/book_p1", "synthetic/twocolumn", "synthetic/table", "synthetic/dense_300dpi", "real/walton_p60", "real/jindallae_p30"] {
            let picture = image::open(format!("{root}/{name}.jpg")).unwrap().into_rgb8();
            let bytes = std::fs::read(format!("{root}/{name}.jpg")).unwrap();
            let lines = crate::ppocr::lines(Path::new(&ocr), &bytes).unwrap();
            let words: usize = lines.iter().map(|l| l.text.chars().filter(|c| !c.is_whitespace()).count()).sum();
            let started = std::time::Instant::now();
            let text = arrange(Path::new(&models), &picture, lines).unwrap().unwrap_or_default();
            let seconds = started.elapsed().as_secs_f64();
            let out = text.chars().filter(|c| !c.is_whitespace() && !"#|-".contains(*c)).count();
            println!("== {name}: {seconds:.1}s, characters in {words} out {out}, blocks {}", text.split("\n\n").count());
            std::fs::write(format!(r"{root}\output\layout\{}.rust.md", name.split('/').next_back().unwrap()), &text).unwrap();
        }
    }
}

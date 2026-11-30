//! Putting the single pages together: `book.md` (everything in order) and `index.md`
//! (headings and printed page numbers). The page files are only read.

use std::fmt::Write as _;

/// One page file in reading order.
pub struct Sheet {
    pub file: String,
    pub text: String,
}

/// The number printed on the page: a line near the top or bottom holding only a number.
pub fn printed_number(text: &str) -> Option<u32> {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let edges = lines.iter().take(2).chain(lines.iter().rev().take(2));
    edges
        .filter_map(|line| {
            let bare = line.trim_matches(|c: char| c.is_whitespace() || "#*_-–—·.[]()〔〕|<>".contains(c));
            (!bare.is_empty() && bare.len() <= 4 && bare.chars().all(|c| c.is_ascii_digit())).then(|| bare.parse().ok())?
        })
        .next()
}

fn headings(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.lines().filter_map(|line| {
        let level = line.chars().take_while(|&c| c == '#').count();
        let title = line.get(level..)?.strip_prefix(' ')?.trim();
        // A page number the model made into a heading is not a chapter.
        ((1..=3).contains(&level) && !title.is_empty() && printed_number(title).is_none()).then_some((level, title))
    })
}

pub fn book(sheets: &[Sheet]) -> String {
    let mut out = String::new();
    for sheet in sheets {
        let _ = write!(out, "<!-- {} -->\n\n{}\n\n", sheet.file, sheet.text.trim());
    }
    out
}

pub fn index(sheets: &[Sheet]) -> String {
    let mut contents = String::new();
    let mut numbers = String::new();
    let mut gaps = String::new();
    let mut last: Option<(usize, u32)> = None;
    for (position, sheet) in sheets.iter().enumerate() {
        let number = printed_number(&sheet.text);
        let at = number.map_or_else(String::new, |n| format!(" (p. {n})"));
        for (level, title) in headings(&sheet.text) {
            let _ = writeln!(contents, "{}- {title}{at} — [{}](pages/{})", "  ".repeat(level - 1), sheet.file, sheet.file);
        }
        if let Some(number) = number {
            let _ = writeln!(numbers, "| {number} | [{}](pages/{}) |", sheet.file, sheet.file);
            if let Some((before, previous)) = last {
                // Pages without a printed number in between still count.
                let expected = previous + u32::try_from(position - before).unwrap_or(0);
                if number != expected {
                    let _ = writeln!(gaps, "- {previous} → {number} ({} / {})", sheets[before].file, sheet.file);
                }
            }
            last = Some((position, number));
        }
    }
    let mut out = String::from("# 색인 / Index\n\n## 목차 / Headings\n\n");
    out += if contents.is_empty() { "-\n" } else { &contents };
    if !gaps.is_empty() {
        let _ = write!(out, "\n## 쪽 번호 확인 / Page numbers to check\n\n{gaps}");
    }
    if !numbers.is_empty() {
        let _ = write!(out, "\n## 쪽 번호 / Printed pages\n\n| p. | file |\n|---|---|\n{numbers}");
    }
    out
}

/// The questions for an AI outline, in pieces a local model can hold.
pub fn outline_prompts(sheets: &[Sheet]) -> Vec<String> {
    sheets
        .chunks(100)
        .map(|chunk| {
            let mut digest = String::new();
            for sheet in chunk {
                let start: String = sheet.text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(120).collect();
                let _ = writeln!(digest, "{}: {start}", sheet.file);
            }
            format!(
                "Below are the first words of consecutive scanned pages, one per line with the file name. Write a short \
                 table of contents as a Markdown list: each entry a topic or chapter and the file where it starts. Use the \
                 language of the pages. Use only what is written here.\n\n{digest}"
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet(file: &str, text: &str) -> Sheet {
        Sheet { file: file.into(), text: text.into() }
    }

    #[test]
    fn printed_page_numbers_are_found_at_the_edges() {
        assert_eq!(printed_number("-- 2 7 --"), None, "spread digits are left alone");
        assert_eq!(printed_number("— 27 —\n\n시"), Some(27));
        assert_eq!(printed_number("본문\n\n[13]"), Some(13));
        assert_eq!(printed_number("# 13\n본문"), Some(13));
        assert_eq!(printed_number("첫 줄\n둘째 줄\n1987년\n넷째\n다섯째"), None);
    }

    #[test]
    fn the_index_lists_chapters_and_missing_pages() {
        let sheets = [
            sheet("p0001.md", "# 안개\n본문\n1"),
            sheet("p0002.md", "그림만 있는 쪽"),
            sheet("p0003.md", "## 느티나무\n3"),
            sheet("p0004.md", "# 7\n본문"),
        ];
        let index = index(&sheets);
        assert!(index.contains("- 안개 (p. 1) — [p0001.md](pages/p0001.md)"), "{index}");
        assert!(index.contains("  - 느티나무 (p. 3)"), "{index}");
        assert!(index.contains("- 3 → 7 (p0003.md / p0004.md)"), "{index}");
        assert!(!index.contains("- 7 (p. 7)"), "a number is not a chapter: {index}");
        assert!(book(&sheets).starts_with("<!-- p0001.md -->\n\n# 안개"));
    }
}

//! Is a corrected picture two pages side by side? Cheap image arithmetic: a wide picture with
//! an empty or shadowed strip down the middle and writing on both sides of it.
//! A wide table or a two-column landscape page can look the same, so the user can override.

use image::GrayImage;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spread {
    pub two: bool,
    pub maybe: bool,
    /// Where to cut, 0..1 across.
    pub x: f64,
}

const NO: Spread = Spread { two: false, maybe: false, x: 0.5 };

pub fn find(gray: &GrayImage) -> Spread {
    let (width, height) = (gray.width() as usize, gray.height() as usize);
    if width < 100 || height < 100 || (width as f64) < height as f64 * 1.15 {
        return NO;
    }
    // Sums over rectangles, to compare each pixel with its surroundings.
    let mut sums = vec![0u64; (width + 1) * (height + 1)];
    for y in 0..height {
        let mut row = 0;
        for x in 0..width {
            row += u64::from(gray.get_pixel(x as u32, y as u32).0[0]);
            sums[(y + 1) * (width + 1) + x + 1] = sums[y * (width + 1) + x + 1] + row;
        }
    }
    let radius = (width / 60).max(6);
    let mean = |x: usize, y: usize| {
        let (x0, x1) = (x.saturating_sub(radius), (x + radius + 1).min(width));
        let (y0, y1) = (y.saturating_sub(radius), (y + radius + 1).min(height));
        let at = |x: usize, y: usize| sums[y * (width + 1) + x];
        (at(x1, y1) + at(x0, y0) - at(x1, y0) - at(x0, y1)) / ((x1 - x0) * (y1 - y0)) as u64
    };
    let (top, bottom) = (height / 20, height - height / 20);
    let mut ink = vec![0.0f64; width];
    // The brightness of the paper in each column: writing covers little of it, a shadow all.
    let mut light = vec![0.0f64; width];
    let mut column = Vec::with_capacity(height);
    for x in 0..width {
        let mut dark = 0usize;
        column.clear();
        for y in top..bottom {
            let value = u64::from(gray.get_pixel(x as u32, y as u32).0[0]);
            column.push(value);
            if value + 30 < mean(x, y) {
                dark += 1;
            }
        }
        ink[x] = dark as f64 / (bottom - top) as f64;
        column.sort_unstable();
        light[x] = column[column.len() * 85 / 100] as f64;
    }
    let average = |slice: &[f64]| slice.iter().sum::<f64>() / slice.len().max(1) as f64;
    let (from, to) = (width * 38 / 100, width * 62 / 100);

    // The shadow of a binding: a middle column clearly darker than the paper.
    let mut sorted = light.clone();
    sorted.sort_by(f64::total_cmp);
    let paper = sorted[width / 2];
    let shadow = (from..to).min_by(|&a, &b| light[a].total_cmp(&light[b])).filter(|&x| light[x] + 25.0 < paper);

    // The widest strip of the middle with no writing.
    let (mut best, mut start) = ((0usize, 0usize), None);
    #[allow(clippy::needless_range_loop)] // `to` itself closes the last strip
    for x in from..=to {
        if x < to && ink[x] < 0.005 {
            start.get_or_insert(x);
        } else if let Some(s) = start.take() {
            if x - s > best.0 {
                best = (x - s, (s + x) / 2);
            }
        }
    }
    let gap = (best.0 >= width / 40).then_some(best.1);

    let Some(cut) = shadow.or(gap) else { return NO };
    let margin = width / 50;
    let left = average(&ink[margin..cut.saturating_sub(margin)]);
    let right = average(&ink[(cut + margin).min(width - margin)..width - margin]);
    if left < 0.01 || right < 0.01 {
        return NO;
    }
    let wide = width as f64 >= height as f64 * 1.25;
    let two = shadow.is_some() || wide;
    Spread { two, maybe: !two, x: cut as f64 / width as f64 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Luma;

    /// Paper with lines of "writing" in the given columns.
    fn page(width: u32, height: u32, columns: &[(u32, u32)]) -> GrayImage {
        GrayImage::from_fn(width, height, |x, y| {
            let written = y > height / 10 && y < height * 9 / 10 && y % 20 < 6 && x % 9 < 5;
            Luma([if written && columns.iter().any(|&(a, b)| x >= a && x < b) { 40 } else { 225 }])
        })
    }

    #[test]
    fn two_pages_side_by_side_are_cut_in_the_gap() {
        let found = find(&page(800, 560, &[(60, 340), (460, 740)]));
        assert!(found.two && (found.x - 0.5).abs() < 0.04, "{found:?}");
    }

    #[test]
    fn a_binding_shadow_marks_the_cut() {
        let mut spread = page(800, 560, &[(60, 360), (440, 740)]);
        for y in 0..560 {
            for x in 372..388 {
                spread.put_pixel(x, y, Luma([150]));
            }
        }
        let found = find(&spread);
        assert!(found.two && (found.x - 0.475).abs() < 0.04, "{found:?}");
    }

    #[test]
    fn one_page_is_not_cut() {
        assert_eq!(find(&page(560, 800, &[(60, 500)])), NO, "upright page");
        assert_eq!(find(&page(800, 560, &[(60, 740)])), NO, "writing across the middle");
        assert_eq!(find(&page(800, 560, &[(60, 340)])), NO, "nothing on the right");
    }
}

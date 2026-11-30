//! Perspective correction: the four corners become the corners of a flat page.

use image::RgbImage;
use rayon::prelude::*;

use super::geometry::{self, Quad};

/// Wider or taller than any camera sensor; a guard against absurd corner input.
const MAX_SIDE: f64 = 30_000.0;
const MIN_SIDE: f64 = 8.0;

/// The page gets the longer of each pair of opposite sides, in source pixels.
pub fn output_size(quad: &Quad) -> Option<(u32, u32)> {
    let [tl, tr, br, bl] = *quad;
    let width = geometry::distance(tl, tr).max(geometry::distance(bl, br)).round();
    let height = geometry::distance(tl, bl).max(geometry::distance(tr, br)).round();
    let fits = |v: f64| (MIN_SIDE..=MAX_SIDE).contains(&v);
    (fits(width) && fits(height)).then_some((width as u32, height as u32))
}

/// `quad` is in source pixels, with (0, 0) the outer corner of the first pixel: a quad that
/// covers the whole image gives the image back unchanged. Bilinear sampling.
pub fn warp(source: &RgbImage, quad: &Quad, width: u32, height: u32) -> Option<RgbImage> {
    let (w, h) = (f64::from(width), f64::from(height));
    let to_source = geometry::homography([[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]], *quad)?;
    let (sw, sh) = (source.width() as usize, source.height() as usize);
    let data = source.as_raw();
    let mut out = RgbImage::new(width, height);
    out.par_chunks_mut(width as usize * 3).enumerate().for_each(|(y, row)| {
        for (x, pixel) in row.chunks_exact_mut(3).enumerate() {
            let [sx, sy] = geometry::project(&to_source, [x as f64 + 0.5, y as f64 + 0.5]);
            // From the outer-corner convention to pixel indices, clamped to the edge pixels.
            let fx = (sx - 0.5).clamp(0.0, (sw - 1) as f64);
            let fy = (sy - 0.5).clamp(0.0, (sh - 1) as f64);
            let (x0, y0) = (fx as usize, fy as usize);
            let (x1, y1) = ((x0 + 1).min(sw - 1), (y0 + 1).min(sh - 1));
            let (tx, ty) = (fx - x0 as f64, fy - y0 as f64);
            let at = |px: usize, py: usize, c: usize| f64::from(data[(py * sw + px) * 3 + c]);
            for (c, value) in pixel.iter_mut().enumerate() {
                let top = at(x0, y0, c) + (at(x1, y0, c) - at(x0, y0, c)) * tx;
                let bottom = at(x0, y1, c) + (at(x1, y1, c) - at(x0, y1, c)) * tx;
                *value = (top + (bottom - top) * ty).round() as u8;
            }
        }
    });
    Some(out)
}

/// Luminance with OpenCV's weights, so grey output matches 1.0.3.
pub fn grayscale(image: &mut RgbImage) {
    image.par_chunks_mut(3).for_each(|p| {
        let y = (u32::from(p[0]) * 4899 + u32::from(p[1]) * 9617 + u32::from(p[2]) * 1868 + 8192) >> 14;
        p.fill(y as u8);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(w: u32, h: u32) -> RgbImage {
        RgbImage::from_fn(w, h, |x, y| image::Rgb([(x * 7 % 256) as u8, (y * 11 % 256) as u8, ((x + y) % 256) as u8]))
    }

    #[test]
    fn a_quad_covering_the_image_returns_it_unchanged() {
        // 1.0.3 mapped corner 1.0 onto the last pixel, which darkened the right and bottom edges.
        let source = gradient(64, 48);
        let quad: Quad = [[0.0, 0.0], [64.0, 0.0], [64.0, 48.0], [0.0, 48.0]];
        let (w, h) = output_size(&quad).unwrap();
        assert_eq!((w, h), (64, 48));
        assert_eq!(warp(&source, &quad, w, h).unwrap(), source);
    }

    #[test]
    fn turned_corners_give_the_turned_page() {
        let source = gradient(40, 30);
        // The whole image after one clockwise turn, in the turned image's own corner order.
        let turned: Quad = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let quad = geometry::scale(geometry::to_source_frame(turned, 1), 40.0, 30.0);
        let (w, h) = output_size(&quad).unwrap();
        assert_eq!((w, h), (30, 40));
        assert_eq!(warp(&source, &quad, w, h).unwrap(), image::imageops::rotate90(&source));
    }

    #[test]
    fn a_degenerate_quad_has_no_size() {
        let line: Quad = [[0.0, 0.0], [100.0, 0.0], [100.0, 0.5], [0.0, 0.5]];
        assert_eq!(output_size(&line), None);
    }

    #[test]
    fn grey_matches_opencv() {
        let mut image = RgbImage::from_fn(3, 1, |x, _| image::Rgb([[255, 0, 0], [0, 255, 0], [0, 0, 255]][x as usize]));
        grayscale(&mut image);
        // cv2.cvtColor(BGR2GRAY) of pure red, green and blue.
        assert_eq!(image.into_raw(), [76, 76, 76, 150, 150, 150, 29, 29, 29]);
    }
}

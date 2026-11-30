//! Putting a signature picture on the page. The preview does the same thing on a canvas
//! (`multiply`, `darken`, `source-over` with `globalAlpha`), so keep `rect` and the blend
//! formulas in step with `src/geometry.ts`.

use image::imageops::{self, FilterType};
use image::{Rgba, RgbaImage, RgbImage};
use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Blend {
    Multiply,
    Darken,
    Normal,
}

/// Where and how the signature sits, relative to the corrected page.
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct Placement {
    /// Centre of the signature, 0..1 across and down the page.
    pub x: f64,
    pub y: f64,
    /// Signature width as a share of the page width.
    pub scale: f64,
    /// 0..100.
    pub opacity: f64,
    pub blend: Blend,
}

/// The signature's box in page pixels. A signature that fits is kept wholly on the page;
/// one larger than the page covers it and is cut off at the edges.
pub fn rect(page: (u32, u32), signature: (u32, u32), placement: &Placement) -> (i64, i64, u32, u32) {
    let (pw, ph) = (f64::from(page.0), f64::from(page.1));
    let width = (pw * placement.scale.clamp(0.0, 4.0)).floor().max(1.0);
    let height = (f64::from(signature.1) * width / f64::from(signature.0)).floor().max(1.0);
    let start = |centre: f64, size: f64, room: f64| {
        let wanted = (centre * room - size / 2.0).trunc();
        wanted.clamp((room - size).min(0.0), (room - size).max(0.0)) as i64
    };
    (start(placement.x, width, pw), start(placement.y, height, ph), width as u32, height as u32)
}

/// Resize with the colour weighted by alpha, so transparent pixels leave no dark fringe.
fn resized(signature: &RgbaImage, width: u32, height: u32) -> RgbaImage {
    if signature.dimensions() == (width, height) {
        return signature.clone();
    }
    let premultiplied = RgbaImage::from_fn(signature.width(), signature.height(), |x, y| {
        let [r, g, b, a] = signature.get_pixel(x, y).0;
        let m = |c: u8| ((u32::from(c) * u32::from(a) + 127) / 255) as u8;
        Rgba([m(r), m(g), m(b), a])
    });
    let mut out = imageops::resize(&premultiplied, width, height, FilterType::Triangle);
    for pixel in out.pixels_mut() {
        let a = u32::from(pixel.0[3]);
        for c in &mut pixel.0[..3] {
            // Where nothing shows (a == 0) the colour stays as it is.
            if let Some(straight) = (u32::from(*c) * 255 + a / 2).checked_div(a) {
                *c = straight.min(255) as u8;
            }
        }
    }
    out
}

pub fn overlay(page: &mut RgbImage, signature: &RgbaImage, placement: &Placement) {
    if signature.width() == 0 || signature.height() == 0 {
        return;
    }
    let (left, top, width, height) = rect(page.dimensions(), signature.dimensions(), placement);
    let scaled = resized(signature, width, height);
    let opacity = (placement.opacity / 100.0).clamp(0.0, 1.0) as f32;
    for (sx, sy, source) in scaled.enumerate_pixels() {
        let (x, y) = (left + i64::from(sx), top + i64::from(sy));
        if x < 0 || y < 0 || x >= i64::from(page.width()) || y >= i64::from(page.height()) {
            continue;
        }
        let alpha = f32::from(source.0[3]) / 255.0 * opacity;
        let pixel = page.get_pixel_mut(x as u32, y as u32);
        for c in 0..3 {
            let below = f32::from(pixel.0[c]);
            let above = f32::from(source.0[c]);
            let blended = match placement.blend {
                Blend::Multiply => below * above / 255.0,
                Blend::Darken => below.min(above),
                Blend::Normal => above,
            };
            // Truncated, as 1.0.3's uint8 conversion did.
            pixel.0[c] = (below * (1.0 - alpha) + blended * alpha).clamp(0.0, 255.0) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(x: f64, y: f64, scale: f64) -> Placement {
        Placement { x, y, scale, opacity: 100.0, blend: Blend::Normal }
    }

    #[test]
    fn a_signature_that_fits_stays_on_the_page() {
        assert_eq!(rect((1000, 800), (200, 100), &place(0.7, 0.85, 0.2)), (600, 630, 200, 100));
        assert_eq!(rect((1000, 800), (200, 100), &place(0.0, 0.0, 0.2)), (0, 0, 200, 100));
        assert_eq!(rect((1000, 800), (200, 100), &place(1.0, 1.0, 0.2)), (800, 700, 200, 100));
    }

    #[test]
    fn blending_matches_1_0_3() {
        // Values printed by 1.0.3's _overlay_signature for these inputs.
        let page_colour = image::Rgb([90, 180, 200]);
        let pixels = [[10, 20, 30, 255], [250, 100, 5, 128], [255, 255, 255, 64], [0, 0, 0, 0]];
        let signature = RgbaImage::from_fn(20, 10, |x, y| Rgba(if y == 0 && x < 4 { pixels[x as usize] } else { [0, 0, 0, 0] }));
        let expected: [(Blend, f64, [[u8; 3]; 4]); 6] = [
            (Blend::Multiply, 100.0, [[3, 14, 23], [89, 125, 101], [90, 180, 200], [90, 180, 200]]),
            (Blend::Multiply, 55.0, [[42, 88, 102], [89, 149, 145], [90, 180, 200], [90, 180, 200]]),
            (Blend::Darken, 100.0, [[10, 20, 30], [90, 139, 102], [90, 180, 200], [90, 180, 200]]),
            (Blend::Darken, 55.0, [[46, 92, 106], [90, 157, 146], [90, 180, 200], [90, 180, 200]]),
            (Blend::Normal, 100.0, [[10, 20, 30], [170, 139, 102], [131, 198, 213], [90, 180, 200]]),
            (Blend::Normal, 55.0, [[46, 92, 106], [134, 157, 146], [112, 190, 207], [90, 180, 200]]),
        ];
        for (blend, opacity, want) in expected {
            let mut page = RgbImage::from_pixel(100, 100, page_colour);
            overlay(&mut page, &signature, &Placement { x: 0.5, y: 0.5, scale: 0.2, opacity, blend });
            let got: [[u8; 3]; 4] = std::array::from_fn(|i| page.get_pixel(40 + i as u32, 45).0);
            assert_eq!(got, want, "{blend:?} {opacity}");
        }
    }

    #[test]
    fn an_oversized_signature_is_cut_off_instead_of_crashing() {
        // 1.0.3 raised on this: the clamped box no longer matched the resized signature.
        let mut page = RgbImage::from_pixel(100, 60, image::Rgb([255, 255, 255]));
        let signature = RgbaImage::from_pixel(20, 10, Rgba([0, 0, 0, 255]));
        let placement = place(0.7, 0.85, 1.5);
        // Bigger than the page both ways: it stays over the whole page, as near its centre as it can.
        assert_eq!(rect((100, 60), (20, 10), &placement), (-5, 0, 150, 75));
        overlay(&mut page, &signature, &placement);
        assert!(page.pixels().all(|p| p.0 == [0, 0, 0]));
    }
}

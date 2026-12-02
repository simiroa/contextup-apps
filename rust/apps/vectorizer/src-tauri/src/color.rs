//! Embedded ICC profiles to sRGB. SVG colours are sRGB, so Adobe RGB, ProPhoto or Display P3
//! pixels would otherwise come out washed out, and grayscale with a dot-gain profile too dark
//! or too light.

use std::sync::Arc;

use moxcms::{ColorProfile, DataColorSpace, Layout, Transform8BitExecutor, TransformOptions};

#[derive(Default, Clone)]
enum Conversion {
    #[default]
    None,
    Rgb(Arc<Transform8BitExecutor>),
    /// sRGB for each gray value.
    Gray(Arc<[[u8; 3]; 256]>),
}

#[derive(Default, Clone)]
pub struct ToSrgb(Conversion);

fn gray_table(profile: &ColorProfile) -> Option<Conversion> {
    let transform = profile
        .create_transform_8bit(Layout::Gray, &ColorProfile::new_srgb(), Layout::Rgb, TransformOptions::default())
        .ok()?;
    let values: Vec<u8> = (0..=255).collect();
    let mut rgb = [0u8; 256 * 3];
    transform.transform(&values, &mut rgb).ok()?;
    let mut table = [[0u8; 3]; 256];
    for (entry, converted) in table.iter_mut().zip(rgb.chunks_exact(3)) {
        entry.copy_from_slice(converted);
    }
    Some(Conversion::Gray(Arc::new(table)))
}

impl ToSrgb {
    /// A conversion for data tagged with `icc`; `gray` says whether the data is grayscale. Without
    /// a profile, with a profile of the other kind or one that cannot be read, the pixels are
    /// taken as sRGB already.
    pub fn from_icc(icc: Option<&[u8]>, gray: bool) -> Self {
        let Some(bytes) = icc else { return Self::default() };
        let conversion = ColorProfile::new_from_slice(bytes).ok().and_then(|profile| match (gray, profile.color_space) {
            (false, DataColorSpace::Rgb) => profile
                .create_transform_8bit(Layout::Rgba, &ColorProfile::new_srgb(), Layout::Rgba, TransformOptions::default())
                .ok()
                .map(Conversion::Rgb),
            (true, DataColorSpace::Gray) => gray_table(&profile),
            _ => None,
        });
        if conversion.is_none() {
            log::warn!("the embedded colour profile was not applied (unreadable, or not made for this kind of image)");
        }
        Self(conversion.unwrap_or_default())
    }

    #[cfg(test)]
    pub fn is_active(&self) -> bool {
        !matches!(self.0, Conversion::None)
    }

    /// Convert straight RGBA in place; alpha is carried over. Grayscale data has equal R, G, B.
    pub fn apply_rgba(&self, pixels: &mut [u8]) {
        match &self.0 {
            Conversion::None => {}
            Conversion::Rgb(transform) => {
                // The executor needs separate buffers; convert in blocks to keep the copy small.
                let mut block = [0u8; 4096];
                for chunk in pixels.chunks_mut(block.len()) {
                    let out = &mut block[..chunk.len()];
                    if transform.transform(chunk, out).is_ok() {
                        chunk.copy_from_slice(out);
                    }
                }
            }
            Conversion::Gray(table) => {
                for pixel in pixels.chunks_exact_mut(4) {
                    let value = usize::from(pixel[0]);
                    pixel[..3].copy_from_slice(&table[value]);
                }
            }
        }
    }

    pub fn apply_rgb(&self, [r, g, b]: [u8; 3]) -> [u8; 3] {
        let mut pixel = [r, g, b, 255];
        self.apply_rgba(&mut pixel);
        [pixel[0], pixel[1], pixel[2]]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gray_profile_applies_to_gray_data_only() {
        let icc = ColorProfile::new_gray_with_gamma(1.8).encode().unwrap();
        let gray = ToSrgb::from_icc(Some(&icc), true);
        assert!(gray.is_active());
        // Gamma 1.8 middle gray is lighter in sRGB numbers.
        let [r, g, b] = gray.apply_rgb([128, 128, 128]);
        assert!(r == g && g == b && (144..=148).contains(&r), "{r} {g} {b}");
        assert_eq!(gray.apply_rgb([0, 0, 0]), [0, 0, 0]);
        let mut pixel = [255, 255, 255, 77];
        gray.apply_rgba(&mut pixel);
        assert_eq!(pixel, [255, 255, 255, 77]);

        assert!(!ToSrgb::from_icc(Some(&icc), false).is_active());
        assert!(!ToSrgb::from_icc(Some(b"junk"), true).is_active());
        assert!(!ToSrgb::from_icc(None, true).is_active());
    }
}

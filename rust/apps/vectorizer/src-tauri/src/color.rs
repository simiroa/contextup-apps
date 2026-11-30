//! Embedded ICC profiles to sRGB. SVG colours are sRGB, so Adobe RGB, ProPhoto or Display P3
//! pixels would otherwise come out washed out.

use std::sync::Arc;

use moxcms::{ColorProfile, DataColorSpace, Layout, Transform8BitExecutor, TransformOptions};

#[derive(Default, Clone)]
pub struct ToSrgb(Option<Arc<Transform8BitExecutor>>);

impl ToSrgb {
    /// A conversion for RGB data tagged with `icc`. Without a profile, with a profile that is not
    /// an RGB one, or with one that cannot be read, the pixels are taken as sRGB already.
    pub fn from_icc(icc: Option<&[u8]>) -> Self {
        let Some(bytes) = icc else { return Self(None) };
        let transform = ColorProfile::new_from_slice(bytes).ok().filter(|p| p.color_space == DataColorSpace::Rgb).and_then(|p| {
            p.create_transform_8bit(Layout::Rgba, &ColorProfile::new_srgb(), Layout::Rgba, TransformOptions::default()).ok()
        });
        if transform.is_none() {
            log::warn!("the embedded colour profile was not applied (not a readable RGB profile)");
        }
        Self(transform)
    }

    #[cfg(test)]
    pub fn is_active(&self) -> bool {
        self.0.is_some()
    }

    /// Convert straight RGBA in place; alpha is carried over.
    pub fn apply_rgba(&self, pixels: &mut [u8]) {
        let Some(transform) = &self.0 else { return };
        // The executor needs separate buffers; convert in blocks to keep the copy small.
        let mut block = [0u8; 4096];
        for chunk in pixels.chunks_mut(block.len()) {
            let out = &mut block[..chunk.len()];
            if transform.transform(chunk, out).is_ok() {
                chunk.copy_from_slice(out);
            }
        }
    }

    pub fn apply_rgb(&self, [r, g, b]: [u8; 3]) -> [u8; 3] {
        let mut pixel = [r, g, b, 255];
        self.apply_rgba(&mut pixel);
        [pixel[0], pixel[1], pixel[2]]
    }
}

//! The image work, with no window and no Tauri in it.

pub mod detect;
pub mod geometry;
pub mod load;
pub mod signature;
#[cfg(test)]
mod tests;
pub mod warp;

use anyhow::{anyhow, Result};
use image::{RgbImage, RgbaImage};
use serde::Deserialize;

use geometry::Quad;

/// What the user has set up for the page, as the web view sends it.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Edit {
    /// Clockwise quarter turns applied to the picture.
    pub quarter_turns: u8,
    /// Normalized corners on the turned picture: top-left, top-right, bottom-right, bottom-left.
    pub corners: Quad,
    pub grayscale: bool,
}

/// The corrected page cut out of `source`, without a signature.
pub fn page(source: &RgbImage, edit: &Edit) -> Result<RgbImage> {
    if edit.corners.iter().flatten().any(|v| !v.is_finite()) {
        return Err(anyhow!("bad corners"));
    }
    let corners = edit.corners.map(|[x, y]| [x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)]);
    let quad = geometry::scale(
        geometry::to_source_frame(corners, edit.quarter_turns),
        f64::from(source.width()),
        f64::from(source.height()),
    );
    // A turn keeps the order clockwise, so the check works in either frame.
    if !geometry::is_upright_convex(&quad) {
        return Err(anyhow!("crossed corners"));
    }
    let (width, height) = warp::output_size(&quad).ok_or_else(|| anyhow!("page too small"))?;
    let mut out = warp::warp(source, &quad, width, height).ok_or_else(|| anyhow!("page too small"))?;
    if edit.grayscale {
        warp::grayscale(&mut out);
    }
    Ok(out)
}

/// The finished page: corrected, then signed (the signature keeps its colour on a grey page).
pub fn render(source: &RgbImage, edit: &Edit, signature: Option<(&RgbaImage, &signature::Placement)>) -> Result<RgbImage> {
    let mut out = page(source, edit)?;
    if let Some((image, placement)) = signature {
        signature::overlay(&mut out, image, placement);
    }
    Ok(out)
}

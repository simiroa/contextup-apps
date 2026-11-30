//! Document Scanner's image work: the shared correction plus its signature.

pub mod signature;

use anyhow::Result;
use image::{RgbImage, RgbaImage};

pub use doc_imaging::{detect, geometry, load, page, warp, Edit};

/// The finished page: corrected, then signed (the signature keeps its colour on a grey page).
pub fn render(source: &RgbImage, edit: &Edit, signature: Option<(&RgbaImage, &signature::Placement)>) -> Result<RgbImage> {
    let mut out = page(source, edit)?;
    if let Some((image, placement)) = signature {
        signature::overlay(&mut out, image, placement);
    }
    Ok(out)
}

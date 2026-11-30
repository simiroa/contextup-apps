//! Plain image files (and flat PSDs) as upright sRGB RGBA.

use std::path::Path;

use image::{DynamicImage, ImageDecoder, ImageReader, Limits, RgbaImage};

use crate::color::ToSrgb;
use crate::error::{Error, Result};

/// Decode the first frame, turn it upright (EXIF) and convert an embedded profile to sRGB.
pub fn load(path: &Path) -> Result<RgbaImage> {
    let reader = ImageReader::open(path).map_err(Error::read)?.with_guessed_format().map_err(Error::read)?;
    let mut decoder = reader.into_decoder().map_err(Error::read)?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(2 << 30);
    decoder.set_limits(limits).map_err(Error::read)?;
    let orientation = decoder.orientation().map_err(Error::read)?;
    let icc = decoder.icc_profile().map_err(Error::read)?;
    // A gray image with a gray profile keeps its values; only RGB profiles are converted.
    let convert = decoder.color_type().has_color();
    let mut image = DynamicImage::from_decoder(decoder).map_err(Error::read)?;
    image.apply_orientation(orientation);
    let mut rgba = image.into_rgba8();
    if convert {
        ToSrgb::from_icc(icc.as_deref()).apply_rgba(&mut rgba);
    }
    Ok(rgba)
}

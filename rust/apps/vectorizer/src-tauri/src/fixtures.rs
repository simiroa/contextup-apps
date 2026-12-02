//! Synthetic PSDs written with ag-psd's own writer, and SVG rendering, for the tests.

use ag_psd::psd::{
    BezierKnot, BezierPath, BlendMode, BooleanOperation, Color, FillRule, Layer, LayerAdditionalInfo, LayerMaskData,
    LayerVectorMask, PixelData, Psd, Rgb, VectorContent, WriteOptions,
};
use image::{Rgba, RgbaImage};
use resvg::{tiny_skia, usvg};

use crate::psd::Rect;

pub const RED: [u8; 4] = [200, 30, 30, 255];
pub const BLUE: [u8; 4] = [30, 60, 200, 255];
pub const GREEN: [u8; 4] = [20, 160, 60, 255];

pub fn rect(left: i32, top: i32, right: i32, bottom: i32) -> Rect {
    Rect { left, top, right, bottom }
}

fn pixels(image: &RgbaImage) -> PixelData {
    PixelData { width: image.width(), height: image.height(), data: image.as_raw().clone() }
}

/// A layer of `color` filling `area`.
pub fn solid(name: &str, area: Rect, color: [u8; 4]) -> Layer {
    layer(name, area, &RgbaImage::from_pixel(area.width(), area.height(), Rgba(color)))
}

pub fn layer(name: &str, area: Rect, image: &RgbaImage) -> Layer {
    Layer {
        additional_info: LayerAdditionalInfo { name: Some(name.into()), ..Default::default() },
        left: Some(area.left.into()),
        top: Some(area.top.into()),
        right: Some(area.right.into()),
        bottom: Some(area.bottom.into()),
        blend_mode: Some(BlendMode::Normal),
        opacity: Some(1.0),
        image_data: Some(pixels(image)),
        ..Default::default()
    }
}

pub fn group(name: &str, children: Vec<Layer>) -> Layer {
    Layer {
        additional_info: LayerAdditionalInfo { name: Some(name.into()), ..Default::default() },
        blend_mode: Some(BlendMode::PassThrough),
        opacity: Some(1.0),
        children: Some(children),
        ..Default::default()
    }
}

pub fn hidden(mut layer: Layer) -> Layer {
    layer.hidden = Some(true);
    layer
}

pub fn clipped(mut layer: Layer) -> Layer {
    layer.clipping = Some(true);
    layer
}

/// A gray mask over `area`; `outside` is the value elsewhere.
pub fn masked(mut layer: Layer, area: Rect, outside: u8, value: impl Fn(u32, u32) -> u8) -> Layer {
    let gray = RgbaImage::from_fn(area.width(), area.height(), |x, y| {
        let v = value(x, y);
        Rgba([v, v, v, 255])
    });
    layer.additional_info.mask = Some(LayerMaskData {
        left: Some(area.left.into()),
        top: Some(area.top.into()),
        right: Some(area.right.into()),
        bottom: Some(area.bottom.into()),
        default_color: Some(outside.into()),
        image_data: Some(pixels(&gray)),
        ..Default::default()
    });
    layer
}

/// Knots of a closed polygon (control points on the anchors), in canvas pixels.
pub fn polygon(points: &[(f64, f64)], width: u32, height: u32, operation: Option<BooleanOperation>) -> BezierPath {
    let knots = points
        .iter()
        .map(|&(x, y)| {
            let (x, y) = (x / f64::from(width), y / f64::from(height));
            BezierKnot { linked: false, points: vec![x, y, x, y, x, y] }
        })
        .collect();
    BezierPath { open: false, operation, knots, fill_rule: FillRule::EvenOdd }
}

/// A circle as four cubic knots, in canvas pixels.
pub fn circle(cx: f64, cy: f64, r: f64, width: u32, height: u32) -> BezierPath {
    let k = r * 0.552_284_749_8;
    let (w, h) = (f64::from(width), f64::from(height));
    // (anchor, in control, out control), going clockwise from the top.
    let knots = [
        ((cx, cy - r), (cx - k, cy - r), (cx + k, cy - r)),
        ((cx + r, cy), (cx + r, cy - k), (cx + r, cy + k)),
        ((cx, cy + r), (cx + k, cy + r), (cx - k, cy + r)),
        ((cx - r, cy), (cx - r, cy + k), (cx - r, cy - k)),
    ]
    .iter()
    .map(|&((ax, ay), (ix, iy), (ox, oy))| BezierKnot { linked: true, points: vec![ix / w, iy / h, ax / w, ay / h, ox / w, oy / h] })
    .collect();
    BezierPath { open: false, operation: Some(BooleanOperation::Combine), knots, fill_rule: FillRule::EvenOdd }
}

/// A shape layer: solid fill, vector mask and the matching pixels, as Photoshop stores it.
pub fn shape(name: &str, area: Rect, image: &RgbaImage, color: [u8; 3], paths: Vec<BezierPath>) -> Layer {
    let mut layer = layer(name, area, image);
    layer.additional_info.vector_mask = Some(LayerVectorMask {
        invert: Some(false),
        not_link: Some(false),
        disable: Some(false),
        fill_starts_with_all_pixels: None,
        clipboard: None,
        paths,
    });
    layer.additional_info.vector_fill = Some(VectorContent::Color(Color::Rgb(Rgb {
        r: color[0].into(),
        g: color[1].into(),
        b: color[2].into(),
    })));
    layer
}

/// Encode; `layers` are bottom-most first.
pub fn psd(width: u32, height: u32, layers: Vec<Layer>) -> Vec<u8> {
    encode(width, height, layers, 8, false)
}

pub fn encode(width: u32, height: u32, layers: Vec<Layer>, depth: u8, psb: bool) -> Vec<u8> {
    let document = Psd {
        width: width.into(),
        height: height.into(),
        bits_per_channel: Some(depth.into()),
        children: Some(layers),
        ..Default::default()
    };
    ag_psd::write_psd(&document, &WriteOptions { psb: Some(psb), ..Default::default() })
}

/// Add an ICC profile as image resource 1039.
pub fn with_icc(psd: &[u8], icc: &[u8]) -> Vec<u8> {
    let word = |at: usize| u32::from_be_bytes(psd[at..at + 4].try_into().unwrap()) as usize;
    let resources = 26 + 4 + word(26);
    let length = word(resources);
    let mut block = b"8BIM".to_vec();
    block.extend_from_slice(&1039u16.to_be_bytes());
    block.extend_from_slice(&[0, 0]);
    block.extend_from_slice(&(icc.len() as u32).to_be_bytes());
    block.extend_from_slice(icc);
    if icc.len() % 2 == 1 {
        block.push(0);
    }
    let mut out = psd[..resources].to_vec();
    out.extend_from_slice(&((length + block.len()) as u32).to_be_bytes());
    out.extend_from_slice(&psd[resources + 4..resources + 4 + length]);
    out.extend_from_slice(&block);
    out.extend_from_slice(&psd[resources + 4 + length..]);
    out
}

/// Render an SVG document to straight RGBA.
pub fn render(svg: &str) -> RgbaImage {
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).expect("valid SVG");
    let size = tree.size().to_int_size();
    let mut pixmap = tiny_skia::Pixmap::new(size.width(), size.height()).unwrap();
    resvg::render(&tree, tiny_skia::Transform::default(), &mut pixmap.as_mut());
    RgbaImage::from_fn(size.width(), size.height(), |x, y| {
        let c = pixmap.pixel(x, y).unwrap().demultiply();
        Rgba([c.red(), c.green(), c.blue(), c.alpha()])
    })
}

/// Share of pixels whose coverage differs (one covered, the other not).
pub fn coverage_mismatch(a: &RgbaImage, b: &RgbaImage) -> f64 {
    assert_eq!(a.dimensions(), b.dimensions());
    let differ = a.pixels().zip(b.pixels()).filter(|(a, b)| (a.0[3] >= 128) != (b.0[3] >= 128)).count();
    differ as f64 / (a.width() * a.height()) as f64
}

/// Mean colour difference (0..255) where both are covered.
pub fn colour_difference(a: &RgbaImage, b: &RgbaImage) -> f64 {
    let (mut sum, mut count) = (0u64, 0u64);
    for (a, b) in a.pixels().zip(b.pixels()) {
        if a.0[3] >= 128 && b.0[3] >= 128 {
            sum += (0..3).map(|i| u64::from(a.0[i].abs_diff(b.0[i]))).sum::<u64>();
            count += 3;
        }
    }
    sum as f64 / count.max(1) as f64
}

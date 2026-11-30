//! Shape layers that are a solid fill of one path can be written as that path itself, so no
//! tracing is needed and the curves stay exactly as drawn. Anything this cannot express (strokes,
//! gradients, combined paths, extra masks, clipping) is traced from the layer's pixels instead.

use std::fmt::Write;

use ag_psd::psd::{BezierPath, BooleanOperation, Color, VectorContent};

use crate::psd::{Document, Kind, Node};
use crate::trace::Path;

fn number(value: f64) -> f64 {
    let rounded = (value * 1000.0).round() / 1000.0;
    if rounded == 0.0 {
        0.0
    } else {
        rounded
    }
}

/// The path data of one subpath, in pixels relative to (`left`, `top`). Knot points are fractions
/// of the canvas: [in control, anchor, out control], each as x, y.
fn subpath(out: &mut String, path: &BezierPath, width: f64, height: f64, left: f64, top: f64) -> Option<()> {
    if path.knots.len() < 2 || path.knots.iter().any(|k| k.points.len() < 6) {
        return None;
    }
    let point = |p: &[f64], at: usize| (number(p[at] * width - left), number(p[at + 1] * height - top));
    let (x, y) = point(&path.knots[0].points, 2);
    let _ = write!(out, "M{x} {y} ");
    let count = path.knots.len();
    // A fill closes open paths too, so the closing segment is always drawn.
    for i in 1..=count {
        let from = &path.knots[(i - 1) % count].points;
        let to = &path.knots[i % count].points;
        let ((ax, ay), (bx, by), (x, y)) = (point(from, 4), point(to, 0), point(to, 2));
        let _ = write!(out, "C{ax} {ay} {bx} {by} {x} {y} ");
    }
    out.push_str("Z ");
    Some(())
}

fn solid_color(content: &VectorContent) -> Option<[u8; 3]> {
    let VectorContent::Color(color) = content else { return None };
    let channel = |v: f64| v.round().clamp(0.0, 255.0) as u8;
    match color {
        Color::Rgb(c) => Some([channel(c.r), channel(c.g), channel(c.b)]),
        Color::Rgba(c) => Some([channel(c.r), channel(c.g), channel(c.b)]),
        _ => None,
    }
}

/// The layer as vector paths relative to its top-left corner, or `None` when it has to be traced.
pub fn direct(doc: &Document, node: &Node) -> Option<Vec<Path>> {
    if node.kind != Kind::Shape || node.clipping || doc.has_group_mask(node.id) {
        return None;
    }
    let info = &node.layer.additional_info;
    // A mask drawn by hand cuts into the shape.
    if let Some(mask) = &info.mask {
        let from_vector = mask.from_vector_data == Some(true) && info.real_mask.is_none();
        if mask.disabled != Some(true) && !from_vector {
            return None;
        }
    }
    let vector = info.vector_mask.as_ref()?;
    if vector.disable == Some(true) || vector.invert == Some(true) || vector.fill_starts_with_all_pixels == Some(true) {
        return None;
    }
    if let Some(stroke) = &info.vector_stroke {
        if stroke.stroke_enabled == Some(true) || stroke.fill_enabled == Some(false) {
            return None;
        }
    }
    let color = doc.icc.apply_rgb(solid_color(info.vector_fill.as_ref()?)?);
    let representable = vector.paths.iter().enumerate().all(|(i, p)| match p.operation {
        Some(BooleanOperation::Exclude) => true,
        None | Some(BooleanOperation::Combine) => i == 0,
        _ => false,
    });
    if vector.paths.is_empty() || !representable {
        return None;
    }
    let mut d = String::new();
    for path in &vector.paths {
        subpath(&mut d, path, f64::from(doc.width), f64::from(doc.height), f64::from(node.rect.left), f64::from(node.rect.top))?;
    }
    Some(vec![Path { d, fill: color, x: 0.0, y: 0.0, even_odd: true }])
}

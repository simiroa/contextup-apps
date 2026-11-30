//! SVG documents: one picture, one layer, or a whole layer tree as nested `<g>`.

use std::fmt::Write;

use crate::trace::Path;

pub struct Element {
    pub id: String,
    pub name: String,
    /// 1.0 is fully opaque.
    pub opacity: f32,
    /// A CSS `mix-blend-mode` value.
    pub blend: Option<&'static str>,
    /// Further `data-…` attributes (rigging anchors).
    pub data: Vec<(&'static str, String)>,
    pub body: Body,
}

pub enum Body {
    Group(Vec<Element>),
    /// Paths relative to the layer's top-left corner at (`x`, `y`); `scale` maps their units to
    /// canvas pixels (1.0 except in the preview, which traces smaller copies).
    Layer { x: i32, y: i32, scale: (f64, f64), paths: Vec<Path> },
}

/// Text made safe for an XML attribute: layer names may hold quotes, `&` or control characters.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' | '\r' => out.push(' '),
            c if c < ' ' || matches!(c, '\u{FFFE}' | '\u{FFFF}') => {}
            c => out.push(c),
        }
    }
    out
}

/// A unique XML id that still shows the layer's name (`l003_Left_Arm`).
pub fn element_id(prefix: char, index: usize, name: &str) -> String {
    let safe: String = name.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '.' { c } else { '_' }).take(60).collect();
    format!("{prefix}{index:03}_{safe}")
}

pub fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

fn path_markup(out: &mut String, indent: &str, path: &Path) {
    let rule = if path.even_odd { " fill-rule=\"evenodd\"" } else { "" };
    let _ = writeln!(
        out,
        "{indent}<path d=\"{}\" fill=\"{}\"{rule} transform=\"translate({},{})\"/>",
        path.d,
        hex(path.fill),
        path.x,
        path.y
    );
}

fn open(width: u32, height: u32) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg version=\"1.1\" xmlns=\"http://www.w3.org/2000/svg\" \
         width=\"{width}\" height=\"{height}\" viewBox=\"0 0 {width} {height}\">\n"
    )
}

/// A document holding bare paths: a traced picture or a single layer at its own size.
pub fn plain(width: u32, height: u32, opacity: f32, paths: &[Path]) -> String {
    let mut out = open(width, height);
    let dim = opacity < 1.0;
    if dim {
        let _ = writeln!(out, "<g opacity=\"{}\">", round(opacity));
    }
    for path in paths {
        path_markup(&mut out, "", path);
    }
    if dim {
        out.push_str("</g>\n");
    }
    out.push_str("</svg>\n");
    out
}

fn round(opacity: f32) -> f64 {
    (f64::from(opacity) * 1000.0).round() / 1000.0
}

fn element(out: &mut String, depth: usize, node: &Element, origin: (i32, i32)) {
    let indent = "  ".repeat(depth);
    let _ = write!(out, "{indent}<g id=\"{}\" data-name=\"{}\"", escape(&node.id), escape(&node.name));
    for (key, value) in &node.data {
        let _ = write!(out, " data-{key}=\"{}\"", escape(value));
    }
    if node.opacity < 1.0 {
        let _ = write!(out, " opacity=\"{}\"", round(node.opacity));
    }
    if let Some(blend) = node.blend {
        let _ = write!(out, " style=\"mix-blend-mode:{blend}\"");
    }
    match &node.body {
        Body::Group(children) => {
            out.push_str(">\n");
            for child in children {
                element(out, depth + 1, child, origin);
            }
        }
        Body::Layer { x, y, scale, paths } => {
            let (dx, dy) = (x - origin.0, y - origin.1);
            let mut transform = Vec::new();
            if (dx, dy) != (0, 0) {
                transform.push(format!("translate({dx},{dy})"));
            }
            if *scale != (1.0, 1.0) {
                transform.push(format!("scale({},{})", scale.0, scale.1));
            }
            if !transform.is_empty() {
                let _ = write!(out, " transform=\"{}\"", transform.join(" "));
            }
            out.push_str(">\n");
            for path in paths {
                path_markup(out, &format!("{indent}  "), path);
            }
        }
    }
    let _ = writeln!(out, "{indent}</g>");
}

/// The combined document: `children` bottom-most first, layers placed on the canvas.
pub fn tree(width: u32, height: u32, children: &[Element]) -> String {
    let mut out = open(width, height);
    for child in children {
        element(&mut out, 1, child, (0, 0));
    }
    out.push_str("</svg>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_with_markup_stay_well_formed() {
        let node = Element {
            id: element_id('l', 3, "a \"b\" <c> & d\u{1}"),
            name: "a \"b\" <c> & d\u{1}--".into(),
            opacity: 0.5,
            blend: Some("multiply"),
            data: vec![("duik", "L \"Arm\"".into())],
            body: Body::Layer { x: 4, y: 5, scale: (1.0, 1.0), paths: vec![Path { d: "M0 0 L1 0 L1 1 Z ".into(), fill: [255, 0, 16], x: 0.0, y: 0.0, even_odd: true }] },
        };
        let group = Element { id: "g001_G".into(), name: "G".into(), opacity: 1.0, blend: None, data: vec![], body: Body::Group(vec![node]) };
        let svg = tree(10, 10, &[group]);
        let parsed = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()).expect("valid SVG");
        assert_eq!(parsed.size().width(), 10.0);
        assert!(svg.contains("id=\"l003_a__b___c____d_\""), "{svg}");
        assert!(svg.contains("data-name=\"a &quot;b&quot; &lt;c&gt; &amp; d--\""));
        assert!(svg.contains("fill=\"#FF0010\" fill-rule=\"evenodd\""));
        assert!(svg.contains("opacity=\"0.5\" style=\"mix-blend-mode:multiply\" transform=\"translate(4,5)\""));
    }
}

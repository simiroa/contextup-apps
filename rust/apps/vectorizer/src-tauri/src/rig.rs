//! The After Effects option: guess each layer's anchor point from its name and write an
//! ExtendScript that builds native shape layers from the traced paths.

use anyhow::{bail, Result};
use serde::Serialize;

use crate::psd::Rect;
use crate::svg;
use crate::trace::Path;

/// Body part keyword, where its joint sits in the layer's box, and its Duik name.
type Part = (&'static str, (f64, f64), Option<&'static str>);

const PARTS: &[Part] = &[
    ("head", (0.5, 0.8), Some("Head")),
    ("face", (0.5, 0.8), None),
    ("hair", (0.5, 0.9), None),
    ("eye", (0.5, 0.5), None),
    ("ear", (0.5, 0.5), None),
    ("nose", (0.5, 0.5), None),
    ("mouth", (0.5, 0.5), None),
    ("neck", (0.5, 0.5), Some("Neck")),
    ("body", (0.5, 0.3), Some("Body")),
    ("torso", (0.5, 0.3), Some("Spine")),
    ("chest", (0.5, 0.5), None),
    ("shoulder", (0.5, 0.5), Some("Shoulder")),
    ("arm", (0.5, 0.1), None),
    ("upper_arm", (0.5, 0.1), Some("Arm")),
    ("upperarm", (0.5, 0.1), Some("Arm")),
    ("forearm", (0.5, 0.1), Some("Forearm")),
    ("lower_arm", (0.5, 0.1), Some("Forearm")),
    ("lowerarm", (0.5, 0.1), Some("Forearm")),
    ("elbow", (0.5, 0.5), None),
    ("hand", (0.5, 0.1), Some("Hand")),
    ("wrist", (0.5, 0.5), None),
    ("finger", (0.5, 0.1), None),
    ("thumb", (0.5, 0.1), None),
    ("leg", (0.5, 0.1), None),
    ("upper_leg", (0.5, 0.1), Some("Thigh")),
    ("upperleg", (0.5, 0.1), Some("Thigh")),
    ("thigh", (0.5, 0.1), Some("Thigh")),
    ("lower_leg", (0.5, 0.1), Some("Calf")),
    ("lowerleg", (0.5, 0.1), Some("Calf")),
    ("calf", (0.5, 0.1), Some("Calf")),
    ("shin", (0.5, 0.1), Some("Calf")),
    ("knee", (0.5, 0.5), None),
    ("foot", (0.5, 0.1), Some("Foot")),
    ("ankle", (0.5, 0.5), None),
    ("toe", (0.5, 0.1), Some("Toes")),
    ("tail", (0.5, 0.1), None),
    ("wing", (0.2, 0.2), None),
    ("accessory", (0.5, 0.5), None),
    ("prop", (0.5, 0.5), None),
];

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Anchor {
    pub x: f64,
    pub y: f64,
    /// Duik Angela name ("L Forearm"), when the part has one.
    pub duik: Option<String>,
}

/// The longest keyword in the name, so "forearm" is not read as "arm" or "ear".
fn part(name: &str) -> Option<&'static Part> {
    let normalized = name.to_lowercase().replace([' ', '-'], "_");
    PARTS.iter().rev().filter(|(keyword, ..)| normalized.contains(keyword)).max_by_key(|(keyword, ..)| keyword.len())
}

/// "L"/"R" as its own word ("arm_L", "L arm", "armL"), or "left"/"right" anywhere. A name that
/// merely ends in the letter ("tail", "hair") has no side.
fn side(name: &str) -> Option<char> {
    let lower = name.to_lowercase();
    let words: Vec<&str> = lower.split(['_', '-', ' ', '.']).collect();
    let chars: Vec<char> = name.chars().collect();
    let camel = |letter: char| {
        let suffix = chars.len() >= 2 && chars[chars.len() - 1] == letter && chars[chars.len() - 2].is_lowercase();
        let prefix = chars.len() >= 3 && chars[0] == letter && chars[1].is_uppercase() && chars[2].is_lowercase();
        suffix || prefix
    };
    if words.contains(&"l") || lower.contains("left") || camel('L') {
        Some('L')
    } else if words.contains(&"r") || lower.contains("right") || camel('R') {
        Some('R')
    } else {
        None
    }
}

/// Where the layer should pivot, in canvas pixels. Unknown names pivot at their centre.
pub fn anchor(name: &str, rect: Rect) -> Anchor {
    let found = part(name);
    let (rx, ry) = found.map_or((0.5, 0.5), |(_, ratio, _)| *ratio);
    let duik = found.and_then(|(_, _, duik)| *duik).map(|base| match side(name) {
        Some(side) => format!("{side} {base}"),
        None => base.to_string(),
    });
    Anchor {
        x: f64::from(rect.left) + f64::from(rect.width()) * rx,
        y: f64::from(rect.top) + f64::from(rect.height()) * ry,
        duik,
    }
}

/// One After Effects shape path.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct AePath {
    pub vertices: Vec<[f64; 2]>,
    #[serde(rename = "inTangents")]
    pub in_tangents: Vec<[f64; 2]>,
    #[serde(rename = "outTangents")]
    pub out_tangents: Vec<[f64; 2]>,
    pub closed: bool,
}

impl AePath {
    fn push(&mut self, vertex: [f64; 2], in_tangent: [f64; 2]) {
        self.vertices.push(vertex);
        self.in_tangents.push(in_tangent);
        self.out_tangents.push([0.0, 0.0]);
    }
}

/// Parse the path data this app writes (absolute M, L, C, Z), moved by (`dx`, `dy`).
pub fn ae_paths(d: &str, dx: f64, dy: f64) -> Result<Vec<AePath>> {
    let mut tokens = Vec::new();
    let mut number = String::new();
    for c in d.chars().chain([' ']) {
        let part_of_number = c.is_ascii_digit() || c == '.' || c == 'e' || (c == '-' && (number.is_empty() || number.ends_with('e')));
        if part_of_number {
            number.push(c);
            continue;
        }
        if !number.is_empty() {
            tokens.push(Ok(number.parse::<f64>()?));
            number.clear();
        }
        match c {
            'M' | 'L' | 'C' | 'Z' => tokens.push(Err(c)),
            '-' => number.push(c),
            ' ' | ',' => {}
            other => bail!("unexpected '{other}' in path data"),
        }
    }

    let mut paths: Vec<AePath> = Vec::new();
    let mut command = ' ';
    let mut values = Vec::new();
    for token in tokens {
        match token {
            Err('Z') => {
                if let Some(path) = paths.last_mut() {
                    path.closed = true;
                }
                command = ' ';
            }
            Err(letter) => command = letter,
            Ok(value) => {
                values.push(value);
                let needed = if command == 'C' { 6 } else { 2 };
                if values.len() < needed {
                    continue;
                }
                let at = |i: usize| [values[i] + dx, values[i + 1] + dy];
                match command {
                    'M' => {
                        let mut path = AePath::default();
                        path.push(at(0), [0.0, 0.0]);
                        paths.push(path);
                        command = 'L';
                    }
                    'L' | 'C' => {
                        let Some(path) = paths.last_mut() else { bail!("path data does not start with M") };
                        if command == 'L' {
                            path.push(at(0), [0.0, 0.0]);
                        } else {
                            let (first, second, end) = (at(0), at(2), at(4));
                            let previous = *path.vertices.last().expect("a subpath has its start");
                            *path.out_tangents.last_mut().expect("same length") = [first[0] - previous[0], first[1] - previous[1]];
                            path.push(end, [second[0] - end[0], second[1] - end[1]]);
                        }
                    }
                    _ => bail!("numbers without a command in path data"),
                }
                values.clear();
            }
        }
    }
    // A lone point draws nothing.
    paths.retain(|p| p.vertices.len() > 1);
    // A curve back to the start leaves the same point twice; AE closes the path itself.
    for path in &mut paths {
        let n = path.vertices.len();
        if path.closed && n > 1 {
            let (first, last) = (path.vertices[0], path.vertices[n - 1]);
            if (first[0] - last[0]).abs() < 1e-6 && (first[1] - last[1]).abs() < 1e-6 {
                path.in_tangents[0] = path.in_tangents[n - 1];
                path.vertices.pop();
                path.in_tangents.pop();
                path.out_tangents.pop();
            }
        }
    }
    Ok(paths)
}

#[derive(Serialize)]
struct Group {
    fill: String,
    even_odd: bool,
    paths: Vec<AePath>,
}

#[derive(Serialize)]
struct JsxLayer {
    name: String,
    anchor: [f64; 2],
    position: [f64; 2],
    opacity: f64,
    shapes: Vec<Group>,
}

/// A layer to rebuild in After Effects; `paths` are relative to the layer's top-left corner.
pub struct RigLayer {
    pub name: String,
    pub rect: Rect,
    pub anchor: Anchor,
    pub opacity: f32,
    pub paths: Vec<Path>,
}

pub struct Messages {
    pub done: &'static str,
    pub failed: &'static str,
}

/// JSON that ExtendScript (ES3) reads the same whatever code page it assumes: non-ASCII escaped.
fn ascii_json<T: Serialize>(value: &T) -> Result<String> {
    let json = serde_json::to_string(value)?;
    let mut out = String::with_capacity(json.len());
    for c in json.chars() {
        if c.is_ascii() {
            out.push(c);
        } else {
            let mut units = [0u16; 2];
            for unit in c.encode_utf16(&mut units) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    Ok(out)
}

/// The import script. `layers` are bottom-most first, so each new layer lands on top.
pub fn jsx(comp_name: &str, width: u32, height: u32, layers: &[RigLayer], messages: &Messages) -> Result<String> {
    let mut out = Vec::new();
    for layer in layers {
        let mut shapes = Vec::new();
        for path in &layer.paths {
            let paths = ae_paths(&path.d, path.x, path.y)?;
            if !paths.is_empty() {
                shapes.push(Group { fill: svg::hex(path.fill), even_odd: path.even_odd, paths });
            }
        }
        if shapes.is_empty() {
            continue;
        }
        out.push(JsxLayer {
            name: layer.name.clone(),
            anchor: [layer.anchor.x - f64::from(layer.rect.left), layer.anchor.y - f64::from(layer.rect.top)],
            position: [layer.anchor.x, layer.anchor.y],
            opacity: (f64::from(layer.opacity) * 1000.0).round() / 10.0,
            shapes,
        });
    }
    let template = r#"// Vectorizer - After Effects shape layer import
// Run from After Effects: File > Scripts > Run Script File.
(function () {
    var data = __DATA__;
    var compName = __NAME__;
    var messages = __MESSAGES__;

    function color(hex) {
        return [
            parseInt(hex.substring(1, 3), 16) / 255,
            parseInt(hex.substring(3, 5), 16) / 255,
            parseInt(hex.substring(5, 7), 16) / 255
        ];
    }

    app.beginUndoGroup("Vectorizer import");
    try {
        var comp = app.project.items.addComp(compName, __WIDTH__, __HEIGHT__, 1, 10, 24);
        // Bottom layer first: every new layer is added on top.
        for (var i = 0; i < data.length; i++) {
            var item = data[i];
            var layer = comp.layers.addShape();
            layer.name = item.name;
            var transform = layer.property("ADBE Transform Group");
            transform.property("ADBE Anchor Point").setValue(item.anchor);
            transform.property("ADBE Position").setValue(item.position);
            transform.property("ADBE Opacity").setValue(item.opacity);
            var contents = layer.property("ADBE Root Vectors Group");
            // The last path is drawn on top, and a group added first stays on top.
            for (var j = item.shapes.length - 1; j >= 0; j--) {
                var shape = item.shapes[j];
                var group = contents.addProperty("ADBE Vector Group");
                group.name = "Path " + (j + 1);
                var inside = group.property("ADBE Vectors Group");
                for (var k = 0; k < shape.paths.length; k++) {
                    var source = shape.paths[k];
                    var outline = new Shape();
                    outline.vertices = source.vertices;
                    outline.inTangents = source.inTangents;
                    outline.outTangents = source.outTangents;
                    outline.closed = source.closed;
                    inside.addProperty("ADBE Vector Shape - Group").property("ADBE Vector Shape").setValue(outline);
                }
                var fill = inside.addProperty("ADBE Vector Graphic - Fill");
                fill.property("ADBE Vector Fill Color").setValue(color(shape.fill));
                if (shape.even_odd) {
                    fill.property("ADBE Vector Fill Rule").setValue(2);
                }
            }
        }
        comp.openInViewer();
        alert(messages.done + data.length);
    } catch (e) {
        alert(messages.failed + e.toString() + " (line " + e.line + ")");
    }
    app.endUndoGroup();
}());
"#;
    let messages = ascii_json(&serde_json::json!({ "done": messages.done, "failed": messages.failed }))?;
    // AE comps are limited to 4..30000 pixels a side. The data goes in last: layer names must not
    // be mistaken for placeholders.
    Ok(template
        .replace("__WIDTH__", &width.clamp(4, 30000).to_string())
        .replace("__HEIGHT__", &height.clamp(4, 30000).to_string())
        .replace("__MESSAGES__", &messages)
        .replace("__NAME__", &ascii_json(&comp_name)?)
        .replacen("__DATA__", &ascii_json(&out)?, 1))
}

//! The side-by-side preview: trace smaller copies, show the result at the original size.
//!
//! The open file and the per-layer work are cached, so changing a slider or a checkbox only
//! redoes what changed. A newer request, or a switch to another file, stops older work at once.

use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::SystemTime;

use base64::Engine as _;
use image::{imageops, RgbaImage};
use serde::{Deserialize, Serialize};

use crate::error::{Code, Error, Result};
use crate::export::{self, Options, Traced};
use crate::psd::{self, Document, Node, Rect};
use crate::trace::{self, TraceSettings};
use crate::{key, picture, rig, svg};

/// Longest side of the copies that are traced and shown as the original.
pub const PROXY_SIDE: u32 = 1000;

/// Shrink without letting the colour of transparent pixels bleed into the edges.
fn resize(image: &RgbaImage, width: u32, height: u32) -> RgbaImage {
    if image.dimensions() == (width, height) {
        return image.clone();
    }
    let mut premultiplied = image.clone();
    for p in premultiplied.pixels_mut() {
        let a = u32::from(p.0[3]);
        for c in &mut p.0[..3] {
            *c = ((u32::from(*c) * a + 127) / 255) as u8;
        }
    }
    let mut out = imageops::resize(&premultiplied, width, height, imageops::FilterType::Triangle);
    for p in out.pixels_mut() {
        let a = u32::from(p.0[3]);
        for c in &mut p.0[..3] {
            if let Some(value) = (u32::from(*c) * 255 + a / 2).checked_div(a) {
                *c = value.min(255) as u8;
            }
        }
    }
    out
}

fn scaled_side(side: u32, scale: f64) -> u32 {
    ((f64::from(side) * scale).round() as u32).max(1)
}

fn proxy_scale(width: u32, height: u32) -> f64 {
    (f64::from(PROXY_SIDE) / f64::from(width.max(height).max(1))).min(1.0)
}

fn data_url(image: &RgbaImage) -> Result<String> {
    let mut png = Vec::new();
    image.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png).map_err(Error::write)?;
    Ok(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png)))
}

struct Layer {
    /// The layer on the proxy canvas.
    image: RgbaImage,
    rect: Rect,
    traced: Option<(TraceSettings, Vec<trace::Path>, (f64, f64))>,
}

enum Source {
    Picture { proxy: RgbaImage, width: u32, height: u32 },
    Layered { doc: Box<Document>, layers: HashMap<usize, Option<Layer>> },
}

struct Cache {
    path: PathBuf,
    stamp: (Option<SystemTime>, u64),
    source: Source,
}

fn stamp(path: &Path) -> (Option<SystemTime>, u64) {
    std::fs::metadata(path).map_or((None, 0), |m| (m.modified().ok(), m.len()))
}

fn load(path: &Path) -> Result<Source> {
    let picture = |image: RgbaImage| {
        let (width, height) = image.dimensions();
        let scale = proxy_scale(width, height);
        let proxy = resize(&image, scaled_side(width, scale), scaled_side(height, scale));
        Source::Picture { proxy, width, height }
    };
    if !export::is_psd(path) {
        return Ok(picture(picture::load(path)?));
    }
    let mut doc = psd::open(path)?;
    Ok(match doc.flat.take() {
        Some(flat) => picture(flat),
        None => Source::Layered { doc: Box::new(doc), layers: HashMap::new() },
    })
}

#[derive(Debug, Serialize)]
pub struct TreeNode {
    pub id: usize,
    pub name: String,
    pub kind: psd::Kind,
    pub visible: bool,
    pub clipping: bool,
    /// Has something to export (for a group: something inside it has).
    pub enabled: bool,
    /// Top-most first, as Photoshop's layer panel lists them.
    pub children: Vec<TreeNode>,
}

#[derive(Debug, Serialize)]
pub struct Tree {
    pub width: u32,
    pub height: u32,
    /// A picture, or a PSD without layers: nothing to choose.
    pub flat: bool,
    pub nodes: Vec<TreeNode>,
    pub selected: Vec<usize>,
}

fn tree_nodes(nodes: &[Node]) -> Vec<TreeNode> {
    nodes
        .iter()
        .rev()
        .map(|node| {
            let children = tree_nodes(&node.children);
            TreeNode {
                id: node.id,
                name: node.name.clone(),
                kind: node.kind,
                visible: node.visible,
                clipping: node.clipping,
                enabled: node.exportable() || children.iter().any(|c| c.enabled),
                children,
            }
        })
        .collect()
}

#[derive(Debug, Clone, Deserialize)]
pub struct Request {
    pub path: PathBuf,
    #[serde(default)]
    pub selected: Option<Vec<usize>>,
    /// Show only this layer or group.
    #[serde(default)]
    pub focus: Option<usize>,
    pub options: Options,
    /// Larger means newer.
    pub generation: u64,
}

/// An estimated rigging anchor.
#[derive(Debug, Serialize)]
pub struct Marker {
    pub x: f64,
    pub y: f64,
    /// The layer's name.
    pub name: String,
    /// Its Duik name, when the layer was recognised.
    pub label: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Response {
    pub generation: u64,
    /// Size of the artwork; the SVG and the markers use these units.
    pub width: u32,
    pub height: u32,
    /// The artwork as a PNG `data:` URL, at most `PROXY_SIDE` on its longer side.
    pub original: String,
    pub svg: String,
    pub paths: usize,
    pub layers: usize,
    pub markers: Vec<Marker>,
    /// "Remove background" was on but the edges have no solid colour.
    pub no_background: bool,
    pub reduced: bool,
}

#[derive(Default)]
pub struct Previewer {
    cache: Mutex<Option<Cache>>,
    latest: AtomicU64,
    /// The file the user looks at now.
    wanted: Mutex<PathBuf>,
}

impl Previewer {
    fn want(&self, path: &Path) {
        *self.wanted.lock().unwrap_or_else(|e| e.into_inner()) = path.to_path_buf();
    }

    /// The open file, reusing the cache when it has not changed.
    fn with<T>(&self, path: &Path, work: impl FnOnce(&mut Source) -> Result<T>) -> Result<T> {
        let mut slot = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        let now = stamp(path);
        let fresh = slot.as_ref().is_some_and(|c| c.path == path && c.stamp == now);
        if !fresh {
            *slot = None;
            *slot = Some(Cache { path: path.to_path_buf(), stamp: now, source: load(path)? });
        }
        work(&mut slot.as_mut().expect("just filled").source)
    }

    pub fn tree(&self, path: &Path) -> Result<Tree> {
        // Before waiting for the cache: a preview of the previous file gives up.
        self.want(path);
        self.with(path, |source| {
            Ok(match source {
                Source::Picture { width, height, .. } => {
                    Tree { width: *width, height: *height, flat: true, nodes: Vec::new(), selected: Vec::new() }
                }
                Source::Layered { doc, .. } => Tree {
                    width: doc.width,
                    height: doc.height,
                    flat: false,
                    nodes: tree_nodes(&doc.nodes),
                    selected: doc.default_selection(),
                },
            })
        })
    }

    pub fn render(&self, request: &Request) -> Result<Response> {
        if self.latest.fetch_max(request.generation, Ordering::SeqCst) <= request.generation {
            self.want(&request.path);
        }
        let stale = || {
            self.latest.load(Ordering::SeqCst) > request.generation
                || *self.wanted.lock().unwrap_or_else(|e| e.into_inner()) != request.path
        };
        let check = || match stale() {
            true => Err(Error::new(Code::Stale)),
            false => Ok(()),
        };
        check()?;
        self.with(&request.path, |source| {
            check()?;
            match source {
                Source::Picture { proxy, width, height } => picture_preview(request, proxy, *width, *height, &stale),
                Source::Layered { doc, layers } => layered_preview(request, doc, layers, &stale),
            }
        })
    }
}

fn picture_preview(request: &Request, proxy: &RgbaImage, width: u32, height: u32, stale: &dyn Fn() -> bool) -> Result<Response> {
    let options = &request.options;
    let scale = f64::from(proxy.width()) / f64::from(width);
    let mut input = proxy.clone();
    let no_background = options.remove_background
        && !export::is_psd(&request.path)
        && key::remove_background(&mut input, options.tolerance).is_none();
    let paths = trace::trace_unless(input, options.trace.scaled(scale), stale)?.ok_or_else(|| Error::new(Code::Stale))?;
    let count = paths.len();
    let element = svg::Element {
        id: "artwork".into(),
        name: "artwork".into(),
        opacity: 1.0,
        blend: None,
        data: Vec::new(),
        body: svg::Body::Layer {
            x: 0,
            y: 0,
            scale: (f64::from(width) / f64::from(proxy.width()), f64::from(height) / f64::from(proxy.height())),
            paths,
        },
    };
    Ok(Response {
        generation: request.generation,
        width,
        height,
        original: data_url(proxy)?,
        svg: svg::tree(width, height, &[element]),
        paths: count,
        layers: 0,
        markers: Vec::new(),
        no_background,
        reduced: scale < 1.0,
    })
}

fn proxy_layer(doc: &Document, id: usize, scale: f64) -> Result<Option<Layer>> {
    let Some(rendered) = doc.render(id)? else { return Ok(None) };
    let r = rendered.rect;
    let (width, height) = (scaled_side(r.width(), scale), scaled_side(r.height(), scale));
    let (left, top) = ((f64::from(r.left) * scale).round() as i32, (f64::from(r.top) * scale).round() as i32);
    Ok(Some(Layer {
        image: resize(&rendered.image, width, height),
        rect: Rect { left, top, right: left + width as i32, bottom: top + height as i32 },
        traced: None,
    }))
}

/// Normal blending of `layer` at `opacity` onto the canvas (the "original" side).
fn paint(canvas: &mut RgbaImage, layer: &Layer, opacity: f32) {
    for (x, y, p) in layer.image.enumerate_pixels() {
        let (cx, cy) = (layer.rect.left + x as i32, layer.rect.top + y as i32);
        if cx < 0 || cy < 0 || cx as u32 >= canvas.width() || cy as u32 >= canvas.height() {
            continue;
        }
        let sa = f32::from(p.0[3]) / 255.0 * opacity;
        if sa <= 0.0 {
            continue;
        }
        let below = canvas.get_pixel_mut(cx as u32, cy as u32);
        let da = f32::from(below.0[3]) / 255.0;
        let out = sa + da * (1.0 - sa);
        for i in 0..3 {
            let mixed = (f32::from(p.0[i]) * sa + f32::from(below.0[i]) * da * (1.0 - sa)) / out;
            below.0[i] = mixed.round() as u8;
        }
        below.0[3] = (out * 255.0).round() as u8;
    }
}

/// The layers to show: the chosen ones, or the focused layer or group.
fn shown(doc: &Document, request: &Request) -> Vec<usize> {
    let mut ids = match request.focus.and_then(|id| doc.node(id)) {
        Some(node) if node.is_group() => {
            let inside = |id: usize| doc.ancestors(id).iter().any(|g| g.id == node.id);
            let chosen = request.selected.clone().unwrap_or_else(|| doc.default_selection());
            chosen.into_iter().filter(|&id| inside(id)).collect()
        }
        Some(node) => vec![node.id],
        None => request.selected.clone().unwrap_or_else(|| doc.default_selection()),
    };
    ids.sort_unstable();
    ids.dedup();
    ids.retain(|&id| doc.node(id).is_some_and(Node::exportable));
    ids
}

fn layered_preview(
    request: &Request,
    doc: &Document,
    cache: &mut HashMap<usize, Option<Layer>>,
    stale: &dyn Fn() -> bool,
) -> Result<Response> {
    let check = || match stale() {
        true => Err(Error::new(Code::Stale)),
        false => Ok(()),
    };
    let settings = request.options.trace;
    let scale = proxy_scale(doc.width, doc.height);
    let mut canvas = RgbaImage::new(scaled_side(doc.width, scale), scaled_side(doc.height, scale));
    let mut traced = HashMap::new();
    let mut markers = Vec::new();
    let mut count = 0;
    let ids = shown(doc, request);
    for &id in &ids {
        check()?;
        let Some(node) = doc.node(id) else { continue };
        let slot = match cache.entry(id) {
            Entry::Occupied(slot) => slot.into_mut(),
            Entry::Vacant(slot) => slot.insert(proxy_layer(doc, id, scale)?),
        };
        let Some(layer) = slot.as_mut() else { continue };
        let around: f32 = doc.ancestors(id).iter().map(|g| g.opacity * g.fill_opacity).product();
        paint(&mut canvas, layer, export::layer_opacity(doc, node) * around);

        if layer.traced.as_ref().is_none_or(|(used, ..)| *used != settings) {
            // A plain shape is shown as the path that will be written; everything else is
            // traced from the small copy.
            let direct = export::shape_paths(doc, node, &settings);
            let (paths, factor) = match direct {
                Some(paths) => (paths, (1.0, 1.0)),
                None => {
                    let paths = trace::trace_unless(layer.image.clone(), settings.scaled(scale), stale)?
                        .ok_or_else(|| Error::new(Code::Stale))?;
                    let factor = (
                        f64::from(node.rect.width()) / f64::from(layer.image.width()),
                        f64::from(node.rect.height()) / f64::from(layer.image.height()),
                    );
                    (paths, factor)
                }
            };
            layer.traced = Some((settings, paths, factor));
        }
        let (_, paths, factor) = layer.traced.as_ref().expect("just traced");
        count += paths.len();
        let anchor = request.options.rig.then(|| rig::anchor(&node.name, node.rect));
        if let Some(a) = &anchor {
            markers.push(Marker { x: a.x, y: a.y, name: node.name.clone(), label: a.duik.clone() });
        }
        traced.insert(id, Traced { paths: paths.clone(), rect: node.rect, scale: *factor, anchor });
    }
    check()?;
    let elements = export::elements(doc, &doc.nodes, &traced);
    Ok(Response {
        generation: request.generation,
        width: doc.width,
        height: doc.height,
        original: data_url(&canvas)?,
        svg: svg::tree(doc.width, doc.height, &elements),
        paths: count,
        layers: traced.len(),
        markers,
        no_background: false,
        reduced: scale < 1.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::*;

    fn request(path: &Path, generation: u64) -> Request {
        Request { path: path.into(), selected: None, focus: None, options: Options::default(), generation }
    }

    #[test]
    fn a_large_picture_is_traced_small_and_shown_at_its_size() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("big.png");
        let image = RgbaImage::from_fn(3000, 1500, |x, _| image::Rgba(if x < 1500 { RED } else { BLUE }));
        image.save(&source).unwrap();
        let previewer = Previewer::default();
        let tree = previewer.tree(&source).unwrap();
        assert!(tree.flat && (tree.width, tree.height) == (3000, 1500));
        let out = previewer.render(&request(&source, 1)).unwrap();
        assert_eq!((out.width, out.height, out.reduced), (3000, 1500, true));
        assert!(out.original.starts_with("data:image/png;base64,"));
        let rendered = render(&out.svg);
        assert_eq!(rendered.dimensions(), (3000, 1500));
        // Shrinking may round a flat colour by one step.
        let close = |p: [u8; 4], c: [u8; 4]| p.iter().zip(c).all(|(a, b)| a.abs_diff(b) <= 2);
        assert!(close(rendered.get_pixel(100, 700).0, RED) && close(rendered.get_pixel(2900, 700).0, BLUE));
        // An older request that arrives late is dropped.
        assert_eq!(previewer.render(&request(&source, 0)).err().unwrap().code, Code::Stale);
    }

    /// Opening another file must not wait for a slow trace of the previous one.
    #[test]
    fn switching_files_drops_the_running_preview() {
        let dir = tempfile::tempdir().unwrap();
        let (noise, other) = (dir.path().join("noise.png"), dir.path().join("other.png"));
        let mut seed = 7u32;
        RgbaImage::from_fn(600, 600, |_, _| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let [_, r, g, b] = seed.to_be_bytes();
            image::Rgba([r, g, b, 255])
        })
        .save(&noise)
        .unwrap();
        RgbaImage::from_pixel(10, 10, image::Rgba(RED)).save(&other).unwrap();
        let previewer = std::sync::Arc::new(Previewer::default());
        previewer.tree(&noise).unwrap();
        let slow = {
            let previewer = previewer.clone();
            let request = request(&noise, 1);
            std::thread::spawn(move || previewer.render(&request).map(|_| ()))
        };
        std::thread::sleep(std::time::Duration::from_millis(200));
        let switched = std::time::Instant::now();
        previewer.tree(&other).unwrap();
        assert!(switched.elapsed() < std::time::Duration::from_secs(2), "{:?}", switched.elapsed());
        assert_eq!(slow.join().unwrap().err().map(|e| e.code), Some(Code::Stale));
    }

    #[test]
    fn a_layered_preview_follows_the_selection_and_focus() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("a.psd");
        let layers = vec![
            solid("body", rect(10, 10, 1590, 790), BLUE),
            group("G", vec![solid("head", rect(100, 100, 500, 400), RED)]),
        ];
        std::fs::write(&source, psd(1600, 800, layers)).unwrap();
        let previewer = Previewer::default();
        let tree = previewer.tree(&source).unwrap();
        assert_eq!(tree.selected, [0, 2]);
        assert_eq!((tree.nodes[0].name.as_str(), tree.nodes[0].children[0].name.as_str()), ("G", "head"), "top first");
        let all = previewer.render(&request(&source, 1)).unwrap();
        assert_eq!(all.layers, 2);
        let picture = render(&all.svg);
        assert_eq!((picture.get_pixel(300, 250).0, picture.get_pixel(1000, 500).0, picture.get_pixel(2, 2)[3]), (RED, BLUE, 0));

        let mut only = request(&source, 2);
        only.focus = Some(1);
        only.options.rig = true;
        let focused = previewer.render(&only).unwrap();
        assert_eq!(focused.layers, 1);
        assert_eq!(render(&focused.svg).get_pixel(1000, 500)[3], 0);
        assert_eq!(focused.markers.len(), 1);
        assert_eq!((focused.markers[0].name.as_str(), focused.markers[0].label.as_deref()), ("head", Some("Head")));

        let mut none = request(&source, 3);
        none.selected = Some(Vec::new());
        assert_eq!(previewer.render(&none).unwrap().layers, 0);
    }
}

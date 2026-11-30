//! One file in, one `<stem>_vector` folder out.
//!
//! A picture (or a PSD without layers) gives `<stem>.svg`. A PSD gives what was chosen:
//! `png/` and `svg/` with one file per layer, `<stem>.svg` with the group tree, `layers.json`
//! describing the layers, and for After Effects `<stem>_rig.jsx`.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use image::RgbaImage;
use serde::{Deserialize, Serialize};

use crate::error::{Code, Error, Result};
use crate::psd::{self, Document, Node};
use crate::trace::{self, Preset, TraceSettings};
use crate::{key, picture, rig, shapes, svg};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub trace: TraceSettings,
    /// Pictures only: clear a solid background found at the edges.
    pub remove_background: bool,
    pub tolerance: u8,
    pub png_layers: bool,
    pub svg_layers: bool,
    pub combined_svg: bool,
    pub rig: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            trace: TraceSettings::default(),
            remove_background: false,
            tolerance: 24,
            png_layers: true,
            svg_layers: true,
            combined_svg: true,
            rig: false,
        }
    }
}

/// Messages shown by the After Effects script, in the app's language.
pub const RIG_EN: rig::Messages = rig::Messages { done: "Imported layers: ", failed: "Import failed: " };
pub const RIG_KO: rig::Messages = rig::Messages { done: "가져온 레이어 수: ", failed: "가져오기에 실패했습니다: " };

#[derive(Debug, Clone, Deserialize)]
pub struct Request {
    pub path: PathBuf,
    /// Layer ids to export; what shows in Photoshop when absent.
    #[serde(default)]
    pub selected: Option<Vec<usize>>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Warning {
    NoBackground,
    /// Layers whose effects (shadows, strokes, overlays) were left out.
    Effects { count: usize },
    /// Layers or groups whose blend mode SVG cannot express.
    BlendModes { count: usize },
    /// Chosen layers with nothing to export.
    Skipped { count: usize },
}

#[derive(Debug)]
pub struct Written {
    pub folder: PathBuf,
    /// Layers exported; 0 for a single picture.
    pub layers: usize,
    pub warnings: Vec<Warning>,
}

#[derive(Debug)]
pub enum Outcome {
    Done(Written),
    Cancelled,
}

pub fn is_psd(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("psd") || e.eq_ignore_ascii_case("psb"))
}

/// A layer name usable as part of a Windows file name.
pub fn file_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c })
        .take(60)
        .collect();
    match cleaned.trim_matches([' ', '.']) {
        "" => "layer".into(),
        trimmed => trimmed.into(),
    }
}

/// `name`, or `name_01`, `name_02`, …: earlier results are never overwritten.
fn new_folder(parent: &Path, name: &str) -> Result<PathBuf> {
    fs::create_dir_all(parent).map_err(|e| Error::write(format!("cannot create {}: {e}", parent.display())))?;
    for n in 0..1000 {
        let candidate = match n {
            0 => parent.join(name),
            n => parent.join(format!("{name}_{n:02}")),
        };
        match fs::create_dir(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(Error::write(format!("cannot create {}: {e}", candidate.display()))),
        }
    }
    Err(Error::write(format!("too many {name} folders in {}", parent.display())))
}

fn write(path: &Path, contents: impl AsRef<[u8]>) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(Error::write)?;
    }
    fs::write(path, contents).map_err(|e| Error::write(format!("cannot write {}: {e}", path.display())))
}

fn save_png(path: &Path, image: &RgbaImage) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(Error::write)?;
    }
    image.save(path).map_err(|e| Error::write(format!("cannot write {}: {e}", path.display())))
}

struct Run<'a> {
    cancel: &'a AtomicBool,
    progress: &'a mut dyn FnMut(f64, &str),
}

impl Run<'_> {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    /// Trace, giving up at once when cancelled (`None`).
    fn trace(&self, image: RgbaImage, settings: TraceSettings) -> Result<Option<Vec<trace::Path>>> {
        trace::trace_unless(image, settings, &|| self.cancelled())
    }
}

fn picture_out(image: RgbaImage, source: &Path, parent: &Path, stem: &str, options: &Options, run: &mut Run) -> Result<Outcome> {
    let mut image = image;
    let mut warnings = Vec::new();
    // A PSD without layers keeps the transparency it has.
    if options.remove_background && !is_psd(source) && key::remove_background(&mut image, options.tolerance).is_none() {
        warnings.push(Warning::NoBackground);
    }
    (run.progress)(0.2, "");
    let (width, height) = image.dimensions();
    let Some(paths) = run.trace(image, options.trace)? else { return Ok(Outcome::Cancelled) };
    if paths.is_empty() {
        return Err(Error::new(Code::Empty));
    }
    if run.cancelled() {
        return Ok(Outcome::Cancelled);
    }
    (run.progress)(0.9, "");
    let folder = new_folder(parent, &format!("{stem}_vector"))?;
    let document = svg::plain(width, height, 1.0, &paths);
    if let Err(e) = write(&folder.join(format!("{stem}.svg")), document) {
        let _ = fs::remove_dir_all(&folder);
        return Err(e);
    }
    Ok(Outcome::Done(Written { folder, layers: 0, warnings }))
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Point {
    x: f64,
    y: f64,
}

/// The same shape as the hub's "PSD Explode" layers.json, with what SVG and rigging add.
#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct LayerEntry {
    relative_path: String,
    name: String,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    visible: bool,
    /// Names of the surrounding groups, outermost first.
    group: Vec<String>,
    /// Layer opacity times fill; already applied to the PNG.
    opacity: f32,
    blend_mode: String,
    clipping: bool,
    kind: psd::Kind,
    #[serde(skip_serializing_if = "Option::is_none")]
    svg: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    anchor: Option<Point>,
    #[serde(skip_serializing_if = "Option::is_none")]
    duik_name: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Manifest {
    canvas_width: u32,
    canvas_height: u32,
    layers: Vec<LayerEntry>,
}

/// A traced layer, waiting to be placed in the combined document.
pub struct Traced {
    pub paths: Vec<trace::Path>,
    pub rect: psd::Rect,
    /// Path units to canvas pixels.
    pub scale: (f64, f64),
    pub anchor: Option<rig::Anchor>,
}

/// The layer's own opacity, and for a clipped layer that of the layer it is clipped to.
pub fn layer_opacity(doc: &Document, node: &Node) -> f32 {
    let own = node.opacity * node.fill_opacity;
    match doc.clip_base(node.id) {
        Some(base) => own * base.opacity * base.fill_opacity,
        None => own,
    }
}

/// The layer's own path when it is a plain shape in a style that keeps it. Line art and pixel
/// art ask for a particular look, which only tracing gives.
pub fn shape_paths(doc: &Document, node: &Node, settings: &TraceSettings) -> Option<Vec<trace::Path>> {
    matches!(settings.preset, Preset::Logo | Preset::Photo).then(|| shapes::direct(doc, node)).flatten()
}

/// The group tree holding the traced layers, bottom-most first. Groups without any are left out.
pub fn elements(doc: &Document, nodes: &[Node], traced: &std::collections::HashMap<usize, Traced>) -> Vec<svg::Element> {
    nodes
        .iter()
        .filter_map(|node| {
            let (body, opacity, data, prefix) = if node.is_group() {
                let children = elements(doc, &node.children, traced);
                if children.is_empty() {
                    return None;
                }
                (svg::Body::Group(children), node.opacity * node.fill_opacity, Vec::new(), 'g')
            } else {
                let layer = traced.get(&node.id).filter(|t| !t.paths.is_empty())?;
                let mut data = Vec::new();
                if let Some(anchor) = &layer.anchor {
                    data.push(("anchor-x", anchor.x.to_string()));
                    data.push(("anchor-y", anchor.y.to_string()));
                    if let Some(duik) = &anchor.duik {
                        data.push(("duik", duik.clone()));
                    }
                }
                let body = svg::Body::Layer { x: layer.rect.left, y: layer.rect.top, scale: layer.scale, paths: layer.paths.clone() };
                (body, layer_opacity(doc, node), data, 'l')
            };
            Some(svg::Element {
                id: svg::element_id(prefix, node.id, &node.name),
                name: node.name.clone(),
                opacity,
                blend: psd::css_blend(node.blend),
                data,
                body,
            })
        })
        .collect()
}

fn layered_out(
    doc: &Document,
    selected: &[usize],
    folder: &Path,
    stem: &str,
    options: &Options,
    messages: &rig::Messages,
    run: &mut Run,
) -> Result<Option<(usize, Vec<Warning>)>> {
    let vectors = options.svg_layers || options.combined_svg || options.rig;
    let mut traced = std::collections::HashMap::new();
    let mut rig_layers = Vec::new();
    let mut entries = Vec::new();
    let (mut skipped, mut effects) = (0, 0);

    for (done, &id) in selected.iter().enumerate() {
        if run.cancelled() {
            return Ok(None);
        }
        let Some(node) = doc.node(id).filter(|n| n.exportable()) else { continue };
        (run.progress)(done as f64 / (selected.len() + 1) as f64, &node.name);
        let rendered = doc.render(id)?.filter(|r| r.image.pixels().any(|p| p.0[3] > 0));
        let Some(rendered) = rendered else {
            skipped += 1;
            continue;
        };
        effects += usize::from(node.effects);
        let index = entries.len();
        let name = format!("{index:03}_{}", file_name(&node.name));
        let opacity = node.opacity * node.fill_opacity;
        let mut relative = String::new();
        let mut svg_file = None;

        if options.png_layers {
            let mut image = rendered.image.clone();
            if opacity < 1.0 {
                for pixel in image.pixels_mut() {
                    pixel.0[3] = (f32::from(pixel.0[3]) * opacity).round() as u8;
                }
            }
            relative = format!("png/{name}.png");
            save_png(&folder.join(&relative), &image)?;
        }

        let anchor = options.rig.then(|| rig::anchor(&node.name, rendered.rect));
        if vectors {
            let paths = match shape_paths(doc, node, &options.trace) {
                Some(paths) => paths,
                None => match run.trace(rendered.image.clone(), options.trace)? {
                    Some(paths) => paths,
                    None => return Ok(None),
                },
            };
            if options.svg_layers {
                let file = format!("svg/{name}.svg");
                write(&folder.join(&file), svg::plain(rendered.rect.width(), rendered.rect.height(), opacity, &paths))?;
                if relative.is_empty() {
                    relative = file.clone();
                }
                svg_file = Some(file);
            }
            if let Some(anchor) = &anchor {
                let around: f32 = doc.ancestors(id).iter().map(|g| g.opacity * g.fill_opacity).product();
                rig_layers.push(rig::RigLayer {
                    name: node.name.clone(),
                    rect: rendered.rect,
                    anchor: anchor.clone(),
                    opacity: layer_opacity(doc, node) * around,
                    paths: paths.clone(),
                });
            }
            traced.insert(id, Traced { paths, rect: rendered.rect, scale: (1.0, 1.0), anchor: anchor.clone() });
        }

        entries.push(LayerEntry {
            relative_path: relative,
            name: node.name.clone(),
            x: rendered.rect.left,
            y: rendered.rect.top,
            width: rendered.rect.width(),
            height: rendered.rect.height(),
            visible: doc.shows(id),
            group: doc.ancestors(id).iter().map(|g| g.name.clone()).collect(),
            opacity,
            blend_mode: format!("{:?}", node.blend),
            clipping: node.clipping,
            kind: node.kind,
            svg: svg_file,
            anchor: anchor.as_ref().map(|a| Point { x: a.x, y: a.y }),
            duik_name: anchor.and_then(|a| a.duik),
        });
    }

    if entries.is_empty() {
        return Err(Error::new(Code::Empty));
    }
    (run.progress)(selected.len() as f64 / (selected.len() + 1) as f64, "");

    let mut warnings = Vec::new();
    if options.combined_svg {
        let tree = elements(doc, &doc.nodes, &traced);
        write(&folder.join(format!("{stem}.svg")), svg::tree(doc.width, doc.height, &tree))?;
        // A layer's blend mode matters only where layers are stacked.
        let count = (0..doc.len())
            .filter_map(|id| doc.node(id))
            .filter(|n| psd::blend_unsupported(n.blend))
            .filter(|n| traced.contains_key(&n.id) || traced.keys().any(|&id| doc.ancestors(id).iter().any(|g| g.id == n.id)))
            .count();
        if count > 0 {
            warnings.push(Warning::BlendModes { count });
        }
    }
    if options.rig {
        let script = rig::jsx(stem, doc.width, doc.height, &rig_layers, messages).map_err(Error::write)?;
        write(&folder.join(format!("{stem}_rig.jsx")), script)?;
    }
    let layers = entries.len();
    if options.png_layers || options.svg_layers || options.rig {
        let manifest = Manifest { canvas_width: doc.width, canvas_height: doc.height, layers: entries };
        write(&folder.join("layers.json"), serde_json::to_vec_pretty(&manifest).map_err(Error::write)?)?;
    }
    if effects > 0 {
        warnings.push(Warning::Effects { count: effects });
    }
    if skipped > 0 {
        warnings.push(Warning::Skipped { count: skipped });
    }
    Ok(Some((layers, warnings)))
}

/// Process one file. `progress` gets 0..1 and the layer being worked on. A cancelled or failed
/// run leaves nothing behind.
pub fn run(
    request: &Request,
    options: &Options,
    output_dir: Option<&Path>,
    messages: &rig::Messages,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f64, &str),
) -> Result<Outcome> {
    let mut run = Run { cancel, progress };
    let source = &request.path;
    if run.cancelled() {
        return Ok(Outcome::Cancelled);
    }
    let stem = source.file_stem().ok_or_else(|| Error::read("the file has no name"))?.to_string_lossy().into_owned();
    let parent = match output_dir {
        Some(dir) => dir.to_path_buf(),
        None => source.parent().ok_or_else(|| Error::read("the file has no folder"))?.to_path_buf(),
    };

    if !is_psd(source) {
        let image = picture::load(source)?;
        return picture_out(image, source, &parent, &stem, options, &mut run);
    }

    let mut doc = psd::open(source)?;
    if let Some(flat) = doc.flat.take() {
        return picture_out(flat, source, &parent, &stem, options, &mut run);
    }
    if !(options.png_layers || options.svg_layers || options.combined_svg || options.rig) {
        return Err(Error::new(Code::NoOutputs));
    }
    let mut selected = request.selected.clone().unwrap_or_else(|| doc.default_selection());
    selected.sort_unstable();
    selected.dedup();
    selected.retain(|&id| doc.node(id).is_some_and(Node::exportable));
    if selected.is_empty() {
        return Err(Error::new(Code::Empty));
    }

    // The folder is new, so removing it on failure cannot touch anything that was there before.
    let folder = new_folder(&parent, &format!("{stem}_vector"))?;
    match layered_out(&doc, &selected, &folder, &stem, options, messages, &mut run) {
        Ok(Some((layers, warnings))) => Ok(Outcome::Done(Written { folder, layers, warnings })),
        Ok(None) => {
            let _ = fs::remove_dir_all(&folder);
            Ok(Outcome::Cancelled)
        }
        Err(e) => {
            let _ = fs::remove_dir_all(&folder);
            Err(e)
        }
    }
}

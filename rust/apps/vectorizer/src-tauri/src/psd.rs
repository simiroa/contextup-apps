//! A PSD/PSB as a layer tree, and the pixels each layer contributes on its own.
//!
//! Reading is `ag-psd` (vendored, see ../ag-psd/VENDORED.md); bitmaps are decoded one layer at
//! a time. What the app does with them follows what psd-tools composited for the previous app:
//!
//! - the layer's pixels, converted from the document's ICC profile to sRGB;
//! - times its layer mask (density included) and the masks of the groups around it;
//! - a clipped layer is cut to the shape of the layer it is clipped to;
//! - opacity is *not* applied here (SVG carries it as an attribute).
//!
//! Layer effects (shadows, strokes, overlays) are not drawn.

use std::path::Path;

use ag_psd::psd::{BlendMode, Layer, LayerMaskData, ReadOptions};
use ag_psd::reader::{get_layer_image_data, get_layer_mask_image_data, get_layer_real_mask_image_data};
use image::RgbaImage;

use crate::color::ToSrgb;
use crate::error::{Code, Error, Result};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn width(&self) -> u32 {
        (self.right - self.left).max(0) as u32
    }

    pub fn height(&self) -> u32 {
        (self.bottom - self.top).max(0) as u32
    }

    pub fn is_empty(&self) -> bool {
        self.width() == 0 || self.height() == 0
    }

    fn union(self, other: Rect) -> Rect {
        match (self.is_empty(), other.is_empty()) {
            (true, _) => other,
            (_, true) => self,
            _ => Rect {
                left: self.left.min(other.left),
                top: self.top.min(other.top),
                right: self.right.max(other.right),
                bottom: self.bottom.max(other.bottom),
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Group,
    Pixels,
    Text,
    SmartObject,
    Shape,
    /// Changes the layers below it; has no picture of its own.
    Adjustment,
    /// No pixels stored.
    Empty,
}

pub struct Node {
    /// Pre-order position in the tree, bottom-most layer first.
    pub id: usize,
    pub name: String,
    pub kind: Kind,
    pub visible: bool,
    /// Clipped to the first unclipped layer below it.
    pub clipping: bool,
    pub opacity: f32,
    pub fill_opacity: f32,
    pub blend: BlendMode,
    pub rect: Rect,
    /// Has layer effects switched on; they are not drawn.
    pub effects: bool,
    pub children: Vec<Node>,
    pub layer: Layer,
}

impl Node {
    pub fn is_group(&self) -> bool {
        self.kind == Kind::Group
    }

    /// Whether there is anything to export for this layer.
    pub fn exportable(&self) -> bool {
        !matches!(self.kind, Kind::Group | Kind::Adjustment | Kind::Empty)
    }
}

pub struct Document {
    pub width: u32,
    pub height: u32,
    /// Bottom-most first, as Photoshop stores them.
    pub nodes: Vec<Node>,
    pub icc: ToSrgb,
    /// The flattened picture, read only when the file has no layers.
    pub flat: Option<RgbaImage>,
    /// For each node id, the child indices leading to it from the root.
    paths: Vec<Vec<usize>>,
}

/// A layer's own picture at its own size; `rect` places it on the canvas.
pub struct Rendered {
    pub rect: Rect,
    pub image: RgbaImage,
}

struct Header {
    width: u32,
    height: u32,
    gray: bool,
}

/// Refuse what cannot be turned into correct colours, with a message the user can act on.
fn check_header(bytes: &[u8]) -> Result<Header> {
    if bytes.len() < 26 || &bytes[..4] != b"8BPS" || !matches!(u16::from_be_bytes([bytes[4], bytes[5]]), 1 | 2) {
        return Err(Error::read("not a PSD or PSB file"));
    }
    let word = |at: usize| u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    let depth = u16::from_be_bytes([bytes[22], bytes[23]]);
    let mode = u16::from_be_bytes([bytes[24], bytes[25]]);
    match mode {
        1 | 3 => {}
        4 => return Err(Error::new(Code::Cmyk)),
        8 => return Err(Error::new(Code::Duotone)),
        _ => return Err(Error::new(Code::ColorMode)),
    }
    match depth {
        8 | 16 => {}
        32 => return Err(Error::new(Code::Depth32)),
        _ => return Err(Error::new(Code::ColorMode)),
    }
    Ok(Header { width: word(18), height: word(14), gray: mode == 1 })
}

/// The ICC profile (image resource 1039); ag-psd does not hand it over.
fn icc_profile(bytes: &[u8]) -> Option<&[u8]> {
    let word = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize);
    // Header, then the colour mode data section, then the image resources section.
    let resources = 26 + 4 + word(26)?;
    let end = resources + 4 + word(resources)?;
    let mut at = resources + 4;
    while at + 12 <= end && end <= bytes.len() {
        let id = u16::from_be_bytes([bytes[at + 4], bytes[at + 5]]);
        let name = usize::from(bytes[at + 6]);
        // Pascal string padded to an even length.
        let size_at = at + 6 + ((1 + name + 1) & !1);
        let size = word(size_at)?;
        let data = size_at + 4;
        if id == 1039 {
            return bytes.get(data..data.checked_add(size)?);
        }
        at = data + ((size + 1) & !1);
    }
    None
}

fn options() -> ReadOptions {
    ReadOptions {
        use_raw_data: Some(true),
        skip_thumbnail: Some(true),
        skip_composite_image_data: Some(true),
        skip_linked_files_data: Some(true),
        total_memory_limit: Some(4 << 30),
        ..ReadOptions::default()
    }
}

fn has_effects(layer: &Layer) -> bool {
    let Some(effects) = &layer.additional_info.effects else { return false };
    if effects.disabled == Some(true) {
        return false;
    }
    let on = |flag: Option<bool>| flag != Some(false);
    effects.drop_shadow.iter().flatten().any(|e| on(e.enabled))
        || effects.inner_shadow.iter().flatten().any(|e| on(e.enabled))
        || effects.outer_glow.iter().any(|e| on(e.enabled))
        || effects.inner_glow.iter().any(|e| on(e.enabled))
        || effects.bevel.iter().any(|e| on(e.enabled))
        || effects.solid_fill.iter().flatten().any(|e| on(e.enabled))
        || effects.satin.iter().any(|e| on(e.enabled))
        || effects.stroke.iter().flatten().any(|e| on(e.enabled))
        || effects.gradient_overlay.iter().flatten().any(|e| on(e.enabled))
        || effects.pattern_overlay.iter().any(|e| on(e.enabled))
}

fn rect_of(layer: &Layer) -> Rect {
    let side = |v: Option<f64>| v.unwrap_or(0.0) as i32;
    Rect { left: side(layer.left), top: side(layer.top), right: side(layer.right), bottom: side(layer.bottom) }
}

fn convert(layers: Vec<Layer>, prefix: &[usize], paths: &mut Vec<Vec<usize>>) -> Vec<Node> {
    layers
        .into_iter()
        .enumerate()
        .map(|(index, mut layer)| {
            let mut path = prefix.to_vec();
            path.push(index);
            let id = paths.len();
            paths.push(path.clone());
            let children = layer.children.take();
            let group = children.is_some();
            let children = convert(children.unwrap_or_default(), &path, paths);
            let info = &layer.additional_info;
            let rect = match group {
                true => children.iter().fold(Rect::default(), |all, child| all.union(child.rect)),
                false => rect_of(&layer),
            };
            let kind = if group {
                Kind::Group
            } else if info.adjustment.is_some() {
                Kind::Adjustment
            } else if rect.is_empty() || layer.raw_data.is_none() {
                Kind::Empty
            } else if info.text.is_some() {
                Kind::Text
            } else if info.placed_layer.is_some() {
                Kind::SmartObject
            } else if info.vector_mask.is_some() && info.vector_fill.is_some() {
                Kind::Shape
            } else {
                Kind::Pixels
            };
            Node {
                id,
                name: info.name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| format!("Layer_{index}")),
                kind,
                visible: layer.hidden != Some(true),
                clipping: layer.clipping == Some(true),
                opacity: layer.opacity.unwrap_or(1.0).clamp(0.0, 1.0) as f32,
                fill_opacity: info.fill_opacity.unwrap_or(1.0).clamp(0.0, 1.0) as f32,
                blend: layer.blend_mode.unwrap_or(BlendMode::Normal),
                rect,
                effects: has_effects(&layer),
                children,
                layer,
            }
        })
        .collect()
}

pub fn parse(bytes: &[u8]) -> Result<Document> {
    let header = check_header(bytes)?;
    let mut psd = ag_psd::read_psd(bytes, &options()).map_err(Error::read)?;
    let icc = ToSrgb::from_icc(icc_profile(bytes), header.gray);
    let mut paths = Vec::new();
    let nodes = convert(psd.children.take().unwrap_or_default(), &[], &mut paths);
    let flat = match nodes.is_empty() {
        false => None,
        true => Some(flattened(bytes, &icc)?),
    };
    Ok(Document { width: header.width, height: header.height, nodes, icc, flat, paths })
}

/// The merged picture of a file without layers (a "flattened" PSD).
fn flattened(bytes: &[u8], icc: &ToSrgb) -> Result<RgbaImage> {
    let options = ReadOptions { use_raw_data: None, skip_composite_image_data: None, use_image_data: Some(true), ..options() };
    let psd = ag_psd::read_psd(bytes, &options).map_err(Error::read)?;
    let pixels = psd.image_data.or(psd.canvas).ok_or_else(|| Error::new(Code::NoLayers))?;
    let mut image = RgbaImage::from_raw(pixels.width, pixels.height, pixels.data)
        .ok_or_else(|| Error::read("the flattened picture has the wrong size"))?;
    icc.apply_rgba(&mut image);
    Ok(image)
}

pub fn open(path: &Path) -> Result<Document> {
    let bytes = std::fs::read(path).map_err(Error::read)?;
    parse(&bytes)
}

/// A layer mask ready to be multiplied into alpha.
struct Mask {
    rect: Rect,
    data: Vec<u8>,
    /// Value outside `rect`.
    outside: u8,
    density: f32,
}

impl Mask {
    /// The enabled mask of a layer, as Photoshop applies it: the "real" mask (user and vector mask
    /// combined) when there is one.
    fn of(layer: &Layer) -> Result<Option<Mask>> {
        let info = &layer.additional_info;
        let Some(user) = &info.mask else { return Ok(None) };
        if user.disabled == Some(true) {
            return Ok(None);
        }
        let (mask, pixels): (&LayerMaskData, _) = match &info.real_mask {
            Some(real) => (real, get_layer_real_mask_image_data(layer).map_err(Error::read)?),
            None => (user, get_layer_mask_image_data(layer).map_err(Error::read)?),
        };
        let side = |v: Option<f64>| v.unwrap_or(0.0) as i32;
        let mut rect = Rect { left: side(mask.left), top: side(mask.top), right: side(mask.right), bottom: side(mask.bottom) };
        let area = rect.width() as usize * rect.height() as usize;
        // Gray stored as RGBA by the reader.
        let data: Vec<u8> = match pixels {
            Some(p) if area > 0 && p.data.len() == area * 4 => p.data.chunks_exact(4).map(|c| c[0]).collect(),
            _ => Vec::new(),
        };
        if data.is_empty() {
            rect = Rect::default();
        }
        let density = user.user_mask_density.or(user.vector_mask_density).unwrap_or(1.0) as f32;
        Ok(Some(Mask { rect, data, outside: mask.default_color.unwrap_or(0.0) as u8, density: density.clamp(0.0, 1.0) }))
    }

    /// 0..=255 at a canvas position.
    fn at(&self, x: i32, y: i32) -> u8 {
        let inside = x >= self.rect.left && x < self.rect.right && y >= self.rect.top && y < self.rect.bottom;
        let value = match inside {
            true => self.data[((y - self.rect.top) as usize) * self.rect.width() as usize + (x - self.rect.left) as usize],
            false => self.outside,
        };
        (self.density * f32::from(value) + (1.0 - self.density) * 255.0).round() as u8
    }
}

fn scale_alpha(image: &mut RgbaImage, origin: Rect, factor: impl Fn(i32, i32) -> u8) {
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        if pixel.0[3] > 0 {
            let value = u32::from(factor(origin.left + x as i32, origin.top + y as i32));
            pixel.0[3] = ((u32::from(pixel.0[3]) * value + 127) / 255) as u8;
        }
    }
}

impl Document {
    pub fn node(&self, id: usize) -> Option<&Node> {
        let path = self.paths.get(id)?;
        let mut nodes = &self.nodes;
        let (last, parents) = path.split_last()?;
        for &index in parents {
            nodes = &nodes[index].children;
        }
        nodes.get(*last)
    }

    pub fn len(&self) -> usize {
        self.paths.len()
    }

    /// The groups around a node, outermost first.
    pub fn ancestors(&self, id: usize) -> Vec<&Node> {
        let Some(path) = self.paths.get(id) else { return Vec::new() };
        let mut nodes = &self.nodes;
        let mut out = Vec::new();
        for &index in &path[..path.len().saturating_sub(1)] {
            out.push(&nodes[index]);
            nodes = &nodes[index].children;
        }
        out
    }

    /// Whether a group around the node masks it.
    pub fn has_group_mask(&self, id: usize) -> bool {
        self.ancestors(id).iter().any(|g| g.layer.additional_info.mask.as_ref().is_some_and(|m| m.disabled != Some(true)))
    }

    /// What a clipped node is clipped to: the nearest unclipped sibling below it.
    pub fn clip_base(&self, id: usize) -> Option<&Node> {
        let node = self.node(id)?;
        if !node.clipping {
            return None;
        }
        let siblings = match self.ancestors(id).last() {
            Some(group) => &group.children,
            None => &self.nodes,
        };
        let at = siblings.iter().position(|n| n.id == id)?;
        siblings[..at].iter().rev().find(|n| !n.clipping)
    }

    /// Whether the layer shows in Photoshop: itself, its groups and, when clipped, its base.
    pub fn shows(&self, id: usize) -> bool {
        let Some(node) = self.node(id) else { return false };
        node.visible
            && self.ancestors(id).iter().all(|g| g.visible)
            && self.clip_base(id).is_none_or(|base| base.visible)
    }

    /// Ids of the layers chosen when the user has not changed anything: what shows.
    pub fn default_selection(&self) -> Vec<usize> {
        (0..self.len()).filter(|&id| self.node(id).is_some_and(Node::exportable) && self.shows(id)).collect()
    }

    /// The stored pixels of a layer in sRGB, without masks.
    fn pixels(&self, node: &Node) -> Result<Option<RgbaImage>> {
        if node.rect.is_empty() || node.layer.raw_data.is_none() {
            return Ok(None);
        }
        let Some(data) = get_layer_image_data(&node.layer).map_err(Error::read)? else { return Ok(None) };
        if (data.width, data.height) != (node.rect.width(), node.rect.height()) {
            return Err(Error::read(format!("layer \"{}\" has pixels of the wrong size", node.name)));
        }
        let Some(mut image) = RgbaImage::from_raw(data.width, data.height, data.data) else { return Ok(None) };
        self.icc.apply_rgba(&mut image);
        Ok(Some(image))
    }

    /// The pixels with the layer's own mask.
    fn masked(&self, node: &Node) -> Result<Option<RgbaImage>> {
        let Some(mut image) = self.pixels(node)? else { return Ok(None) };
        // A shape layer's pixels already have the shape cut out; a mask rendered from the same
        // vector data would thin its edges a second time.
        let repeated = node.kind == Kind::Shape
            && node.layer.additional_info.real_mask.is_none()
            && node.layer.additional_info.mask.as_ref().is_some_and(|m| m.from_vector_data == Some(true));
        if !repeated {
            if let Some(mask) = Mask::of(&node.layer)? {
                scale_alpha(&mut image, node.rect, |x, y| mask.at(x, y));
            }
        }
        Ok(Some(image))
    }

    /// Alpha of a clipping base over its own rectangle.
    fn shape_of(&self, base: &Node) -> Result<(Rect, Vec<u8>)> {
        let rect = base.rect;
        let mut alpha = vec![0u8; rect.width() as usize * rect.height() as usize];
        let mut leaves = vec![base];
        while let Some(node) = leaves.pop() {
            if node.is_group() {
                leaves.extend(node.children.iter().filter(|n| n.visible));
                continue;
            }
            let Some(image) = self.masked(node)? else { continue };
            for (x, y, pixel) in image.enumerate_pixels() {
                let (cx, cy) = (node.rect.left + x as i32 - rect.left, node.rect.top + y as i32 - rect.top);
                if cx >= 0 && cy >= 0 && (cx as u32) < rect.width() && (cy as u32) < rect.height() {
                    let at = cy as usize * rect.width() as usize + cx as usize;
                    alpha[at] = alpha[at].max(pixel.0[3]);
                }
            }
        }
        Ok((rect, alpha))
    }

    /// A layer as its own picture. `None` for groups and layers without pixels.
    pub fn render(&self, id: usize) -> Result<Option<Rendered>> {
        let Some(node) = self.node(id).filter(|n| n.exportable()) else { return Ok(None) };
        let Some(mut image) = self.masked(node)? else { return Ok(None) };
        for group in self.ancestors(id) {
            if let Some(mask) = Mask::of(&group.layer)? {
                scale_alpha(&mut image, node.rect, |x, y| mask.at(x, y));
            }
        }
        if let Some(base) = self.clip_base(id) {
            let (rect, alpha) = self.shape_of(base)?;
            scale_alpha(&mut image, node.rect, |x, y| {
                let (cx, cy) = (x - rect.left, y - rect.top);
                match cx >= 0 && cy >= 0 && (cx as u32) < rect.width() && (cy as u32) < rect.height() {
                    true => alpha[cy as usize * rect.width() as usize + cx as usize],
                    false => 0,
                }
            });
        }
        Ok(Some(Rendered { rect: node.rect, image }))
    }
}

/// The CSS `mix-blend-mode` for a Photoshop blend mode, when CSS has the same one.
pub fn css_blend(blend: BlendMode) -> Option<&'static str> {
    Some(match blend {
        BlendMode::Multiply => "multiply",
        BlendMode::Screen => "screen",
        BlendMode::Overlay => "overlay",
        BlendMode::Darken => "darken",
        BlendMode::Lighten => "lighten",
        BlendMode::ColorDodge => "color-dodge",
        BlendMode::ColorBurn => "color-burn",
        BlendMode::HardLight => "hard-light",
        BlendMode::SoftLight => "soft-light",
        BlendMode::Difference => "difference",
        BlendMode::Exclusion => "exclusion",
        BlendMode::Hue => "hue",
        BlendMode::Saturation => "saturation",
        BlendMode::Color => "color",
        BlendMode::Luminosity => "luminosity",
        _ => return None,
    })
}

/// A blend mode that the outputs cannot express.
pub fn blend_unsupported(blend: BlendMode) -> bool {
    !matches!(blend, BlendMode::Normal | BlendMode::PassThrough) && css_blend(blend).is_none()
}

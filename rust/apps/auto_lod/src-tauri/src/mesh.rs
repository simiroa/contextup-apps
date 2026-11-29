//! The mesh every reader produces and the writer saves: separate position, UV and normal pools
//! (as in OBJ) and triangles that index them, plus the material text that goes into the MTL.

use std::collections::HashMap;
use std::path::PathBuf;

use anyhow::{ensure, Result};
use serde::Serialize;

/// "This corner has no UV / normal", "this triangle has no material".
pub const NONE: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Corner {
    pub p: u32,
    pub t: u32,
    pub n: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct Triangle {
    pub corners: [Corner; 3],
    pub material: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub positions: Vec<[f64; 3]>,
    /// Vertex colours (0..1): empty, or one per position.
    pub colors: Vec<[f32; 3]>,
    pub uvs: Vec<[f64; 2]>,
    pub normals: Vec<[f64; 3]>,
    pub triangles: Vec<Triangle>,
    /// `Triangle::material` indexes these.
    pub material_names: Vec<String>,
    /// The source stored 32-bit floats (STL, glTF, `float` PLY): write them back as such.
    pub single: bool,
}

impl Mesh {
    /// The index of `name`, adding it on first use.
    pub fn material(&mut self, name: &str) -> u32 {
        match self.material_names.iter().position(|m| m == name) {
            Some(i) => i as u32,
            None => {
                self.material_names.push(name.to_string());
                (self.material_names.len() - 1) as u32
            }
        }
    }

    /// Everything later code relies on: it indexes these arrays without further checks, and hands
    /// them to meshoptimizer (C++), where a bad index would end the process.
    pub fn check(&self) -> Result<()> {
        ensure!(!self.triangles.is_empty(), "the model has no triangles");
        ensure!(self.positions.len() < NONE as usize / 4 && self.triangles.len() < NONE as usize / 4, "the model is too large");
        ensure!(self.colors.is_empty() || self.colors.len() == self.positions.len(), "vertex colours do not match the vertices");
        ensure!(self.positions.iter().flatten().all(|v| v.is_finite() && v.abs() < 1e30), "a vertex position is not a usable number");
        for triangle in &self.triangles {
            for c in triangle.corners {
                ensure!((c.p as usize) < self.positions.len(), "a face refers to a vertex that does not exist");
                ensure!(c.t == NONE || (c.t as usize) < self.uvs.len(), "a face refers to a UV that does not exist");
                ensure!(c.n == NONE || (c.n as usize) < self.normals.len(), "a face refers to a normal that does not exist");
            }
            ensure!(
                triangle.material == NONE || (triangle.material as usize) < self.material_names.len(),
                "a face refers to a material that does not exist"
            );
        }
        Ok(())
    }

    /// Broken UVs, normals and colours become zero rather than "NaN" in the output.
    pub fn clean(&mut self) {
        for v in self.uvs.iter_mut().flatten().chain(self.normals.iter_mut().flatten()) {
            if !v.is_finite() {
                *v = 0.0;
            }
        }
        for v in self.colors.iter_mut().flatten() {
            *v = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
        }
    }

    /// Merge identical positions (with their colour), UVs and normals, and drop unused ones.
    /// Readers repeat them (per face, per object, per primitive); equal values must share an
    /// index or the simplifier would see seams that are not there. Assumes valid indices.
    pub fn compact(&self) -> Mesh {
        let colored = !self.colors.is_empty();
        let mut out = Mesh { material_names: self.material_names.clone(), single: self.single, ..Default::default() };
        let mut positions: HashMap<([u64; 3], [u32; 3]), u32> = HashMap::new();
        let mut uvs: HashMap<[u64; 2], u32> = HashMap::new();
        let mut normals: HashMap<[u64; 3], u32> = HashMap::new();
        out.triangles.reserve(self.triangles.len());
        for triangle in &self.triangles {
            let corners = triangle.corners.map(|c| {
                let p = self.positions[c.p as usize];
                let color = if colored { self.colors[c.p as usize] } else { [0.0; 3] };
                let key = (p.map(bits), color.map(f32::to_bits));
                let new_p = *positions.entry(key).or_insert_with(|| {
                    out.positions.push(p);
                    if colored {
                        out.colors.push(color);
                    }
                    (out.positions.len() - 1) as u32
                });
                let new_t = if c.t == NONE {
                    NONE
                } else {
                    let uv = self.uvs[c.t as usize];
                    *uvs.entry(uv.map(bits)).or_insert_with(|| {
                        out.uvs.push(uv);
                        (out.uvs.len() - 1) as u32
                    })
                };
                let new_n = if c.n == NONE {
                    NONE
                } else {
                    let normal = self.normals[c.n as usize];
                    *normals.entry(normal.map(bits)).or_insert_with(|| {
                        out.normals.push(normal);
                        (out.normals.len() - 1) as u32
                    })
                };
                Corner { p: new_p, t: new_t, n: new_n }
            });
            out.triangles.push(Triangle { corners, material: triangle.material });
        }
        out
    }
}

/// The bit pattern used to compare coordinates (0.0 and -0.0 are the same point).
pub fn bits(v: f64) -> u64 {
    (v + 0.0).to_bits()
}

/// A texture the material text points at.
#[derive(Debug, Clone)]
pub struct TextureRef {
    /// The path as the source file wrote it (forward slashes).
    pub written: String,
    pub source: TextureSource,
}

#[derive(Debug, Clone)]
pub enum TextureSource {
    File(PathBuf),
    /// Embedded in the model file (GLB, data URI, FBX).
    Bytes { name: String, data: Vec<u8> },
    Missing,
}

#[derive(Debug, Clone)]
pub enum MtlLine {
    Text(String),
    /// A `map_…` statement: `prefix` is the key with its options, then the texture path follows.
    Map { prefix: String, texture: usize },
}

/// The material library of a model, ready to be written next to the LODs.
#[derive(Debug, Clone, Default)]
pub struct MaterialLib {
    pub lines: Vec<MtlLine>,
    pub textures: Vec<TextureRef>,
}

impl MaterialLib {
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    pub fn text(&mut self, line: impl Into<String>) {
        self.lines.push(MtlLine::Text(line.into()));
    }

    /// Register a texture (once per path or file) and return its index.
    pub fn texture(&mut self, texture: TextureRef) -> usize {
        let same = |other: &TextureRef| match (&other.source, &texture.source) {
            (TextureSource::File(a), TextureSource::File(b)) => a == b && other.written == texture.written,
            (TextureSource::Bytes { name: a, data: x }, TextureSource::Bytes { name: b, data: y }) => a == b && x == y,
            (TextureSource::Missing, TextureSource::Missing) => other.written == texture.written,
            _ => false,
        };
        match self.textures.iter().position(same) {
            Some(i) => i,
            None => {
                self.textures.push(texture);
                self.textures.len() - 1
            }
        }
    }

    pub fn map(&mut self, prefix: impl Into<String>, texture: usize) {
        self.lines.push(MtlLine::Map { prefix: prefix.into(), texture });
    }
}

/// Something the user should know about that did not stop the file.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Warning {
    MissingMtl { name: String },
    MissingTexture { name: String },
    /// From `level` on, the mesh could not be reduced to the requested ratio.
    Stalled { level: u32, triangles: usize },
}

#[derive(Debug, Default)]
pub struct Model {
    pub mesh: Mesh,
    pub materials: MaterialLib,
    pub warnings: Vec<Warning>,
}

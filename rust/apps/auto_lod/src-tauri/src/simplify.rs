//! One decimation step with meshoptimizer, doing what the Python app asked of pymeshlab:
//! quadric edge collapse that respects UVs and normals, places the merged vertices where they
//! fit the surface best, and never moves the open boundary or a UV seam.

use std::collections::HashMap;

use meshopt::{SimplifyOptions, SimplifyVertex};

use crate::mesh::{Corner, Mesh, Triangle, NONE};

/// Attribute weights, relative to the position error of a mesh scaled to unit size.
const UV_WEIGHT: f32 = 1.0;
const NORMAL_WEIGHT: f32 = 0.5;
const COLOR_WEIGHT: f32 = 0.5;

/// A corner of a flat-shaded face: its normal does not hold the mesh together and is recomputed
/// from whatever face it ends up in.
const FLAT: u32 = NONE - 1;

/// Keep `ratio` of the triangles (pymeshlab's `targetperc`). May stop above the target when the
/// boundary and the topology leave nothing else to collapse; never returns an empty mesh.
pub fn decimate(mesh: &Mesh, ratio: f64) -> Mesh {
    // Not below a tetrahedron (smaller targets collapse a solid into two coincident faces), and
    // never above the input, which meshoptimizer asserts.
    let target = ((mesh.triangles.len() as f64 * ratio) as usize).max(4).min(mesh.triangles.len());
    let wedges = Wedges::build(mesh);

    let mut solved = wedges.simplify(target, false);
    if solved.indices.len() / 3 > target + target / 20 + 1 {
        // Hard normal edges can pin the mesh. Let collapses cross them, still keeping UV,
        // colour and material seams.
        let relaxed = wedges.simplify(target, true);
        if relaxed.indices.len() < solved.indices.len() {
            solved = relaxed;
        }
    }
    if solved.indices.is_empty() {
        return mesh.clone();
    }
    wedges.rebuild(mesh, &solved)
}

/// What meshoptimizer returns: the faces, and the vertex data it adjusted to fit them.
struct Solved {
    indices: Vec<u32>,
    positions: Vec<[f32; 3]>,
    attributes: Vec<f32>,
}

/// meshoptimizer's view: one vertex per distinct (position, UV, normal, material) combination.
struct Wedges {
    /// The corner and material each wedge stands for.
    source: Vec<(Corner, u32)>,
    positions: Vec<[f32; 3]>,
    attributes: Vec<f32>,
    weights: Vec<f32>,
    /// What must stay apart even in the relaxed pass: UV, material and colour.
    seam: Vec<Seam>,
    indices: Vec<u32>,
    center: [f64; 3],
    /// Size of the model, for rounding the positions that moved.
    extent: f64,
    has_uv: bool,
    has_normal: bool,
}

type Seam = (u32, u32, [u32; 3]);

impl Wedges {
    fn build(mesh: &Mesh) -> Self {
        let mut min = [f64::MAX; 3];
        let mut max = [f64::MIN; 3];
        for p in &mesh.positions {
            for i in 0..3 {
                min[i] = min[i].min(p[i]);
                max[i] = max[i].max(p[i]);
            }
        }
        // Centred before the cast to f32, so models far from the origin keep their shape.
        let center = [0, 1, 2].map(|i| (min[i] + max[i]) * 0.5);

        let normals = corner_normals(mesh);
        let mut ids: HashMap<(u32, u32, u32, u32), u32> = HashMap::new();
        let mut source = Vec::new();
        // For the flat wedges: the sum of the face normals around them, as their attribute.
        let mut flat_sum: Vec<[f64; 3]> = Vec::new();
        let mut indices = Vec::with_capacity(mesh.triangles.len() * 3);
        for (triangle, normals) in mesh.triangles.iter().zip(normals) {
            for (corner, n) in triangle.corners.into_iter().zip(normals) {
                let id = *ids.entry((corner.p, corner.t, n, triangle.material)).or_insert_with(|| {
                    source.push((Corner { n, ..corner }, triangle.material));
                    flat_sum.push([0.0; 3]);
                    (source.len() - 1) as u32
                });
                if n == FLAT {
                    let own = mesh.normals[corner.n as usize];
                    for i in 0..3 {
                        flat_sum[id as usize][i] += own[i];
                    }
                }
                indices.push(id);
            }
        }

        let has_uv = source.iter().any(|(c, _)| c.t != NONE);
        let has_normal = source.iter().any(|(c, _)| c.n != NONE);
        let has_color = !mesh.colors.is_empty();

        let mut weights = Vec::new();
        if has_uv {
            // Tiled UVs span more than one unit; weigh them by their extent.
            let mut low = [f64::MAX; 2];
            let mut high = [f64::MIN; 2];
            for uv in &mesh.uvs {
                for i in 0..2 {
                    low[i] = low[i].min(uv[i]);
                    high[i] = high[i].max(uv[i]);
                }
            }
            let extent = (high[0] - low[0]).max(high[1] - low[1]).max(1.0) as f32;
            weights.extend([UV_WEIGHT / extent; 2]);
        }
        if has_normal {
            weights.extend([NORMAL_WEIGHT; 3]);
        }
        if has_color {
            weights.extend([COLOR_WEIGHT; 3]);
        }

        let positions: Vec<[f32; 3]> = source
            .iter()
            .map(|(c, _)| {
                let p = mesh.positions[c.p as usize];
                [0, 1, 2].map(|i| (p[i] - center[i]) as f32 + 0.0)
            })
            .collect();

        let mut attributes = Vec::with_capacity(source.len() * weights.len());
        for ((corner, _), sum) in source.iter().zip(&flat_sum) {
            if has_uv {
                let uv = if corner.t == NONE { [0.0; 2] } else { mesh.uvs[corner.t as usize] };
                attributes.extend(uv.map(|v| v as f32));
            }
            if has_normal {
                let n = match corner.n {
                    NONE => [0.0; 3],
                    FLAT => unit(*sum).unwrap_or([0.0; 3]),
                    n => mesh.normals[n as usize],
                };
                attributes.extend(n.map(|v| v as f32));
            }
            if has_color {
                attributes.extend(mesh.colors[corner.p as usize]);
            }
        }

        let seam = source
            .iter()
            .map(|(c, material)| {
                let color = if has_color { mesh.colors[c.p as usize].map(f32::to_bits) } else { [0; 3] };
                (c.t, *material, color)
            })
            .collect();
        let extent = (0..3).map(|i| max[i] - min[i]).fold(0.0, f64::max);
        Self { source, positions, attributes, weights, seam, indices, center, extent, has_uv, has_normal }
    }

    fn simplify(&self, target: usize, relaxed: bool) -> Solved {
        // meshoptimizer reads one lock entry per vertex; the array must never be shorter.
        let mut locks = vec![SimplifyVertex::None; self.positions.len()];
        let mut options = SimplifyOptions::LockBorder;
        if relaxed {
            options |= SimplifyOptions::Permissive;
            let mut first: HashMap<[u32; 3], Seam> = HashMap::new();
            let mut split: std::collections::HashSet<[u32; 3]> = Default::default();
            for (p, seam) in self.positions.iter().zip(&self.seam) {
                let key = p.map(f32::to_bits);
                if *first.entry(key).or_insert(*seam) != *seam {
                    split.insert(key);
                }
            }
            for (lock, p) in locks.iter_mut().zip(&self.positions) {
                if split.contains(&p.map(f32::to_bits)) {
                    *lock = SimplifyVertex::Protect;
                }
            }
        }

        let mut solved = Solved { indices: self.indices.clone(), positions: self.positions.clone(), attributes: self.attributes.clone() };
        // No error limit: the ratio decides, as with the Python app.
        let count = meshopt::simplify_with_update(
            &mut solved.indices,
            &mut solved.positions,
            &mut solved.attributes,
            &self.weights,
            self.weights.len() * std::mem::size_of::<f32>(),
            Some(&locks),
            target * 3,
            f32::MAX,
            options,
            None,
        );
        solved.indices.truncate(count);
        solved
    }

    /// The mesh the surviving faces describe. Values meshoptimizer did not touch are taken from
    /// the source as they are, so an unmoved vertex keeps every digit.
    fn rebuild(&self, mesh: &Mesh, solved: &Solved) -> Mesh {
        let stride = self.weights.len();
        let digits = 6 - if self.extent > 0.0 { self.extent.log10().floor() as i32 } else { 0 };
        let step = 10f64.powi(digits.clamp(-12, 12));
        let colored = !mesh.colors.is_empty();
        // Tiled or not, an adjusted UV stays within the range the model uses.
        let mut uv_low = [f64::MAX; 2];
        let mut uv_high = [f64::MIN; 2];
        for uv in &mesh.uvs {
            for i in 0..2 {
                uv_low[i] = uv_low[i].min(uv[i]);
                uv_high[i] = uv_high[i].max(uv[i]);
            }
        }

        let mut out = Mesh { material_names: mesh.material_names.clone(), single: mesh.single, ..Default::default() };
        // One entry per wedge; compact() merges the equal ones afterwards.
        let mut corners_of: Vec<Corner> = Vec::with_capacity(self.source.len());
        for (w, (corner, _)) in self.source.iter().enumerate() {
            let before = &self.attributes[w * stride..(w + 1) * stride];
            let after = &solved.attributes[w * stride..(w + 1) * stride];
            let moved = |at: usize, len: usize| before[at..at + len] != after[at..at + len];

            let original = mesh.positions[corner.p as usize];
            out.positions.push(if solved.positions[w] == self.positions[w] {
                original
            } else {
                std::array::from_fn(|i| ((self.center[i] + f64::from(solved.positions[w][i])) * step).round() / step)
            });
            let mut at = 0;
            let mut t = NONE;
            if self.has_uv {
                if corner.t != NONE {
                    let source = mesh.uvs[corner.t as usize];
                    t = out.uvs.len() as u32;
                    out.uvs.push(if moved(at, 2) {
                        std::array::from_fn(|i| {
                            let v = (f64::from(after[at + i]) * 1e6).round() / 1e6;
                            if v.is_finite() { v.clamp(uv_low[i], uv_high[i]) } else { source[i] }
                        })
                    } else {
                        source
                    });
                }
                at += 2;
            }
            let mut n = NONE;
            if self.has_normal {
                if corner.n == FLAT {
                    n = FLAT;
                } else if corner.n != NONE {
                    let source = mesh.normals[corner.n as usize];
                    n = out.normals.len() as u32;
                    let adjusted = moved(at, 3).then(|| unit(std::array::from_fn(|i| f64::from(after[at + i])))).flatten();
                    out.normals.push(adjusted.map_or(source, |a| a.map(|v| (v * 1e6).round() / 1e6)));
                }
                at += 3;
            }
            if colored {
                let source = mesh.colors[corner.p as usize];
                out.colors.push(if moved(at, 3) {
                    std::array::from_fn(|i| (after[at + i].clamp(0.0, 1.0) * 1e5).round() / 1e5)
                } else {
                    source
                });
            }
            corners_of.push(Corner { p: w as u32, t, n });
        }

        for face in solved.indices.chunks_exact(3) {
            let wedges = [face[0], face[1], face[2]].map(|i| i as usize);
            let mut corners = wedges.map(|w| corners_of[w]);
            // Seams keep a face inside one material; majority vote covers the relaxed pass.
            let [a, b, c] = wedges.map(|w| self.source[w].1);
            let material = if b == c { b } else { a };
            let points = corners.map(|c| out.positions[c.p as usize]);
            if points[0] == points[1] || points[1] == points[2] || points[0] == points[2] {
                continue;
            }
            if corners.iter().any(|c| c.n == FLAT) {
                let n = match face_normal(points) {
                    Some(normal) => {
                        out.normals.push(normal.map(|v| (v * 1e6).round() / 1e6));
                        (out.normals.len() - 1) as u32
                    }
                    None => NONE,
                };
                for corner in corners.iter_mut().filter(|c| c.n == FLAT) {
                    corner.n = n;
                }
            }
            out.triangles.push(Triangle { corners, material });
        }
        if out.triangles.is_empty() {
            return mesh.clone();
        }
        out.compact()
    }
}

fn face_normal(p: [[f64; 3]; 3]) -> Option<[f64; 3]> {
    let a = [0, 1, 2].map(|i| p[1][i] - p[0][i]);
    let b = [0, 1, 2].map(|i| p[2][i] - p[0][i]);
    unit([a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]])
}

pub fn unit(v: [f64; 3]) -> Option<[f64; 3]> {
    let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (length > 0.0 && length.is_finite()).then(|| v.map(|c| c / length))
}

/// The normal each triangle corner contributes to the topology: an index into `mesh.normals`,
/// `NONE`, or `FLAT`. Decided corner by corner, so a flat-shaded part and a smooth part of one
/// model are each treated as what they are.
fn corner_normals(mesh: &Mesh) -> Vec<[u32; 3]> {
    // Exporters repeat a vertex normal with tiny differences, which would look like hard edges.
    let mut first_like: HashMap<[i32; 3], u32> = HashMap::new();
    let group: Vec<u32> = mesh
        .normals
        .iter()
        .enumerate()
        .map(|(i, n)| *first_like.entry(n.map(|v| (v * 512.0).round() as i32)).or_insert(i as u32))
        .collect();

    // Positions where the model has more than one normal.
    let mut seen = vec![NONE; mesh.positions.len()];
    let mut split = vec![false; mesh.positions.len()];
    let groups: Vec<[u32; 3]> = mesh
        .triangles
        .iter()
        .map(|t| t.corners.map(|c| if c.n == NONE { NONE } else { group[c.n as usize] }))
        .collect();
    for (triangle, normals) in mesh.triangles.iter().zip(&groups) {
        for (corner, &n) in triangle.corners.iter().zip(normals) {
            let first = &mut seen[corner.p as usize];
            if *first == NONE {
                *first = n;
            } else if n != NONE && *first != n {
                split[corner.p as usize] = true;
            }
        }
    }

    // Flat shading: one normal over the whole face (which points the face's way), at a vertex
    // whose neighbours have another.
    mesh.triangles
        .iter()
        .zip(groups)
        .map(|(triangle, normals)| {
            if normals[0] == NONE || normals[0] != normals[1] || normals[1] != normals[2] {
                return normals;
            }
            let face = face_normal(triangle.corners.map(|c| mesh.positions[c.p as usize]));
            let own = unit(mesh.normals[normals[0] as usize]);
            let aligned = face.zip(own).is_some_and(|(f, n)| f[0] * n[0] + f[1] * n[1] + f[2] * n[2] > 0.5);
            std::array::from_fn(|i| if aligned && split[triangle.corners[i].p as usize] { FLAT } else { normals[i] })
        })
        .collect()
}

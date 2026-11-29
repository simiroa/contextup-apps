//! STL (ASCII and binary). Only positions: facet normals would make every edge a seam.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use anyhow::{ensure, Context, Result};

use crate::mesh::{Corner, Mesh, Model, Triangle, NONE};

pub fn load(path: &Path) -> Result<Model> {
    let mut reader = BufReader::new(File::open(path).with_context(|| format!("cannot open {}", path.display()))?);
    // read_stl merges identical vertices, which turns the triangle soup into a connected mesh.
    let stl = stl_io::read_stl(&mut reader).context("invalid STL")?;
    let mut mesh = Mesh {
        positions: stl.vertices.iter().map(|v| [0, 1, 2].map(|i| f64::from(v.0[i] + 0.0))).collect(),
        single: true,
        ..Default::default()
    };
    for face in &stl.faces {
        ensure!(face.vertices.iter().all(|&i| i < mesh.positions.len()), "invalid STL");
        let corners = face.vertices.map(|i| Corner { p: i as u32, t: NONE, n: NONE });
        mesh.triangles.push(Triangle { corners, material: NONE });
    }
    Ok(Model { mesh, ..Default::default() })
}

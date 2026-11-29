//! OFF (ASCII), with the usual prefixes: ST (texture coordinates), C (colours), N (normals).

use std::path::Path;

use anyhow::{bail, ensure, Context, Result};

use super::read_text;
use crate::mesh::{Corner, Mesh, Model, Triangle, NONE};

pub fn load(path: &Path) -> Result<Model> {
    let text = read_text(path)?;
    let mut lines = text.lines().map(|l| l.split('#').next().unwrap_or("").trim()).filter(|l| !l.is_empty());

    let head = lines.next().context("the OFF file is empty")?;
    let mut words = head.split_whitespace();
    let magic = words.next().unwrap_or_default();
    let prefix = magic.strip_suffix("OFF").context("not an OFF file")?;
    let (textured, rest) = prefix.strip_prefix("ST").map_or((false, prefix), |r| (true, r));
    let (colored, rest) = rest.strip_prefix('C').map_or((false, rest), |r| (true, r));
    let (normals, rest) = rest.strip_prefix('N').map_or((false, rest), |r| (true, r));
    ensure!(rest.is_empty(), "this OFF variant ({magic}) is not supported");

    let mut counts: Vec<&str> = words.collect();
    if counts.first() == Some(&"BINARY") {
        bail!("binary OFF is not supported");
    }
    if counts.is_empty() {
        counts = lines.next().context("the OFF file has no counts")?.split_whitespace().collect();
    }
    let count = |i: usize| counts.get(i).and_then(|v| v.parse::<usize>().ok()).context("the OFF counts are invalid");
    let (vertex_count, face_count) = (count(0)?, count(1)?);

    let numbers = |line: &str| -> Result<Vec<f64>> {
        line.split_whitespace().map(|v| v.parse().with_context(|| format!("not a number in the OFF file: {v}"))).collect()
    };

    let mut mesh = Mesh::default();
    for _ in 0..vertex_count {
        let v = numbers(lines.next().context("the OFF file ends inside the vertex list")?)?;
        let fixed = 3 + if normals { 3 } else { 0 };
        let uv_len = if textured { 2 } else { 0 };
        ensure!(v.len() >= fixed + uv_len, "an OFF vertex line is too short");
        mesh.positions.push([v[0], v[1], v[2]]);
        if normals {
            mesh.normals.push([v[3], v[4], v[5]]);
        }
        if colored {
            // Whatever sits between position/normal and UV is the colour (RGB or RGBA).
            let c = &v[fixed..v.len() - uv_len];
            let color = if c.len() >= 3 { [c[0], c[1], c[2]] } else { [1.0; 3] };
            // Integers go up to 255, floats up to 1.
            let scale = if color.iter().any(|&x| x > 1.0) { 255.0 } else { 1.0 };
            mesh.colors.push(color.map(|x| (x / scale) as f32));
        }
        if textured {
            mesh.uvs.push([v[v.len() - 2], v[v.len() - 1]]);
        }
    }

    for _ in 0..face_count {
        let line = lines.next().context("the OFF file ends inside the face list")?;
        let mut words = line.split_whitespace();
        let size: usize = words.next().and_then(|v| v.parse().ok()).context("an OFF face is invalid")?;
        let indices: Vec<usize> = words
            .take(size)
            .map(|v| v.parse::<usize>().ok().filter(|&i| i < mesh.positions.len()))
            .collect::<Option<_>>()
            .context("an OFF face refers to a vertex that does not exist")?;
        ensure!(indices.len() == size, "an OFF face is too short");
        let corner = |i: usize| {
            let p = indices[i] as u32;
            Corner { p, t: if textured { p } else { NONE }, n: if normals { p } else { NONE } }
        };
        for i in 1..size.saturating_sub(1) {
            mesh.triangles.push(Triangle { corners: [corner(0), corner(i), corner(i + 1)], material: NONE });
        }
    }
    Ok(Model { mesh, ..Default::default() })
}

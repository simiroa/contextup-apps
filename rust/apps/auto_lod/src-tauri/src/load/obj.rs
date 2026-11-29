//! OBJ (geometry through tobj) with its MTL files, which are kept as text.

use std::cell::Cell;
use std::collections::HashMap;
use std::io::Cursor;
use std::path::Path;

use anyhow::{anyhow, Result};

use super::read_text;
use crate::mesh::{Corner, Mesh, Model, Triangle, Warning, NONE};
use crate::mtl;

pub fn load(path: &Path) -> Result<Model> {
    // Join continued lines; tobj reads line by line.
    let text = read_text(path)?.replace("\\\r\n", " ").replace("\\\n", " ");
    let dir = path.parent().unwrap_or(Path::new("."));

    // tobj drops the material of a `usemtl` it cannot find in a library. Give it every name the
    // file uses, so faces keep their material even when the MTL is missing; the MTL itself is
    // copied as text below.
    let mut names: Vec<String> = Vec::new();
    let mut libraries: Vec<&str> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some((key, rest)) = line.split_once(char::is_whitespace) {
            let rest = rest.trim();
            if key == "usemtl" && !rest.is_empty() && !names.iter().any(|n| n == rest) {
                names.push(rest.to_string());
            }
            if key == "mtllib" && !rest.is_empty() && !libraries.contains(&rest) {
                libraries.push(rest);
            }
        }
    }

    let given = Cell::new(false);
    let stand_in = |_: &Path| {
        if given.replace(true) {
            return Ok((Vec::new(), Default::default()));
        }
        let materials = names.iter().map(|n| tobj::Material { name: n.clone(), ..Default::default() }).collect();
        let index = names.iter().enumerate().map(|(i, n)| (n.clone(), i)).collect::<HashMap<_, _>>();
        Ok((materials, index.into_iter().collect()))
    };
    // tobj asks for the library only on `mtllib`, splits `usemtl` at a space only (not a tab)
    // and rejects an empty one; some exporters write both.
    let mut body = String::from("mtllib stand-in.mtl\n");
    for line in text.lines() {
        let line = line.trim();
        match line.split_once(char::is_whitespace) {
            Some(("usemtl", name)) => {
                body.push_str("usemtl ");
                body.push_str(name.trim());
            }
            _ if line == "usemtl" => {}
            _ => body.push_str(line),
        }
        body.push('\n');
    }
    let mut reader = Cursor::new(body);
    let options = tobj::LoadOptions { triangulate: true, ignore_points: true, ignore_lines: true, ..Default::default() };
    let (models, _) = tobj::load_obj_buf(&mut reader, &options, stand_in).map_err(|e| anyhow!("invalid OBJ: {e}"))?;

    let mut mesh = Mesh { material_names: names.clone(), ..Default::default() };
    let colored = models.iter().any(|m| !m.mesh.vertex_color.is_empty());
    for model in &models {
        let part = &model.mesh;
        let (base_p, base_t, base_n) = (mesh.positions.len(), mesh.uvs.len(), mesh.normals.len());
        mesh.positions.extend(part.positions.chunks_exact(3).map(|p| [p[0], p[1], p[2]]));
        if colored {
            let mut colors = part.vertex_color.chunks_exact(3).map(|c| [c[0] as f32, c[1] as f32, c[2] as f32]);
            mesh.colors.extend((0..part.positions.len() / 3).map(|_| colors.next().unwrap_or([1.0; 3])));
        }
        mesh.uvs.extend(part.texcoords.chunks_exact(2).map(|t| [t[0], t[1]]));
        mesh.normals.extend(part.normals.chunks_exact(3).map(|n| [n[0], n[1], n[2]]));
        let material = part.material_id.filter(|&m| m < names.len()).map_or(NONE, |m| m as u32);
        let index = |indices: &[u32], i: usize, base: usize| indices.get(i).map_or(NONE, |&v| (base + v as usize) as u32);
        for face in 0..part.indices.len() / 3 {
            let corners = [0, 1, 2].map(|k| {
                let i = face * 3 + k;
                Corner {
                    p: index(&part.indices, i, base_p),
                    t: index(&part.texcoord_indices, i, base_t),
                    n: index(&part.normal_indices, i, base_n),
                }
            });
            mesh.triangles.push(Triangle { corners, material });
        }
    }

    let mut result = Model { mesh, ..Default::default() };
    for entry in libraries {
        // A name with spaces, or several names on one line: try the whole line first.
        let files: Vec<&str> = if dir.join(entry).is_file() { vec![entry] } else { entry.split_whitespace().collect() };
        for file in files {
            let library = dir.join(file);
            match read_text(&library) {
                Ok(text) => {
                    let mtl_dir = library.parent().unwrap_or(dir);
                    mtl::parse(&text, mtl_dir, dir, &mut result.materials, &mut result.warnings);
                }
                Err(_) => result.warnings.push(Warning::MissingMtl { name: file.to_string() }),
            }
        }
    }
    Ok(result)
}

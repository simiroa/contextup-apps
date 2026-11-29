//! PLY (ASCII and binary), including MeshLab's per-face UVs and `comment TextureFile`.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use anyhow::{anyhow, bail, ensure, Context, Result};
use ply_rs_bw::parser::Parser;
use ply_rs_bw::ply::{DefaultElement, Property};

use super::one_line;
use crate::mesh::{Corner, Mesh, Model, TextureRef, TextureSource, Triangle, Warning, NONE};
use crate::mtl;

fn number(element: &DefaultElement, names: &[&str]) -> Option<f64> {
    let property = names.iter().find_map(|n| element.get(&n.to_string()))?;
    Some(match *property {
        Property::Char(v) => v.into(),
        Property::UChar(v) => v.into(),
        Property::Short(v) => v.into(),
        Property::UShort(v) => v.into(),
        Property::Int(v) => v.into(),
        Property::UInt(v) => v.into(),
        Property::Float(v) => v.into(),
        Property::Double(v) => v,
        _ => return None,
    })
}

/// A colour channel in 0..1, from whichever integer or float type the file uses.
fn channel(element: &DefaultElement, names: &[&str]) -> Option<f32> {
    let property = names.iter().find_map(|n| element.get(&n.to_string()))?;
    Some(match *property {
        Property::UChar(v) => f32::from(v) / 255.0,
        Property::UShort(v) => f32::from(v) / 65535.0,
        Property::Float(v) => v,
        Property::Double(v) => v as f32,
        _ => return None,
    })
}

fn list(element: &DefaultElement, names: &[&str]) -> Option<Vec<f64>> {
    let property = names.iter().find_map(|n| element.get(&n.to_string()))?;
    Some(match property {
        Property::ListChar(v) => v.iter().map(|&x| x.into()).collect(),
        Property::ListUChar(v) => v.iter().map(|&x| x.into()).collect(),
        Property::ListShort(v) => v.iter().map(|&x| x.into()).collect(),
        Property::ListUShort(v) => v.iter().map(|&x| x.into()).collect(),
        Property::ListInt(v) => v.iter().map(|&x| x.into()).collect(),
        Property::ListUInt(v) => v.iter().map(|&x| x.into()).collect(),
        Property::ListFloat(v) => v.iter().map(|&x| x.into()).collect(),
        Property::ListDouble(v) => v.clone(),
        _ => return None,
    })
}

pub fn load(path: &Path) -> Result<Model> {
    let mut reader = BufReader::new(File::open(path).with_context(|| format!("cannot open {}", path.display()))?);
    let ply = Parser::<DefaultElement>::new().read_ply(&mut reader).map_err(|e| anyhow!("invalid PLY: {e}"))?;

    let vertices = ply.payload.get("vertex").context("the PLY has no vertices")?;
    let faces = ply.payload.get("face").context("the PLY has no faces (a point cloud cannot be decimated)")?;
    let first = vertices.first();
    let has = |names: &[&str]| first.is_some_and(|v| number(v, names).is_some());

    const U: [&str; 4] = ["s", "u", "texture_u", "texture_s"];
    const V: [&str; 4] = ["t", "v", "texture_v", "texture_t"];
    const RED: [&str; 2] = ["red", "diffuse_red"];
    let (has_uv, has_normal, has_color) = (has(&U) && has(&V), has(&["nx"]), has(&RED));

    let single = first.is_some_and(|v| matches!(v.get(&"x".to_string()), Some(Property::Float(_))));
    let mut mesh = Mesh { single, ..Default::default() };
    for vertex in vertices {
        let get = |name: &str| number(vertex, &[name]).with_context(|| format!("a vertex has no {name}"));
        mesh.positions.push([get("x")?, get("y")?, get("z")?]);
        if has_color {
            let get = |names: &[&str]| channel(vertex, names).unwrap_or(1.0);
            mesh.colors.push([get(&RED), get(&["green", "diffuse_green"]), get(&["blue", "diffuse_blue"])]);
        }
        if has_uv {
            mesh.uvs.push([number(vertex, &U).unwrap_or(0.0), number(vertex, &V).unwrap_or(0.0)]);
        }
        if has_normal {
            let get = |name: &str| number(vertex, &[name]).unwrap_or(0.0);
            mesh.normals.push([get("nx"), get("ny"), get("nz")]);
        }
    }

    // MeshLab writes the texture names as header comments; `texnumber` picks one per face.
    let textures: Vec<String> = ply
        .header
        .comments
        .iter()
        .filter_map(|c| c.trim().strip_prefix("TextureFile "))
        .map(|name| one_line(name).replace('\\', "/"))
        .collect();

    let count = mesh.positions.len();
    let mut uses_texture = vec![false; textures.len()];
    for face in faces {
        let indices = list(face, &["vertex_indices", "vertex_index"]).context("a face has no vertex list")?;
        if indices.len() < 3 {
            continue;
        }
        ensure!(indices.iter().all(|&i| i >= 0.0 && (i as usize) < count && i.fract() == 0.0), "a face refers to a vertex that does not exist");
        // Per-face (wedge) UVs take priority over per-vertex ones.
        let wedge = list(face, &["texcoord"]).filter(|t| t.len() >= indices.len() * 2);
        let texture = number(face, &["texnumber"]).unwrap_or(0.0).max(0.0) as usize;
        let material = if (wedge.is_some() || has_uv) && texture < textures.len() {
            uses_texture[texture] = true;
            mesh.material(&format!("material_{texture}"))
        } else {
            NONE
        };
        let uv_base = mesh.uvs.len();
        if let Some(wedge) = &wedge {
            mesh.uvs.extend((0..indices.len()).map(|i| [wedge[i * 2], wedge[i * 2 + 1]]));
        }
        let corner = |i: usize| {
            let p = indices[i] as u32;
            Corner {
                p,
                t: if wedge.is_some() { (uv_base + i) as u32 } else if has_uv { p } else { NONE },
                n: if has_normal { p } else { NONE },
            }
        };
        for i in 1..indices.len() - 1 {
            mesh.triangles.push(Triangle { corners: [corner(0), corner(i), corner(i + 1)], material });
        }
    }
    if mesh.triangles.is_empty() {
        bail!("the PLY has no faces (a point cloud cannot be decimated)");
    }

    let mut model = Model { mesh, ..Default::default() };
    let dir = path.parent().unwrap_or(Path::new("."));
    for (index, written) in textures.iter().enumerate() {
        if !uses_texture[index] {
            continue;
        }
        let source = match mtl::locate(written, &[dir]) {
            Some(file) => TextureSource::File(file),
            None => {
                model.warnings.push(Warning::MissingTexture { name: written.clone() });
                TextureSource::Missing
            }
        };
        let texture = model.materials.texture(TextureRef { written: written.clone(), source });
        model.materials.text(format!("newmtl material_{index}"));
        model.materials.text("Kd 1 1 1");
        model.materials.map("map_Kd", texture);
    }
    Ok(model)
}

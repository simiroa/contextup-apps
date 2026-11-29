//! FBX through ufbx: every mesh instance flattened into world space (the file's own units and
//! axes), with base colour, normal and emissive textures.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{anyhow, bail, Context, Result};

use super::one_line;
use crate::mesh::{Corner, Mesh, Model, TextureRef, TextureSource, Triangle, Warning, NONE};
use crate::mtl;
use crate::simplify::unit;

pub fn load(path: &Path) -> Result<Model> {
    let filename = path.to_str().context("the file name is not valid text")?;
    let scene = ufbx::load_file(filename, ufbx::LoadOpts::default()).map_err(|e| anyhow!("invalid FBX: {}", e.description))?;

    let mut model = Model::default();
    let mut materials: HashMap<u32, u32> = HashMap::new();
    let colored = scene.nodes.iter().filter_map(|n| n.mesh.as_ref()).any(|m| m.vertex_color.exists);

    for node in &scene.nodes {
        let Some(source) = node.mesh.as_ref() else { continue };
        let matrix = node.geometry_to_world;
        let determinant = matrix.m00 * (matrix.m11 * matrix.m22 - matrix.m12 * matrix.m21)
            - matrix.m01 * (matrix.m10 * matrix.m22 - matrix.m12 * matrix.m20)
            + matrix.m02 * (matrix.m10 * matrix.m21 - matrix.m11 * matrix.m20);
        let mirrored = determinant < 0.0;
        let normal_matrix = ufbx::matrix_for_normals(&matrix);

        // Per-instance materials win over the mesh's own.
        let local: Vec<u32> = if node.materials.is_empty() { &source.materials } else { &node.materials }
            .iter()
            .map(|material| {
                let id = material.element.element_id;
                *materials.entry(id).or_insert_with(|| add_material(&mut model, material, path))
            })
            .collect();

        let mut triangle = Vec::new();
        for (face_index, face) in source.faces.iter().enumerate() {
            let count = ufbx::triangulate_face_vec(&mut triangle, source, *face) as usize;
            let material = source
                .face_material
                .get(face_index)
                .and_then(|&i| local.get(i as usize))
                .copied()
                .unwrap_or(NONE);
            for corners in triangle.chunks_exact(3).take(count) {
                let mut out = [Corner { p: 0, t: NONE, n: NONE }; 3];
                for (slot, &index) in out.iter_mut().zip(corners) {
                    let index = index as usize;
                    let mesh: &mut Mesh = &mut model.mesh;
                    let position = source
                        .vertex_position
                        .indices
                        .get(index)
                        .and_then(|&i| source.vertex_position.values.get(i as usize))
                        .context("invalid FBX: a vertex is missing")?;
                    let p = ufbx::transform_position(&matrix, *position);
                    slot.p = mesh.positions.len() as u32;
                    mesh.positions.push([p.x, p.y, p.z]);
                    if colored {
                        let color = source
                            .vertex_color
                            .exists
                            .then(|| source.vertex_color.indices.get(index))
                            .flatten()
                            .and_then(|&i| source.vertex_color.values.get(i as usize))
                            .map_or([1.0; 3], |c| [c.x as f32, c.y as f32, c.z as f32]);
                        mesh.colors.push(color);
                    }
                    if source.vertex_uv.exists {
                        if let Some(uv) = source.vertex_uv.indices.get(index).and_then(|&i| source.vertex_uv.values.get(i as usize)) {
                            slot.t = mesh.uvs.len() as u32;
                            mesh.uvs.push([uv.x, uv.y]);
                        }
                    }
                    if source.vertex_normal.exists {
                        if let Some(n) = source.vertex_normal.indices.get(index).and_then(|&i| source.vertex_normal.values.get(i as usize)) {
                            let n = ufbx::transform_direction(&normal_matrix, *n);
                            if let Some(n) = unit([n.x, n.y, n.z]) {
                                slot.n = mesh.normals.len() as u32;
                                mesh.normals.push(n);
                            }
                        }
                    }
                }
                if mirrored {
                    out.swap(1, 2);
                }
                model.mesh.triangles.push(Triangle { corners: out, material });
            }
        }
    }
    if model.mesh.triangles.is_empty() {
        bail!("the FBX has no polygon meshes");
    }
    Ok(model)
}

fn add_material(model: &mut Model, material: &ufbx::Material, path: &Path) -> u32 {
    let base_name = one_line(&material.element.name);
    let base_name = if base_name.is_empty() { "material".to_string() } else { base_name };
    let mut name = base_name.clone();
    let mut n = 1;
    while model.mesh.material_names.contains(&name) {
        name = format!("{base_name}_{n}");
        n += 1;
    }
    model.materials.text(format!("newmtl {name}"));
    let diffuse = if material.fbx.diffuse_color.has_value { &material.fbx.diffuse_color } else { &material.pbr.base_color };
    if diffuse.has_value {
        let c = diffuse.value_vec4;
        model.materials.text(format!("Kd {} {} {}", c.x as f32, c.y as f32, c.z as f32));
    }

    let pick = |a: &ufbx::MaterialMap, b: &ufbx::MaterialMap| a.texture.as_ref().or(b.texture.as_ref()).map(|t| texture_ref(t, path));
    let textures = [
        ("map_Kd", pick(&material.pbr.base_color, &material.fbx.diffuse_color)),
        ("map_Bump", pick(&material.fbx.normal_map, &material.pbr.normal_map)),
        ("map_Ke", pick(&material.pbr.emission_color, &material.fbx.emission_color)),
    ];
    for (key, reference) in textures {
        let Some(reference) = reference else { continue };
        if matches!(reference.source, TextureSource::Missing) {
            let warning = Warning::MissingTexture { name: reference.written.clone() };
            if !model.warnings.contains(&warning) {
                model.warnings.push(warning);
            }
        }
        let id = model.materials.texture(reference);
        model.materials.map(key, id);
    }
    model.mesh.material(&name)
}

fn texture_ref(texture: &ufbx::Texture, path: &Path) -> TextureRef {
    let dir = path.parent().unwrap_or(Path::new("."));
    let slashed = |s: &str| one_line(s).replace('\\', "/");
    let relative = slashed(&texture.relative_filename);
    let absolute = slashed(&texture.absolute_filename);
    let filename = slashed(&texture.filename);
    let written = [&relative, &filename, &absolute].into_iter().find(|s| !s.is_empty()).cloned().unwrap_or_default();

    if !texture.content.is_empty() {
        let name = Path::new(&written).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "texture.png".into());
        return TextureRef { written: name.clone(), source: TextureSource::Bytes { name, data: texture.content.to_vec() } };
    }
    let found = [&relative, &absolute, &filename].into_iter().find_map(|s| mtl::locate(s, &[dir]));
    match found {
        Some(file) => TextureRef { written, source: TextureSource::File(file) },
        None => TextureRef { written, source: TextureSource::Missing },
    }
}

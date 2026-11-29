//! glTF / GLB: the default scene flattened to one mesh in world space (bind pose), with base
//! colour, normal and emissive textures.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{bail, ensure, Context, Result};
use base64::Engine;
use gltf::accessor::{DataType, Dimensions};
use gltf::image::Source;
use gltf::mesh::Mode;

use super::one_line;
use crate::mesh::{Corner, Model, TextureRef, TextureSource, Triangle, Warning, NONE};
use crate::simplify::unit;

type Matrix = [[f64; 4]; 4]; // column-major, as glTF

const IDENTITY: Matrix = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];

fn multiply(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|c| std::array::from_fn(|r| (0..4).map(|k| a[k][r] * b[c][k]).sum()))
}

fn data_uri(uri: &str) -> Option<(&str, &str)> {
    uri.strip_prefix("data:")?.split_once(";base64,")
}

fn decode_base64(data: &str) -> Result<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(data).context("invalid base64 data in the glTF")
}

fn relative_path(dir: &Path, uri: &str) -> Result<PathBuf> {
    ensure!(!uri.contains("://"), "the glTF refers to an online file: {uri}");
    Ok(dir.join(urlencoding::decode(uri).context("invalid file name in the glTF")?.as_ref()))
}

/// The gltf crate reads accessors without checking their type or size, so check both here:
/// a broken file must be an error, not a crash.
fn check(accessor: &gltf::Accessor, buffers: &[Vec<u8>], dimensions: &[Dimensions], types: &[DataType]) -> Result<()> {
    ensure!(dimensions.contains(&accessor.dimensions()) && types.contains(&accessor.data_type()), "unsupported data type in the glTF");
    ensure!(accessor.count() > 0 && accessor.count() < 100_000_000, "an empty or oversized accessor in the glTF");
    ensure!(accessor.sparse().is_none(), "sparse glTF accessors are not supported");
    let view = accessor.view().context("a glTF accessor has no data")?;
    let size = accessor.size();
    let stride = view.stride().unwrap_or(size);
    let end = stride
        .checked_mul(accessor.count() - 1)
        .and_then(|v| v.checked_add(accessor.offset()))
        .and_then(|v| v.checked_add(size));
    let buffer = buffers.get(view.buffer().index()).context("a glTF buffer is missing")?;
    let view_end = view.offset().checked_add(view.length());
    ensure!(
        stride >= size && end.is_some_and(|e| e <= view.length()) && view_end.is_some_and(|e| e <= buffer.len()),
        "a glTF accessor points outside its buffer"
    );
    Ok(())
}

pub fn load(path: &Path) -> Result<Model> {
    let gltf = gltf::Gltf::open(path).context("invalid glTF")?;
    let document = gltf.document;
    let mut blob = gltf.blob;
    let dir = path.parent().unwrap_or(Path::new("."));

    let mut buffers = Vec::new();
    for buffer in document.buffers() {
        let data = match buffer.source() {
            gltf::buffer::Source::Bin => blob.take().context("the GLB has no binary chunk")?,
            gltf::buffer::Source::Uri(uri) => match data_uri(uri) {
                Some((_, data)) => decode_base64(data)?,
                None => {
                    let file = relative_path(dir, uri)?;
                    std::fs::read(&file).with_context(|| format!("cannot open {}", file.display()))?
                }
            },
        };
        ensure!(data.len() >= buffer.length(), "a glTF buffer is shorter than declared");
        buffers.push(data);
    }

    // Every (mesh node, world matrix) of the default scene.
    let mut instances = Vec::new();
    let scene = document.default_scene().or_else(|| document.scenes().next());
    match scene {
        Some(scene) => {
            let mut stack: Vec<(gltf::Node, Matrix, usize)> = scene.nodes().map(|n| (n, IDENTITY, 0)).collect();
            stack.reverse();
            // Counted, because a broken file can link its nodes into a loop.
            let mut visits = 0;
            while let Some((node, parent, depth)) = stack.pop() {
                visits += 1;
                ensure!(depth < 256 && visits < 100_000, "the glTF node tree is too deep or loops");
                let local = node.transform().matrix().map(|c| c.map(f64::from));
                let world = multiply(&parent, &local);
                if let Some(mesh) = node.mesh() {
                    // glTF: a skinned mesh's vertices are already in place; its node is ignored.
                    instances.push((mesh, if node.skin().is_some() { IDENTITY } else { world }));
                }
                let mut children: Vec<_> = node.children().map(|c| (c, world, depth + 1)).collect();
                children.reverse();
                stack.extend(children);
            }
        }
        None => instances.extend(document.meshes().map(|m| (m, IDENTITY))),
    }

    let mut model = Model::default();
    model.mesh.single = true;
    let mut materials: HashMap<usize, u32> = HashMap::new();
    let colored = instances
        .iter()
        .flat_map(|(m, _)| m.primitives())
        .any(|p| p.get(&gltf::Semantic::Colors(0)).is_some());

    for (gltf_mesh, world) in &instances {
        // The linear part, its cofactor matrix (for normals) and its determinant.
        let m = |r: usize, c: usize| world[c][r];
        let cofactor = |r: usize, c: usize| {
            let (r1, r2, c1, c2) = ((r + 1) % 3, (r + 2) % 3, (c + 1) % 3, (c + 2) % 3);
            m(r1, c1) * m(r2, c2) - m(r1, c2) * m(r2, c1)
        };
        let determinant: f64 = (0..3).map(|c| m(0, c) * cofactor(0, c)).sum();
        let mirrored = determinant < 0.0;

        for primitive in gltf_mesh.primitives() {
            let mode = primitive.mode();
            if !matches!(mode, Mode::Triangles | Mode::TriangleStrip | Mode::TriangleFan) {
                continue; // points and lines
            }
            let mesh = &mut model.mesh;
            let material = primitive.material();
            let base_info = material.pbr_metallic_roughness().base_color_texture();
            let uv_set = base_info.as_ref().map_or(0, |i| i.tex_coord());

            let Some(positions) = primitive.get(&gltf::Semantic::Positions) else { continue };
            check(&positions, &buffers, &[Dimensions::Vec3], &[DataType::F32])?;
            let count = positions.count();
            let attribute = |semantic: gltf::Semantic, dimensions: &[Dimensions], types: &[DataType]| -> Result<bool> {
                let Some(accessor) = primitive.get(&semantic) else { return Ok(false) };
                check(&accessor, &buffers, dimensions, types)?;
                ensure!(accessor.count() == count, "glTF vertex attributes differ in length");
                Ok(true)
            };
            let normalized = [DataType::F32, DataType::U8, DataType::U16];
            let has_normal = attribute(gltf::Semantic::Normals, &[Dimensions::Vec3], &[DataType::F32])?;
            let has_uv = attribute(gltf::Semantic::TexCoords(uv_set), &[Dimensions::Vec2], &normalized)?;
            let has_color = attribute(gltf::Semantic::Colors(0), &[Dimensions::Vec3, Dimensions::Vec4], &normalized)?;
            if let Some(indices) = primitive.indices() {
                check(&indices, &buffers, &[Dimensions::Scalar], &[DataType::U8, DataType::U16, DataType::U32])?;
            }

            let reader = primitive.reader(|buffer| buffers.get(buffer.index()).map(Vec::as_slice));
            let (base_p, base_t, base_n) = (mesh.positions.len(), mesh.uvs.len(), mesh.normals.len());
            for p in reader.read_positions().context("unreadable glTF positions")? {
                let p = p.map(f64::from);
                mesh.positions.push(std::array::from_fn(|r| m(r, 0) * p[0] + m(r, 1) * p[1] + m(r, 2) * p[2] + world[3][r]));
            }
            if has_normal {
                for n in reader.read_normals().context("unreadable glTF normals")? {
                    let n = n.map(f64::from);
                    let turned: [f64; 3] = std::array::from_fn(|r| (0..3).map(|c| cofactor(r, c) * n[c]).sum());
                    let turned = if mirrored { turned.map(|v| -v) } else { turned };
                    mesh.normals.push(unit(turned).unwrap_or([0.0; 3]));
                }
            }
            if has_uv {
                let transform = base_info.as_ref().and_then(|i| i.texture_transform());
                for uv in reader.read_tex_coords(uv_set).context("unreadable glTF UVs")?.into_f32() {
                    let [mut u, mut v] = uv.map(f64::from);
                    if let Some(t) = &transform {
                        let [ox, oy] = t.offset().map(f64::from);
                        let [sx, sy] = t.scale().map(f64::from);
                        let (sin, cos) = f64::from(t.rotation()).sin_cos();
                        let (a, b) = (u * sx, v * sy);
                        (u, v) = (cos * a + sin * b + ox, -sin * a + cos * b + oy);
                    }
                    // glTF puts the UV origin top-left, OBJ bottom-left.
                    mesh.uvs.push([u, 1.0 - v]);
                }
            }
            if colored {
                if has_color {
                    for c in reader.read_colors(0).context("unreadable glTF colours")?.into_rgb_f32() {
                        mesh.colors.push(c);
                    }
                } else {
                    mesh.colors.extend(std::iter::repeat_n([1.0; 3], count));
                }
            }

            let list: Vec<usize> = match reader.read_indices() {
                Some(indices) => indices.into_u32().map(|i| i as usize).collect(),
                None => (0..count).collect(),
            };
            ensure!(list.iter().all(|&i| i < count), "a glTF index points outside the vertices");

            let material = match material.index() {
                Some(index) => match materials.get(&index) {
                    Some(&id) => id,
                    None => {
                        let id = add_material(&mut model, &material, index, dir, path, &buffers)?;
                        materials.insert(index, id);
                        id
                    }
                },
                None => NONE,
            };

            let mesh = &mut model.mesh;
            let corner = |i: usize| Corner {
                p: (base_p + i) as u32,
                t: if has_uv { (base_t + i) as u32 } else { NONE },
                n: if has_normal { (base_n + i) as u32 } else { NONE },
            };
            let mut push = |a: usize, b: usize, c: usize| {
                if a == b || b == c || a == c {
                    return;
                }
                let (b, c) = if mirrored { (c, b) } else { (b, c) };
                mesh.triangles.push(Triangle { corners: [corner(a), corner(b), corner(c)], material });
            };
            match mode {
                Mode::Triangles => list.chunks_exact(3).for_each(|t| push(t[0], t[1], t[2])),
                Mode::TriangleStrip => {
                    for (i, t) in list.windows(3).enumerate() {
                        if i % 2 == 0 {
                            push(t[0], t[1], t[2]);
                        } else {
                            push(t[1], t[0], t[2]);
                        }
                    }
                }
                _ => {
                    for t in list.windows(2).skip(1) {
                        push(list[0], t[0], t[1]);
                    }
                }
            }
        }
    }
    if model.mesh.triangles.is_empty() {
        bail!("the glTF scene has no triangles");
    }
    Ok(model)
}

/// Append one material to the MTL and return its index in the mesh.
fn add_material(
    model: &mut Model,
    material: &gltf::Material,
    index: usize,
    dir: &Path,
    path: &Path,
    buffers: &[Vec<u8>],
) -> Result<u32> {
    let mut name = material.name().map(one_line).filter(|n| !n.is_empty()).unwrap_or_else(|| format!("material_{index}"));
    while model.mesh.material_names.contains(&name) {
        name = format!("{name}_{index}");
    }
    let pbr = material.pbr_metallic_roughness();
    let [r, g, b, a] = pbr.base_color_factor();
    let lib = &mut model.materials;
    lib.text(format!("newmtl {name}"));
    lib.text(format!("Kd {r} {g} {b}"));
    if a < 1.0 {
        lib.text(format!("d {a}"));
    }
    let emissive = material.emissive_factor();
    if emissive != [0.0; 3] {
        lib.text(format!("Ke {} {} {}", emissive[0], emissive[1], emissive[2]));
    }

    let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let textures = [
        ("map_Kd", pbr.base_color_texture().map(|i| i.texture())),
        ("map_Bump", material.normal_texture().map(|i| i.texture())),
        ("map_Ke", material.emissive_texture().map(|i| i.texture())),
    ];
    for (key, texture) in textures {
        let Some(texture) = texture else { continue };
        let image = texture.source();
        let image_name = image.name().map(one_line).filter(|n| !n.is_empty()).unwrap_or_else(|| format!("{stem}_tex{}", image.index()));
        let embedded = |mime: &str, data: Vec<u8>| {
            let extension = match mime {
                "image/jpeg" => "jpg",
                "image/webp" => "webp",
                "image/ktx2" => "ktx2",
                _ => "png",
            };
            let base = image_name.trim_end_matches(&format!(".{extension}"));
            let name = format!("{base}.{extension}");
            TextureRef { written: name.clone(), source: TextureSource::Bytes { name, data } }
        };
        let reference = match image.source() {
            Source::View { view, mime_type } => {
                let buffer = buffers.get(view.buffer().index()).context("a glTF buffer is missing")?;
                let data = view
                    .offset()
                    .checked_add(view.length())
                    .and_then(|end| buffer.get(view.offset()..end))
                    .context("a glTF image points outside its buffer")?;
                embedded(mime_type, data.to_vec())
            }
            Source::Uri { uri, mime_type } => match data_uri(uri) {
                Some((mime, data)) => embedded(mime_type.unwrap_or(mime), decode_base64(data)?),
                None => {
                    let file = relative_path(dir, uri)?;
                    let written = urlencoding::decode(uri).map(|s| s.into_owned()).unwrap_or_else(|_| uri.to_string());
                    let source = if file.is_file() {
                        TextureSource::File(file)
                    } else {
                        let warning = Warning::MissingTexture { name: written.clone() };
                        if !model.warnings.contains(&warning) {
                            model.warnings.push(warning);
                        }
                        TextureSource::Missing
                    };
                    TextureRef { written, source }
                }
            },
        };
        let id = model.materials.texture(reference);
        model.materials.map(key, id);
    }
    Ok(model.mesh.material(&name))
}

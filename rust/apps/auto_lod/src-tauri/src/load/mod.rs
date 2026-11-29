//! Model readers. Each returns the mesh as triangles with separate position/UV/normal pools, in
//! OBJ conventions (UV origin bottom-left), with its materials.

mod fbx;
mod gltf;
mod obj;
mod off;
mod ply;
mod stl;

use std::path::Path;

use anyhow::{bail, Context, Result};

use crate::mesh::Model;

/// The extensions the app accepts (and the manifest's context menu lists).
pub const SUPPORTED: [&str; 7] = ["obj", "ply", "stl", "off", "gltf", "glb", "fbx"];

fn extension(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

pub fn is_supported(path: &Path) -> bool {
    SUPPORTED.contains(&extension(path).as_str())
}

/// Read a model and validate it: what this returns is safe to index without further checks.
pub fn load(path: &Path) -> Result<Model> {
    let mut model = match extension(path).as_str() {
        "obj" => obj::load(path),
        "ply" => ply::load(path),
        "stl" => stl::load(path),
        "off" => off::load(path),
        "gltf" | "glb" => gltf::load(path),
        "fbx" => fbx::load(path),
        other => bail!("unsupported format: .{other}"),
    }
    .context("cannot read the model")?;
    model.mesh.check()?;
    model.mesh.clean();
    model.mesh = model.mesh.compact();
    Ok(model)
}

/// Text files: UTF-8, else the Korean Windows code page (old exporters), else lossy UTF-8.
fn read_text(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path).with_context(|| format!("cannot open {}", path.display()))?;
    Ok(decode(&bytes))
}

fn decode(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => {
            let (text, _, failed) = encoding_rs::EUC_KR.decode(bytes);
            if failed {
                String::from_utf8_lossy(bytes).into_owned()
            } else {
                text.into_owned()
            }
        }
    }
}

/// A material or file name that fits on one line.
fn one_line(name: &str) -> String {
    name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().trim().to_string()
}

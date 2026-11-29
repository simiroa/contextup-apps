//! Writing the LOD chain: one shared MTL with its textures, and one OBJ per level.

use std::collections::HashMap;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result};

use crate::mesh::{MaterialLib, Mesh, MtlLine, TextureSource, NONE};

/// Files and folders this run created, so a cancelled chain can be taken away again.
#[derive(Default)]
pub struct Created {
    files: Vec<PathBuf>,
    dirs: Vec<PathBuf>,
}

impl Created {
    pub fn folder(&mut self, path: PathBuf) {
        self.dirs.push(path);
    }

    /// Remove only what was created here; anything else in the folder keeps it alive.
    pub fn remove(self) {
        for file in self.files.iter().rev() {
            let _ = fs::remove_file(file);
        }
        for dir in self.dirs.iter().rev() {
            let _ = fs::remove_dir(dir);
        }
    }

    fn make_dirs(&mut self, dir: &Path) -> io::Result<()> {
        if dir.is_dir() {
            return Ok(());
        }
        if let Some(parent) = dir.parent() {
            self.make_dirs(parent)?;
        }
        fs::create_dir(dir)?;
        self.dirs.push(dir.to_path_buf());
        Ok(())
    }
}

pub fn lod_name(stem: &str, level: u32) -> String {
    format!("{stem}_LOD{level}.obj")
}

/// Copy the textures into `dir` and write the MTL there. Returns its name, if the model has
/// materials. Relative texture paths keep their sub-folders; others are copied beside the LODs.
pub fn materials(dir: &Path, stem: &str, levels: u32, lib: &MaterialLib, created: &mut Created) -> Result<Option<String>> {
    if lib.is_empty() {
        return Ok(None);
    }
    // `mtllib` may list several files separated by spaces, so the name has none.
    let mtl_name = format!("{}.mtl", stem.split_whitespace().collect::<Vec<_>>().join("_"));

    // Lower-cased destination -> what was put there (Windows file names ignore case).
    let mut taken: HashMap<String, usize> = (0..levels).map(|l| (lod_name(stem, l).to_lowercase(), usize::MAX)).collect();
    taken.insert(mtl_name.to_lowercase(), usize::MAX);

    let mut references = Vec::with_capacity(lib.textures.len());
    for (index, texture) in lib.textures.iter().enumerate() {
        let wanted = match &texture.source {
            TextureSource::Missing => {
                references.push(texture.written.clone());
                continue;
            }
            TextureSource::File(file) => relative_inside(&texture.written)
                .unwrap_or_else(|| PathBuf::from(file.file_name().unwrap_or_default())),
            TextureSource::Bytes { name, .. } => PathBuf::from(safe_name(name)),
        };
        let mut destination = wanted.clone();
        let mut reuse = false;
        for n in 1.. {
            match taken.get(&slashes(&destination).to_lowercase()) {
                None => break,
                Some(&other) if other != usize::MAX && same_source(&lib.textures[other].source, &texture.source) => {
                    reuse = true;
                    break;
                }
                Some(_) => destination = numbered(&wanted, n),
            }
        }
        if !reuse {
            let path = dir.join(&destination);
            if let Some(parent) = path.parent() {
                created.make_dirs(parent).with_context(|| format!("cannot create {}", parent.display()))?;
            }
            match &texture.source {
                TextureSource::File(file) => fs::copy(file, &path).map(drop),
                TextureSource::Bytes { data, .. } => fs::write(&path, data),
                TextureSource::Missing => unreachable!("handled above"),
            }
            .with_context(|| format!("cannot write {}", path.display()))?;
            created.files.push(path);
            taken.insert(slashes(&destination).to_lowercase(), index);
        }
        references.push(slashes(&destination));
    }

    let path = dir.join(&mtl_name);
    let mut text = String::new();
    for line in &lib.lines {
        match line {
            MtlLine::Text(line) => text.push_str(line),
            MtlLine::Map { prefix, texture } => {
                text.push_str(prefix);
                text.push(' ');
                text.push_str(&references[*texture]);
            }
        }
        text.push('\n');
    }
    fs::write(&path, text).with_context(|| format!("cannot write {}", path.display()))?;
    created.files.push(path);
    Ok(Some(mtl_name))
}

fn same_source(a: &TextureSource, b: &TextureSource) -> bool {
    match (a, b) {
        // One file can be written both as `../a.png` and as an absolute path.
        (TextureSource::File(a), TextureSource::File(b)) => a == b || matches!((fs::canonicalize(a), fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b),
        (TextureSource::Bytes { data: a, .. }, TextureSource::Bytes { data: b, .. }) => a == b,
        _ => false,
    }
}

/// `textures/skin.png` stays where it is; absolute paths and paths leading outside do not.
fn relative_inside(written: &str) -> Option<PathBuf> {
    let mut path = PathBuf::new();
    for component in Path::new(written).components() {
        match component {
            Component::Normal(part) => path.push(part),
            Component::CurDir => {}
            _ => return None,
        }
    }
    (!path.as_os_str().is_empty()).then_some(path)
}

/// A file name from inside a model file, safe to create on Windows.
fn safe_name(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = name.chars().map(|c| if c.is_control() || "<>:\"|?*".contains(c) { '_' } else { c }).collect();
    let clean = clean.trim().trim_end_matches('.');
    if clean.is_empty() {
        "texture".into()
    } else {
        clean.to_string()
    }
}

fn numbered(path: &Path, n: u32) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let extension = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    path.with_file_name(format!("{stem}_{n}{extension}"))
}

fn slashes(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// The shortest text that reads back as the same number at the source's precision.
struct Num(f64, bool);

impl fmt::Display for Num {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Num(value, true) => write!(f, "{}", *value as f32),
            Num(value, false) => write!(f, "{value}"),
        }
    }
}

pub fn obj(path: &Path, mesh: &Mesh, mtl_name: Option<&str>, created: &mut Created) -> Result<()> {
    let file = File::create(path).with_context(|| format!("cannot write {}", path.display()))?;
    created.files.push(path.to_path_buf());
    write_obj(&mut BufWriter::new(file), mesh, mtl_name).with_context(|| format!("cannot write {}", path.display()))
}

fn write_obj(out: &mut impl Write, mesh: &Mesh, mtl_name: Option<&str>) -> io::Result<()> {
    writeln!(out, "# Auto LOD {}: {} triangles", env!("CARGO_PKG_VERSION"), mesh.triangles.len())?;
    if let Some(name) = mtl_name {
        writeln!(out, "mtllib {name}")?;
    }
    let num = |v: f64| Num(v, mesh.single);
    for (i, p) in mesh.positions.iter().enumerate() {
        write!(out, "v {} {} {}", num(p[0]), num(p[1]), num(p[2]))?;
        if let Some(c) = mesh.colors.get(i) {
            write!(out, " {} {} {}", c[0], c[1], c[2])?;
        }
        writeln!(out)?;
    }
    for uv in &mesh.uvs {
        writeln!(out, "vt {} {}", num(uv[0]), num(uv[1]))?;
    }
    for n in &mesh.normals {
        writeln!(out, "vn {} {} {}", num(n[0]), num(n[1]), num(n[2]))?;
    }
    let mut material = NONE;
    for triangle in &mesh.triangles {
        if triangle.material != material {
            material = triangle.material;
            if let Some(name) = mesh.material_names.get(material as usize) {
                writeln!(out, "usemtl {name}")?;
            }
        }
        out.write_all(b"f")?;
        for c in triangle.corners {
            let p = c.p + 1;
            match (c.t != NONE, c.n != NONE) {
                (true, true) => write!(out, " {p}/{}/{}", c.t + 1, c.n + 1)?,
                (true, false) => write!(out, " {p}/{}", c.t + 1)?,
                (false, true) => write!(out, " {p}//{}", c.n + 1)?,
                (false, false) => write!(out, " {p}")?,
            }
        }
        writeln!(out)?;
    }
    out.flush()
}

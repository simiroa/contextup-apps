//! One model in, one `<stem>_lod` folder out. The behaviour of the Python `AutoLodService`:
//! LOD0 is the model re-saved as OBJ, every later level decimates the one before it.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{bail, Context, Result};

use crate::mesh::Warning;
use crate::{load, simplify, write};

pub const DEFAULT_RATIO: f64 = 0.5;
pub const DEFAULT_LEVELS: u32 = 6;

#[derive(Debug, Clone)]
pub struct Settings {
    /// Share of the triangles each level keeps from the level before.
    pub ratio: f64,
    /// Number of files, LOD0 included.
    pub levels: u32,
    /// Where the `<stem>_lod` folder goes; next to the model when empty.
    pub output_dir: Option<PathBuf>,
}

impl Settings {
    pub fn new(ratio: f64, levels: i64, output_dir: Option<PathBuf>) -> Self {
        let ratio = if ratio.is_finite() { ratio.clamp(0.05, 0.95) } else { DEFAULT_RATIO };
        Self { ratio, levels: levels.clamp(1, 10) as u32, output_dir }
    }
}

#[derive(Debug)]
pub struct Chain {
    pub folder: PathBuf,
    /// Triangle count per level, LOD0 first.
    pub triangles: Vec<usize>,
    pub warnings: Vec<Warning>,
}

#[derive(Debug)]
pub enum Outcome {
    Done(Chain),
    Cancelled,
}

/// `progress` gets 0..1 for this file. Cancelling is checked between the steps and leaves no
/// half-written chain behind.
pub fn run(source: &Path, settings: &Settings, cancel: &AtomicBool, progress: &mut dyn FnMut(f64)) -> Result<Outcome> {
    let cancelled = || cancel.load(Ordering::SeqCst);
    if cancelled() {
        return Ok(Outcome::Cancelled);
    }
    let stem = source.file_stem().context("the file has no name")?.to_string_lossy().into_owned();
    let parent = match &settings.output_dir {
        Some(dir) => dir.clone(),
        None => source.parent().context("the file has no folder")?.to_path_buf(),
    };

    // Load before creating anything, so a bad file leaves no empty folder.
    let model = load::load(source)?;
    let steps = f64::from(settings.levels) + 1.0;
    progress(1.0 / steps);
    if cancelled() {
        return Ok(Outcome::Cancelled);
    }

    let folder = new_folder(&parent, &format!("{stem}_lod"))?;
    let mut created = write::Created::default();
    created.folder(folder.clone());
    let mtl = write::materials(&folder, &stem, settings.levels, &model.materials, &mut created)?;

    let mut warnings = model.warnings;
    let mut triangles = Vec::new();
    let mut mesh = model.mesh;
    let mut stalled = false;
    for level in 0..settings.levels {
        if level > 0 {
            let next = simplify::decimate(&mesh, settings.ratio);
            // More than 10% above the target: say so once, but still write every level.
            let target = mesh.triangles.len() as f64 * settings.ratio;
            if !stalled && next.triangles.len() as f64 > target * 1.1 + 2.0 {
                stalled = true;
                warnings.push(Warning::Stalled { level, triangles: next.triangles.len() });
            }
            mesh = next;
        }
        if cancelled() {
            created.remove();
            return Ok(Outcome::Cancelled);
        }
        write::obj(&folder.join(write::lod_name(&stem, level)), &mesh, mtl.as_deref(), &mut created)?;
        triangles.push(mesh.triangles.len());
        progress((f64::from(level) + 2.0) / steps);
    }
    Ok(Outcome::Done(Chain { folder, triangles, warnings }))
}

/// `name`, or `name_01`, `name_02`, …: an earlier chain is never overwritten.
fn new_folder(parent: &Path, name: &str) -> Result<PathBuf> {
    fs::create_dir_all(parent).with_context(|| format!("cannot create {}", parent.display()))?;
    for n in 0..1000 {
        let candidate = match n {
            0 => parent.join(name),
            n => parent.join(format!("{name}_{n:02}")),
        };
        match fs::create_dir(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e).with_context(|| format!("cannot create {}", candidate.display())),
        }
    }
    bail!("too many {name} folders in {}", parent.display())
}

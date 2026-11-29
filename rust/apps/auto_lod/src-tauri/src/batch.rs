//! The file list and the run over it: which paths are accepted, and what the window is told
//! while the models are processed one after another.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;

use crate::job::{self, Outcome, Settings};
use crate::load;
use crate::mesh::Warning;

#[derive(Debug, Serialize, PartialEq)]
pub struct FileEntry {
    pub path: String,
    pub name: String,
}

/// Existing model files only, without duplicates (Windows paths ignore case).
pub fn entries(paths: impl IntoIterator<Item = PathBuf>) -> Vec<FileEntry> {
    let mut seen = HashSet::new();
    paths
        .into_iter()
        .map(|p| std::path::absolute(&p).unwrap_or(p))
        .filter(|p| p.is_file() && load::is_supported(p))
        .filter(|p| seen.insert(p.to_string_lossy().to_lowercase()))
        .map(|p| FileEntry {
            name: p.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            path: p.to_string_lossy().into_owned(),
        })
        .collect()
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    Started { path: String, index: usize, total: usize },
    /// `overall` is 0..1 across the whole batch.
    Progress { path: String, overall: f64 },
    Done { path: String, folder: String, triangles: Vec<usize>, warnings: Vec<Warning> },
    Failed { path: String, error: String },
    Cancelled { path: String },
}

#[derive(Debug, Default, Serialize)]
pub struct Summary {
    pub done: usize,
    pub failed: usize,
    pub total: usize,
    pub cancelled: bool,
}

/// One bad file does not stop the others; cancelling does.
pub fn run(files: &[String], settings: &Settings, cancel: &AtomicBool, emit: &mut dyn FnMut(Event)) -> Summary {
    let total = files.len();
    let mut summary = Summary { total, ..Default::default() };
    for (index, path) in files.iter().enumerate() {
        if cancel.load(Ordering::SeqCst) {
            summary.cancelled = true;
            break;
        }
        emit(Event::Started { path: path.clone(), index, total });
        let outcome = job::run(path.as_ref(), settings, cancel, &mut |part| {
            emit(Event::Progress { path: path.clone(), overall: (index as f64 + part) / total as f64 })
        });
        match outcome {
            Ok(Outcome::Done(chain)) => {
                summary.done += 1;
                log::info!("{path}: {:?} triangles in {}", chain.triangles, chain.folder.display());
                emit(Event::Done {
                    path: path.clone(),
                    folder: chain.folder.to_string_lossy().into_owned(),
                    triangles: chain.triangles,
                    warnings: chain.warnings,
                });
            }
            Ok(Outcome::Cancelled) => {
                summary.cancelled = true;
                emit(Event::Cancelled { path: path.clone() });
                break;
            }
            Err(error) => {
                summary.failed += 1;
                log::error!("{path}: {error:#}");
                emit(Event::Failed { path: path.clone(), error: format!("{error:#}") });
            }
        }
    }
    summary
}

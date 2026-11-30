//! Batches on disk. The state lives in the app's data folder (`jobs/<id>/job.json`), the
//! Markdown in the batch's output folder. Everything is written as soon as it changes, so a
//! closed or crashed app continues where it was.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use serde::{de::DeserializeOwned, Serialize};

use crate::model::{Job, Settings, Status};

/// Write through a temporary file, so a crash leaves the old content.
pub fn write(path: &Path, content: &[u8]) -> Result<()> {
    let parent = path.parent().context("no parent folder")?;
    fs::create_dir_all(parent)?;
    let temp = path.with_extension("tmp");
    let mut file = fs::File::create(&temp)?;
    file.write_all(content)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temp, path).with_context(|| format!("cannot write {}", path.display()))
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    write(path, &serde_json::to_vec(value)?)
}

#[derive(Debug, Clone)]
pub struct Store {
    root: PathBuf,
}

/// Held while a window works on a batch; a second window cannot open the same one.
pub struct Lock {
    _file: fs::File,
}

impl Store {
    pub fn new(data_dir: &Path) -> Self {
        Self { root: data_dir.to_path_buf() }
    }

    pub fn settings(&self) -> Settings {
        read_json(&self.root.join("settings.json")).unwrap_or_default()
    }

    pub fn save_settings(&self, settings: &Settings) -> Result<()> {
        write_json(&self.root.join("settings.json"), settings)
    }

    pub fn dir(&self, id: &str) -> PathBuf {
        self.root.join("jobs").join(id)
    }

    pub fn thumb(&self, id: &str, page: u32) -> PathBuf {
        self.dir(id).join("thumbs").join(format!("{page}.jpg"))
    }

    /// The second engine's reading of a part, kept for the review screen.
    pub fn other(&self, id: &str, file: &str) -> PathBuf {
        self.dir(id).join("other").join(file)
    }

    pub fn lock(&self, id: &str) -> Option<Lock> {
        fs::create_dir_all(self.dir(id)).ok()?;
        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(false);
        #[cfg(windows)]
        std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 0);
        options.open(self.dir(id).join("lock")).ok().map(|file| Lock { _file: file })
    }

    pub fn load(&self, id: &str) -> Option<Job> {
        let mut job: Job = read_json(&self.dir(id).join("job.json"))?;
        // A page that was being read when the app stopped starts over.
        for page in &mut job.pages {
            if page.status == Status::Reading {
                page.status = Status::Waiting;
            }
        }
        Some(job)
    }

    pub fn save(&self, job: &Job) -> Result<()> {
        write_json(&self.dir(&job.id).join("job.json"), job)
    }

    /// (id, name, pages), newest first.
    pub fn list(&self) -> Vec<(String, String, usize)> {
        let mut jobs: Vec<(String, String, usize)> = fs::read_dir(self.root.join("jobs"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| self.load(&entry.file_name().to_string_lossy()))
            .map(|job| (job.id, job.name, job.pages.len()))
            .collect();
        jobs.sort_by(|a, b| b.0.cmp(&a.0));
        jobs
    }

    /// A new, empty batch. Its output folder sits next to `first` and never reuses a folder
    /// that already holds something.
    pub fn create(&self, first: &Path) -> Result<Job> {
        let millis = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
        let mut id = format!("{millis:015}");
        let mut extra = 0;
        while self.dir(&id).exists() {
            extra += 1;
            id = format!("{millis:015}-{extra}");
        }
        let name = if first.is_dir() { first.file_name() } else { first.file_stem() }
            .map_or_else(|| "scan".into(), |n| n.to_string_lossy().into_owned());
        let parent = first.parent().context("no parent folder")?;
        let job = Job { id, output: free_folder(parent, &format!("{name}_scan")), name, next_page: 1, pages: Vec::new() };
        self.save(&job)?;
        Ok(job)
    }
}

fn free_folder(parent: &Path, name: &str) -> PathBuf {
    let used = |path: &Path| fs::read_dir(path).map(|mut entries| entries.next().is_some()).unwrap_or(path.exists());
    let mut candidate = parent.join(name);
    let mut number = 2;
    while used(&candidate) {
        candidate = parent.join(format!("{name}_{number}"));
        number += 1;
    }
    candidate
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Page;

    #[test]
    fn a_batch_comes_back_and_a_half_read_page_waits_again() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let first = dir.path().join("책.pdf");
        let mut job = store.create(&first).unwrap();
        assert_eq!(job.name, "책");
        assert_eq!(job.output, dir.path().join("책_scan"));
        job.pages.push(Page { id: 1, status: Status::Reading, ..Default::default() });
        job.pages.push(Page { id: 2, status: Status::Done, ..Default::default() });
        store.save(&job).unwrap();
        let back = store.load(&job.id).unwrap();
        assert_eq!(back.pages.iter().map(|p| p.status).collect::<Vec<_>>(), [Status::Waiting, Status::Done]);
        assert_eq!(store.list(), [(job.id.clone(), "책".to_string(), 2)]);
    }

    #[test]
    fn an_output_folder_with_files_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("a_scan")).unwrap();
        fs::write(dir.path().join("a_scan/book.md"), "mine").unwrap();
        let job = Store::new(&dir.path().join("data")).create(&dir.path().join("a.png")).unwrap();
        assert_eq!(job.output, dir.path().join("a_scan_2"));
    }

    #[cfg(windows)]
    #[test]
    fn only_one_window_holds_a_batch() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let held = store.lock("x").unwrap();
        assert!(store.lock("x").is_none());
        drop(held);
        assert!(store.lock("x").is_some());
    }
}

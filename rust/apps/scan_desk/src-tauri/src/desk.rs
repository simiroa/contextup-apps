//! The open batch and the one worker thread. The worker looks at new pages first, then reads
//! waiting pages while scanning is on. It holds one picture at a time, and each page is written
//! to disk as soon as it is read.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use serde::Serialize;

use crate::engine::{self, Reading};
use crate::model::{Engine, EngineKind, Fix, Job, Page, Part, Problem, Settings, Split, Status};
use crate::store::{self, Lock, Store};
use crate::{picture, tidy, winrt};

const THUMB_SIDE: u32 = 480;
const VIEW_SIDE: u32 = 1400;
/// Two readings that agree less than this are marked.
const AGREEMENT: f64 = 0.97;
/// How often to ask where the model is while a page is read.
const WATCH: std::time::Duration = std::time::Duration::from_millis(if cfg!(test) { 20 } else { 3000 });

#[derive(Default)]
struct State {
    job: Option<Job>,
    lock: Option<Lock>,
    settings: Settings,
    /// (id, name, pages) of every batch; reading them all on each change would be slow.
    jobs: Vec<(String, String, usize)>,
    running: bool,
    /// Seconds and pages of this run, for the time left.
    spent: (f64, u32),
    placement: Option<&'static str>,
    problem: Option<Problem>,
    failures: u32,
    tidying: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobEntry {
    id: String,
    name: String,
    pages: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    job: Option<Job>,
    jobs: Vec<JobEntry>,
    settings: Settings,
    running: bool,
    seconds_left: Option<u64>,
    placement: Option<&'static str>,
    problem: Option<Problem>,
    tidying: bool,
}

#[derive(Serialize)]
pub struct Text {
    pub text: String,
    pub other: Option<String>,
}

pub struct Desk {
    store: Store,
    state: Mutex<State>,
    wake: Condvar,
    cancel: AtomicBool,
    /// Tells the window that something changed.
    changed: Box<dyn Fn() + Send + Sync>,
}

fn io(error: impl ToString) -> Problem {
    Problem::new("file", error)
}

/// How alike two readings are, 0..1, ignoring spacing and Markdown marks.
pub fn agreement(a: &str, b: &str) -> f64 {
    let bare = |t: &str| t.chars().filter(|c| !c.is_whitespace() && !"#*_|>`-:".contains(*c)).take(12_000).collect::<Vec<char>>();
    let (a, b) = (bare(a), bare(b));
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    let mut row = vec![0u32; b.len() + 1];
    for &x in &a {
        let mut diagonal = 0;
        for (j, &y) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = if x == y { diagonal + 1 } else { above.max(row[j]) };
            diagonal = above;
        }
    }
    2.0 * f64::from(row[b.len()]) / (a.len() + b.len()) as f64
}

pub fn part_name(page: u32, index: usize, of: usize) -> String {
    if of > 1 { format!("p{page:04}-{}.md", index + 1) } else { format!("p{page:04}.md") }
}

/// Problems that every following page would hit too.
fn stops_the_run(problem: &Problem) -> bool {
    matches!(problem.kind.as_str(), "not_downloaded" | "engine_off" | "no_model" | "model_missing" | "no_recognizer" | "not_local" | "no_vision_model")
}

struct Part2 {
    flags: Vec<String>,
    text: String,
    other: Option<String>,
}

/// Read one page picture, retrying a looping model and comparing with the second engine.
fn read_part(settings: &Settings, jpeg: &[u8], cancel: &AtomicBool) -> Result<Part2, Problem> {
    let mut flags = Vec::new();
    let mut reading: Reading = engine::read(&settings.engine, jpeg, false, cancel)?;
    let model = matches!(settings.engine.kind, EngineKind::Ollama | EngineKind::Openai);
    if model && (reading.looped || reading.text.is_empty()) {
        let first_flag = if reading.looped { "looped" } else { "empty" };
        // The other engine if it is a model, else the same one told not to repeat itself.
        let again = match &settings.second {
            Some(second) if matches!(second.kind, EngineKind::Ollama | EngineKind::Openai) => engine::read(second, jpeg, false, cancel)?,
            _ => engine::read(&settings.engine, jpeg, true, cancel)?,
        };
        if !again.looped && !again.text.is_empty() {
            reading = again;
        }
        flags.push(first_flag.to_string());
    }
    if reading.looped && !flags.iter().any(|f| f == "looped") {
        flags.push("looped".into());
    }
    if reading.truncated {
        flags.push("truncated".into());
    }
    if reading.unarranged {
        flags.push("unarranged".into());
    }
    if reading.text.is_empty() && !flags.iter().any(|f| f == "empty") {
        flags.push("empty".into());
    }
    let mut other = None;
    if let Some(second) = &settings.second {
        let compared = engine::read(second, jpeg, false, cancel)?;
        if agreement(&reading.text, &compared.text) < AGREEMENT {
            flags.push("differs".into());
            other = Some(compared.text);
        }
    }
    Ok(Part2 { flags, text: reading.text, other })
}

fn read_page(settings: &Settings, page: &Page, cancel: &AtomicBool) -> Result<Vec<Part2>, Problem> {
    let pictures = picture::parts(page).map_err(|e| Problem::new("unreadable", format!("{e:#}")))?;
    pictures
        .into_iter()
        .map(|image| {
            if cancel.load(Ordering::SeqCst) {
                return Err(Problem::new("cancelled", ""));
            }
            let jpeg = picture::jpeg(&image, 90).map_err(|e| Problem::new("unreadable", e))?;
            drop(image);
            read_part(settings, &jpeg, cancel)
        })
        .collect()
}

impl Desk {
    pub fn new(data_dir: &Path, changed: impl Fn() + Send + Sync + 'static) -> Arc<Self> {
        let store = Store::new(data_dir);
        let state = State { settings: store.settings(), jobs: store.list(), ..Default::default() };
        Arc::new(Self { store, state: Mutex::new(state), wake: Condvar::new(), cancel: AtomicBool::new(false), changed: Box::new(changed) })
    }

    pub fn start_worker(self: &Arc<Self>) {
        let desk = Arc::clone(self);
        std::thread::spawn(move || loop {
            if !desk.step() {
                let state = desk.state();
                // Woken by every change; the timeout covers a wake-up sent just before waiting.
                let _ = desk.wake.wait_timeout(state, std::time::Duration::from_millis(500));
            }
        });
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn touch(&self) {
        self.wake.notify_all();
        (self.changed)();
    }

    fn save(&self, job: &Job) {
        if let Err(e) = self.store.save(job) {
            log::error!("could not save the batch: {e:#}");
        }
    }

    pub fn view(&self) -> View {
        let state = self.state();
        let jobs = state.jobs.iter().cloned().map(|(id, name, pages)| JobEntry { id, name, pages }).collect();
        let waiting = state.job.as_ref().map_or(0, |j| j.pages.iter().filter(|p| matches!(p.status, Status::Waiting | Status::Reading)).count());
        let seconds_left = (state.running && state.spent.1 > 0).then(|| (state.spent.0 / f64::from(state.spent.1) * waiting as f64) as u64);
        View {
            job: state.job.clone(),
            jobs,
            settings: state.settings.clone(),
            running: state.running,
            seconds_left,
            placement: state.placement,
            problem: state.problem.clone(),
            tidying: state.tidying,
        }
    }

    /// Do one piece of work. False when there is nothing to do.
    fn step(&self) -> bool {
        let state = self.state();
        let Some(job) = &state.job else { return false };
        let id = job.id.clone();
        if let Some(page) = job.pages.iter().find(|p| !p.prepared) {
            let page = page.clone();
            drop(state);
            self.prepare(&id, page);
            return true;
        }
        if !state.running {
            return false;
        }
        let Some(page) = job.pages.iter().find(|p| p.status == Status::Waiting).cloned() else {
            drop(state);
            self.state().running = false;
            (self.changed)();
            return false;
        };
        let settings = state.settings.clone();
        drop(state);
        self.read(&id, page, settings);
        true
    }

    fn prepare(&self, job_id: &str, page: Page) {
        let looked = picture::source(&page).and_then(|image| {
            let thumb = picture::turned(picture::shrink(image.clone(), THUMB_SIDE), page.fix.quarter_turns);
            store::write(&self.store.thumb(job_id, page.id), &picture::jpeg(&thumb, 80)?)?;
            Ok(picture::look(image, page.pdf_page.is_some()))
        });
        let mut state = self.state();
        let Some(job) = state.job.as_mut().filter(|j| j.id == job_id) else { return };
        let Some(target) = job.pages.iter_mut().find(|p| p.id == page.id) else { return };
        target.prepared = true;
        match looked {
            Ok((seen, fix)) => {
                target.seen = seen;
                // The user may have set something while the picture was being looked at.
                if target.revision == page.revision {
                    target.fix = fix;
                }
                target.flags.clear();
                if !seen.corners_found {
                    target.flags.push("no_corners".into());
                }
                if seen.one_side {
                    target.flags.push("one_side".into());
                }
                if seen.maybe_two {
                    target.flags.push("maybe_two".into());
                }
            }
            Err(e) => {
                target.status = Status::Failed;
                target.error = Some(Problem::new("unreadable", format!("{e:#}")));
            }
        }
        self.save(job);
        drop(state);
        (self.changed)();
    }

    fn read(&self, job_id: &str, page: Page, settings: Settings) {
        {
            let mut state = self.state();
            if !state.running {
                return;
            }
            self.cancel.store(false, Ordering::SeqCst);
            let Some(target) = state.job.as_mut().and_then(|j| j.pages.iter_mut().find(|p| p.id == page.id)) else { return };
            target.status = Status::Reading;
        }
        (self.changed)();
        let started = Instant::now();
        // A model on the processor takes minutes for the first page: say so while it works.
        let (finished, watching) = std::sync::mpsc::channel::<()>();
        let engine = &settings.engine;
        let result = std::thread::scope(|scope| {
            scope.spawn(move || {
                while watching.recv_timeout(WATCH) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                    if let Some(found) = engine::placement(engine) {
                        self.state().placement = Some(found);
                        (self.changed)();
                        break;
                    }
                }
            });
            let result = read_page(&settings, &page, &self.cancel);
            drop(finished);
            result
        });
        let seconds = started.elapsed().as_secs_f64();
        let placement = result.as_ref().ok().and_then(|_| engine::placement(&settings.engine));

        let mut state = self.state();
        let mut counted = false;
        let mut stop = None;
        let mut failed = false;
        if let Some(job) = state.job.as_mut().filter(|j| j.id == job_id) {
            let output = job.output.join("pages");
            if let Some(target) = job.pages.iter_mut().find(|p| p.id == page.id) {
                if target.revision != page.revision {
                    target.status = Status::Waiting;
                } else {
                    let written = result.and_then(|parts| self.write_parts(job_id, &output, target, parts));
                    match written {
                        Ok(()) => {
                            target.status = Status::Done;
                            target.error = None;
                            target.reviewed = false;
                            target.seconds = seconds;
                            counted = true;
                        }
                        Err(problem) if problem.kind == "cancelled" => target.status = Status::Waiting,
                        Err(problem) if stops_the_run(&problem) => {
                            target.status = Status::Waiting;
                            stop = Some(problem);
                        }
                        Err(problem) => {
                            log::warn!("page {}: {} {}", target.id, problem.kind, problem.detail);
                            target.status = Status::Failed;
                            target.error = Some(problem);
                            failed = true;
                        }
                    }
                }
            }
            self.save(job);
        }
        if counted {
            state.spent.0 += seconds;
            state.spent.1 += 1;
            state.failures = 0;
            state.placement = placement.or(state.placement);
        }
        if failed {
            state.failures += 1;
            // Several in a row is the engine, not the pages.
            if state.failures >= 3 {
                state.running = false;
                state.problem = Some(Problem::new("many_failures", ""));
            }
        }
        if let Some(problem) = stop {
            state.running = false;
            state.problem = Some(problem);
        }
        drop(state);
        (self.changed)();
    }

    fn write_parts(&self, job_id: &str, output: &Path, page: &mut Page, parts: Vec<Part2>) -> Result<(), Problem> {
        let count = parts.len();
        let mut written = Vec::with_capacity(count);
        for (index, part) in parts.into_iter().enumerate() {
            let file = part_name(page.id, index, count);
            store::write(&output.join(&file), format!("{}\n", part.text).as_bytes()).map_err(io)?;
            let other = part.other.is_some();
            if let Some(text) = part.other {
                store::write(&self.store.other(job_id, &file), text.as_bytes()).map_err(io)?;
            }
            written.push(Part { file, flags: part.flags, other });
        }
        // A page that was split before and is not now (or the reverse) leaves files behind.
        for old in &page.parts {
            if !written.iter().any(|p| p.file == old.file) {
                let _ = std::fs::remove_file(output.join(&old.file));
            }
        }
        page.parts = written;
        Ok(())
    }

    // ------------------------------------------------------------ what the window asks for

    /// Add files and folders to the open batch, or to a new one. Returns what was left out.
    pub fn add(&self, paths: &[PathBuf], new_batch: bool) -> Result<Vec<Problem>, Problem> {
        let files = picture::expand(paths);
        let Some(first) = paths.first().filter(|_| !files.is_empty()) else {
            return Err(Problem::new("nothing_to_add", ""));
        };
        let mut skipped = Vec::new();
        let mut pages = Vec::new();
        for file in files {
            if picture::is_pdf(&file) {
                match winrt::pdf_pages(&file) {
                    Ok(count) => pages.extend((0..count).map(|n| Page { source: file.clone(), pdf_page: Some(n), ..Default::default() })),
                    Err(e) => skipped.push(Problem::new("bad_pdf", format!("{}: {e}", file.display()))),
                }
            } else {
                pages.push(Page { source: file, ..Default::default() });
            }
        }
        if pages.is_empty() {
            return Err(skipped.into_iter().next().unwrap_or_else(|| Problem::new("nothing_to_add", "")));
        }
        let mut state = self.state();
        if new_batch || state.job.is_none() {
            let job = self.store.create(first).map_err(io)?;
            self.cancel.store(true, Ordering::SeqCst);
            state.running = false;
            state.problem = None;
            state.lock = self.store.lock(&job.id);
            state.job = Some(job);
        }
        let job = state.job.as_mut().expect("just set");
        for mut page in pages {
            page.id = job.next_page;
            job.next_page += 1;
            job.pages.push(page);
        }
        self.save(job);
        state.jobs = self.store.list();
        drop(state);
        self.touch();
        Ok(skipped)
    }

    pub fn open(&self, id: &str) -> Result<(), Problem> {
        let mut state = self.state();
        if state.job.as_ref().is_some_and(|j| j.id == id) {
            return Ok(());
        }
        let job = self.store.load(id).ok_or_else(|| Problem::new("file", "batch not found"))?;
        let lock = self.store.lock(id).ok_or_else(|| Problem::new("in_use", &job.name))?;
        self.cancel.store(true, Ordering::SeqCst);
        state.running = false;
        state.problem = None;
        state.job = Some(job);
        state.lock = Some(lock);
        state.jobs = self.store.list();
        drop(state);
        self.touch();
        Ok(())
    }

    /// Open the newest batch no other window holds.
    pub fn open_latest(&self) {
        for (id, ..) in self.store.list() {
            if self.open(&id).is_ok() {
                return;
            }
        }
    }

    fn edit(&self, ids: &[u32], change: impl Fn(&mut Page)) {
        let mut state = self.state();
        let Some(job) = state.job.as_mut() else { return };
        for page in job.pages.iter_mut().filter(|p| ids.contains(&p.id)) {
            change(page);
        }
        self.save(job);
        drop(state);
        self.touch();
    }

    fn refix(page: &mut Page, change: impl FnOnce(&mut Fix)) {
        let before = page.fix.clone();
        change(&mut page.fix);
        if page.fix != before {
            page.revision += 1;
            page.status = Status::Waiting;
            page.reviewed = false;
            page.error = None;
        }
    }

    pub fn set_fix(&self, id: u32, fix: Fix) {
        self.edit(&[id], |page| {
            Self::refix(page, |f| *f = fix.clone());
            // The user has looked at the corners and the split.
            page.flags.clear();
        });
    }

    /// The same choice for many pages; corners and cut positions stay each page's own.
    pub fn set_many(&self, ids: &[u32], raw: Option<bool>, grayscale: Option<bool>, split: Option<Split>, right_first: Option<bool>) {
        self.edit(ids, |page| {
            Self::refix(page, |f| {
                f.raw = raw.unwrap_or(f.raw);
                f.grayscale = grayscale.unwrap_or(f.grayscale);
                f.split = split.unwrap_or(f.split);
                f.right_first = right_first.unwrap_or(f.right_first);
            });
        });
    }

    pub fn rotate(&self, ids: &[u32], clockwise: bool) {
        let job_id = self.state().job.as_ref().map(|j| j.id.clone()).unwrap_or_default();
        self.edit(ids, |page| {
            Self::refix(page, |f| {
                for _ in 0..if clockwise { 1 } else { 3 } {
                    f.quarter_turns = (f.quarter_turns + 1) % 4;
                    f.corners = picture::turn_corners(f.corners);
                }
            });
            // The thumbnail is made again for the turned picture.
            let _ = std::fs::remove_file(self.store.thumb(&job_id, page.id));
        });
        // So is the guess about two pages: a book is often photographed sideways.
        for &id in ids {
            let Ok((_, _, page)) = self.page(id) else { continue };
            let Ok(found) = picture::respread(&page) else { continue };
            self.edit(&[id], |target| {
                target.seen.two = found.two;
                target.seen.maybe_two = found.maybe;
                target.fix.split_x = found.x;
                target.flags.retain(|f| f != "maybe_two");
                if found.maybe {
                    target.flags.push("maybe_two".into());
                }
            });
        }
    }

    pub fn remove(&self, ids: &[u32]) {
        let mut state = self.state();
        let Some(job) = state.job.as_mut() else { return };
        // Markdown already written stays in the output folder.
        job.pages.retain(|p| !ids.contains(&p.id));
        self.save(job);
        state.jobs = self.store.list();
        drop(state);
        self.touch();
    }

    pub fn start(&self) -> Result<(), Problem> {
        let engine = self.state().settings.engine.clone();
        let health = engine::health(&engine);
        if let Some(problem) = health.problem {
            return Err(problem);
        }
        if matches!(engine.kind, EngineKind::Ollama | EngineKind::Openai) && !health.models.iter().any(|m| m == &engine.model) {
            return Err(Problem::new("no_model", &engine.model));
        }
        let mut state = self.state();
        // Failed pages get another try.
        if let Some(job) = state.job.as_mut() {
            for page in job.pages.iter_mut().filter(|p| p.status == Status::Failed && p.prepared) {
                page.status = Status::Waiting;
            }
        }
        state.running = true;
        state.problem = None;
        state.failures = 0;
        state.spent = (0.0, 0);
        self.cancel.store(false, Ordering::SeqCst);
        drop(state);
        self.touch();
        Ok(())
    }

    pub fn pause(&self) {
        self.state().running = false;
        self.cancel.store(true, Ordering::SeqCst);
        self.touch();
    }

    pub fn rescan(&self, ids: &[u32]) {
        self.edit(ids, |page| {
            page.status = Status::Waiting;
            page.reviewed = false;
            page.error = None;
            page.revision += 1;
        });
    }

    pub fn set_reviewed(&self, id: u32) {
        self.edit(&[id], |page| page.reviewed = true);
    }

    pub fn save_settings(&self, settings: Settings) -> Result<(), Problem> {
        self.store.save_settings(&settings).map_err(io)?;
        let mut state = self.state();
        if state.settings.engine != settings.engine {
            state.placement = None;
            state.spent = (0.0, 0);
        }
        state.settings = settings;
        state.problem = None;
        drop(state);
        self.touch();
        Ok(())
    }

    /// The batch id, the output folder and the page, if it is still there.
    fn page(&self, id: u32) -> Result<(String, PathBuf, Page), Problem> {
        let state = self.state();
        let job = state.job.as_ref().ok_or_else(|| Problem::new("file", "no batch"))?;
        let page = job.pages.iter().find(|p| p.id == id).ok_or_else(|| Problem::new("file", "page not found"))?;
        Ok((job.id.clone(), job.output.clone(), page.clone()))
    }

    pub fn thumb(&self, id: u32) -> Result<Vec<u8>, Problem> {
        let (job, _, page) = self.page(id)?;
        let path = self.store.thumb(&job, id);
        if let Ok(bytes) = std::fs::read(&path) {
            return Ok(bytes);
        }
        let make = || -> anyhow::Result<Vec<u8>> {
            let small = picture::shrink(picture::source(&page)?, THUMB_SIDE);
            let bytes = picture::jpeg(&picture::turned(small, page.fix.quarter_turns), 80)?;
            store::write(&path, &bytes)?;
            Ok(bytes)
        };
        make().map_err(|e| Problem::new("unreadable", format!("{e:#}")))
    }

    /// The picture to drag corners on (`corrected` false) or the result of the correction.
    pub fn picture(&self, id: u32, corrected: bool) -> Result<Vec<u8>, Problem> {
        let (_, _, page) = self.page(id)?;
        let make = || -> anyhow::Result<Vec<u8>> {
            let small = picture::shrink(picture::source(&page)?, VIEW_SIDE);
            let shown = if corrected { picture::corrected(small, &page.fix)? } else { picture::turned(small, page.fix.quarter_turns) };
            picture::jpeg(&shown, 85)
        };
        make().map_err(|e| Problem::new("unreadable", format!("{e:#}")))
    }

    fn part(&self, id: u32, index: usize) -> Result<(String, PathBuf, Part), Problem> {
        let (job, output, page) = self.page(id)?;
        let part = page.parts.get(index).ok_or_else(|| Problem::new("file", "not scanned yet"))?;
        Ok((job, output.join("pages").join(&part.file), part.clone()))
    }

    pub fn text(&self, id: u32, index: usize) -> Result<Text, Problem> {
        let (job, path, part) = self.part(id, index)?;
        let text = std::fs::read_to_string(&path).map_err(io)?;
        let other = part.other.then(|| std::fs::read_to_string(self.store.other(&job, &part.file)).ok()).flatten();
        Ok(Text { text, other })
    }

    pub fn save_text(&self, id: u32, index: usize, text: &str) -> Result<(), Problem> {
        let (_, path, _) = self.part(id, index)?;
        store::write(&path, text.as_bytes()).map_err(io)
    }

    /// Write book.md and index.md; with `ai`, add the model's outline to the index.
    pub fn tidy(&self, ai: bool) -> Result<PathBuf, Problem> {
        let (output, sheets, engine) = {
            let state = self.state();
            let job = state.job.as_ref().ok_or_else(|| Problem::new("file", "no batch"))?;
            let sheets: Vec<tidy::Sheet> = job
                .pages
                .iter()
                .filter(|p| p.status == Status::Done)
                .flat_map(|p| &p.parts)
                .map(|part| {
                    let text = std::fs::read_to_string(job.output.join("pages").join(&part.file)).map_err(io)?;
                    Ok(tidy::Sheet { file: part.file.clone(), text })
                })
                .collect::<Result<_, Problem>>()?;
            if sheets.is_empty() {
                return Err(Problem::new("nothing_scanned", ""));
            }
            if ai && state.running {
                // Two models at once would only slow both down.
                return Err(Problem::new("busy", ""));
            }
            (job.output.clone(), sheets, state.settings.engine.clone())
        };
        store::write(&output.join("book.md"), tidy::book(&sheets).as_bytes()).map_err(io)?;
        let mut index = tidy::index(&sheets);
        if ai {
            self.state().tidying = true;
            self.cancel.store(false, Ordering::SeqCst);
            (self.changed)();
            let outline = self.outline(&engine, &sheets);
            self.state().tidying = false;
            (self.changed)();
            index = format!("{index}\n## AI 목차 (확인 필요) / AI outline (check it)\n\n{}\n", outline?);
        }
        store::write(&output.join("index.md"), index.as_bytes()).map_err(io)?;
        Ok(output)
    }

    fn outline(&self, engine: &Engine, sheets: &[tidy::Sheet]) -> Result<String, Problem> {
        let mut parts = Vec::new();
        for prompt in tidy::outline_prompts(sheets) {
            let reply = engine::ask(engine, &prompt, None, false, &self.cancel)?;
            if reply.looped || reply.text.is_empty() {
                return Err(Problem::new("engine_error", "the model gave no usable outline"));
            }
            parts.push(reply.text);
        }
        Ok(parts.join("\n"))
    }

    pub fn output(&self) -> Option<PathBuf> {
        self.state().job.as_ref().map(|j| j.output.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    /// A stand-in Ollama: answers every chat with `pages` in turn.
    fn server(pages: Vec<&'static str>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        std::thread::spawn(move || {
            let mut next = 0;
            for stream in listener.incoming().flatten() {
                let mut reader = BufReader::new(stream);
                let (mut head, mut length) = (String::new(), 0);
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = n.trim().parse().unwrap_or(0);
                    }
                    head.push_str(&line);
                }
                let mut sent = vec![0; length];
                let _ = reader.read_exact(&mut sent);
                let body = if head.starts_with("GET /api/tags") {
                    r#"{"models":[{"name":"m","capabilities":["vision"]}]}"#.to_string()
                } else if head.starts_with("GET /api/ps") {
                    r#"{"models":[{"name":"m","size":10,"size_vram":0}]}"#.to_string()
                } else {
                    let page = pages[next.min(pages.len() - 1)];
                    next += 1;
                    format!("{}\n{}\n", serde_json::json!({"message":{"content":page},"done":false}), serde_json::json!({"done":true}))
                };
                let reply = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = reader.get_mut().write_all(reply.as_bytes());
            }
        });
        url
    }

    fn picture_file(dir: &Path, name: &str) -> PathBuf {
        let path = dir.join(name);
        image::RgbImage::from_pixel(300, 400, image::Rgb([230, 230, 230])).save(&path).unwrap();
        path
    }

    fn desk(dir: &Path, url: String) -> Arc<Desk> {
        let desk = Desk::new(&dir.join("data"), || {});
        let engine = Engine { kind: EngineKind::Ollama, model: "m".into(), url };
        desk.save_settings(Settings { engine, second: None }).unwrap();
        desk
    }

    fn run(desk: &Desk) {
        while desk.step() {}
    }

    #[test]
    fn pages_are_read_written_resumed_and_put_together() {
        let dir = tempfile::tempdir().unwrap();
        let files = [picture_file(dir.path(), "p2.png"), picture_file(dir.path(), "p10.png")];
        let url = server(vec!["```markdown\n# 안개\n1\n```", "둘째 쪽\n2"]);
        let first = desk(dir.path(), url.clone());
        first.add(&files, true).unwrap();
        run(&first);
        first.start().unwrap();
        run(&first);

        let view = first.view();
        let job = view.job.unwrap();
        assert!(job.pages.iter().all(|p| p.status == Status::Done), "{:?}", job.pages);
        assert_eq!(view.placement, Some("cpu"));
        assert_eq!(std::fs::read_to_string(job.output.join("pages/p0001.md")).unwrap(), "# 안개\n1\n");
        first.tidy(false).unwrap();
        assert!(std::fs::read_to_string(job.output.join("book.md")).unwrap().contains("둘째 쪽"));
        assert!(std::fs::read_to_string(job.output.join("index.md")).unwrap().contains("안개 (p. 1)"));
        drop(first);

        let second = desk(dir.path(), url);
        second.open_latest();
        let again = second.view().job.unwrap();
        assert_eq!(again.id, job.id);
        assert!(again.pages.iter().all(|p| p.status == Status::Done));
    }

    #[test]
    fn a_looping_model_is_asked_again_and_the_page_is_marked() {
        let dir = tempfile::tempdir().unwrap();
        let looping: &'static str = Box::leak("같은 문장이 되풀이된다.\n".repeat(80).into_boxed_str());
        let desk = desk(dir.path(), server(vec![looping, "제대로 읽은 쪽"]));
        desk.add(&[picture_file(dir.path(), "a.png")], true).unwrap();
        run(&desk);
        desk.start().unwrap();
        run(&desk);
        let job = desk.view().job.unwrap();
        assert_eq!(job.pages[0].parts[0].flags, ["looped"]);
        assert!(job.pages[0].needs_check());
        assert_eq!(desk.text(1, 0).unwrap().text, "제대로 읽은 쪽\n");
    }

    #[test]
    fn a_missing_engine_stops_the_run_and_keeps_the_pages() {
        let dir = tempfile::tempdir().unwrap();
        let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let desk = desk(dir.path(), format!("http://127.0.0.1:{closed}"));
        desk.add(&[picture_file(dir.path(), "a.png")], true).unwrap();
        run(&desk);
        assert_eq!(desk.start().unwrap_err().kind, "engine_off");
        assert_eq!(desk.view().job.unwrap().pages[0].status, Status::Waiting);
    }

    #[test]
    fn a_spread_becomes_two_documents_and_changing_it_removes_the_old_ones() {
        let dir = tempfile::tempdir().unwrap();
        let desk = desk(dir.path(), server(vec!["왼쪽", "오른쪽", "한 쪽"]));
        desk.add(&[picture_file(dir.path(), "a.png")], true).unwrap();
        run(&desk);
        desk.set_many(&[1], None, None, Some(Split::Two), None);
        desk.start().unwrap();
        run(&desk);
        let job = desk.view().job.unwrap();
        let pages = job.output.join("pages");
        assert!(pages.join("p0001-1.md").is_file() && pages.join("p0001-2.md").is_file());
        desk.set_many(&[1], None, None, Some(Split::One), None);
        desk.start().unwrap();
        run(&desk);
        assert!(pages.join("p0001.md").is_file() && !pages.join("p0001-1.md").exists());
    }

    #[test]
    fn a_model_on_the_processor_is_reported_while_the_first_page_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        // Answers "where is the model" at once and takes two seconds over the page.
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                std::thread::spawn(move || {
                    let mut reader = BufReader::new(stream);
                    let (mut head, mut length) = (String::new(), 0);
                    loop {
                        let mut line = String::new();
                        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                            break;
                        }
                        if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                            length = n.trim().parse().unwrap_or(0);
                        }
                        head.push_str(&line);
                    }
                    let mut sent = vec![0; length];
                    let _ = reader.read_exact(&mut sent);
                    let body = if head.starts_with("GET /api/ps") {
                        r#"{"models":[{"name":"m","size":10,"size_vram":0}]}"#.to_string()
                    } else if head.starts_with("GET /api/tags") {
                        r#"{"models":[{"name":"m","capabilities":["vision"]}]}"#.to_string()
                    } else {
                        std::thread::sleep(std::time::Duration::from_secs(2));
                        format!("{}\n{}\n", r#"{"message":{"content":"x"},"done":false}"#, r#"{"done":true}"#)
                    };
                    let reply = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                    let _ = reader.get_mut().write_all(reply.as_bytes());
                });
            }
        });
        let desk = desk(dir.path(), url);
        desk.add(&[picture_file(dir.path(), "a.png")], true).unwrap();
        run(&desk);
        desk.start().unwrap();
        let worker = Arc::clone(&desk);
        let reading = std::thread::spawn(move || worker.step());
        let mut seen = false;
        for _ in 0..75 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            let view = desk.view();
            seen |= view.placement == Some("cpu") && view.job.unwrap().pages[0].status == Status::Reading;
        }
        reading.join().unwrap();
        assert!(seen);
    }

    #[test]
    fn agreement_ignores_layout_but_sees_a_changed_word() {
        assert!(agreement("# 제목\n본문 이다", "제목 본문이다") > 0.999);
        assert!(agreement("박쥐가 발부리에 이러납니다", "박쥐가 발부리에 이릅니다") < AGREEMENT);
    }

    /// The real thing, with this computer's PDF renderer and engines:
    /// `SCANDESK_INPUT=<file> SCANDESK_ENGINE=windows:ko|ollama:<model> cargo test -p scan_desk real_engines -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_engines() {
        let (Ok(input), Ok(spec)) = (std::env::var("SCANDESK_INPUT"), std::env::var("SCANDESK_ENGINE")) else { return };
        let (kind, model) = spec.split_once(':').unwrap();
        let kind = if kind == "windows" { EngineKind::Windows } else { EngineKind::Ollama };
        let dir = tempfile::tempdir().unwrap();
        let copy = dir.path().join(Path::new(&input).file_name().unwrap());
        std::fs::copy(&input, &copy).unwrap();
        let desk = Desk::new(&dir.path().join("data"), || {});
        desk.save_settings(Settings { engine: Engine { kind, model: model.into(), url: String::new() }, second: None }).unwrap();
        desk.add(&[copy], true).unwrap();
        run(&desk);
        desk.start().unwrap();
        run(&desk);
        let view = desk.view();
        let job = view.job.unwrap();
        for page in &job.pages {
            println!("page {} {:?} {:.1}s flags={:?} error={:?}", page.id, page.status, page.seconds, page.parts.iter().map(|p| &p.flags).collect::<Vec<_>>(), page.error);
        }
        println!("placement {:?}", view.placement);
        for page in &job.pages {
            println!("--- {}
{}", page.id, desk.text(page.id, 0).unwrap().text.chars().take(220).collect::<String>());
        }
        desk.tidy(false).unwrap();
        println!("{}", std::fs::read_to_string(job.output.join("index.md")).unwrap());
        assert!(job.pages.iter().all(|p| p.status == Status::Done));
    }
}

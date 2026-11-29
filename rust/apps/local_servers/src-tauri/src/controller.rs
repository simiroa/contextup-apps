//! State the window works with: pinned entries, processes started here, and probe results.
//! No Tauri here, so it can be driven from tests.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::comfyui;
use crate::entries::{self, entry_from_process, new_entry_id, Entry, EntryStore};
use crate::launcher::{self, Launch, LaunchRecord, StartError};
use crate::model::{self, is_dev_runtime, is_system_process, EntryState, LaunchStatus, Message, ServerView, Snapshot};
use crate::probe::{self, connect_host, ProbeResult};
use crate::scan::{self, Listener, ProcessCache};
use crate::winports::{self, PortState};

/// A port that accepted the connection but did not answer in time is asked again with longer
/// waits while it is new; dev servers compile their first page on that request.
const RETRY_TIMEOUTS: [Duration; 3] = [Duration::from_millis(1500), Duration::from_secs(3), Duration::from_secs(6)];
const RETRY_WINDOW: Duration = Duration::from_secs(90);
const PROBE_WORKERS: usize = 16;

// ------------------------------------------------------------------------- probes

/// (pid, port, creation time): a new process on an old port is asked again.
type ProbeKey = (u32, u16, u64);

#[derive(Default)]
struct ProbeState {
    results: HashMap<ProbeKey, ProbeResult>,
    probing: HashSet<ProbeKey>,
    /// (attempts so far, when the port was first seen) for ports that answered slowly.
    meta: HashMap<ProbeKey, (usize, Instant)>,
}

struct Job {
    key: ProbeKey,
    host: String,
    timeout: Duration,
}

/// Probe results and the worker pool that fills them.
pub struct ProbeBoard {
    state: Arc<Mutex<ProbeState>>,
    queue: Sender<Job>,
}

impl ProbeBoard {
    /// `done` is called after each answer, so the window can rescan.
    pub fn new(done: Arc<dyn Fn() + Send + Sync>) -> Self {
        let state = Arc::new(Mutex::new(ProbeState::default()));
        let (queue, jobs) = mpsc::channel::<Job>();
        let jobs = Arc::new(Mutex::new(jobs));
        for index in 0..PROBE_WORKERS {
            let (jobs, state, done) = (jobs.clone(), state.clone(), done.clone());
            let _ = std::thread::Builder::new().name(format!("probe-{index}")).spawn(move || loop {
                let job = match jobs.lock() {
                    Ok(receiver) => receiver.recv(),
                    Err(_) => break,
                };
                let Ok(job) = job else { break };
                let result = probe::probe(&job.host, job.key.1, job.timeout);
                if let Ok(mut state) = state.lock() {
                    state.results.insert(job.key, result);
                    state.probing.remove(&job.key);
                }
                done();
            });
        }
        Self { state, queue }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ProbeState> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Used once at startup so the first paint already knows which ports are web pages.
    pub fn wait(&self, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline && !self.lock().probing.is_empty() {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    pub fn forget(&self) {
        let mut state = self.lock();
        state.results.clear();
        state.meta.clear();
    }
}

// ------------------------------------------------------------------------- plans

/// What happens when the user presses Start, decided before anything is launched.
#[derive(Debug, Clone)]
pub enum Plan {
    Open,
    Start { port: Option<u16> },
    Conflict { port: u16, alternative: Option<u16>, holder: Option<Box<ServerView>> },
    /// The port is reserved by Windows or cannot be bound.
    Unavailable { alternative: Option<u16>, message: Message },
    Cannot { message: Message },
}

/// The facts `plan_start` needs, copied out so the port checks run without holding the controller.
pub struct PlanInput {
    state: EntryState,
    message: Option<Message>,
    entry: Entry,
    blocker: Option<ServerView>,
    listeners: Vec<Listener>,
}

impl PlanInput {
    pub fn plan(self) -> Plan {
        match self.state {
            EntryState::Running => return Plan::Open,
            EntryState::Starting => return Plan::Cannot { message: Message::AlreadyStarting },
            _ => {}
        }
        if !self.entry.can_start() {
            return Plan::Cannot { message: self.message.unwrap_or(Message::NoCommand) };
        }
        if self.entry.port == 0 {
            return Plan::Start { port: None };
        }
        let port = self.entry.port;
        let ranges = winports::excluded_ranges();
        let plan = winports::plan_port(port, self.entry.has_port_placeholder(), &self.listeners, &ranges, &winports::can_bind);
        match plan.state {
            PortState::Free => Plan::Start { port: Some(port) },
            PortState::Listening(_) => {
                Plan::Conflict { port, alternative: plan.alternative, holder: self.blocker.map(Box::new) }
            }
            PortState::Reserved => Plan::Unavailable { alternative: plan.alternative, message: Message::PortReserved { port } },
            PortState::Blocked => Plan::Unavailable { alternative: plan.alternative, message: Message::PortBlocked { port } },
        }
    }
}

/// Everything needed to stop an entry, gathered under the lock and carried out without it.
pub struct StopJob {
    tree: Vec<(u32, u64)>,
    outside: Vec<(u32, u64)>,
    parents: HashMap<u32, u32>,
}

impl StopJob {
    /// Returns pids still running.
    pub fn run(self) -> Vec<u32> {
        let mut survivors = if self.tree.is_empty() { Vec::new() } else { launcher::stop_tree(&self.tree, &self.parents) };
        let handled: HashSet<u32> = self.tree.iter().map(|t| t.0).collect();
        for (pid, created) in self.outside {
            if !handled.contains(&pid) && !launcher::stop_one(pid, created) {
                survivors.push(pid);
            }
        }
        survivors
    }
}

// ------------------------------------------------------------------------- controller

pub struct Paths {
    /// Pinned entries.
    pub store: PathBuf,
    pub logs: PathBuf,
    /// Processes launched by this app that were still running.
    pub launched: PathBuf,
    /// Where the Python version kept the pinned entries, copied once.
    pub legacy_store: Option<PathBuf>,
}

impl Paths {
    pub fn new(data_dir: &Path, hub_root: Option<&Path>) -> Self {
        Self {
            store: data_dir.join("local_servers.json"),
            logs: data_dir.join("logs"),
            launched: data_dir.join("launched.json"),
            legacy_store: hub_root.map(|root| root.join("userdata").join("local_servers.json")),
        }
    }
}

pub struct Controller {
    pub store: EntryStore,
    paths: Paths,
    comfy: comfyui::Sources,
    processes: ProcessCache,
    launches: HashMap<String, Launch>,
    problems: HashMap<String, Message>,
    probes: Arc<ProbeBoard>,
    listeners: Vec<Listener>,
    pub snapshot: Snapshot,
    pub lan_ip: Option<String>,
    saved_records: Vec<LaunchRecord>,
}

impl Controller {
    pub fn new(paths: Paths, comfy: comfyui::Sources, probes: Arc<ProbeBoard>) -> Self {
        if let Some(legacy) = &paths.legacy_store {
            match entries::migrate(&paths.store, legacy) {
                Ok(true) => log::info!("copied pinned entries from {}", legacy.display()),
                Ok(false) => {}
                Err(error) => log::warn!("could not copy {}: {error}", legacy.display()),
            }
        }
        let mut store = EntryStore::new(paths.store.clone());
        store.load();
        let mut controller = Self {
            store,
            paths,
            comfy,
            processes: ProcessCache::new(),
            launches: HashMap::new(),
            problems: HashMap::new(),
            probes,
            listeners: Vec::new(),
            snapshot: Snapshot::default(),
            lan_ip: scan::lan_ipv4(),
            saved_records: Vec::new(),
        };
        controller.ensure_comfy_preset();
        controller.restore_launches();
        controller
    }

    // ----- entries -----

    /// ComfyUI is pinned on the first run only, so removing it stays removed.
    fn ensure_comfy_preset(&mut self) {
        let pinned = self.store.entries.iter().any(|e| e.preset == comfyui::PRESET_ID);
        if !pinned && !self.store.path.exists() {
            let entry = comfyui::build_entry(&comfyui::resolve(&self.comfy), comfyui::PRESET_ID);
            self.store.entries.insert(0, entry);
            self.save_store();
        }
        self.refresh_presets();
    }

    pub fn refresh_presets(&mut self) {
        for entry in self.store.entries.iter_mut().filter(|e| e.preset == comfyui::PRESET_ID) {
            let (fresh, problem) = comfyui::refresh_preset(entry, &self.comfy);
            *entry = fresh;
            match problem {
                Some(problem) => self.problems.insert(entry.id.clone(), Message::from(&problem)),
                None => self.problems.remove(&entry.id),
            };
        }
    }

    fn save_store(&mut self) {
        if let Err(error) = self.store.save() {
            log::error!("could not save {}: {error}", self.store.path.display());
        }
    }

    /// A blank entry for the Add dialog.
    pub fn draft(&self) -> Entry {
        Entry { id: new_entry_id(&self.store.entries), ..Default::default() }
    }

    /// An entry filled from a running server, for the Pin dialog.
    pub fn pin_draft(&self, pid: u32, port: u16, windows_dir: &str) -> Option<Entry> {
        let view = self.snapshot.servers.iter().find(|v| v.server.key() == (pid, port))?;
        (!view.process.cmdline.is_empty())
            .then(|| entry_from_process(&view.process, new_entry_id(&self.store.entries), &view.label(windows_dir), port))
    }

    /// Validate what the dialog sent and store it.
    pub fn save_entry(&mut self, mut entry: Entry) -> Result<(), Message> {
        entry.name = entry.name.trim().to_string();
        entry.command = entry.command.trim().to_string();
        entry.cwd = entry.cwd.trim().to_string();
        entry.match_text = entry.match_text.iter().map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect();
        if entry.name.is_empty() {
            return Err(Message::NameRequired);
        }
        if !entry.cwd.is_empty() && !Path::new(&entry.cwd).is_dir() {
            return Err(Message::FolderMissing { path: entry.cwd });
        }
        if entry.id.is_empty() {
            entry.id = new_entry_id(&self.store.entries);
        }
        if !entry.preset.is_empty() {
            // An edited preset keeps what the user typed from now on.
            entry.customized = true;
        }
        let id = entry.id.clone();
        self.store.upsert(entry).map_err(|e| Message::Failed { error: e.to_string() })?;
        self.problems.remove(&id);
        Ok(())
    }

    pub fn remove_entry(&mut self, id: &str) -> Result<(), Message> {
        self.store.remove(id).map_err(|e| Message::Failed { error: e.to_string() })?;
        self.launches.remove(id);
        self.problems.remove(id);
        self.save_launches();
        Ok(())
    }

    pub fn reset_preset(&mut self, id: &str) {
        if let Some(entry) = self.store.entries.iter_mut().find(|e| e.id == id) {
            entry.customized = false;
        }
        self.refresh_presets();
        self.save_store();
    }

    pub fn log_path(&self, id: &str) -> PathBuf {
        launcher::log_path(&self.paths.logs, id)
    }

    // ----- launches kept across windows -----

    fn restore_launches(&mut self) {
        let records: Vec<LaunchRecord> = std::fs::read_to_string(&self.paths.launched)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        for record in &records {
            if self.store.get(&record.entry_id).is_none() {
                continue;
            }
            if let Some(launch) = Launch::restore(record) {
                log::info!("adopted {} running process(es) for {}", launch.targets().len(), record.entry_id);
                self.launches.insert(record.entry_id.clone(), launch);
            }
        }
        self.saved_records = records;
        self.save_launches();
    }

    fn save_launches(&mut self) {
        let mut records: Vec<LaunchRecord> =
            self.launches.values().map(Launch::record).filter(|r| !r.members.is_empty()).collect();
        records.sort_by(|a, b| a.entry_id.cmp(&b.entry_id));
        if records == self.saved_records {
            return;
        }
        let written = serde_json::to_vec_pretty(&records)
            .map_err(std::io::Error::from)
            .and_then(|bytes| entries::write_atomically(&self.paths.launched, &bytes));
        match written {
            Ok(()) => self.saved_records = records,
            Err(error) => log::warn!("could not record launched processes: {error}"),
        }
    }

    // ----- scanning -----

    pub fn scan(&mut self) -> std::io::Result<&Snapshot> {
        let listeners = scan::scan_listeners()?;
        let servers = scan::group_servers(&listeners);
        let parents = self.processes.parents();
        let pids: Vec<u32> = servers.iter().map(|s| s.pid).collect();
        let details = self.processes.details(&pids);

        let mut statuses = HashMap::new();
        self.launches.retain(|id, launch| {
            let tree = launch.refresh_tree(&parents);
            if launch.is_gone() && (launch.seen_listening || launch.restored) {
                // It ran and has now exited (stopped elsewhere): nothing left to follow.
                return false;
            }
            let status = LaunchStatus {
                pids: tree,
                failed: launch.failed_to_start().then(|| launch.exit_code()),
                starting: launch.still_starting(),
            };
            statuses.insert(id.clone(), status);
            true
        });

        let mut probes: HashMap<(u32, u16), ProbeResult> = HashMap::new();
        {
            // Dev runtimes first: they are what the default view is for.
            let mut ordered: Vec<&scan::Server> = servers.iter().collect();
            ordered.sort_by_key(|s| !details.get(&s.pid).is_some_and(|p| is_dev_runtime(p)));
            let key_of = |s: &scan::Server| (s.pid, s.port, details.get(&s.pid).map_or(0, |p| p.created));
            let now = Instant::now();
            let mut board = self.probes.lock();
            for server in &ordered {
                let key = key_of(server);
                let job = |timeout| Job { key, host: connect_host(&server.addresses), timeout };
                if let Some(result) = board.results.get(&key).cloned() {
                    if result.slow && !board.probing.contains(&key) {
                        let (attempts, first_seen) = board.meta.get(&key).copied().unwrap_or((1, now));
                        if attempts <= RETRY_TIMEOUTS.len() && now - first_seen < RETRY_WINDOW {
                            board.meta.insert(key, (attempts + 1, first_seen));
                            board.probing.insert(key);
                            let _ = self.probes.queue.send(job(RETRY_TIMEOUTS[attempts - 1]));
                        }
                    }
                    probes.insert(server.key(), result);
                } else if details.get(&server.pid).is_none_or(|p| is_system_process(p)) {
                    board.results.insert(key, ProbeResult::not_web());
                    probes.insert(server.key(), ProbeResult::not_web());
                } else if board.probing.insert(key) {
                    board.meta.insert(key, (1, now));
                    let _ = self.probes.queue.send(job(probe::TIMEOUT));
                }
            }
            let live: HashSet<ProbeKey> = servers.iter().map(key_of).collect();
            board.results.retain(|k, _| live.contains(k));
            board.meta.retain(|k, _| live.contains(k));
        }

        let (snapshot, listened) =
            model::build(&servers, &details, &probes, &self.store.entries, &statuses, &self.problems);
        for id in listened {
            if let Some(launch) = self.launches.get_mut(&id) {
                launch.seen_listening = true;
            }
        }
        self.save_launches();
        self.listeners = listeners;
        self.snapshot = snapshot;
        Ok(&self.snapshot)
    }

    // ----- starting and stopping -----

    pub fn plan_input(&self, id: &str) -> Option<PlanInput> {
        let view = self.snapshot.entries.iter().find(|e| e.entry.id == id)?;
        Some(PlanInput {
            state: view.state,
            message: view.message.clone(),
            entry: self.store.get(id)?.clone(),
            blocker: view.blocker.clone(),
            listeners: self.listeners.clone(),
        })
    }

    pub fn start(&mut self, id: &str, port: Option<u16>) -> Result<(), Message> {
        let entry = self.store.get(id).cloned().ok_or(Message::NoCommand)?;
        // A failed launch left behind by an earlier try is replaced.
        let launch = launcher::start(&entry, port, &self.paths.logs).map_err(|error| match error {
            StartError::NoCommand => Message::NoCommand,
            StartError::FolderMissing(path) => Message::FolderMissing { path },
            StartError::Failed(error) => Message::Failed { error },
        })?;
        log::info!("started {} (pid {}, port {:?})", entry.id, launch.root, port);
        self.launches.insert(entry.id.clone(), launch);
        self.save_launches();
        Ok(())
    }

    /// Processes this app launched go with their whole tree; a server recognised by process only
    /// is stopped by its own pid. `confirmed` holds the (pid, creation time) pairs the user
    /// agreed to; anything else running outside the launched tree is left alone.
    pub fn stop_job(&mut self, id: &str, confirmed: &[(u32, u64)]) -> StopJob {
        let parents = self.processes.parents();
        let tree = match self.launches.get_mut(id) {
            Some(launch) => {
                launch.refresh_tree(&parents);
                launch.targets()
            }
            None => Vec::new(),
        };
        StopJob { tree, outside: confirmed.to_vec(), parents }
    }

    pub fn stopped(&mut self, id: &str) {
        self.launches.remove(id);
        self.save_launches();
    }

    pub fn dismiss_failure(&mut self, id: &str) {
        if self.launches.get(id).is_some_and(Launch::is_gone) {
            self.launches.remove(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entries::tests::scratch;

    fn controller(name: &str, hub: Option<&Path>) -> (Controller, PathBuf) {
        let data = scratch(name);
        let board = Arc::new(ProbeBoard::new(Arc::new(|| {})));
        let paths = Paths::new(&data, hub);
        (Controller::new(paths, comfyui::Sources::default(), board), data)
    }

    #[test]
    fn a_first_run_pins_comfyui_once() {
        let (mut first, data) = controller("first-run", None);
        assert_eq!(first.store.entries.len(), 1);
        assert_eq!(first.store.entries[0].preset, comfyui::PRESET_ID);
        assert_eq!(first.problems.get("comfyui"), Some(&Message::ComfyNoPath));
        first.remove_entry("comfyui").unwrap();
        let again = Controller::new(Paths::new(&data, None), comfyui::Sources::default(), first.probes.clone());
        assert!(again.store.entries.is_empty(), "removed entries stay removed");
    }

    #[test]
    fn the_old_entries_are_brought_over_before_the_preset_check() {
        let hub = scratch("hub");
        std::fs::create_dir_all(hub.join("userdata")).unwrap();
        let old = hub.join("userdata").join("local_servers.json");
        std::fs::write(&old, r#"{"version":1,"entries":[{"id":"a1","name":"Old site","command":"x","port":3000}]}"#).unwrap();
        let (controller, _) = controller("migrated", Some(&hub));
        assert_eq!(controller.store.entries.len(), 1, "an existing file means no extra ComfyUI entry");
        assert_eq!(controller.store.entries[0].name, "Old site");
        assert!(old.exists());
    }

    #[test]
    fn saving_validates_and_marks_edited_presets() {
        let (mut c, _) = controller("save", None);
        assert_eq!(c.save_entry(Entry { name: "  ".into(), ..c.draft() }), Err(Message::NameRequired));
        let missing = Entry { name: "x".into(), cwd: "Z:/nope".into(), ..c.draft() };
        assert_eq!(c.save_entry(missing), Err(Message::FolderMissing { path: "Z:/nope".into() }));
        let mut comfy = c.store.entries[0].clone();
        comfy.command = " run.bat ".into();
        c.save_entry(comfy).unwrap();
        assert!(c.store.entries[0].customized);
        assert_eq!(c.store.entries[0].command, "run.bat");
        c.reset_preset("comfyui");
        assert!(!c.store.entries[0].customized && c.store.entries[0].command.is_empty());
    }

    #[test]
    fn a_scan_finds_a_pinned_server_and_plans_its_start() {
        let page = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\nContent-Length: 24\r\n\r\n<title>From test</title>";
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut stream = stream;
                let mut buffer = [0u8; 2048];
                let _ = std::io::Read::read(&mut stream, &mut buffer);
                let _ = std::io::Write::write_all(&mut stream, page.as_bytes());
            }
        });
        let (mut c, _) = controller("scan", None);
        let me = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().into_owned();
        let entry = Entry { name: "Self".into(), command: "x".into(), port, match_text: vec![me], ..c.draft() };
        let id = entry.id.clone();
        c.save_entry(entry).unwrap();
        c.scan().unwrap();
        c.probes.wait(Duration::from_secs(5));
        let snapshot = c.scan().unwrap();
        let view = snapshot.entries.iter().find(|e| e.entry.id == id).unwrap();
        assert_eq!(view.state, EntryState::Running);
        let primary = view.primary().unwrap();
        assert_eq!(primary.probe.as_ref().map(|p| p.title.as_str()), Some("From test"));
        assert!(matches!(c.plan_input(&id).unwrap().plan(), Plan::Open));

        // Another entry wanting the same port is told who holds it.
        let other = Entry { name: "Other".into(), command: "x --port {port}".into(), port, match_text: vec!["no-such-text".into()], ..c.draft() };
        let other_id = other.id.clone();
        c.save_entry(other).unwrap();
        c.scan().unwrap();
        match c.plan_input(&other_id).unwrap().plan() {
            Plan::Conflict { port: p, alternative, holder } => {
                assert_eq!(p, port);
                assert!(alternative.is_some_and(|a| a > port));
                // The holder is claimed by "Self", but it is still shown as who has the port.
                assert_eq!(holder.map(|h| h.server.pid), Some(std::process::id()));
            }
            plan => panic!("unexpected {plan:?}"),
        }
    }
}

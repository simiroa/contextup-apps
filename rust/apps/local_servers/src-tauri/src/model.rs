//! Combine one scan with the pinned entries into what the window shows.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use serde::Serialize;

use crate::comfyui;
use crate::entries::Entry;
use crate::probe::{connect_host, is_lan_reachable, url_host, ProbeResult};
use crate::scan::{canonical_path, ProcInfo, Server};

/// Processes that run code the user wrote or started: their servers are shown even when the root
/// page has no title (an API answering 404 at "/", a Jupyter redirect). wslrelay and Docker
/// forward servers running inside WSL and containers.
const DEV_RUNTIMES: [&str; 25] = [
    "python.exe", "pythonw.exe", "py.exe", "node.exe", "deno.exe", "bun.exe", "java.exe", "javaw.exe",
    "dotnet.exe", "ruby.exe", "php.exe", "php-cgi.exe", "uvicorn.exe", "hugo.exe", "caddy.exe",
    "nginx.exe", "httpd.exe", "wslrelay.exe", "com.docker.backend.exe", "docker-proxy.exe",
    "vpnkit.exe", "streamlit.exe", "jupyter.exe", "jupyter-lab.exe", "gradio.exe",
];
/// Never web pages the user opens; not worth an HTTP request.
const SYSTEM_PROCESSES: [&str; 12] = [
    "", "system", "system idle", "svchost.exe", "lsass.exe", "wininit.exe", "services.exe",
    "spoolsv.exe", "smss.exe", "csrss.exe", "winlogon.exe", "mdnsresponder.exe",
];

pub fn is_dev_runtime(process: &ProcInfo) -> bool {
    DEV_RUNTIMES.contains(&process.name.to_lowercase().as_str())
}

pub fn is_system_process(process: &ProcInfo) -> bool {
    process.pid == 0 || process.pid == 4 || SYSTEM_PROCESSES.contains(&process.name.to_lowercase().as_str())
}

/// The working folder name, unless it says nothing: Windows folders, or the folder the program
/// itself is installed in.
fn meaningful_folder(process: &ProcInfo, windows_dir: &str) -> String {
    if process.cwd.is_empty() {
        return String::new();
    }
    let cwd = canonical_path(&process.cwd);
    let windows = canonical_path(windows_dir);
    if cwd == windows || cwd.starts_with(&format!("{windows}\\")) {
        return String::new();
    }
    if let Some(parent) = Path::new(&process.exe).parent().filter(|_| !process.exe.is_empty()) {
        if canonical_path(&parent.to_string_lossy()) == cwd {
            return String::new();
        }
    }
    process.folder_name()
}

/// Messages the UI words in the user's language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum Message {
    AlreadyStarting,
    NoCommand,
    ExitedEarly { exit: Option<i32> },
    PortInUse { port: u16, who: String },
    PortReserved { port: u16 },
    PortBlocked { port: u16 },
    ComfyNoPath,
    ComfyPathMissing { path: String },
    ComfyNoMain { base: String, nested: String },
    ComfyNoPython,
    NameRequired,
    NoLog,
    FolderMissing { path: String },
    Failed { error: String },
}

impl From<&comfyui::Problem> for Message {
    fn from(problem: &comfyui::Problem) -> Self {
        match problem {
            comfyui::Problem::NoPath => Message::ComfyNoPath,
            comfyui::Problem::PathMissing(path) => Message::ComfyPathMissing { path: path.clone() },
            comfyui::Problem::NoMain(base) => Message::ComfyNoMain {
                base: base.to_string_lossy().into_owned(),
                nested: base.join("ComfyUI").to_string_lossy().into_owned(),
            },
            comfyui::Problem::NoPython => Message::ComfyNoPython,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ServerView {
    pub server: Server,
    pub process: Arc<ProcInfo>,
    /// None while the port is still being asked.
    pub probe: Option<ProbeResult>,
    pub entry_id: Option<String>,
    pub launched: bool,
}

impl ServerView {
    pub fn is_web(&self) -> bool {
        self.probe.as_ref().is_some_and(|p| p.is_web)
    }

    /// Shown in the default view: a real page, or any HTTP answer from a dev runtime. Background
    /// apps that happen to answer HTTP (license servers, launchers, VPNs) stay behind the "All
    /// ports" toggle.
    pub fn is_page(&self) -> bool {
        let Some(probe) = self.probe.as_ref().filter(|p| p.is_web) else {
            return false;
        };
        is_dev_runtime(&self.process) || ((200..400).contains(&probe.status) && !probe.title.is_empty())
    }

    pub fn label(&self, windows_dir: &str) -> String {
        let title = self.probe.as_ref().map(|p| p.title.as_str()).unwrap_or("");
        let folder = meaningful_folder(&self.process, windows_dir);
        if !title.is_empty() && !folder.is_empty() && !title.to_lowercase().contains(&folder.to_lowercase()) {
            return format!("{title} · {folder}");
        }
        if !title.is_empty() {
            return title.to_string();
        }
        let name = if self.process.name.is_empty() { format!("PID {}", self.server.pid) } else { self.process.name.clone() };
        if !folder.is_empty() {
            return format!("{name} · {folder}");
        }
        match &self.probe {
            Some(p) if p.is_web && p.status != 0 => format!("{name} (HTTP {})", p.status),
            _ => name,
        }
    }

    fn address(&self, host: &str) -> String {
        let scheme = self.probe.as_ref().filter(|p| p.is_web).map_or("http", |p| p.scheme.as_str());
        format!("{scheme}://{host}:{}/", self.server.port)
    }

    pub fn url(&self) -> String {
        self.address(&url_host(&connect_host(&self.server.addresses)))
    }

    pub fn lan_url(&self, lan_ip: Option<&str>) -> Option<String> {
        let ip = lan_ip?;
        is_lan_reachable(&self.server.addresses).then(|| self.address(ip))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryState {
    Running,
    Starting,
    Stopped,
    Failed,
    Unconfigured,
}

#[derive(Debug, Clone)]
pub struct EntryView {
    pub entry: Entry,
    pub state: EntryState,
    pub servers: Vec<ServerView>,
    pub message: Option<Message>,
    /// Who holds the entry's port while none of its own servers run.
    pub blocker: Option<ServerView>,
}

impl EntryView {
    /// The server Open uses: a web page, on the entry's own port when it has one.
    pub fn primary(&self) -> Option<&ServerView> {
        let web: Vec<&ServerView> = self.servers.iter().filter(|s| s.is_web()).collect();
        let pool = if web.is_empty() { self.servers.iter().collect() } else { web };
        pool.iter()
            .copied()
            .find(|v| self.entry.port != 0 && v.server.port == self.entry.port)
            .or_else(|| pool.first().copied())
    }
}

/// What a launch made from this window contributes to one scan.
#[derive(Debug, Clone, Default)]
pub struct LaunchStatus {
    pub pids: HashSet<u32>,
    /// `Some(exit code)` when it ended without ever listening.
    pub failed: Option<Option<i32>>,
    pub starting: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub entries: Vec<EntryView>,
    /// Servers no pinned entry claims.
    pub servers: Vec<ServerView>,
}

/// Returns the snapshot and the entries whose launched tree was seen listening.
pub fn build(
    servers: &[Server],
    processes: &HashMap<u32, Arc<ProcInfo>>,
    probes: &HashMap<(u32, u16), ProbeResult>,
    entries: &[Entry],
    launches: &HashMap<String, LaunchStatus>,
    problems: &HashMap<String, Message>,
) -> (Snapshot, HashSet<String>) {
    let mut views: Vec<ServerView> = servers
        .iter()
        .map(|server| ServerView {
            server: server.clone(),
            process: processes
                .get(&server.pid)
                .cloned()
                .unwrap_or_else(|| Arc::new(ProcInfo::unknown(server.pid))),
            probe: probes.get(&server.key()).cloned(),
            entry_id: None,
            launched: false,
        })
        .collect();

    // 1. Servers started from this app: anything listening inside the launched process tree.
    let mut listened = HashSet::new();
    for entry in entries {
        let Some(launch) = launches.get(&entry.id) else { continue };
        for view in views.iter_mut().filter(|v| v.entry_id.is_none() && launch.pids.contains(&v.server.pid)) {
            view.entry_id = Some(entry.id.clone());
            view.launched = true;
            listened.insert(entry.id.clone());
        }
    }

    // 2. Servers started elsewhere: recognise them by process (folder, exe, command line). An
    // entry known only by its folder would also claim a debugger or language server started in
    // that folder, so it takes a listener only if it is a web page or sits on the entry's port.
    for entry in entries {
        let by_folder_only = entry.match_tokens().is_empty();
        for view in views.iter_mut().filter(|v| v.entry_id.is_none()) {
            if !entry.matches(&view.process) {
                continue;
            }
            if by_folder_only && !(view.is_web() || (entry.port != 0 && view.server.port == entry.port)) {
                continue;
            }
            view.entry_id = Some(entry.id.clone());
        }
    }

    // 3. Last resort for the ComfyUI preset: a page titled "ComfyUI".
    for entry in entries.iter().filter(|e| e.preset == comfyui::PRESET_ID) {
        if views.iter().any(|v| v.entry_id.as_deref() == Some(&entry.id)) {
            continue;
        }
        for view in views.iter_mut().filter(|v| v.entry_id.is_none()) {
            if view.probe.as_ref().is_some_and(|p| comfyui::is_comfy_title(&p.title)) {
                view.entry_id = Some(entry.id.clone());
            }
        }
    }

    let entry_views = entries
        .iter()
        .map(|entry| {
            let own: Vec<ServerView> =
                views.iter().filter(|v| v.entry_id.as_deref() == Some(&entry.id)).cloned().collect();
            let launch = launches.get(&entry.id);
            let problem = problems.get(&entry.id);
            let (state, mut message) = if !own.is_empty() {
                (EntryState::Running, None)
            } else if let Some(exit) = launch.and_then(|l| l.failed) {
                (EntryState::Failed, Some(Message::ExitedEarly { exit }))
            } else if launch.is_some_and(|l| l.starting) {
                (EntryState::Starting, None)
            } else if !entry.can_start() {
                (EntryState::Unconfigured, Some(problem.cloned().unwrap_or(Message::NoCommand)))
            } else {
                (EntryState::Stopped, problem.cloned())
            };
            let blocker = (own.is_empty() && entry.port != 0)
                .then(|| views.iter().find(|v| v.server.port == entry.port).cloned())
                .flatten();
            if let Some(holder) = &blocker {
                if matches!(state, EntryState::Stopped | EntryState::Failed) {
                    let who = if holder.process.name.is_empty() {
                        format!("PID {}", holder.server.pid)
                    } else {
                        holder.process.name.clone()
                    };
                    message = Some(Message::PortInUse { port: entry.port, who });
                }
            }
            EntryView { entry: entry.clone(), state, servers: own, message, blocker }
        })
        .collect();

    let free = views.into_iter().filter(|v| v.entry_id.is_none()).collect();
    (Snapshot { entries: entry_views, servers: free }, listened)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probe::Scheme;

    fn server(pid: u32, port: u16) -> Server {
        Server { pid, port, addresses: vec!["0.0.0.0".into()] }
    }

    fn page(status: u16, title: &str) -> ProbeResult {
        ProbeResult { is_web: true, scheme: Scheme::Http, status, title: title.into(), slow: false }
    }

    struct Scene {
        servers: Vec<Server>,
        processes: HashMap<u32, Arc<ProcInfo>>,
        probes: HashMap<(u32, u16), ProbeResult>,
    }

    impl Scene {
        fn new() -> Self {
            Self { servers: Vec::new(), processes: HashMap::new(), probes: HashMap::new() }
        }

        fn add(&mut self, pid: u32, port: u16, name: &str, cwd: &str, cmdline: &[&str], probe: Option<ProbeResult>) {
            self.servers.push(server(pid, port));
            self.processes.insert(pid, Arc::new(ProcInfo::new(pid, 1, name, "", cwd, cmdline)));
            if let Some(probe) = probe {
                self.probes.insert((pid, port), probe);
            }
        }

        fn build(&self, entries: &[Entry], launches: &HashMap<String, LaunchStatus>) -> (Snapshot, HashSet<String>) {
            build(&self.servers, &self.processes, &self.probes, entries, launches, &HashMap::new())
        }
    }

    fn entry(id: &str, port: u16, command: &str, cwd: &str, tokens: &[&str]) -> Entry {
        Entry {
            id: id.into(),
            name: id.into(),
            command: command.into(),
            cwd: cwd.into(),
            port,
            match_text: tokens.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn launched_matched_and_comfy_servers_are_claimed_in_that_order() {
        let mut scene = Scene::new();
        scene.add(10, 5173, "node.exe", r"D:\web", &["node", "vite"], Some(page(200, "Vite")));
        scene.add(11, 8000, "python.exe", r"D:\api", &["python", "-m", "uvicorn", "app:app"], Some(page(404, "")));
        scene.add(12, 9229, "node.exe", r"D:\api", &["node", "--inspect"], Some(ProbeResult::not_web()));
        scene.add(13, 8188, "python.exe", r"D:\other", &["python"], Some(page(200, "ComfyUI")));
        scene.add(14, 4000, "python.exe", r"D:\free", &["python"], Some(page(200, "Free")));

        let mut comfy = entry("comfyui", 8190, "x", "", &["nothing-matches"]);
        comfy.preset = comfyui::PRESET_ID.into();
        let entries = [entry("web", 0, "x", "", &[]), entry("api", 8000, "x", r"D:\api", &[]), comfy];
        let launches = HashMap::from([("web".to_string(), LaunchStatus { pids: HashSet::from([10]), ..Default::default() })]);
        let (snapshot, listened) = scene.build(&entries, &launches);

        assert_eq!(listened, HashSet::from(["web".to_string()]));
        assert!(snapshot.entries.iter().all(|e| e.state == EntryState::Running));
        assert!(snapshot.entries[0].servers[0].launched);
        // The folder-only entry takes its API port but not the debugger in the same folder.
        assert_eq!(snapshot.entries[1].servers.iter().map(|s| s.server.port).collect::<Vec<_>>(), vec![8000]);
        assert_eq!(snapshot.entries[2].servers[0].server.port, 8188);
        assert_eq!(snapshot.servers.iter().map(|s| s.server.port).collect::<Vec<_>>(), vec![9229, 4000]);
    }

    #[test]
    fn states_without_servers_say_why() {
        let mut scene = Scene::new();
        scene.add(20, 3000, "node.exe", r"D:\x", &["node"], None);
        let entries = [
            entry("failed", 0, "x", "", &["zzz"]),
            entry("starting", 0, "x", "", &["zzz"]),
            entry("empty", 0, "", "", &["zzz"]),
            entry("blocked", 3000, "x", "", &["zzz"]),
        ];
        let launches = HashMap::from([
            ("failed".to_string(), LaunchStatus { failed: Some(Some(1)), ..Default::default() }),
            ("starting".to_string(), LaunchStatus { starting: true, ..Default::default() }),
        ]);
        let (snapshot, _) = scene.build(&entries, &launches);
        let states: Vec<EntryState> = snapshot.entries.iter().map(|e| e.state).collect();
        assert_eq!(states, vec![EntryState::Failed, EntryState::Starting, EntryState::Unconfigured, EntryState::Stopped]);
        assert_eq!(snapshot.entries[0].message, Some(Message::ExitedEarly { exit: Some(1) }));
        assert_eq!(snapshot.entries[2].message, Some(Message::NoCommand));
        assert_eq!(snapshot.entries[3].message, Some(Message::PortInUse { port: 3000, who: "node.exe".into() }));
        assert_eq!(snapshot.entries[3].blocker.as_ref().map(|b| b.server.pid), Some(20));
    }

    #[test]
    fn pages_labels_and_urls() {
        let mut scene = Scene::new();
        scene.add(30, 80, "python.exe", r"D:\shop", &["python"], Some(page(200, "Store")));
        scene.add(31, 81, "launcher.exe", r"C:\Windows\System32", &["launcher"], Some(page(404, "")));
        scene.add(32, 82, "launcher.exe", "", &[], Some(page(200, "")));
        let (snapshot, _) = scene.build(&[], &HashMap::new());
        let windows = r"C:\Windows";
        assert_eq!(snapshot.servers[0].label(windows), "Store · shop");
        assert_eq!(snapshot.servers[1].label(windows), "launcher.exe (HTTP 404)");
        assert_eq!(snapshot.servers[2].label(windows), "launcher.exe (HTTP 200)");
        assert_eq!(snapshot.servers.iter().map(ServerView::is_page).collect::<Vec<_>>(), vec![true, false, false]);
        assert_eq!(snapshot.servers[0].url(), "http://127.0.0.1:80/");
        assert_eq!(snapshot.servers[0].lan_url(Some("192.168.0.9")).as_deref(), Some("http://192.168.0.9:80/"));
        assert!(snapshot.servers[0].lan_url(None).is_none());
    }

    #[test]
    fn the_system_is_never_probed() {
        let process = |pid, name: &str| ProcInfo::new(pid, 0, name, "", "", &[]);
        assert!(is_system_process(&process(4, "x.exe")));
        assert!(is_system_process(&process(900, "SvcHost.exe")));
        assert!(is_system_process(&process(900, "")));
        assert!(!is_system_process(&process(900, "node.exe")));
    }
}

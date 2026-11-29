//! Listening TCP sockets and the processes that own them.

use std::collections::HashMap;
use std::net::{IpAddr, UdpSocket};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use sysinfo::{Pid, Process, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

use crate::win;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listener {
    pub port: u16,
    pub address: String,
    pub pid: u32,
}

/// One process listening on one port, possibly on several addresses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    pub port: u16,
    pub pid: u32,
    pub addresses: Vec<String>,
}

impl Server {
    pub fn key(&self) -> (u32, u16) {
        (self.pid, self.port)
    }
}

pub fn scan_listeners() -> std::io::Result<Vec<Listener>> {
    let mut found: Vec<Listener> = win::tcp_listeners()?
        .into_iter()
        .map(|(address, port, pid)| Listener { port, address: address.to_string(), pid })
        .collect();
    found.sort_by(|a, b| (a.port, &a.address, a.pid).cmp(&(b.port, &b.address, b.pid)));
    found.dedup();
    Ok(found)
}

pub fn group_servers(listeners: &[Listener]) -> Vec<Server> {
    let mut grouped: HashMap<(u32, u16), Vec<String>> = HashMap::new();
    for item in listeners {
        grouped.entry((item.pid, item.port)).or_default().push(item.address.clone());
    }
    let mut servers: Vec<Server> = grouped
        .into_iter()
        .map(|((pid, port), mut addresses)| {
            addresses.sort();
            addresses.dedup();
            Server { port, pid, addresses }
        })
        .collect();
    servers.sort_by_key(|s| (s.port, s.pid));
    servers
}

// ------------------------------------------------------------------------- process details

#[derive(Debug, Default)]
pub struct ProcInfo {
    pub pid: u32,
    /// Creation time (FILETIME); 0 when unknown.
    pub created: u64,
    pub name: String,
    pub exe: String,
    pub cwd: String,
    pub cmdline: Vec<String>,
    haystack: OnceLock<String>,
}

impl ProcInfo {
    /// A process whose details could not be read.
    pub fn unknown(pid: u32) -> Self {
        Self { pid, ..Default::default() }
    }

    #[cfg(test)]
    pub fn new(pid: u32, created: u64, name: &str, exe: &str, cwd: &str, cmdline: &[&str]) -> Self {
        Self {
            pid,
            created,
            name: name.into(),
            exe: exe.into(),
            cwd: cwd.into(),
            cmdline: cmdline.iter().map(|s| s.to_string()).collect(),
            haystack: OnceLock::new(),
        }
    }

    pub fn folder_name(&self) -> String {
        if self.cwd.is_empty() {
            return String::new();
        }
        Path::new(&normpath(&self.cwd)).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    pub fn command_text(&self) -> String {
        self.cmdline.join(" ")
    }

    /// Lower-cased text that pinned-entry match tokens are searched in. Folder and exe are added
    /// both as reported and resolved, so a token written either way matches.
    pub fn haystack(&self) -> &str {
        self.haystack.get_or_init(|| {
            let mut parts = vec![
                self.cwd.clone(),
                canonical_path(&self.cwd),
                self.exe.clone(),
                canonical_path(&self.exe),
                self.command_text(),
            ];
            parts.extend(self.resolved_relative_args());
            let joined: Vec<String> = parts.into_iter().filter(|p| !p.is_empty()).collect();
            normalize_text(&joined.join(" "))
        })
    }

    /// Relative paths in the command line, resolved against the working folder: `python
    /// ComfyUI\main.py` run from the install root also mentions the full path. (A venv's
    /// python.exe re-launches the base interpreter, so the exe path alone does not point into
    /// the project.)
    fn resolved_relative_args(&self) -> Vec<String> {
        if self.cwd.is_empty() {
            return Vec::new();
        }
        self.cmdline
            .iter()
            .skip(1)
            .filter(|arg| {
                !arg.is_empty()
                    && !arg.starts_with('-')
                    && !Path::new(arg).is_absolute()
                    && (arg.contains('\\') || arg.contains('/') || arg.contains('.'))
            })
            .filter_map(|arg| {
                let candidate = Path::new(&self.cwd).join(arg);
                candidate.exists().then(|| canonical_path(&candidate.to_string_lossy()))
            })
            .collect()
    }
}

/// Backslashes and lower case, so `C:/Dev` and `c:\dev` read the same.
pub fn normalize_text(text: &str) -> String {
    text.replace('/', "\\").to_lowercase()
}

/// `.` and `..` resolved and separators unified, without touching the disk (like `ntpath.normpath`).
pub fn normpath(path: &str) -> String {
    let path = path.replace('/', "\\");
    let (prefix, rest) = if let Some(unc) = path.strip_prefix("\\\\") {
        ("\\\\".to_string(), unc)
    } else if path.len() >= 2 && path.as_bytes()[1] == b':' {
        let root = if path.as_bytes().get(2) == Some(&b'\\') { 3 } else { 2 };
        (path[..root].to_string(), &path[root..])
    } else if let Some(rooted) = path.strip_prefix('\\') {
        ("\\".to_string(), rooted)
    } else {
        (String::new(), path.as_str())
    };
    let rooted = prefix.ends_with('\\');
    let mut parts: Vec<&str> = Vec::new();
    for part in rest.split('\\') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != "..") => {
                parts.pop();
            }
            ".." if rooted => {}
            other => parts.push(other),
        }
    }
    let result = format!("{prefix}{}", parts.join("\\"));
    if result.is_empty() {
        ".".into()
    } else {
        result
    }
}

fn strip_verbatim(path: &str) -> String {
    if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else {
        path.strip_prefix(r"\\?\").unwrap_or(path).to_string()
    }
}

/// The same folder written the same way: 8.3 short names (HG_MAI~1), junctions and letter case
/// all resolve to one long path. Text that is not an existing path is only normalised.
pub fn canonical_path(path: &str) -> String {
    static CACHE: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
    if path.is_empty() {
        return String::new();
    }
    if let Some(found) = CACHE.lock().ok().and_then(|c| c.as_ref().and_then(|m| m.get(path).cloned())) {
        return found;
    }
    let mut resolved = path.to_string();
    if Path::new(path).is_absolute() {
        if let Ok(real) = std::fs::canonicalize(path) {
            resolved = strip_verbatim(&real.to_string_lossy());
        }
    }
    let result = normalize_text(&normpath(&resolved)).trim_end_matches('\\').to_string();
    if let Ok(mut cache) = CACHE.lock() {
        let map = cache.get_or_insert_with(HashMap::new);
        if map.len() >= 512 {
            map.clear();
        }
        map.insert(path.to_string(), result.clone());
    }
    result
}

/// Process details keyed by pid and checked against the creation time, so a reused pid never
/// shows the details of the process that had it before.
///
/// A cached entry is re-checked only every `RECHECK` while its pid stays alive. Stopping a
/// process always checks the creation time again, so a stale entry can only mislabel, not kill.
pub struct ProcessCache {
    cache: HashMap<u32, (Arc<ProcInfo>, Instant)>,
    system: Option<System>,
}

const RECHECK: Duration = Duration::from_secs(15);
/// Seconds between 1601 (FILETIME) and 1970 (Unix).
const FILETIME_EPOCH_SECONDS: u64 = 11_644_473_600;

impl Default for ProcessCache {
    fn default() -> Self {
        Self::new()
    }
}

impl ProcessCache {
    pub fn new() -> Self {
        Self { cache: HashMap::new(), system: System::new().ok() }
    }

    /// Every process and its parent, read now (for following process trees).
    pub fn parents(&mut self) -> HashMap<u32, u32> {
        let Some(system) = self.system.as_mut() else {
            return HashMap::new();
        };
        system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
        system
            .processes()
            .iter()
            .map(|(pid, p)| (pid.as_u32(), p.parent().map_or(0, Pid::as_u32)))
            .collect()
    }

    /// Details for `pids`. Processes must have been listed by `parents` just before.
    pub fn details(&mut self, pids: &[u32]) -> HashMap<u32, Arc<ProcInfo>> {
        let now = Instant::now();
        let mut result: HashMap<u32, Arc<ProcInfo>> = HashMap::new();
        let mut to_read: Vec<(u32, u64)> = Vec::new();
        for &pid in pids {
            if result.contains_key(&pid) {
                continue;
            }
            if pid == 0 {
                result.insert(0, Arc::new(ProcInfo { pid: 0, name: "System Idle".into(), ..Default::default() }));
                continue;
            }
            let listed = self.system.as_ref().and_then(|s| s.process(Pid::from_u32(pid)));
            if let Some((info, checked)) = self.cache.get(&pid) {
                if listed.is_some() && now.duration_since(*checked) < RECHECK {
                    result.insert(pid, info.clone());
                    continue;
                }
            }
            let Some(listed) = listed else {
                result.insert(pid, Arc::new(ProcInfo::unknown(pid)));
                continue;
            };
            let created = win::process_created(pid)
                .unwrap_or_else(|| (listed.start_time() + FILETIME_EPOCH_SECONDS) * 10_000_000);
            if let Some((info, checked)) = self.cache.get_mut(&pid) {
                if info.created == created {
                    *checked = now;
                    result.insert(pid, info.clone());
                    continue;
                }
            }
            to_read.push((pid, created));
        }
        if let Some(system) = self.system.as_mut() {
            if !to_read.is_empty() {
                let pids: Vec<Pid> = to_read.iter().map(|(p, _)| Pid::from_u32(*p)).collect();
                system.refresh_processes_specifics(
                    ProcessesToUpdate::Some(&pids),
                    false,
                    ProcessRefreshKind::nothing()
                        .with_exe(UpdateKind::Always)
                        .with_cmd(UpdateKind::Always)
                        .with_cwd(UpdateKind::Always),
                );
            }
        }
        for (pid, created) in to_read {
            let info = Arc::new(match self.system.as_ref().and_then(|s| s.process(Pid::from_u32(pid))) {
                Some(process) => read_process(pid, created, process),
                None => ProcInfo::unknown(pid),
            });
            self.cache.insert(pid, (info.clone(), now));
            result.insert(pid, info);
        }
        self.cache.retain(|pid, _| result.contains_key(pid));
        result
    }
}

fn read_process(pid: u32, created: u64, process: &Process) -> ProcInfo {
    // pid 4 is the kernel; sysinfo's name for it varies, the app treats it as "System".
    let name = if pid == 4 { "System".to_string() } else { process.name().to_string_lossy().into_owned() };
    ProcInfo {
        pid,
        created,
        name,
        exe: process.exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
        cwd: process.cwd().map(|p| trim_folder(&p.to_string_lossy())).unwrap_or_default(),
        cmdline: process.cmd().iter().map(|s| s.to_string_lossy().into_owned()).collect(),
        haystack: OnceLock::new(),
    }
}

/// Windows reports the working folder with a trailing backslash; keep it only for a drive root.
fn trim_folder(path: &str) -> String {
    let trimmed = path.trim_end_matches('\\');
    if trimmed.len() == 2 && trimmed.ends_with(':') {
        format!("{trimmed}\\")
    } else {
        trimmed.to_string()
    }
}

// ------------------------------------------------------------------------- network

/// This PC's address on the network it reaches the internet through, for "Copy LAN URL".
/// Connecting a UDP socket sends nothing; it only asks Windows which interface the default
/// route uses, which skips Hyper-V, WSL and VPN adapters that are listed first.
pub fn lan_ipv4() -> Option<String> {
    let routed = (|| {
        let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
        socket.connect("192.0.2.1:9").ok()?; // TEST-NET-1: never routed anywhere
        Some(socket.local_addr().ok()?.ip())
    })();
    if let Some(IpAddr::V4(ip)) = routed {
        if !ip.is_loopback() && !ip.is_unspecified() && !ip.is_link_local() {
            return Some(ip.to_string());
        }
    }
    let networks = sysinfo::Networks::new_with_refreshed_list().ok()?;
    let found = networks.values().flat_map(|data| data.ip_networks()).find_map(|net| match net.addr {
        IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified() => Some(ip.to_string()),
        _ => None,
    });
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listeners_are_grouped_per_process_and_port() {
        let listeners = [
            Listener { port: 8000, address: "::".into(), pid: 7 },
            Listener { port: 8000, address: "0.0.0.0".into(), pid: 7 },
            Listener { port: 80, address: "127.0.0.1".into(), pid: 9 },
        ];
        let servers = group_servers(&listeners);
        assert_eq!(servers.len(), 2);
        assert_eq!(servers[0].port, 80);
        assert_eq!(servers[1].addresses, vec!["0.0.0.0", "::"]);
    }

    #[test]
    fn the_scan_sees_a_socket_this_test_opens() {
        let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = socket.local_addr().unwrap().port();
        let me = std::process::id();
        let listeners = scan_listeners().unwrap();
        assert!(listeners.iter().any(|l| l.port == port && l.pid == me && l.address == "127.0.0.1"));

        let v6 = std::net::TcpListener::bind("[::1]:0").unwrap();
        let port = v6.local_addr().unwrap().port();
        assert!(scan_listeners().unwrap().iter().any(|l| l.port == port && l.pid == me && l.address == "::1"));

        let mut cache = ProcessCache::new();
        cache.parents();
        let info = cache.details(&[me]).remove(&me).unwrap();
        assert!(info.name.to_lowercase().ends_with(".exe"), "name was {:?}", info.name);
        assert!(info.created > 0);
        assert!(!info.exe.is_empty() && !info.cwd.is_empty() && !info.cmdline.is_empty(), "{info:?}");
    }

    #[test]
    fn paths_are_normalised_the_python_way() {
        assert_eq!(normpath("C:/dev//app/./x/.."), r"C:\dev\app");
        assert_eq!(normpath(r"..\a"), r"..\a");
        assert_eq!(normpath(r"C:\"), r"C:\");
        assert_eq!(normpath(r"\\server\share\a\"), r"\\server\share\a");
        assert_eq!(normpath("main.py"), "main.py");
        assert_eq!(canonical_path("Main.PY"), "main.py");
        assert_eq!(canonical_path(""), "");
        // An existing folder resolves to one long, lower-case spelling without a verbatim prefix.
        let windir = std::env::var("WINDIR").unwrap();
        let canonical = canonical_path(&windir.to_uppercase());
        assert!(!canonical.starts_with(r"\\?\") && canonical.ends_with("windows"), "{canonical}");
    }
}

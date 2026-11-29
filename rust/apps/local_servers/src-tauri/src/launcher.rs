//! Start a pinned entry, follow the processes it spawns, and stop them together.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::entries::Entry;
use crate::scan::normpath;
use crate::win::{self, OpenError, Process};

const STOP_WAIT: Duration = Duration::from_secs(5);
const KILL_WAIT: Duration = Duration::from_secs(2);

/// Variables that must not leak into the server we start: another Python inheriting PYTHONPATH
/// or VIRTUAL_ENV from the hub imports the wrong packages. `CTX_*` and `QT_*` go too.
const STRIP_ENV: [&str; 10] = [
    "PYTHONPATH",
    "PYTHONHOME",
    "PYTHONNOUSERSITE",
    "PYTHONEXECUTABLE",
    "VIRTUAL_ENV",
    "VIRTUAL_ENV_PROMPT",
    "__PYVENV_LAUNCHER__",
    "QT_QPA_PLATFORM",
    "QT_PLUGIN_PATH",
    "QML2_IMPORT_PATH",
];

// ------------------------------------------------------------------------- command

pub fn clean_environment(vars: impl IntoIterator<Item = (OsString, OsString)>) -> Vec<(OsString, OsString)> {
    let all: Vec<(OsString, OsString)> = vars.into_iter().collect();
    let folder = |text: &str| normpath(text).to_lowercase().trim_end_matches('\\').to_string();
    let venv = all
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("VIRTUAL_ENV"))
        .map(|(_, v)| folder(&v.to_string_lossy()))
        .filter(|v| !v.is_empty() && v != ".");
    let mut env: Vec<(OsString, OsString)> = all
        .into_iter()
        .filter(|(key, _)| {
            let key = key.to_string_lossy().to_uppercase();
            !STRIP_ENV.contains(&key.as_str())
                && !key.starts_with("CTX_")
                && !key.starts_with("QT_")
                && key != "PYTHONUNBUFFERED"
        })
        .collect();
    if let Some(venv) = venv {
        // Started from inside a virtual environment: its Scripts folder leaves PATH, so
        // `python` in the server's command means the user's Python, not ours.
        for (_, value) in env.iter_mut().filter(|(k, _)| k.eq_ignore_ascii_case("PATH")) {
            let kept: Vec<String> = value
                .to_string_lossy()
                .split(';')
                .filter(|part| {
                    let part = if part.is_empty() { String::new() } else { folder(part) };
                    !(part == venv || part.starts_with(&format!("{venv}\\")))
                })
                .map(String::from)
                .collect();
            *value = kept.join(";").into();
        }
    }
    env.push(("PYTHONUNBUFFERED".into(), "1".into()));
    env
}

/// The command line to give Windows. A command string reaches CreateProcess unchanged, so the
/// user's quoting is kept; batch files need cmd.exe. That includes a bare `npm` or `.\gradlew`,
/// which CreateProcess alone cannot find because it only appends `.exe`.
pub fn command_line(command: &str, cwd: Option<&Path>, path_dirs: &[PathBuf], is_file: &dyn Fn(&Path) -> bool) -> String {
    let stripped = command.trim();
    let first = match stripped.strip_prefix('"') {
        Some(rest) => rest.split('"').next().unwrap_or(""),
        None => stripped.split(' ').next().unwrap_or(""),
    };
    let through_cmd = || format!("cmd.exe /d /c \"{stripped}\"");
    let lower = first.to_lowercase();
    if lower.ends_with(".bat") || lower.ends_with(".cmd") {
        return through_cmd();
    }
    if !first.is_empty() && Path::new(first).extension().is_none() {
        let bases: Vec<PathBuf> = if first.contains('\\') || first.contains('/') {
            vec![cwd.map_or_else(|| PathBuf::from(first), |c| c.join(first))]
        } else {
            path_dirs.iter().map(|d| d.join(first)).collect()
        };
        let has = |extension: &str| bases.iter().any(|b| is_file(&b.with_extension(extension)));
        if !has("exe") && (has("cmd") || has("bat")) {
            return through_cmd();
        }
    }
    stripped.to_string()
}

// ------------------------------------------------------------------------- launches

#[derive(Debug)]
struct Member {
    /// Held open for the life of the launch, so the pid is not reused and children of a parent
    /// that already exited can still be recognised.
    process: Process,
    created: u64,
}

#[derive(Debug)]
pub struct Launch {
    pub entry_id: String,
    pub root: u32,
    pub port: Option<u16>,
    pub started: SystemTime,
    pub seen_listening: bool,
    /// Taken over from an earlier window; its exit is not reported as a failed start.
    pub restored: bool,
    members: HashMap<u32, Member>,
    alive: HashSet<u32>,
}

/// What is kept in the data folder, so Stop still works after the window is reopened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchRecord {
    pub entry_id: String,
    pub root: u32,
    pub port: Option<u16>,
    pub started_ms: u64,
    pub seen_listening: bool,
    /// (pid, creation time) of every process that was running.
    pub members: Vec<(u32, u64)>,
}

impl Launch {
    /// Add every descendant that appeared and return the pids still running. A launcher script
    /// that exits after starting the real server does not lose track of it.
    pub fn refresh_tree(&mut self, parents: &HashMap<u32, u32>) -> HashSet<u32> {
        loop {
            let found: Vec<(u32, u32)> = parents
                .iter()
                .filter(|(pid, parent)| **pid != 0 && !self.members.contains_key(pid) && self.members.contains_key(parent))
                .map(|(pid, parent)| (*pid, *parent))
                .collect();
            let mut added = false;
            for (pid, parent) in found {
                let Ok(process) = Process::watch(pid) else { continue };
                let Some(created) = process.created() else { continue };
                // A child cannot be older than its parent; if it is, the parent id was reused.
                if self.members.get(&parent).is_some_and(|p| created >= p.created) {
                    self.members.insert(pid, Member { process, created });
                    added = true;
                }
            }
            if !added {
                break;
            }
        }
        self.alive = self.members.iter().filter(|(_, m)| m.process.is_running()).map(|(p, _)| *p).collect();
        self.alive.clone()
    }

    /// The process and everything it started have exited.
    pub fn is_gone(&self) -> bool {
        self.alive.is_empty()
    }

    pub fn failed_to_start(&self) -> bool {
        !self.restored && self.is_gone() && !self.seen_listening
    }

    /// Running but not listening yet. There is no time limit: a slow server (ComfyUI loading its
    /// nodes) must not turn back into "stopped" with Start enabled, or it gets started twice.
    pub fn still_starting(&self) -> bool {
        !self.seen_listening && !self.is_gone()
    }

    pub fn exit_code(&self) -> Option<i32> {
        self.members.get(&self.root)?.process.exit_code()
    }

    /// (pid, creation time) of the processes still running.
    pub fn targets(&self) -> Vec<(u32, u64)> {
        let mut targets: Vec<(u32, u64)> =
            self.members.iter().filter(|(_, m)| m.process.is_running()).map(|(p, m)| (*p, m.created)).collect();
        targets.sort_unstable();
        targets
    }

    pub fn record(&self) -> LaunchRecord {
        LaunchRecord {
            entry_id: self.entry_id.clone(),
            root: self.root,
            port: self.port,
            started_ms: self.started.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64),
            seen_listening: self.seen_listening,
            members: self.targets(),
        }
    }

    /// Take over a launch from an earlier window. Only processes whose creation time still
    /// matches are adopted, so a reused pid is never stopped.
    pub fn restore(record: &LaunchRecord) -> Option<Launch> {
        let members: HashMap<u32, Member> = record
            .members
            .iter()
            .filter_map(|&(pid, created)| {
                let process = Process::watch(pid).ok()?;
                (process.created() == Some(created) && process.is_running()).then_some((pid, Member { process, created }))
            })
            .collect();
        if members.is_empty() {
            return None;
        }
        let alive = members.keys().copied().collect();
        Some(Launch {
            entry_id: record.entry_id.clone(),
            root: record.root,
            port: record.port,
            started: UNIX_EPOCH + Duration::from_millis(record.started_ms),
            seen_listening: record.seen_listening,
            restored: true,
            members,
            alive,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartError {
    NoCommand,
    FolderMissing(String),
    Failed(String),
}

pub fn start(entry: &Entry, port: Option<u16>, log_dir: &Path) -> Result<Launch, StartError> {
    if !entry.can_start() {
        return Err(StartError::NoCommand);
    }
    let cwd = (!entry.cwd.is_empty()).then(|| PathBuf::from(&entry.cwd));
    if cwd.as_ref().is_some_and(|c| !c.is_dir()) {
        return Err(StartError::FolderMissing(entry.cwd.clone()));
    }
    let failed = |e: std::io::Error| StartError::Failed(e.to_string());
    std::fs::create_dir_all(log_dir).map_err(failed)?;
    let mut log = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(log_path(log_dir, &entry.id))
        .map_err(failed)?;
    let command = entry.command_for(port);
    write!(log, "\n===== {} start: {command}\n", win::local_timestamp()).map_err(failed)?;
    log.flush().map_err(failed)?;
    let env = clean_environment(std::env::vars_os());
    let path_dirs: Vec<PathBuf> = env
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("PATH"))
        .map(|(_, v)| std::env::split_paths(v).collect())
        .unwrap_or_default();
    let line = command_line(&command, cwd.as_deref(), &path_dirs, &|p| p.is_file());
    let started = match win::spawn_hidden(&line, cwd.as_deref(), &env, &log) {
        Ok(started) => started,
        Err(error) => {
            let _ = writeln!(log, "Could not start: {error}");
            return Err(failed(error));
        }
    };
    let created = started.process.created().unwrap_or(0);
    Ok(Launch {
        entry_id: entry.id.clone(),
        root: started.pid,
        port,
        started: SystemTime::now(),
        seen_listening: false,
        restored: false,
        members: HashMap::from([(started.pid, Member { process: started.process, created })]),
        alive: HashSet::from([started.pid]),
    })
}

pub fn log_path(log_dir: &Path, entry_id: &str) -> PathBuf {
    // Ids come from the stored file; keep a hand-edited one inside the log folder.
    let safe: String = entry_id.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    log_dir.join(format!("{safe}.log"))
}

// ------------------------------------------------------------------------- stopping

/// Stop the given processes and all their children, children first. Returns pids still running.
pub fn stop_tree(targets: &[(u32, u64)], parents: &HashMap<u32, u32>) -> Vec<u32> {
    let own = std::process::id();
    let mut tree: HashMap<u32, (Process, u64)> = HashMap::new();
    let mut survivors: Vec<u32> = Vec::new();
    for &(pid, created) in targets {
        match Process::for_stop(pid) {
            Ok(process) if pid != own && process.created() == Some(created) && process.is_running() => {
                tree.insert(pid, (process, created));
            }
            Err(OpenError::Denied) if win::process_created(pid) == Some(created) => survivors.push(pid),
            _ => {}
        }
    }
    loop {
        let found: Vec<(u32, u32)> = parents
            .iter()
            .filter(|(pid, parent)| **pid != 0 && **pid != own && !tree.contains_key(pid) && tree.contains_key(parent))
            .map(|(pid, parent)| (*pid, *parent))
            .collect();
        let mut added = false;
        for (pid, parent) in found {
            let Ok(process) = Process::for_stop(pid) else { continue };
            let Some(created) = process.created() else { continue };
            if tree.get(&parent).is_some_and(|(_, parent_created)| created >= *parent_created) {
                tree.insert(pid, (process, created));
                added = true;
            }
        }
        if !added {
            break;
        }
    }
    // Children first (deepest first), so a parent cannot respawn one that was already stopped.
    let depth = |mut pid: u32| {
        let mut steps = 0;
        while let Some(parent) = parents.get(&pid).filter(|p| tree.contains_key(p)) {
            pid = *parent;
            steps += 1;
            if steps > tree.len() {
                break;
            }
        }
        steps
    };
    let mut order: Vec<u32> = tree.keys().copied().collect();
    order.sort_by_key(|&pid| std::cmp::Reverse(depth(pid)));
    for pid in &order {
        tree[pid].0.terminate();
    }
    let deadline = Instant::now() + STOP_WAIT;
    for pid in &order {
        tree[pid].0.wait(deadline.saturating_duration_since(Instant::now()));
    }
    for pid in &order {
        let process = &tree[pid].0;
        if process.is_running() {
            process.terminate();
            if !process.wait(KILL_WAIT) {
                survivors.push(*pid);
            }
        }
    }
    survivors
}

/// Stop exactly this process (a server this app did not start). The creation time check keeps a
/// reused pid from stopping an unrelated process.
pub fn stop_one(pid: u32, created: u64) -> bool {
    if pid == 0 || pid == 4 || pid == std::process::id() || created == 0 {
        return false;
    }
    let process = match Process::for_stop(pid) {
        Ok(process) => process,
        Err(OpenError::NotFound) => return true,
        Err(OpenError::Denied) => return false,
    };
    if process.created() != Some(created) {
        return false;
    }
    if !process.is_running() {
        return true;
    }
    process.terminate();
    if process.wait(STOP_WAIT) {
        return true;
    }
    process.terminate();
    process.wait(KILL_WAIT)
}

// ------------------------------------------------------------------------- logs

/// The last `lines` lines of a log, reading at most `max_bytes` from its end.
pub fn tail(path: &Path, lines: usize, max_bytes: u64) -> String {
    let read = || -> std::io::Result<Vec<u8>> {
        let mut file = std::fs::File::open(path)?;
        let size = file.seek(SeekFrom::End(0))?;
        file.seek(SeekFrom::Start(size.saturating_sub(max_bytes)))?;
        let mut data = Vec::new();
        file.read_to_end(&mut data)?;
        Ok(data)
    };
    let Ok(data) = read() else {
        return String::new();
    };
    // Progress bars redraw with a lone CR; show each redraw as its own line.
    let text = String::from_utf8_lossy(&data).replace("\r\n", "\n").replace('\r', "\n");
    let all: Vec<&str> = text.strip_suffix('\n').unwrap_or(&text).split('\n').collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entries::tests::scratch;
    use crate::scan::ProcessCache;

    fn vars(items: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
        items.iter().map(|(k, v)| (OsString::from(*k), OsString::from(*v))).collect()
    }

    fn value<'a>(env: &'a [(OsString, OsString)], key: &str) -> Option<&'a str> {
        env.iter().find(|(k, _)| k == key).and_then(|(_, v)| v.to_str())
    }

    #[test]
    fn the_hubs_variables_stay_out_of_the_server() {
        let env = clean_environment(vars(&[
            ("PythonPath", "x"),
            ("VIRTUAL_ENV", r"C:\hub\venv"),
            ("CTX_ROOT", "x"),
            ("ctx_lang", "ko"),
            ("QT_SCALE_FACTOR", "2"),
            ("__PYVENV_LAUNCHER__", "x"),
            ("PYTHONUNBUFFERED", "0"),
            ("KEEP", "yes"),
            ("Path", r"C:\hub\venv\Scripts;C:\hub\venv;C:\hub\venv2;C:\Windows"),
        ]));
        let keys: Vec<String> = env.iter().map(|(k, _)| k.to_string_lossy().into_owned()).collect();
        assert_eq!(keys, vec!["KEEP", "Path", "PYTHONUNBUFFERED"]);
        assert_eq!(value(&env, "Path"), Some(r"C:\hub\venv2;C:\Windows"));
        assert_eq!(value(&env, "PYTHONUNBUFFERED"), Some("1"));
    }

    #[test]
    fn batch_files_go_through_cmd_and_other_commands_stay_as_written() {
        let dirs = [PathBuf::from(r"C:\node"), PathBuf::from(r"C:\bin")];
        let files = [r"C:\node\npm.cmd", r"C:\bin\python.exe", r"C:\bin\python.bat", r"C:\app\gradlew.bat"];
        let is_file = |p: &Path| files.iter().any(|f| p == Path::new(f));
        let line = |c: &str| command_line(c, Some(Path::new(r"C:\app")), &dirs, &is_file);
        assert_eq!(line(r"  C:\x\run.bat --port 5 "), "cmd.exe /d /c \"C:\\x\\run.bat --port 5\"");
        assert_eq!(line(r#""C:\a b\run.CMD" -x"#), "cmd.exe /d /c \"\"C:\\a b\\run.CMD\" -x\"");
        assert_eq!(line("python -m http.server 8000"), "python -m http.server 8000");
        assert_eq!(line("npm run dev -- --port 3000"), "cmd.exe /d /c \"npm run dev -- --port 3000\"");
        assert_eq!(line(r".\gradlew bootRun"), "cmd.exe /d /c \".\\gradlew bootRun\"");
        assert_eq!(line(r#""C:\Program Files\x\app.exe" a"#), r#""C:\Program Files\x\app.exe" a"#);
        assert_eq!(line("unknown-tool --go"), "unknown-tool --go");
    }

    #[test]
    fn the_log_tail_keeps_the_last_lines() {
        let path = scratch("tail").join("a.log");
        std::fs::write(&path, "one\r\ntwo\r10%\r20%\nthree\n").unwrap();
        assert_eq!(tail(&path, 3, 1024), "10%\n20%\nthree");
        assert_eq!(tail(&path, 1, 1024), "three");
        assert_eq!(tail(Path::new("Z:/missing.log"), 10, 1024), "");
        assert_eq!(log_path(Path::new("logs"), r"..\..\x"), Path::new("logs").join("______x.log"));
    }

    fn entry(command: &str, cwd: &Path) -> Entry {
        Entry { id: "t".into(), name: "T".into(), command: command.into(), cwd: cwd.to_string_lossy().into(), ..Default::default() }
    }

    fn wait_until(what: impl FnMut() -> bool) -> bool {
        let mut what = what;
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if what() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    #[test]
    fn a_started_tree_is_followed_and_stopped_with_its_children() {
        let dir = scratch("tree");
        let mut launch = start(&entry("cmd.exe /d /c ping -n 60 127.0.0.1", &dir), None, &dir.join("logs")).unwrap();
        let mut processes = ProcessCache::new();
        assert!(wait_until(|| launch.refresh_tree(&processes.parents()).len() >= 2), "ping did not appear");
        assert!(launch.still_starting() && !launch.failed_to_start());
        // Still starting however long it takes to listen.
        launch.started -= Duration::from_secs(3600);
        assert!(launch.still_starting());
        let targets = launch.targets();
        // A reopened window can adopt it from the record and still stop it.
        let mut adopted = Launch::restore(&launch.record()).expect("restore");
        assert_eq!(adopted.targets(), targets);
        assert!(adopted.restored && adopted.still_starting() && !adopted.failed_to_start());
        adopted.seen_listening = true;
        assert!(!adopted.still_starting());
        // A record whose creation time does not match is not adopted.
        let mut stale = launch.record();
        stale.members.iter_mut().for_each(|(_, created)| *created += 1);
        assert!(Launch::restore(&stale).is_none());
        assert_eq!(stop_tree(&targets, &processes.parents()), Vec::<u32>::new());
        assert!(wait_until(|| launch.refresh_tree(&processes.parents()).is_empty()));
        assert!(!launch.still_starting());
        let log = tail(&log_path(&dir.join("logs"), "t"), 200, 65536);
        assert!(log.contains("start: cmd.exe /d /c ping"), "{log}");
    }

    #[test]
    fn an_early_exit_is_a_failed_start_with_its_code() {
        let dir = scratch("exit");
        std::fs::write(dir.join("run me.cmd"), "@echo off\r\necho unbuffered=%PYTHONUNBUFFERED%\r\necho ctx=[%CTX_TEST_LEAK%]\r\nexit /b 3\r\n").unwrap();
        std::env::set_var("CTX_TEST_LEAK", "leaked");
        let command = format!("\"{}\"", dir.join("run me.cmd").display());
        let mut launch = start(&entry(&command, &dir), None, &dir.join("logs")).unwrap();
        let mut processes = ProcessCache::new();
        assert!(wait_until(|| launch.refresh_tree(&processes.parents()).is_empty()));
        assert!(launch.failed_to_start());
        assert_eq!(launch.exit_code(), Some(3));
        let log = tail(&log_path(&dir.join("logs"), "t"), 200, 65536);
        assert!(log.contains("unbuffered=1") && log.contains("ctx=[]"), "{log}");
    }

    #[test]
    fn start_reports_a_missing_folder_and_command() {
        let dir = scratch("nostart");
        assert_eq!(start(&entry("", &dir), None, &dir).err(), Some(StartError::NoCommand));
        let missing = dir.join("nope");
        assert_eq!(
            start(&entry("x", &missing), None, &dir).err(),
            Some(StartError::FolderMissing(missing.to_string_lossy().into()))
        );
        assert!(matches!(start(&entry("no-such-program-xyz", &dir), None, &dir), Err(StartError::Failed(_))));
    }

    #[test]
    fn stopping_one_process_checks_its_creation_time() {
        let mut child = std::process::Command::new("ping").args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let created = win::process_created(child.id()).unwrap();
        assert!(!stop_one(child.id(), created + 1), "a different process must not be stopped");
        assert!(child.try_wait().unwrap().is_none());
        assert!(stop_one(child.id(), created));
        assert!(child.wait().is_ok());
        assert!(!stop_one(0, 1) && !stop_one(4, 1) && !stop_one(std::process::id(), 1));
    }
}

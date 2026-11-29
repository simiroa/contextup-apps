//! Pinned entries: servers the user starts from here, recognised by process, not by port.
//! The file format is the Python version's (`{"version": 1, "entries": […]}`).

use std::hash::{BuildHasher, Hasher, RandomState};
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::scan::{canonical_path, ProcInfo};

pub const PORT_PLACEHOLDER: &str = "{port}";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub command: String,
    pub cwd: String,
    pub port: u16,
    /// Every token must appear in the process's folder, exe path or command line.
    /// Empty means "recognise by working folder".
    #[serde(rename = "match")]
    pub match_text: Vec<String>,
    pub preset: String,
    /// A preset entry follows the hub's settings until the user edits it.
    pub customized: bool,
}

impl Entry {
    pub fn has_port_placeholder(&self) -> bool {
        self.command.contains(PORT_PLACEHOLDER)
    }

    pub fn can_start(&self) -> bool {
        !self.command.trim().is_empty()
    }

    /// The command with `{port}` filled in: `port` when given, else the entry's own.
    pub fn command_for(&self, port: Option<u16>) -> String {
        let port = port.filter(|p| *p != 0).or((self.port != 0).then_some(self.port));
        self.command.replace(PORT_PLACEHOLDER, &port.map(|p| p.to_string()).unwrap_or_default())
    }

    /// Path tokens are resolved (8.3 names, junctions) to match the resolved paths in the
    /// process haystack; other text is only lower-cased.
    pub fn match_tokens(&self) -> Vec<String> {
        self.match_text.iter().map(|t| t.trim()).filter(|t| !t.is_empty()).map(canonical_path).collect()
    }

    pub fn matches(&self, process: &ProcInfo) -> bool {
        let tokens = self.match_tokens();
        if !tokens.is_empty() {
            let haystack = process.haystack();
            return !haystack.is_empty() && tokens.iter().all(|token| haystack.contains(token.as_str()));
        }
        if !self.cwd.is_empty() && !process.cwd.is_empty() {
            let own = canonical_path(&self.cwd);
            let theirs = canonical_path(&process.cwd);
            return theirs == own || theirs.starts_with(&format!("{own}\\"));
        }
        false
    }

    /// Read one stored entry, tolerating the same variations the Python version accepted.
    fn from_value(raw: &Value) -> Option<Entry> {
        let raw = raw.as_object()?;
        let text = |key: &str| match raw.get(key) {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ => String::new(),
        };
        let (id, name) = (text("id"), text("name"));
        if id.is_empty() || name.is_empty() {
            return None;
        }
        let match_text = match raw.get("match") {
            Some(Value::String(s)) => vec![s.clone()],
            Some(Value::Array(items)) => items.iter().filter_map(|v| v.as_str().map(String::from)).collect(),
            _ => Vec::new(),
        };
        let port = match raw.get("port") {
            Some(Value::Number(n)) => n.as_f64().map_or(0, |f| f as i64),
            Some(Value::String(s)) => s.trim().parse::<i64>().unwrap_or(0),
            _ => 0,
        };
        Some(Entry {
            id,
            name,
            command: text("command"),
            cwd: text("cwd"),
            port: u16::try_from(port).unwrap_or(0),
            match_text,
            preset: text("preset"),
            customized: truthy(raw.get("customized")),
        })
    }
}

/// Python's idea of true, for values the hub or the old app wrote.
pub fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64() != Some(0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

/// Ten hex characters that no current entry uses.
pub fn new_entry_id(existing: &[Entry]) -> String {
    loop {
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_usize(existing.len());
        let id = format!("{:010x}", hasher.finish() & 0xFF_FFFF_FFFF);
        if !existing.iter().any(|e| e.id == id) {
            return id;
        }
    }
}

#[derive(Serialize)]
struct StoredFile<'a> {
    version: u8,
    entries: &'a [Entry],
}

pub struct EntryStore {
    pub path: PathBuf,
    pub entries: Vec<Entry>,
    /// Why the file could not be read; the file is kept aside before it is written over.
    pub load_error: Option<String>,
}

impl EntryStore {
    pub fn new(path: PathBuf) -> Self {
        Self { path, entries: Vec::new(), load_error: None }
    }

    pub fn load(&mut self) {
        self.entries.clear();
        self.load_error = None;
        if !self.path.exists() {
            return;
        }
        let parsed: Result<Value, String> = std::fs::read_to_string(&self.path)
            .map_err(|e| e.to_string())
            .and_then(|text| serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string()));
        match parsed {
            Ok(data) => {
                let stored = data.get("entries").and_then(Value::as_array);
                self.entries = stored.into_iter().flatten().filter_map(Entry::from_value).collect();
            }
            Err(error) => self.load_error = Some(error),
        }
    }

    pub fn save(&mut self) -> io::Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if self.load_error.take().is_some() {
            let aside = self.path.with_extension("json.bad");
            if !aside.exists() {
                std::fs::copy(&self.path, aside)?;
            }
        }
        let text = serde_json::to_string_pretty(&StoredFile { version: 1, entries: &self.entries })?;
        write_atomically(&self.path, text.as_bytes())
    }

    pub fn get(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    pub fn upsert(&mut self, entry: Entry) -> io::Result<()> {
        match self.entries.iter_mut().find(|e| e.id == entry.id) {
            Some(existing) => *existing = entry,
            None => self.entries.push(entry),
        }
        self.save()
    }

    pub fn remove(&mut self, id: &str) -> io::Result<()> {
        self.entries.retain(|e| e.id != id);
        self.save()
    }
}

/// Write a sibling temporary file, then rename over the target.
pub fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    let temporary = path.with_file_name(name);
    std::fs::write(&temporary, bytes)?;
    std::fs::rename(&temporary, path)
}

/// Copy the pinned entries the Python version kept in the hub's userdata, once. The old file
/// stays. Returns whether anything was copied.
pub fn migrate(new_path: &Path, old_path: &Path) -> io::Result<bool> {
    if new_path.exists() || !old_path.is_file() {
        return Ok(false);
    }
    if let Some(parent) = new_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    write_atomically(new_path, &std::fs::read(old_path)?)?;
    Ok(true)
}

/// Pin a server that is already running: reuse its command line and folder.
pub fn entry_from_process(process: &ProcInfo, id: String, name: &str, port: u16) -> Entry {
    let port_text = (port != 0).then(|| port.to_string());
    let swap = |part: &String| -> String {
        if let Some(port) = &port_text {
            if part == port {
                return PORT_PLACEHOLDER.to_string();
            }
            if part.ends_with(&format!("={port}")) || part.ends_with(&format!(":{port}")) {
                return quote(&format!("{}{PORT_PLACEHOLDER}", &part[..part.len() - port.len()]));
            }
        }
        quote(part)
    };
    let command = process.cmdline.iter().map(swap).collect::<Vec<_>>().join(" ");
    Entry { id, name: name.into(), command, cwd: process.cwd.clone(), port, ..Default::default() }
}

fn quote(part: &str) -> String {
    if part.contains(' ') && !part.starts_with('"') {
        format!("\"{part}\"")
    } else {
        part.to_string()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A fresh, empty folder under the temp directory.
    pub(crate) fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("localservers-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn process(cwd: &str, exe: &str, cmdline: &[&str]) -> ProcInfo {
        ProcInfo::new(100, 1, "python.exe", exe, cwd, cmdline)
    }

    #[test]
    fn every_match_token_must_appear() {
        let entry = Entry { match_text: vec!["main.py".into(), r"d:/AI/ComfyUI".into()], ..Default::default() };
        assert!(entry.matches(&process(r"D:\ai\comfyui", r"C:\py\python.exe", &["python", "-s", "main.py"])));
        // A token also matches the command line when the working folder is elsewhere.
        assert!(entry.matches(&process(r"C:\x", r"C:\py\python.exe", &["python", r"D:\AI\ComfyUI\main.py"])));
        assert!(!entry.matches(&process(r"D:\ai\comfyui", r"C:\py\python.exe", &["python", "server.py"])));
        assert!(!entry.matches(&process("", "", &[])));
    }

    #[test]
    fn without_tokens_the_working_folder_decides() {
        let entry = Entry { cwd: r"D:\dev\site".into(), ..Default::default() };
        assert!(entry.matches(&process(r"d:\dev\SITE", "", &[])));
        assert!(entry.matches(&process(r"D:\dev\site\web", "", &[])));
        assert!(!entry.matches(&process(r"D:\dev\site2", "", &[])));
        assert!(!entry.matches(&process("", "", &["node"])));
        assert!(!Entry::default().matches(&process(r"D:\dev", "", &[])));
    }

    #[test]
    fn relative_script_paths_count_as_full_paths() {
        let root = scratch("relative");
        std::fs::create_dir_all(root.join("ComfyUI")).unwrap();
        std::fs::write(root.join("ComfyUI").join("main.py"), "").unwrap();
        let entry = Entry { match_text: vec![root.join("ComfyUI").join("main.py").to_string_lossy().into()], ..Default::default() };
        let running = process(&root.to_string_lossy(), r"C:\py\python.exe", &["python", r"ComfyUI\main.py"]);
        assert!(entry.matches(&running));
    }

    #[test]
    fn the_command_takes_the_planned_port() {
        let entry = Entry { command: "serve --port {port}".into(), port: 3000, ..Default::default() };
        assert_eq!(entry.command_for(Some(3001)), "serve --port 3001");
        assert_eq!(entry.command_for(None), "serve --port 3000");
        assert_eq!(Entry { command: "x {port}".into(), ..Default::default() }.command_for(None), "x ");
    }

    #[test]
    fn pinning_turns_the_port_into_a_placeholder() {
        let running = process(r"D:\dev", r"C:\Program Files\nodejs\node.exe", &[
            r"C:\Program Files\nodejs\node.exe", "server.js", "--port=8080", "--bind", "127.0.0.1:8080", "8080", "x 8080",
        ]);
        let entry = entry_from_process(&running, "abc".into(), "Dev server", 8080);
        assert_eq!(
            entry.command,
            "\"C:\\Program Files\\nodejs\\node.exe\" server.js --port={port} --bind 127.0.0.1:{port} {port} \"x 8080\""
        );
        assert_eq!((entry.cwd.as_str(), entry.port, entry.name.as_str()), (r"D:\dev", 8080, "Dev server"));
    }

    #[test]
    fn migration_copies_the_old_file_once_and_keeps_it() {
        let dir = scratch("migrate");
        let old = dir.join("userdata").join("local_servers.json");
        let new = dir.join("app_data").join("local_servers.json");
        assert!(!migrate(&new, &old).unwrap(), "nothing to copy");
        std::fs::create_dir_all(old.parent().unwrap()).unwrap();
        // What the Python version wrote (with a BOM an editor may have added).
        std::fs::write(&old, "\u{feff}{\"version\": 1, \"entries\": [{\"id\": \"comfyui\", \"name\": \"ComfyUI\", \"port\": 8190, \"match\": [\"main.py\"], \"preset\": \"comfyui\", \"customized\": false}]}").unwrap();
        assert!(migrate(&new, &old).unwrap());
        assert!(old.exists(), "the old file is kept");
        let mut store = EntryStore::new(new.clone());
        store.load();
        assert_eq!(store.entries.len(), 1);
        assert_eq!((store.entries[0].port, store.entries[0].preset.as_str()), (8190, "comfyui"));
        // A second run must not bring old data back over the new file.
        store.remove("comfyui").unwrap();
        assert!(!migrate(&new, &old).unwrap());
        store.load();
        assert!(store.entries.is_empty());
    }

    #[test]
    fn stored_entries_are_read_leniently_and_written_in_the_old_format() {
        let dir = scratch("store");
        let path = dir.join("local_servers.json");
        std::fs::write(&path, r#"{"entries": [{"id": "a", "name": "A", "port": "3000", "match": "npm", "extra": 1},
            {"name": "no id"}, {"id": "b"}, 5, {"id": "c", "name": "C", "port": "x", "customized": 1}]}"#).unwrap();
        let mut store = EntryStore::new(path.clone());
        store.load();
        assert_eq!(store.entries.len(), 2);
        assert_eq!((store.entries[0].port, store.entries[0].match_text.clone()), (3000, vec!["npm".to_string()]));
        assert!(store.entries[1].port == 0 && store.entries[1].customized);
        store.upsert(Entry { id: "d".into(), name: "한글".into(), ..Default::default() }).unwrap();
        let written = std::fs::read_to_string(&path).unwrap();
        assert!(written.contains("\"version\": 1") && written.contains("\"match\"") && written.contains("한글"));
    }

    #[test]
    fn an_unreadable_file_is_kept_aside_before_it_is_replaced() {
        let dir = scratch("broken");
        let path = dir.join("local_servers.json");
        std::fs::write(&path, "{ not json").unwrap();
        let mut store = EntryStore::new(path.clone());
        store.load();
        assert!(store.load_error.is_some() && store.entries.is_empty());
        store.upsert(Entry { id: "a".into(), name: "A".into(), ..Default::default() }).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("local_servers.json.bad")).unwrap(), "{ not json");
    }

    #[test]
    fn new_ids_are_ten_hex_characters() {
        let id = new_entry_id(&[]);
        assert!(id.len() == 10 && id.chars().all(|c| c.is_ascii_hexdigit()), "{id}");
        assert_ne!(id, new_entry_id(&[]));
    }
}

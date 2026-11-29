//! ComfyUI as a pinned entry, built from the ComfyUI path the hub already knows.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::entries::{truthy, Entry, PORT_PLACEHOLDER};
use crate::scan::normpath;

pub const PRESET_ID: &str = "comfyui";
pub const DEFAULT_PORT: u16 = 8190;
const GPU_FLAGS: [(&str, &str); 5] = [
    ("windows_standalone", "--windows-standalone-build"),
    ("sage_attention", "--use-sage-attention"),
    ("fp16_fast_accumulation", "--fast"),
    ("low_vram", "--lowvram"),
    ("cpu_only", "--cpu"),
];
/// Folders that may hold the Python environment for a ComfyUI checkout: venv and uv (.venv)
/// keep python.exe under Scripts, conda keeps it at the environment root.
const ENV_FOLDERS: [&str; 5] = ["venv", ".venv", "env", ".conda", "conda_env"];

/// Where the ComfyUI settings come from.
#[derive(Debug, Clone, Default)]
pub struct Sources {
    /// `CTX_ROOT`: holds `userdata/settings.json` and `config.json`.
    pub hub_root: Option<PathBuf>,
    /// `COMFYUI_PATH` as the hub exports it.
    pub path_variable: Option<String>,
    /// `COMFYUI_USE_LAUNCHER`, if someone set it as a variable.
    pub launcher_variable: Option<String>,
}

impl Sources {
    pub fn from_env(hub_root: Option<PathBuf>) -> Self {
        let var = |name: &str| std::env::var(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        Self {
            hub_root: hub_root.filter(|r| r.is_dir()),
            path_variable: var("COMFYUI_PATH"),
            launcher_variable: var("COMFYUI_USE_LAUNCHER"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    NoPath,
    PathMissing(String),
    /// main.py is neither in this folder nor in its ComfyUI folder.
    NoMain(PathBuf),
    NoPython,
}

#[derive(Debug, Default)]
pub struct Setup {
    pub comfy_dir: Option<PathBuf>,
    pub python: Option<PathBuf>,
    pub launcher: Option<PathBuf>,
    pub gpu_options: serde_json::Map<String, Value>,
    pub problem: Option<Problem>,
}

fn read_json(path: &Path) -> Value {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(text.trim_start_matches('\u{feff}')).ok())
        .unwrap_or(Value::Null)
}

/// The hub's own order: the path it exports, then the ComfyUI key in user settings, then the
/// hub config override. Also returns the user settings.
fn configured_path(sources: &Sources) -> (String, Value) {
    let root = sources.hub_root.as_deref();
    let settings = root.map_or(Value::Null, |r| read_json(&r.join("userdata").join("settings.json")));
    if let Some(path) = &sources.path_variable {
        return (path.clone(), settings);
    }
    let text = |v: Option<&Value>| v.and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(String::from);
    if let Some(path) = text(settings.get("COMFYUI_PATH")) {
        return (path, settings);
    }
    if let Some(root) = root {
        let config = read_json(&root.join("config.json"));
        let mut value = config.pointer("/paths/tool_overrides/comfyui");
        if let Some(Value::Object(object)) = value {
            value = object.get("path").filter(|v| truthy(Some(v))).or_else(|| object.get("value"));
        }
        if let Some(path) = text(value) {
            return (path, settings);
        }
    }
    (String::new(), settings)
}

/// `%NAME%`, `$NAME` and `${NAME}`; unknown names stay as written.
fn expand_variables(text: &str) -> String {
    let pattern = regex::Regex::new(r"%([^%]+)%|\$\{([^}]+)\}|\$([A-Za-z_][A-Za-z0-9_]*)").unwrap();
    pattern
        .replace_all(text, |found: &regex::Captures| {
            let name = found.get(1).or_else(|| found.get(2)).or_else(|| found.get(3)).map_or("", |m| m.as_str());
            std::env::var(name).unwrap_or_else(|_| found[0].to_string())
        })
        .into_owned()
}

fn find_python(comfy_dir: &Path) -> Option<PathBuf> {
    if let Some(portable) = comfy_dir.parent().map(|p| p.join("python_embeded").join("python.exe")) {
        if portable.is_file() {
            return Some(portable);
        }
    }
    ENV_FOLDERS
        .iter()
        .flat_map(|folder| {
            [comfy_dir.join(folder).join("Scripts").join("python.exe"), comfy_dir.join(folder).join("python.exe")]
        })
        .find(|candidate| candidate.is_file())
}

pub fn resolve(sources: &Sources) -> Setup {
    let (raw, settings) = configured_path(sources);
    let gpu_options = match settings.get("COMFYUI_GPU_OPTIONS") {
        Some(Value::Object(options)) => options.clone(),
        _ => serde_json::Map::from_iter([("windows_standalone".to_string(), Value::Bool(true))]),
    };
    let mut setup = Setup { gpu_options, ..Default::default() };
    if raw.is_empty() {
        setup.problem = Some(Problem::NoPath);
        return setup;
    }
    let path = PathBuf::from(normpath(&expand_variables(&raw)));
    let use_launcher = truthy(settings.get("COMFYUI_USE_LAUNCHER"))
        || sources.launcher_variable.as_deref().is_some_and(|v| !matches!(v.to_lowercase().as_str(), "0" | "false" | "no" | "off"));
    let base = if path.is_file() {
        // Like the old dashboard: a .bat runs only when COMFYUI_USE_LAUNCHER is on. Otherwise
        // its folder is used and ComfyUI is started with the GPU options.
        let batch = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("bat") || e.eq_ignore_ascii_case("cmd"));
        if batch && use_launcher {
            setup.launcher = Some(path.clone());
        }
        path.parent().map(Path::to_path_buf).unwrap_or_default()
    } else if path.is_dir() {
        path
    } else {
        setup.problem = Some(Problem::PathMissing(raw));
        return setup;
    };
    setup.comfy_dir = [base.clone(), base.join("ComfyUI")].into_iter().find(|c| c.join("main.py").is_file());
    let Some(comfy_dir) = &setup.comfy_dir else {
        setup.problem = Some(Problem::NoMain(base));
        return setup;
    };
    setup.python = find_python(comfy_dir);
    if setup.python.is_none() && setup.launcher.is_none() {
        setup.problem = Some(Problem::NoPython);
    }
    setup
}

fn gpu_flags(options: &serde_json::Map<String, Value>) -> Vec<&'static str> {
    GPU_FLAGS.iter().filter(|(key, _)| truthy(options.get(*key))).map(|(_, flag)| *flag).collect()
}

pub fn build_entry(setup: &Setup, id: &str) -> Entry {
    let mut entry =
        Entry { id: id.into(), name: "ComfyUI".into(), port: DEFAULT_PORT, preset: PRESET_ID.into(), ..Default::default() };
    let Some(comfy_dir) = &setup.comfy_dir else {
        return entry;
    };
    let text = |p: &Path| p.to_string_lossy().into_owned();
    let parent = comfy_dir.parent().unwrap_or(comfy_dir);
    // Recognise ComfyUI however it was started (this app, its .bat launcher, or a terminal):
    // python running main.py from this install. The portable build runs from the folder above
    // ComfyUI with a relative path, so only it widens the match to that folder; for other
    // installs the parent may hold unrelated tools.
    let portable = parent.join("python_embeded").join("python.exe").is_file();
    entry.match_text = vec!["main.py".into(), text(if portable { parent } else { comfy_dir })];
    if let Some(launcher) = &setup.launcher {
        entry.command = format!("\"{}\"", text(launcher));
        entry.cwd = launcher.parent().map(text).unwrap_or_default();
        // The .bat chooses its own port; the real one is found from the process tree.
        entry.port = 0;
        return entry;
    }
    entry.cwd = text(comfy_dir);
    let Some(python) = &setup.python else {
        return entry;
    };
    let mut parts = vec![
        format!("\"{}\"", text(python)),
        "-s".into(),
        format!("\"{}\"", text(&comfy_dir.join("main.py"))),
        "--listen".into(),
        "127.0.0.1".into(),
        "--port".into(),
        PORT_PLACEHOLDER.into(),
    ];
    parts.extend(gpu_flags(&setup.gpu_options).into_iter().map(String::from));
    entry.command = parts.join(" ");
    entry
}

/// Rebuild an uncustomised preset from the current hub settings. Returns the entry and why it
/// cannot start (None when ComfyUI can start).
pub fn refresh_preset(entry: &Entry, sources: &Sources) -> (Entry, Option<Problem>) {
    if entry.customized {
        return (entry.clone(), None);
    }
    let setup = resolve(sources);
    let mut fresh = build_entry(&setup, &entry.id);
    if !entry.name.is_empty() {
        fresh.name = entry.name.clone();
    }
    (fresh, setup.problem)
}

pub fn is_comfy_title(title: &str) -> bool {
    title.trim().eq_ignore_ascii_case("comfyui")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entries::tests::scratch;

    fn touch(path: PathBuf) -> PathBuf {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "").unwrap();
        path
    }

    fn sources(root: &Path, settings: &str) -> Sources {
        std::fs::create_dir_all(root.join("userdata")).unwrap();
        std::fs::write(root.join("userdata").join("settings.json"), settings).unwrap();
        Sources { hub_root: Some(root.to_path_buf()), ..Default::default() }
    }

    fn settings_for(path: &Path, extra: &str) -> String {
        format!("{{\"COMFYUI_PATH\": {}{extra}}}", Value::String(path.to_string_lossy().into_owned()))
    }

    #[test]
    fn a_portable_build_gets_its_embedded_python_and_standalone_flag() {
        let root = scratch("comfy-portable");
        let portable = root.join("ComfyUI_windows_portable");
        let python = touch(portable.join("python_embeded").join("python.exe"));
        let main = touch(portable.join("ComfyUI").join("main.py"));
        let setup = resolve(&sources(&root, &settings_for(&portable, "")));
        assert_eq!(setup.problem, None);
        let entry = build_entry(&setup, PRESET_ID);
        assert_eq!(
            entry.command,
            format!(
                "\"{}\" -s \"{}\" --listen 127.0.0.1 --port {{port}} --windows-standalone-build",
                python.display(),
                main.display()
            )
        );
        assert_eq!(entry.cwd, portable.join("ComfyUI").to_string_lossy());
        assert_eq!(entry.port, 8190);
        assert_eq!(entry.match_text, vec!["main.py".to_string(), portable.to_string_lossy().into_owned()]);
    }

    #[test]
    fn venv_uv_and_conda_pythons_are_found_and_gpu_options_apply() {
        for folder in [r"venv\Scripts", r".venv\Scripts", r".conda"] {
            let root = scratch(&format!("comfy-env-{}", folder.replace(['\\', '.'], "")));
            let checkout = root.join("ComfyUI");
            touch(checkout.join("main.py"));
            let python = touch(checkout.join(folder).join("python.exe"));
            let options = r#", "COMFYUI_GPU_OPTIONS": {"low_vram": true, "cpu_only": false, "sage_attention": 1}"#;
            let setup = resolve(&sources(&root, &settings_for(&checkout, options)));
            let entry = build_entry(&setup, PRESET_ID);
            assert!(entry.command.starts_with(&format!("\"{}\" -s ", python.display())), "{}", entry.command);
            assert!(entry.command.ends_with("--port {port} --use-sage-attention --lowvram"), "{}", entry.command);
            assert_eq!(entry.match_text[1], checkout.to_string_lossy(), "only a portable build widens the match");
        }
    }

    #[test]
    fn a_batch_file_runs_only_when_the_launcher_setting_is_on() {
        let root = scratch("comfy-bat");
        let bat = touch(root.join("run_nvidia_gpu.bat"));
        touch(root.join("ComfyUI").join("main.py"));
        let off = resolve(&sources(&root, &settings_for(&bat, "")));
        assert_eq!((off.launcher.clone(), off.problem.clone()), (None, Some(Problem::NoPython)));

        let on = resolve(&sources(&root, &settings_for(&bat, r#", "COMFYUI_USE_LAUNCHER": true"#)));
        let entry = build_entry(&on, PRESET_ID);
        assert_eq!(entry.command, format!("\"{}\"", bat.display()));
        assert_eq!((entry.port, entry.cwd.clone()), (0, root.to_string_lossy().into_owned()));

        let mut by_variable = sources(&root, &settings_for(&bat, ""));
        by_variable.launcher_variable = Some("1".into());
        assert_eq!(resolve(&by_variable).launcher, Some(bat));
    }

    #[test]
    fn the_path_comes_from_variable_then_settings_then_config() {
        let root = scratch("comfy-order");
        std::fs::write(root.join("config.json"), r#"{"paths": {"tool_overrides": {"comfyui": {"value": "C:/from/config"}}}}"#).unwrap();
        let mut from = sources(&root, "{}");
        assert_eq!(configured_path(&from).0, "C:/from/config");
        from = sources(&root, r#"{"COMFYUI_PATH": "C:/from/settings"}"#);
        assert_eq!(configured_path(&from).0, "C:/from/settings");
        from.path_variable = Some("C:/from/variable".into());
        assert_eq!(configured_path(&from).0, "C:/from/variable");
    }

    #[test]
    fn problems_leave_an_entry_without_a_command() {
        let root = scratch("comfy-none");
        let nothing = resolve(&sources(&root, "{}"));
        assert_eq!(nothing.problem, Some(Problem::NoPath));
        let entry = build_entry(&nothing, PRESET_ID);
        assert!(!entry.can_start() && entry.port == 8190 && entry.preset == PRESET_ID);

        let missing = resolve(&sources(&root, r#"{"COMFYUI_PATH": "Z:/no/such/folder"}"#));
        assert_eq!(missing.problem, Some(Problem::PathMissing("Z:/no/such/folder".into())));
        let empty = resolve(&sources(&root, &settings_for(&root, "")));
        assert_eq!(empty.problem, Some(Problem::NoMain(PathBuf::from(normpath(&root.to_string_lossy())))));
    }

    #[test]
    fn a_customised_preset_is_left_alone() {
        let entry = Entry { id: PRESET_ID.into(), name: "Mine".into(), command: "x".into(), preset: PRESET_ID.into(), customized: true, ..Default::default() };
        assert_eq!(refresh_preset(&entry, &Sources::default()), (entry.clone(), None));
        let (fresh, problem) = refresh_preset(&Entry { customized: false, ..entry }, &Sources::default());
        assert_eq!((fresh.name.as_str(), fresh.command.as_str(), problem), ("Mine", "", Some(Problem::NoPath)));
        assert!(is_comfy_title(" ComfyUI ") && !is_comfy_title("ComfyUI Manager"));
    }
}

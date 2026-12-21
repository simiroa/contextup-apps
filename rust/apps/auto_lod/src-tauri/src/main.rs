// No console window in release builds; the hub still captures stderr through its pipes.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod batch;
mod job;
mod load;
mod mesh;
mod mtl;
mod simplify;
#[cfg(test)]
mod tests;
mod write;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use ctx_app::HubEnv;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};

use batch::{FileEntry, Summary};

const APP_ID: &str = "auto_lod";

struct App {
    env: HubEnv,
    /// Files the hub passed on the command line.
    initial: Vec<PathBuf>,
    cancel: AtomicBool,
    busy: AtomicBool,
}

type Shared<'a> = State<'a, Arc<App>>;

/// The choices of the last run, kept in the data folder so the next window starts with them.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct LastRun {
    ratio: Option<f64>,
    levels: Option<u32>,
    /// Empty means next to each model.
    output_dir: String,
}

impl LastRun {
    fn load(data_dir: &std::path::Path) -> Self {
        std::fs::read_to_string(data_dir.join("settings.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    fn save(&self, data_dir: &std::path::Path) -> std::io::Result<()> {
        std::fs::create_dir_all(data_dir)?;
        let tmp = data_dir.join("settings.json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(tmp, data_dir.join("settings.json"))
    }
}

#[derive(Serialize)]
struct AppInfo {
    version: String,
    /// CTX_LANG from the hub ("ko", "en", …); the UI picks its strings from it.
    lang: Option<String>,
    manual: String,
    files: Vec<FileEntry>,
    extensions: Vec<&'static str>,
    ratio: f64,
    iterations: u32,
    output_dir: String,
}

#[tauri::command]
fn app_info(app: Shared) -> AppInfo {
    let last = LastRun::load(&app.env.data_dir());
    // Through job::Settings, so a hand-edited file cannot bring values the run would refuse.
    let checked = job::Settings::new(last.ratio.unwrap_or(job::DEFAULT_RATIO), last.levels.map_or(i64::from(job::DEFAULT_LEVELS), i64::from), None);
    AppInfo {
        version: env!("CARGO_PKG_VERSION").into(),
        lang: app.env.lang.clone(),
        manual: ctx_app::manual_text(&app.env),
        files: batch::entries(app.initial.clone()),
        extensions: load::SUPPORTED.to_vec(),
        ratio: checked.ratio,
        iterations: checked.levels,
        output_dir: last.output_dir,
    }
}

/// Paths picked in the dialog or dropped on the window.
#[tauri::command]
fn check_files(paths: Vec<PathBuf>) -> Vec<FileEntry> {
    batch::entries(paths)
}

/// Process the files on a background thread, reporting each step as a `lod` event.
#[tauri::command]
async fn generate(
    handle: AppHandle,
    app: Shared<'_>,
    files: Vec<String>,
    ratio: f64,
    iterations: i64,
    output_dir: Option<PathBuf>,
) -> Result<Summary, String> {
    let app = Arc::clone(&app);
    if app.busy.swap(true, Ordering::SeqCst) {
        return Err("busy".into());
    }
    app.cancel.store(false, Ordering::SeqCst);
    let settings = job::Settings::new(ratio, iterations, output_dir.filter(|d| !d.as_os_str().is_empty()));
    log::info!("{} file(s), ratio {}, {} levels", files.len(), settings.ratio, settings.levels);
    let last = LastRun {
        ratio: Some(settings.ratio),
        levels: Some(settings.levels),
        output_dir: settings.output_dir.as_ref().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default(),
    };
    if let Err(error) = last.save(&app.env.data_dir()) {
        log::warn!("could not remember the settings: {error}");
    }
    let worker = Arc::clone(&app);
    let result = tauri::async_runtime::spawn_blocking(move || {
        batch::run(&files, &settings, &worker.cancel, &mut |event| {
            let _ = handle.emit("lod", event);
        })
    })
    .await
    .map_err(|e| e.to_string());
    app.busy.store(false, Ordering::SeqCst);
    result
}

#[tauri::command]
fn cancel(app: Shared) {
    app.cancel.store(true, Ordering::SeqCst);
}

#[tauri::command]
fn reveal_folder(path: PathBuf) -> Result<(), String> {
    // ctx_app::reveal_folder creates a missing folder; a LOD folder must only appear from a run.
    if !path.is_dir() {
        return Err(format!("{} does not exist", path.display()));
    }
    ctx_app::reveal_folder(&path).map_err(|e| e.to_string())
}

/// Proves the exe starts and the native simplifier works, without opening a window.
fn self_test() -> bool {
    let mut grid = mesh::Mesh::default();
    const N: u32 = 8;
    for j in 0..=N {
        for i in 0..=N {
            grid.positions.push([f64::from(i), f64::from(j), f64::from((i * j) % 3)]);
        }
    }
    for j in 0..N {
        for i in 0..N {
            let a = j * (N + 1) + i;
            for face in [[a, a + 1, a + N + 2], [a, a + N + 2, a + N + 1]] {
                let corners = face.map(|p| mesh::Corner { p, t: mesh::NONE, n: mesh::NONE });
                grid.triangles.push(mesh::Triangle { corners, material: mesh::NONE });
            }
        }
    }
    let reduced = simplify::decimate(&grid, 0.5);
    grid.check().is_ok() && reduced.check().is_ok() && reduced.triangles.len() < grid.triangles.len()
}

fn main() {
    let env = HubEnv::from_env(APP_ID);
    ctx_app::init_logging(&env);
    if env.self_test {
        // The hub does not run self-tests for exe apps today; CI uses this to prove the exe starts.
        if !self_test() {
            log::error!("self-test failed");
            std::process::exit(1);
        }
        log::info!("self-test ok (v{})", env!("CARGO_PKG_VERSION"));
        return;
    }
    log::info!("starting v{}", env!("CARGO_PKG_VERSION"));
    let initial = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let app = Arc::new(App { env, initial, cancel: AtomicBool::new(false), busy: AtomicBool::new(false) });
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(app)
        .invoke_handler(tauri::generate_handler![app_info, check_files, generate, cancel, reveal_folder])
        .run(tauri::generate_context!())
        .expect("error while running the Tauri application");
}

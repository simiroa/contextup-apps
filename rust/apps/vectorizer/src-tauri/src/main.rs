// No console window in release builds; the hub still captures stderr through its pipes.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod color;
mod error;
mod export;
mod key;
mod picture;
mod preview;
mod psd;
mod rig;
mod settings;
mod shapes;
mod svg;
mod trace;

#[cfg(test)]
mod fixtures;
#[cfg(test)]
mod real_files;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use ctx_app::HubEnv;
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};

use error::Error;
use export::{Outcome, Warning};
use preview::Previewer;
use settings::Settings;
use trace::{Preset, TraceSettings};

const APP_ID: &str = "vectorizer";
const EXTENSIONS: [&str; 10] = ["png", "jpg", "jpeg", "webp", "bmp", "gif", "tif", "tiff", "psd", "psb"];

struct App {
    env: HubEnv,
    /// Files the hub passed on the command line.
    initial: Vec<PathBuf>,
    previewer: Previewer,
    cancel: AtomicBool,
    busy: AtomicBool,
}

type Shared<'a> = State<'a, Arc<App>>;

#[derive(Serialize)]
struct FileEntry {
    path: PathBuf,
    name: String,
    psd: bool,
}

/// The supported files among `paths`, in order and without repeats.
fn entries(paths: Vec<PathBuf>) -> Vec<FileEntry> {
    let mut out: Vec<FileEntry> = Vec::new();
    for path in paths {
        let supported = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(e)));
        if !supported || !path.is_file() || out.iter().any(|f| f.path == path) {
            continue;
        }
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        out.push(FileEntry { psd: export::is_psd(&path), name, path });
    }
    out
}

#[derive(Serialize)]
struct PresetInfo {
    preset: Preset,
    settings: TraceSettings,
}

#[derive(Serialize)]
struct AppInfo {
    version: String,
    /// CTX_LANG from the hub ("ko", "en", …); the UI picks its strings from it.
    lang: Option<String>,
    manual: String,
    files: Vec<FileEntry>,
    extensions: Vec<&'static str>,
    presets: Vec<PresetInfo>,
    settings: Settings,
}

#[tauri::command]
fn app_info(app: Shared) -> AppInfo {
    AppInfo {
        version: env!("CARGO_PKG_VERSION").into(),
        lang: app.env.lang.clone(),
        manual: ctx_app::manual_text(&app.env),
        files: entries(app.initial.clone()),
        extensions: EXTENSIONS.to_vec(),
        presets: [Preset::Logo, Preset::Photo, Preset::Lineart, Preset::Pixel]
            .map(|preset| PresetInfo { preset, settings: TraceSettings::preset(preset) })
            .into(),
        settings: settings::load(&app.env.data_dir()),
    }
}

#[tauri::command]
fn save_settings(app: Shared, settings: Settings) -> Result<(), String> {
    settings::save(&app.env.data_dir(), &settings).map_err(|e| e.to_string())
}

/// Paths picked in the dialog or dropped on the window.
#[tauri::command]
fn check_files(paths: Vec<PathBuf>) -> Vec<FileEntry> {
    entries(paths)
}

async fn background<T: Send + 'static>(work: impl FnOnce() -> Result<T, Error> + Send + 'static) -> Result<T, Error> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(Error::read)?
}

/// The layer tree of a PSD (or just the size of a picture).
#[tauri::command]
async fn open_file(app: Shared<'_>, path: PathBuf) -> Result<preview::Tree, Error> {
    let app = Arc::clone(&app);
    background(move || {
        app.previewer.tree(&path).inspect_err(|e| log::warn!("{}: {e}", path.display()))
    })
    .await
}

#[tauri::command]
async fn render_preview(app: Shared<'_>, mut request: preview::Request) -> Result<preview::Response, Error> {
    let app = Arc::clone(&app);
    request.options.trace = request.options.trace.clamped();
    background(move || app.previewer.render(&request)).await
}

#[derive(Serialize, Clone)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Event {
    Started { path: PathBuf, index: usize, total: usize },
    Progress { path: PathBuf, overall: f64, layer: String },
    Done { path: PathBuf, folder: PathBuf, layers: usize, warnings: Vec<Warning> },
    Failed { path: PathBuf, error: Error },
    Cancelled { path: PathBuf },
}

#[derive(Serialize)]
struct Summary {
    done: usize,
    failed: usize,
    total: usize,
    cancelled: bool,
}

/// Run the files one by one, reporting through `emit`.
fn run_all(
    requests: &[export::Request],
    options: &export::Options,
    output_dir: Option<PathBuf>,
    messages: &rig::Messages,
    cancel: &AtomicBool,
    emit: &mut dyn FnMut(Event),
) -> Summary {
    let total = requests.len();
    let mut summary = Summary { done: 0, failed: 0, total, cancelled: false };
    for (index, request) in requests.iter().enumerate() {
        if cancel.load(Ordering::SeqCst) {
            summary.cancelled = true;
            break;
        }
        let path = request.path.clone();
        emit(Event::Started { path: path.clone(), index, total });
        let result = export::run(request, options, output_dir.as_deref(), messages, cancel, &mut |fraction, layer| {
            let overall = (index as f64 + fraction) / total as f64;
            emit(Event::Progress { path: path.clone(), overall, layer: layer.to_string() });
        });
        match result {
            Ok(Outcome::Done(written)) => {
                summary.done += 1;
                log::info!("wrote {}", written.folder.display());
                emit(Event::Done { path, folder: written.folder, layers: written.layers, warnings: written.warnings });
            }
            Ok(Outcome::Cancelled) => {
                summary.cancelled = true;
                emit(Event::Cancelled { path });
                break;
            }
            Err(error) => {
                summary.failed += 1;
                log::warn!("{}: {error}", path.display());
                emit(Event::Failed { path, error });
            }
        }
    }
    summary
}

#[tauri::command]
async fn convert(
    handle: AppHandle,
    app: Shared<'_>,
    requests: Vec<export::Request>,
    mut options: export::Options,
    output_dir: Option<PathBuf>,
) -> Result<Summary, String> {
    let app = Arc::clone(&app);
    if app.busy.swap(true, Ordering::SeqCst) {
        return Err("busy".into());
    }
    app.cancel.store(false, Ordering::SeqCst);
    options.trace = options.trace.clamped();
    let output_dir = output_dir.filter(|d| !d.as_os_str().is_empty());
    let korean = app.env.lang.as_deref().is_some_and(|l| l.to_lowercase().starts_with("ko"));
    log::info!("converting {} file(s)", requests.len());
    let worker = Arc::clone(&app);
    let result = tauri::async_runtime::spawn_blocking(move || {
        let messages = if korean { &export::RIG_KO } else { &export::RIG_EN };
        run_all(&requests, &options, output_dir, messages, &worker.cancel, &mut |event| {
            let _ = handle.emit("job", event);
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
    // ctx_app::reveal_folder creates a missing folder; a result folder must only appear from a run.
    if !path.is_dir() {
        return Err(format!("{} does not exist", path.display()));
    }
    ctx_app::reveal_folder(&path).map_err(|e| e.to_string())
}

/// Proves the exe starts and tracing works, without opening a window.
fn self_test() -> bool {
    let image = image::RgbaImage::from_fn(24, 24, |x, y| {
        let inside = (6..18).contains(&x) && (6..18).contains(&y);
        image::Rgba([200, 40, 40, if inside { 255 } else { 0 }])
    });
    [Preset::Logo, Preset::Photo, Preset::Lineart, Preset::Pixel]
        .iter()
        .all(|&preset| trace::trace(&image, &TraceSettings::preset(preset)).is_ok_and(|paths| !paths.is_empty()))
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
    let app = Arc::new(App {
        env,
        initial,
        previewer: Previewer::default(),
        cancel: AtomicBool::new(false),
        busy: AtomicBool::new(false),
    });
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(app)
        .invoke_handler(tauri::generate_handler![
            app_info,
            save_settings,
            check_files,
            open_file,
            render_preview,
            convert,
            cancel,
            reveal_folder
        ])
        .run(tauri::generate_context!())
        .expect("error while running the Tauri application");
}

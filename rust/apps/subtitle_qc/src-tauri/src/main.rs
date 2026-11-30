// No console window in release builds; the hub still captures stderr through its pipes.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use ctx_app::HubEnv;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use subtitle_qc_core::error::{Error, Result};
use subtitle_qc_core::export::SaveKind;
use subtitle_qc_core::settings::{self, Settings};
use subtitle_qc_core::workspace::{self, Edit, GenerateRequest, Outcome, Paths, Stage, View, Workspace};
use subtitle_qc_core::{asr, document, media, models, ollama};

const APP_ID: &str = "subtitle_qc";

/// One cancellable piece of work at a time.
#[derive(Default)]
struct Slot(Mutex<Option<Arc<AtomicBool>>>);

impl Slot {
    fn lock(&self) -> MutexGuard<'_, Option<Arc<AtomicBool>>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Start, unless something is running.
    fn start(&self) -> Result<Arc<AtomicBool>> {
        let mut slot = self.lock();
        if slot.is_some() {
            return Err(Error::new("busy", ""));
        }
        let flag = Arc::new(AtomicBool::new(false));
        *slot = Some(flag.clone());
        Ok(flag)
    }

    /// Start, cancelling whatever runs: for work only the latest request matters.
    fn replace(&self) -> Arc<AtomicBool> {
        let flag = Arc::new(AtomicBool::new(false));
        if let Some(old) = self.lock().replace(flag.clone()) {
            old.store(true, Ordering::SeqCst);
        }
        flag
    }

    fn finish(&self, flag: &Arc<AtomicBool>) {
        let mut slot = self.lock();
        if slot.as_ref().is_some_and(|f| Arc::ptr_eq(f, flag)) {
            *slot = None;
        }
    }

    fn cancel(&self) {
        if let Some(flag) = self.lock().as_ref() {
            flag.store(true, Ordering::SeqCst);
        }
    }

    fn busy(&self) -> bool {
        self.lock().is_some()
    }
}

/// On exit, stop what runs and give it a moment, so no ffmpeg is left working for a closed app.
fn stop_work(app: &App) {
    for slot in [&app.job, &app.preview, &app.summary] {
        slot.cancel();
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    while (app.job.busy() || app.preview.busy()) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
}

struct App {
    env: HubEnv,
    workspace: Workspace,
    settings: Mutex<Settings>,
    /// Recordings the hub passed on the command line.
    initial: Vec<PathBuf>,
    job: Slot,
    preview: Slot,
    summary: Slot,
}

impl App {
    fn settings(&self) -> Settings {
        self.settings.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

type Shared<'a> = State<'a, Arc<App>>;

#[derive(Serialize)]
struct ModelInfo {
    id: &'static str,
    size: u64,
    installed: bool,
}

#[derive(Serialize)]
struct AppInfo {
    version: String,
    /// CTX_LANG from the hub ("ko", "en", …); the UI picks its strings from it.
    lang: Option<String>,
    manual: String,
    files: Vec<PathBuf>,
    extensions: Vec<&'static str>,
    models: Vec<ModelInfo>,
    model_folder: PathBuf,
    /// "" in the CPU build.
    gpu_backend: &'static str,
    cpu_supported: bool,
    has_ffmpeg: bool,
    settings: Settings,
}

fn model_list(app: &App) -> Vec<ModelInfo> {
    models::CATALOGUE
        .iter()
        .map(|m| ModelInfo { id: m.id, size: m.size, installed: m.installed(&app.workspace.paths.models) })
        .collect()
}

#[tauri::command(async)]
fn app_info(app: Shared) -> AppInfo {
    AppInfo {
        version: env!("CARGO_PKG_VERSION").into(),
        lang: app.env.lang.clone(),
        manual: ctx_app::manual_text(&app.env),
        files: app.initial.clone(),
        extensions: media::SUPPORTED.to_vec(),
        models: model_list(&app),
        model_folder: app.workspace.paths.models.clone(),
        gpu_backend: asr::GPU_BACKEND,
        cpu_supported: asr::cpu_supported(),
        has_ffmpeg: app.workspace.paths.ffmpeg.is_some(),
        settings: app.settings(),
    }
}

#[tauri::command(async)]
fn list_models(app: Shared) -> Vec<ModelInfo> {
    model_list(&app)
}

#[tauri::command]
fn save_settings(app: Shared, settings: Settings) -> std::result::Result<(), String> {
    *app.settings.lock().unwrap_or_else(|e| e.into_inner()) = settings.clone();
    settings::save(&app.env.data_dir(), &settings).map_err(|e| e.to_string())
}

/// The supported recordings among files and folders picked or dropped.
#[tauri::command(async)]
fn collect_files(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    workspace::collect(&paths)
}

#[tauri::command(async)]
fn open_file(app: Shared, path: PathBuf) -> Result<View> {
    let save = app.settings().save_session;
    app.workspace.open(&path, save)
}

#[tauri::command]
fn close_file(app: Shared, path: PathBuf) {
    app.workspace.close(&path);
}

#[tauri::command(async)]
fn edit(app: Shared, path: PathBuf, edit: Edit) -> Result<View> {
    app.workspace.edit(&path, edit)
}

#[derive(Clone, Serialize)]
struct JobEvent {
    path: PathBuf,
    #[serde(flatten)]
    stage: Stage,
}

#[tauri::command]
async fn generate(handle: AppHandle, app: Shared<'_>, request: GenerateRequest) -> Result<Outcome> {
    let app = Arc::clone(&app);
    let flag = app.job.start()?;
    let worker = Arc::clone(&app);
    let cancel = flag.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let path = request.path.clone();
        log::info!("transcribing {} ({}, {})", path.display(), request.options.model, request.options.language);
        let started = std::time::Instant::now();
        let progress: Arc<dyn Fn(Stage) + Send + Sync> = Arc::new(move |stage| {
            let _ = handle.emit("job", JobEvent { path: path.clone(), stage });
        });
        let outcome = worker.workspace.generate(&request, cancel, progress);
        match &outcome {
            Ok(done) => log::info!("{} segment(s) in {:.1} s", done.view.segments.len(), started.elapsed().as_secs_f64()),
            Err(e) if e.is_cancelled() => log::info!("cancelled"),
            Err(_) => {}
        }
        outcome
    })
    .await
    .map_err(|e| Error::new("transcribe_failed", e.to_string()));
    app.job.finish(&flag);
    result?
}

#[tauri::command]
fn cancel_job(app: Shared) {
    app.job.cancel();
}

#[derive(Serialize)]
struct MediaSource {
    path: PathBuf,
    preview: bool,
}

#[derive(Clone, Serialize)]
struct PreviewProgress {
    path: PathBuf,
    fraction: f64,
}

/// What the player should load: the recording itself, or a preview made with ffmpeg.
#[tauri::command]
async fn media_source(handle: AppHandle, app: Shared<'_>, path: PathBuf, force_preview: bool) -> Result<MediaSource> {
    // Only recordings the workspace holds may be read by the page.
    app.workspace.view(&path)?;
    let scope = handle.asset_protocol_scope();
    let allow = |p: &PathBuf| scope.allow_file(p).map_err(|e| Error::new("preview_failed", e.to_string()));
    if !force_preview && media::plays_directly(&path) {
        allow(&path)?;
        return Ok(MediaSource { path, preview: false });
    }
    let app = Arc::clone(&app);
    let flag = app.preview.replace();
    let (worker, cancel, events) = (Arc::clone(&app), flag.clone(), handle.clone());
    let made = tauri::async_runtime::spawn_blocking(move || {
        let ffmpeg = worker.workspace.paths.ffmpeg.clone().ok_or_else(|| Error::new("no_ffmpeg", ""))?;
        let source = path.clone();
        media::preview(&ffmpeg, &path, &worker.workspace.paths.previews, &cancel, &|fraction| {
            let _ = events.emit("preview", PreviewProgress { path: source.clone(), fraction });
        })
    })
    .await
    .map_err(|e| Error::new("preview_failed", e.to_string()));
    app.preview.finish(&flag);
    let preview = made??;
    allow(&preview)?;
    Ok(MediaSource { path: preview, preview: true })
}

#[tauri::command]
fn cancel_preview(app: Shared) {
    app.preview.cancel();
}

#[derive(Serialize)]
struct Exported {
    view: View,
    written: Vec<PathBuf>,
}

#[tauri::command(async)]
fn export_files(app: Shared, path: PathBuf, formats: Vec<document::Format>) -> Result<Exported> {
    let folder = app.settings().output_folder();
    let (view, written) = app.workspace.export(&path, folder.as_deref(), &formats)?;
    Ok(Exported { view, written })
}

#[tauri::command(async)]
fn save_as(app: Shared, path: PathBuf, kind: SaveKind, target: PathBuf) -> Result<()> {
    app.workspace.save_as(&path, kind, &target)
}

#[tauri::command]
async fn ollama_models(app: Shared<'_>) -> Result<Vec<String>> {
    let url = app.settings().ollama_url;
    tauri::async_runtime::spawn_blocking(move || ollama::Ollama::new(&url)?.models())
        .await
        .map_err(|e| Error::new("ollama_error", e.to_string()))?
}

#[derive(Clone, Serialize)]
struct SummaryProgress {
    path: PathBuf,
    text: String,
}

#[tauri::command]
async fn summarize(handle: AppHandle, app: Shared<'_>, path: PathBuf, model: String) -> Result<View> {
    let app = Arc::clone(&app);
    let flag = app.summary.start()?;
    let (worker, cancel) = (Arc::clone(&app), flag.clone());
    let url = app.settings().ollama_url;
    let result = tauri::async_runtime::spawn_blocking(move || {
        let source = path.clone();
        worker.workspace.summarize(&path, &url, &model, &cancel, &mut |text| {
            let _ = handle.emit("summary", SummaryProgress { path: source.clone(), text: text.to_string() });
        })
    })
    .await
    .map_err(|e| Error::new("ollama_error", e.to_string()));
    app.summary.finish(&flag);
    result?
}

#[tauri::command]
fn cancel_summary(app: Shared) {
    app.summary.cancel();
}

#[tauri::command]
fn reveal_folder(path: PathBuf) -> std::result::Result<(), String> {
    if !path.is_dir() {
        return Err(format!("{} does not exist", path.display()));
    }
    ctx_app::reveal_folder(&path).map_err(|e| e.to_string())
}

/// Proves the exe starts with whisper.cpp linked in, without opening a window.
fn self_test() -> std::result::Result<(), String> {
    asr::check_library()?;
    let segments = document::parse_text("[00:00:01.000-00:00:02.000] ok");
    if !document::render(&segments, document::Format::Srt, 0).contains("00:00:01,000 --> 00:00:02,000") {
        return Err("the SRT export is wrong".into());
    }
    if models::find(models::DEFAULT_MODEL).is_none() {
        return Err("the default model is missing from the catalogue".into());
    }
    Ok(())
}

fn main() {
    let env = HubEnv::from_env(APP_ID);
    ctx_app::init_logging(&env);
    if env.self_test {
        // The hub does not run self-tests for exe apps today; CI uses this to prove the exe starts.
        if let Err(e) = self_test() {
            log::error!("self-test failed: {e}");
            std::process::exit(1);
        }
        log::info!("self-test ok (v{}, GPU backend: {:?})", env!("CARGO_PKG_VERSION"), asr::GPU_BACKEND);
        return;
    }
    log::info!("starting v{}", env!("CARGO_PKG_VERSION"));
    let data = env.data_dir();
    let paths = Paths {
        models: models::folder(&env),
        previews: data.join("cache").join("previews"),
        ffmpeg: media::ffmpeg(&env).ok(),
    };
    if paths.ffmpeg.is_none() {
        log::warn!("ffmpeg was not found (FFMPEG_PATH or PATH)");
    }
    let (previews, model_folder) = (paths.previews.clone(), paths.models.clone());
    std::thread::spawn(move || {
        media::trim_cache(&previews);
        models::trim_partial(&model_folder);
    });
    let initial = workspace::collect(&std::env::args_os().skip(1).map(PathBuf::from).collect::<Vec<_>>());
    let app = Arc::new(App {
        settings: Mutex::new(settings::load(&data)),
        env,
        workspace: Workspace::new(paths),
        initial,
        job: Slot::default(),
        preview: Slot::default(),
        summary: Slot::default(),
    });
    let running = Arc::clone(&app);
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(app)
        .invoke_handler(tauri::generate_handler![
            app_info,
            list_models,
            save_settings,
            collect_files,
            open_file,
            close_file,
            edit,
            generate,
            cancel_job,
            media_source,
            cancel_preview,
            export_files,
            save_as,
            ollama_models,
            summarize,
            cancel_summary,
            reveal_folder
        ])
        .build(tauri::generate_context!())
        .expect("error while building the Tauri application")
        .run(move |_, event| {
            if let tauri::RunEvent::Exit = event {
                stop_work(&running);
            }
        });
}

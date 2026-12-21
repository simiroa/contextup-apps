// No console window in release builds; the hub still captures stderr through its pipes.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod engine;
mod settings;
mod ytdlp;

use std::path::PathBuf;
use std::sync::Arc;

use ctx_app::HubEnv;
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};

use engine::Engine;
use settings::Settings;
use ytdlp::{DownloadRequest, Outcome, Running, VideoInfo};

const APP_ID: &str = "youtube_downloader";

struct App {
    env: HubEnv,
    engine: Engine,
    running: Running,
}

type Shared<'a> = State<'a, Arc<App>>;

#[derive(Serialize)]
struct AppInfo {
    version: String,
    /// CTX_LANG from the hub ("ko", "en", …); the UI picks its strings from it.
    lang: Option<String>,
    manual: String,
    qualities: Vec<&'static str>,
    settings: Settings,
    downloads_dir: PathBuf,
}

/// The UI words the result itself; `note` is a message the user can act on (a failed update
/// check, Deno missing) or the install error.
#[derive(Serialize)]
struct EngineSummary {
    ok: bool,
    version: String,
    note: String,
}

#[derive(Clone, Serialize)]
struct Progress {
    id: u32,
    percent: f64,
}

#[tauri::command]
fn app_info(app: Shared) -> AppInfo {
    AppInfo {
        version: env!("CARGO_PKG_VERSION").into(),
        lang: app.env.lang.clone(),
        manual: ctx_app::manual_text(&app.env),
        qualities: ytdlp::QUALITIES.to_vec(),
        settings: settings::load(&app.env.data_dir()),
        downloads_dir: settings::downloads_dir(),
    }
}

#[tauri::command]
fn save_settings(app: Shared, settings: Settings) -> Result<(), String> {
    settings::save(&app.env.data_dir(), &settings).map_err(|e| e.to_string())
}

/// Install yt-dlp/Deno on first use and let yt-dlp update itself once a day.
#[tauri::command]
async fn prepare_engine(handle: AppHandle, app: Shared<'_>) -> Result<EngineSummary, String> {
    let app = Arc::clone(&app);
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.engine.prepare(&|msg| { let _ = handle.emit("engine-progress", msg); }, true);
        if !state.error.is_empty() {
            return EngineSummary { ok: false, version: String::new(), note: state.error };
        }
        // Only messages the user can act on: an update check that failed, or no Deno.
        let actionable = state.message.to_lowercase().contains("skipped") || state.deno.is_none();
        EngineSummary { ok: true, version: state.version, note: if actionable { state.message } else { String::new() } }
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn analyze(handle: AppHandle, app: Shared<'_>, url: String) -> Result<VideoInfo, String> {
    let app = Arc::clone(&app);
    tauri::async_runtime::spawn_blocking(move || {
        let engine = app.engine.ensure(&|msg| { let _ = handle.emit("engine-progress", msg); })?;
        ytdlp::analyze(&engine, app.env.ffmpeg_location().as_deref(), url.trim())
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

/// Download one item. Resolves "done" or "cancelled"; a failure rejects with yt-dlp's error.
#[tauri::command]
async fn download(handle: AppHandle, app: Shared<'_>, request: DownloadRequest) -> Result<&'static str, String> {
    let app = Arc::clone(&app);
    tauri::async_runtime::spawn_blocking(move || {
        let engine = app.engine.ensure(&|msg| { let _ = handle.emit("engine-progress", msg); })?;
        let id = request.id;
        let outcome = ytdlp::download(&engine, app.env.ffmpeg_location().as_deref(), &request, &app.running, &|percent| {
            let _ = handle.emit("download-progress", Progress { id, percent });
        })?;
        log::info!("download {id} {}", if matches!(outcome, Outcome::Done) { "finished" } else { "cancelled" });
        Ok::<_, anyhow::Error>(match outcome {
            Outcome::Done => "done",
            Outcome::Cancelled => "cancelled",
        })
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn cancel_download(app: Shared, id: u32) -> bool {
    app.running.cancel(id)
}

#[tauri::command]
fn reveal_folder(path: PathBuf) -> Result<(), String> {
    ctx_app::reveal_folder(&path).map_err(|e| e.to_string())
}

fn main() {
    let env = HubEnv::from_env(APP_ID);
    ctx_app::init_logging(&env);
    if env.self_test {
        // The hub does not run self-tests for exe apps today; CI uses this to prove the exe starts.
        log::info!("self-test ok (v{})", env!("CARGO_PKG_VERSION"));
        return;
    }
    log::info!("starting v{}", env!("CARGO_PKG_VERSION"));
    let engine = Engine::new(env.externals_dir());
    let app = Arc::new(App { env, engine, running: Running::default() });
    let closing = Arc::clone(&app);
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(app)
        .invoke_handler(tauri::generate_handler![
            app_info,
            save_settings,
            prepare_engine,
            analyze,
            download,
            cancel_download,
            reveal_folder
        ])
        .build(tauri::generate_context!())
        .expect("error while running the Tauri application")
        .run(move |_, event| {
            if let tauri::RunEvent::Exit = event {
                closing.running.cancel_all();
            }
        });
}

// No console window in release builds; the hub still captures stderr through its pipes.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod catalog;
mod desk;
mod engine;
mod model;
mod picture;
mod ppocr;
mod spread;
mod store;
mod structure;
mod tidy;
mod window;
mod winrt;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use ctx_app::HubEnv;
use serde::Serialize;
use tauri::ipc::Response;
use tauri::{Emitter, Manager, State};

use desk::{Desk, Text, View};
use model::{Engine, EngineKind, Fix, Problem, Settings, Split};

const APP_ID: &str = "scan_desk";

struct App {
    env: HubEnv,
    desk: Arc<Desk>,
    /// One download at a time.
    downloading: Arc<AtomicBool>,
    stop_download: Arc<AtomicBool>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Progress {
    id: &'static str,
    done: u64,
    total: u64,
    /// Set on the last message: null when it worked.
    finished: bool,
    problem: Option<Problem>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Offer {
    #[serde(flatten)]
    choice: catalog::Choice,
    installed: bool,
    /// The program it needs does not answer.
    unavailable: Option<Problem>,
}

/// The guide's choices with what is already here.
#[tauri::command]
async fn offers(app: Shared<'_>) -> Result<Vec<Offer>, Problem> {
    work(&app, |_| {
        let ollama = engine::health(&Engine { kind: EngineKind::Ollama, ..Default::default() });
        let windows = engine::health(&Engine { kind: EngineKind::Windows, ..Default::default() });
        // "Ollama runs but has no model yet" is not a reason to hide the download button.
        let ollama_missing = ollama.problem.clone().filter(|p| p.kind != "no_vision_model");
        Ok(catalog::CHOICES
            .iter()
            .map(|&choice| {
                let (installed, unavailable) = match choice.kind {
                    EngineKind::Ppocr => (catalog::files(choice.id).is_some_and(|f| catalog::installed(&catalog::folder(), f)), None),
                    EngineKind::Windows => (windows.problem.is_none(), windows.problem.clone()),
                    _ => (ollama.models.iter().any(|m| m == choice.model), ollama_missing.clone()),
                };
                Offer { choice, installed, unavailable }
            })
            .collect())
    })
    .await
}

/// Start fetching one choice; progress arrives as "download" events.
#[tauri::command]
fn download(app: Shared, window: tauri::AppHandle, id: String) -> Result<(), Problem> {
    let choice = *catalog::CHOICES.iter().find(|c| c.id == id && c.size > 0).ok_or_else(|| Problem::new("download", "unknown choice"))?;
    if app.downloading.swap(true, Ordering::SeqCst) {
        return Err(Problem::new("one_download", ""));
    }
    app.stop_download.store(false, Ordering::SeqCst);
    let (busy, stop) = (Arc::clone(&app.downloading), Arc::clone(&app.stop_download));
    std::thread::spawn(move || {
        let last = std::sync::Mutex::new((std::time::Instant::now(), 0));
        let progress = |done: u64, total: u64| {
            let mut last = last.lock().expect("progress lock");
            // A few updates a second are enough.
            if last.0.elapsed().as_millis() >= 250 || done >= total {
                *last = (std::time::Instant::now(), done);
                let _ = window.emit("download", Progress { id: choice.id, done, total, finished: false, problem: None });
            }
        };
        let result = match choice.kind {
            EngineKind::Ppocr => catalog::fetch(&catalog::folder(), catalog::files(choice.id).unwrap_or(&[]), &stop, progress),
            _ => engine::pull("", choice.model, &stop, progress),
        };
        busy.store(false, Ordering::SeqCst);
        if let Err(problem) = &result {
            log::warn!("download of {}: {} {}", choice.id, problem.kind, problem.detail);
        }
        let _ = window.emit("download", Progress { id: choice.id, done: 0, total: 0, finished: true, problem: result.err() });
    });
    Ok(())
}

#[tauri::command]
fn cancel_download(app: Shared) {
    app.stop_download.store(true, Ordering::SeqCst);
}

/// Delete the files this app downloaded. Ollama models belong to Ollama and are left alone.
#[tauri::command]
async fn delete_downloaded(app: Shared<'_>, id: String) -> Result<(), Problem> {
    work(&app, move |d| {
        let files = catalog::files(&id).ok_or_else(|| Problem::new("file", "unknown choice"))?;
        d.pause();
        // ONNX Runtime stays loaded, and its file locked, until the app is closed.
        catalog::remove(&catalog::folder(), files).map_err(|e| Problem::new("restart_to_delete", e))
    })
    .await
}

type Shared<'a> = State<'a, App>;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AppInfo {
    version: String,
    /// CTX_LANG from the hub ("ko", "en", …); the UI picks its strings from it.
    lang: Option<String>,
    manual: String,
}

#[tauri::command]
fn app_info(app: Shared) -> AppInfo {
    AppInfo { version: env!("CARGO_PKG_VERSION").into(), lang: app.env.lang.clone(), manual: ctx_app::manual_text(&app.env) }
}

/// Run file and network work off the window's thread.
async fn work<T: Send + 'static>(app: &Shared<'_>, job: impl FnOnce(&Desk) -> Result<T, Problem> + Send + 'static) -> Result<T, Problem> {
    let desk = Arc::clone(&app.desk);
    tauri::async_runtime::spawn_blocking(move || job(&desk)).await.unwrap_or_else(|e| Err(Problem::new("file", e)))
}

#[tauri::command]
async fn view(app: Shared<'_>) -> Result<View, Problem> {
    work(&app, |d| Ok(d.view())).await
}

#[tauri::command]
async fn add(app: Shared<'_>, paths: Vec<PathBuf>, new_batch: bool) -> Result<Vec<Problem>, Problem> {
    work(&app, move |d| d.add(&paths, new_batch)).await
}

#[tauri::command]
async fn open_batch(app: Shared<'_>, id: String) -> Result<(), Problem> {
    work(&app, move |d| d.open(&id)).await
}

#[tauri::command]
async fn set_fix(app: Shared<'_>, id: u32, fix: Fix) -> Result<(), Problem> {
    work(&app, move |d| {
        d.set_fix(id, fix);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn set_many(app: Shared<'_>, ids: Vec<u32>, raw: Option<bool>, grayscale: Option<bool>, split: Option<Split>, right_first: Option<bool>) -> Result<(), Problem> {
    work(&app, move |d| {
        d.set_many(&ids, raw, grayscale, split, right_first);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn rotate(app: Shared<'_>, ids: Vec<u32>, clockwise: bool) -> Result<(), Problem> {
    work(&app, move |d| {
        d.rotate(&ids, clockwise);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn remove_pages(app: Shared<'_>, ids: Vec<u32>) -> Result<(), Problem> {
    work(&app, move |d| {
        d.remove(&ids);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn start(app: Shared<'_>) -> Result<(), Problem> {
    work(&app, Desk::start).await
}

#[tauri::command]
fn pause(app: Shared) {
    app.desk.pause();
}

#[tauri::command]
async fn rescan(app: Shared<'_>, ids: Vec<u32>) -> Result<(), Problem> {
    work(&app, move |d| {
        d.rescan(&ids);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn set_reviewed(app: Shared<'_>, id: u32) -> Result<(), Problem> {
    work(&app, move |d| {
        d.set_reviewed(id);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn engine_health(app: Shared<'_>, engine: Engine) -> Result<engine::Health, Problem> {
    work(&app, move |_| Ok(engine::health(&engine))).await
}

#[tauri::command]
async fn save_settings(app: Shared<'_>, settings: Settings) -> Result<(), Problem> {
    work(&app, move |d| d.save_settings(settings)).await
}

#[tauri::command]
async fn thumb(app: Shared<'_>, id: u32) -> Result<Response, Problem> {
    work(&app, move |d| d.thumb(id)).await.map(Response::new)
}

#[tauri::command]
async fn page_picture(app: Shared<'_>, id: u32, corrected: bool) -> Result<Response, Problem> {
    work(&app, move |d| d.picture(id, corrected)).await.map(Response::new)
}

#[tauri::command]
async fn page_text(app: Shared<'_>, id: u32, part: usize) -> Result<Text, Problem> {
    work(&app, move |d| d.text(id, part)).await
}

#[tauri::command]
async fn save_text(app: Shared<'_>, id: u32, part: usize, text: String) -> Result<(), Problem> {
    work(&app, move |d| d.save_text(id, part, &text)).await
}

#[tauri::command]
async fn tidy_up(app: Shared<'_>, ai: bool) -> Result<PathBuf, Problem> {
    work(&app, move |d| d.tidy(ai)).await
}

#[tauri::command]
fn open_output(app: Shared) -> Result<(), String> {
    let folder = app.desk.output().ok_or("no batch")?;
    ctx_app::reveal_folder(&folder).map_err(|e| e.to_string())
}

/// Proves the exe starts and the image code works, without opening a window.
fn self_test() -> bool {
    let source = image::RgbImage::from_fn(480, 640, |x, y| {
        image::Rgb(if (80..400).contains(&x) && (90..560).contains(&y) { [238, 238, 236] } else { [55, 50, 45] })
    });
    let (seen, fix) = picture::look(source.clone(), false);
    seen.corners_found && !fix.raw && picture::corrected(source, &fix).is_ok_and(|page| page.height() > page.width())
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
    let initial: Vec<PathBuf> = std::env::args_os().skip(1).filter(|a| !a.is_empty()).map(PathBuf::from).collect();
    let data_dir = env.data_dir();
    // The hub's shared model cache when it gives one; either way updates keep the files.
    catalog::set_folder(env.model_cache_dir.as_ref().map_or_else(|| data_dir.join("models"), |cache| cache.join("scan_desk")));
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(move |app| {
            window::restore(app, &data_dir)?;
            let handle = app.handle().clone();
            let desk = Desk::new(&data_dir, move || {
                let _ = handle.emit("changed", ());
            });
            let opening = Arc::clone(&desk);
            std::thread::spawn(move || {
                // Files from the right-click menu start a new batch; otherwise continue the last one.
                if initial.is_empty() {
                    opening.open_latest();
                } else if let Err(problem) = opening.add(&initial, true) {
                    log::warn!("could not add the files: {} {}", problem.kind, problem.detail);
                }
            });
            desk.start_worker();
            app.manage(App { env, desk, downloading: Arc::default(), stop_download: Arc::default() });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            view,
            add,
            open_batch,
            set_fix,
            set_many,
            rotate,
            remove_pages,
            start,
            pause,
            rescan,
            set_reviewed,
            engine_health,
            save_settings,
            thumb,
            page_picture,
            page_text,
            save_text,
            tidy_up,
            open_output,
            offers,
            download,
            cancel_download,
            delete_downloaded
        ])
        .run(tauri::generate_context!())
        .expect("error while running the Tauri application");
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_self_test_passes() {
        assert!(super::self_test());
    }
}

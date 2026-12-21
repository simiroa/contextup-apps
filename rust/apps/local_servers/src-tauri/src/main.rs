// No console window in release builds; the hub still captures stderr through its pipes.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod comfyui;
mod controller;
mod entries;
mod launcher;
mod model;
mod probe;
mod scan;
mod view;
mod win;
mod winports;

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use ctx_app::HubEnv;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use controller::{Controller, Paths, ProbeBoard};
use entries::Entry;
use model::Message;
use view::{PlanDto, SnapshotDto};

const APP_ID: &str = "local_servers";
const REFRESH: Duration = Duration::from_secs(2);
/// Probe answers arrive one by one; rescan once for a burst of them.
const COALESCE: Duration = Duration::from_millis(150);
const FIRST_ANSWERS: Duration = Duration::from_millis(700);
const LOG_LINES: usize = 200;
const LOG_BYTES: u64 = 64 * 1024;

#[derive(Debug, Clone, Copy)]
enum Wake {
    Probe,
    Now,
}

struct App {
    env: HubEnv,
    controller: Mutex<Controller>,
    latest: Mutex<Option<SnapshotDto>>,
    probes: Arc<ProbeBoard>,
    wake: Sender<Wake>,
    windows_dir: String,
    /// Why the stored entries could not be read, if they could not.
    load_error: Option<String>,
}

impl App {
    fn controller(&self) -> MutexGuard<'_, Controller> {
        self.controller.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn rescan(&self) {
        let _ = self.wake.send(Wake::Now);
    }
}

type Shared<'a> = State<'a, Arc<App>>;

/// Run work that may block (the controller lock, files, processes) off the window thread.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, Message> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|e| Message::Failed { error: e.to_string() })
}

// ------------------------------------------------------------------------- scanning

static SCAN_FAILED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn publish(handle: &AppHandle, app: &App) {
    let result = {
        let mut controller = app.controller();
        match controller.scan() {
            Ok(_) => Ok(view::snapshot(&controller, &app.windows_dir)),
            Err(error) => Err(error.to_string()),
        }
    };
    match result {
        Ok(snapshot) => {
            // Most scans find nothing new: the window is told only when the list differs, or
            // after a failed scan so its error line clears.
            let text = serde_json::to_string(&snapshot).unwrap_or_default();
            let same = match app.latest.lock() {
                Ok(mut latest) => {
                    let same = latest.as_ref().is_some_and(|old| serde_json::to_string(old).unwrap_or_default() == text);
                    *latest = Some(snapshot.clone());
                    same
                }
                Err(_) => false,
            };
            if !same || SCAN_FAILED.swap(false, std::sync::atomic::Ordering::Relaxed) {
                let _ = handle.emit("snapshot", snapshot);
            }
        }
        Err(error) => {
            SCAN_FAILED.store(true, std::sync::atomic::Ordering::Relaxed);
            log::warn!("could not read the port list: {error}");
            let _ = handle.emit("scan-error", error);
        }
    }
}

/// One thread scans, so a scan never overlaps another.
fn scan_loop(handle: AppHandle, app: Arc<App>, wake: Receiver<Wake>) {
    // Scan, give the web servers a moment to answer, then paint: the first list is already filled.
    if let Err(error) = app.controller().scan() {
        log::warn!("could not read the port list: {error}");
    }
    app.probes.wait(FIRST_ANSWERS);
    publish(&handle, &app);
    loop {
        match wake.recv_timeout(REFRESH) {
            Ok(Wake::Probe) => std::thread::sleep(COALESCE),
            Ok(Wake::Now) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        while wake.try_recv().is_ok() {}
        let minimized = handle.get_webview_window("main").and_then(|w| w.is_minimized().ok()).unwrap_or(false);
        if !minimized {
            publish(&handle, &app);
        }
    }
}

// ------------------------------------------------------------------------- commands

#[derive(Serialize)]
struct AppInfo {
    version: String,
    /// CTX_LANG from the hub ("ko", "en", …); the UI picks its strings from it.
    lang: Option<String>,
    manual: String,
    load_error: Option<String>,
}

/// Without the controller lock: the first scan holds it, and the UI needs the language first.
#[tauri::command]
fn app_info(app: Shared) -> AppInfo {
    AppInfo {
        version: env!("CARGO_PKG_VERSION").into(),
        lang: app.env.lang.clone(),
        manual: ctx_app::manual_text(&app.env),
        load_error: app.load_error.clone(),
    }
}

#[tauri::command]
fn get_snapshot(app: Shared) -> Option<SnapshotDto> {
    app.latest.lock().ok().and_then(|latest| latest.clone())
}

/// Ask every port again and re-read the ComfyUI settings.
#[tauri::command]
async fn full_refresh(app: Shared<'_>) -> Result<(), Message> {
    let app = Arc::clone(&app);
    blocking(move || {
        app.probes.forget();
        app.controller().refresh_presets();
        app.rescan();
    })
    .await
}

#[tauri::command]
async fn plan_start(app: Shared<'_>, id: String) -> Result<Option<PlanDto>, Message> {
    let app = Arc::clone(&app);
    blocking(move || {
        let (input, lan_ip, has_placeholder) = {
            let mut controller = app.controller();
            controller.dismiss_failure(&id);
            let has_placeholder = controller.store.get(&id).is_some_and(Entry::has_port_placeholder);
            (controller.plan_input(&id), controller.lan_ip.clone(), has_placeholder)
        };
        input.map(|i| view::plan(i.plan(), has_placeholder, lan_ip.as_deref(), &app.windows_dir))
    })
    .await
}

#[tauri::command]
async fn start_entry(app: Shared<'_>, id: String, port: Option<u16>) -> Result<(), Message> {
    let app = Arc::clone(&app);
    blocking(move || {
        let result = app.controller().start(&id, port);
        if let Err(error) = &result {
            log::warn!("could not start {id}: {error:?}");
        }
        app.rescan();
        result
    })
    .await?
}

/// (pid, creation time as text: it does not fit a JavaScript number).
fn parse_targets(targets: &[(u32, String)]) -> Vec<(u32, u64)> {
    targets.iter().filter_map(|(pid, created)| Some((*pid, created.parse().ok()?))).collect()
}

/// Returns the pids that are still running.
#[tauri::command]
async fn stop_entry(app: Shared<'_>, id: String, confirmed: Vec<(u32, String)>) -> Result<Vec<u32>, Message> {
    let app = Arc::clone(&app);
    blocking(move || {
        let job = app.controller().stop_job(&id, &parse_targets(&confirmed));
        let survivors = job.run();
        app.controller().stopped(&id);
        log::info!("stopped {id}; still running: {survivors:?}");
        app.rescan();
        survivors
    })
    .await
}

/// Stop one process the user confirmed.
#[tauri::command]
async fn stop_server(app: Shared<'_>, pid: u32, created: String) -> Result<bool, Message> {
    let app = Arc::clone(&app);
    blocking(move || {
        let stopped = created.parse().is_ok_and(|created| launcher::stop_one(pid, created));
        log::info!("stop pid {pid}: {stopped}");
        app.rescan();
        stopped
    })
    .await
}

#[tauri::command]
async fn new_entry(app: Shared<'_>) -> Result<Entry, Message> {
    let app = Arc::clone(&app);
    blocking(move || app.controller().draft()).await
}

#[tauri::command]
async fn get_entry(app: Shared<'_>, id: String) -> Result<Option<Entry>, Message> {
    let app = Arc::clone(&app);
    blocking(move || app.controller().store.get(&id).cloned()).await
}

#[tauri::command]
async fn pin_draft(app: Shared<'_>, pid: u32, port: u16) -> Result<Option<Entry>, Message> {
    let app = Arc::clone(&app);
    blocking(move || app.controller().pin_draft(pid, port, &app.windows_dir)).await
}

#[tauri::command]
async fn save_entry(app: Shared<'_>, entry: Entry) -> Result<(), Message> {
    let app = Arc::clone(&app);
    blocking(move || {
        let result = app.controller().save_entry(entry);
        app.rescan();
        result
    })
    .await?
}

#[tauri::command]
async fn remove_entry(app: Shared<'_>, id: String) -> Result<(), Message> {
    let app = Arc::clone(&app);
    blocking(move || {
        let result = app.controller().remove_entry(&id);
        app.rescan();
        result
    })
    .await?
}

#[tauri::command]
async fn reset_preset(app: Shared<'_>, id: String) -> Result<(), Message> {
    let app = Arc::clone(&app);
    blocking(move || {
        app.controller().reset_preset(&id);
        app.rescan();
    })
    .await
}

#[tauri::command]
async fn read_log(app: Shared<'_>, id: String) -> Result<String, Message> {
    let app = Arc::clone(&app);
    blocking(move || {
        let path = app.controller().log_path(&id);
        launcher::tail(&path, LOG_LINES, LOG_BYTES)
    })
    .await
}

#[tauri::command]
fn open_log(app: Shared, id: String) -> Result<(), Message> {
    // The path is built from the id alone, so it needs no controller lock on the window thread.
    let path = launcher::log_path(&app.env.data_dir().join("logs"), &id);
    if !path.is_file() {
        return Err(Message::NoLog);
    }
    open_with_shell(path)
}

#[tauri::command]
fn open_url(url: String) -> Result<(), Message> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(Message::Failed { error: url });
    }
    open_with_shell(url)
}

#[tauri::command]
fn open_folder(path: PathBuf) -> Result<(), Message> {
    if !path.is_dir() {
        return Err(Message::FolderMissing { path: path.to_string_lossy().into_owned() });
    }
    open_with_shell(path)
}

/// The error text comes from Windows, in the system's language.
fn open_with_shell(target: impl AsRef<std::ffi::OsStr>) -> Result<(), Message> {
    win::shell_open(target).map_err(|e| Message::Failed { error: e.to_string() })
}

fn focus_main_window(handle: &AppHandle) {
    if let Some(window) = handle.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn main() {
    let env = HubEnv::from_env(APP_ID);
    ctx_app::init_logging(&env);
    if env.self_test {
        // The hub does not run self-tests for exe apps today; CI uses this to prove the exe starts
        // and that the Windows port table can be read.
        match scan::scan_listeners() {
            Ok(listeners) => log::info!("self-test ok (v{}, {} listeners)", env!("CARGO_PKG_VERSION"), listeners.len()),
            Err(error) => {
                log::error!("self-test failed: {error}");
                std::process::exit(1);
            }
        }
        return;
    }
    log::info!("starting v{}", env!("CARGO_PKG_VERSION"));

    tauri::Builder::default()
        // First, so a second launch only focuses the running window (the hub starts every launch).
        .plugin(tauri_plugin_single_instance::init(|handle, _args, _cwd| focus_main_window(handle)))
        .plugin(tauri_plugin_dialog::init())
        .setup(move |tauri_app| {
            let (wake, woken) = mpsc::channel::<Wake>();
            let on_answer = wake.clone();
            let probes = Arc::new(ProbeBoard::new(Arc::new(move || {
                let _ = on_answer.send(Wake::Probe);
            })));
            let data = env.data_dir();
            let hub_root = env.root.clone().filter(|r| r.is_dir());
            let paths = Paths::new(&data, hub_root.as_deref());
            let controller = Controller::new(paths, comfyui::Sources::from_env(hub_root), probes.clone());
            if env.lang.as_deref().is_some_and(|l| l.to_lowercase().starts_with("ko")) {
                if let Some(window) = tauri_app.get_webview_window("main") {
                    let _ = window.set_title("로컬 서버");
                }
            }
            let app = Arc::new(App {
                env: env.clone(),
                load_error: controller.store.load_error.clone(),
                controller: Mutex::new(controller),
                latest: Mutex::new(None),
                probes,
                wake,
                windows_dir: std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into()),
            });
            tauri_app.manage(app.clone());
            let handle = tauri_app.handle().clone();
            std::thread::Builder::new().name("scan".into()).spawn(move || scan_loop(handle, app, woken))?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            get_snapshot,
            full_refresh,
            plan_start,
            start_entry,
            stop_entry,
            stop_server,
            new_entry,
            get_entry,
            pin_draft,
            save_entry,
            remove_entry,
            reset_preset,
            read_log,
            open_log,
            open_url,
            open_folder
        ])
        .run(tauri::generate_context!())
        .expect("error while running the Tauri application");
}

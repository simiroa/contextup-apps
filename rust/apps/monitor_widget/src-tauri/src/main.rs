// No console window in release builds; the hub still captures stderr through its pipes.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod display;
mod extras;
mod ipc;
mod processes;
mod sensors;
mod settings;
mod status_writer;
mod weather;
mod win_util;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ctx_app::HubEnv;
use serde::Serialize;
use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, State, WindowEvent};

use display::MonitorInfoDto;
use extras::{CleanupCategory, CleanupResult, OpenPortItem, SpeedTestProgress};
use ipc::SingleInstanceGuard;
use processes::{EtwNetTracker, PdhGpuProcessCollector, ProcessCollector, ProcessListSnapshot};
use sensors::{HardwareEngine, HardwareSnapshot};
use settings::{SavedLocation, Settings};
use status_writer::StatusWriter;
use weather::{GeoCandidate, WeatherSnapshot};

const APP_ID: &str = "monitor_widget";
const SIDEBAR_WIDTH: f64 = 120.0;
const EXPANDED_WIDTH: f64 = 400.0;
const WINDOW_HEIGHT: f64 = 320.0;
const COMPACT_HEIGHT: f64 = 75.0;

struct AppState {
    env: HubEnv,
    data_dir: PathBuf,
    settings: Mutex<Settings>,
    active_tab: Mutex<String>,
    proc_sort: Mutex<String>,
    latest_hw: Mutex<Option<HardwareSnapshot>>,
    latest_procs: Mutex<Option<ProcessListSnapshot>>,
    status_writer: Arc<StatusWriter>,
    speedtest_cancel: Mutex<Option<Arc<AtomicBool>>>,
    shutting_down: AtomicBool,
    _single_instance: Option<SingleInstanceGuard>,
}

type Shared<'a> = State<'a, Arc<AppState>>;

#[derive(Serialize)]
struct InitPayload {
    settings: Settings,
    lang: String,
    manual: String,
    elevated: bool,
    version: String,
    hardware: Option<HardwareSnapshot>,
}

fn is_korean(env: &HubEnv) -> bool {
    env.lang
        .as_deref()
        .map(|l| l.to_lowercase().starts_with("ko"))
        .unwrap_or(true)
}

fn perform_shutdown(state: &AppState) {
    if state.shutting_down.swap(true, Ordering::SeqCst) {
        return;
    }
    EtwNetTracker::stop();
    display::restore_modified(&state.data_dir);
    state.status_writer.write_stopped();
    if let Ok(s) = state.settings.lock() {
        let _ = s.save(&state.data_dir);
    }
}

// ------------------------------------------------------------------------- Tauri commands

#[tauri::command]
fn get_init(state: Shared<'_>) -> InitPayload {
    let settings = state.settings.lock().map(|s| s.clone()).unwrap_or_default();
    let hardware = state.latest_hw.lock().ok().and_then(|h| h.clone());
    let lang = if is_korean(&state.env) { "ko".into() } else { "en".into() };
    InitPayload {
        settings,
        lang,
        manual: ctx_app::manual_text(&state.env),
        elevated: win_util::is_elevated(),
        version: env!("CARGO_PKG_VERSION").into(),
        hardware,
    }
}

#[tauri::command]
fn set_active_tab(state: Shared<'_>, tab: String) {
    if let Ok(mut t) = state.active_tab.lock() {
        *t = tab.clone();
    }
    if let Ok(mut s) = state.settings.lock() {
        s.active_tab = tab;
        let _ = s.save(&state.data_dir);
    }
}

#[tauri::command]
fn set_process_sort(state: Shared<'_>, sort_by: String) {
    if let Ok(mut s) = state.proc_sort.lock() {
        *s = sort_by;
    }
}

#[tauri::command]
fn set_opacity(app: AppHandle, state: Shared<'_>, opacity: f64) {
    let clamped = opacity.clamp(0.25, 1.0);
    if let Some(win) = app.get_webview_window("main") {
        if let Ok(hwnd) = win.hwnd() {
            win_util::set_window_opacity(hwnd.0 as isize, clamped);
        }
    }
    if let Ok(mut s) = state.settings.lock() {
        s.opacity = clamped;
        let _ = s.save(&state.data_dir);
    }
}

#[tauri::command]
fn set_always_on_top(app: AppHandle, state: Shared<'_>, enabled: bool) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.set_always_on_top(enabled);
    }
    if let Ok(mut s) = state.settings.lock() {
        s.always_on_top = enabled;
        let _ = s.save(&state.data_dir);
    }
}

#[tauri::command]
fn set_window_layout(app: AppHandle, state: Shared<'_>, expanded: bool, compact: bool) {
    if let Ok(mut s) = state.settings.lock() {
        s.expanded = expanded;
        s.compact = compact;
        let _ = s.save(&state.data_dir);
    }
    if let Some(win) = app.get_webview_window("main") {
        let size = if compact {
            LogicalSize::new(SIDEBAR_WIDTH, COMPACT_HEIGHT)
        } else if expanded {
            LogicalSize::new(EXPANDED_WIDTH, WINDOW_HEIGHT)
        } else {
            LogicalSize::new(SIDEBAR_WIDTH, WINDOW_HEIGHT)
        };
        let _ = win.set_size(size);
        if let Ok(hwnd) = win.hwnd() {
            win_util::clamp_to_monitor_work_area(hwnd.0 as isize);
        }
    }
}

#[tauri::command]
fn hide_window(app: AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.hide();
    }
}

#[tauri::command]
fn quit_app(app: AppHandle, state: Shared<'_>) {
    perform_shutdown(&state);
    app.exit(0);
}

#[tauri::command]
fn get_processes(state: Shared<'_>) -> Option<ProcessListSnapshot> {
    state.latest_procs.lock().ok().and_then(|p| p.clone())
}

#[tauri::command]
async fn process_action(pid: u32, action: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || match action.as_str() {
        "kill" => processes::kill_process(pid),
        "suspend" => processes::suspend_process(pid),
        "resume" => processes::resume_process(pid),
        _ => Err(format!("Unknown action: {action}")),
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn open_path(target: String) -> Result<(), String> {
    win_util::shell_open(&target).map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_monitors() -> Result<Vec<MonitorInfoDto>, String> {
    tauri::async_runtime::spawn_blocking(display::list_monitors)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn set_monitor_brightness(state: Shared<'_>, device_name: String, percent: u32) -> Result<(), String> {
    let dir = state.data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || display::set_brightness(&dir, &device_name, percent))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn set_monitor_refresh(state: Shared<'_>, device_name: String, hz: u32) -> Result<(), String> {
    let dir = state.data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || display::set_refresh_rate(&dir, &device_name, hz))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn set_monitor_hdr(device_name: String, enable: bool) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || display::set_hdr(&device_name, enable))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn set_night_mode(state: Shared<'_>, enabled: bool, kelvin: u32) -> Result<(), String> {
    let dir = state.data_dir.clone();
    if let Ok(mut s) = state.settings.lock() {
        s.night_mode_enabled = enabled;
        s.night_mode_kelvin = kelvin.clamp(2500, 6500);
        let _ = s.save(&dir);
    }
    tauri::async_runtime::spawn_blocking(move || display::apply_night_mode(&dir, enabled, kelvin))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn monitor_power_off() {
    display::turn_monitor_off();
}

#[tauri::command]
async fn restore_display_defaults(state: Shared<'_>) -> Result<Vec<MonitorInfoDto>, String> {
    let dir = state.data_dir.clone();
    if let Ok(mut s) = state.settings.lock() {
        s.night_mode_enabled = false;
        let _ = s.save(&dir);
    }
    tauri::async_runtime::spawn_blocking(move || {
        display::restore_modified(&dir);
        display::list_monitors()
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_weather(state: Shared<'_>, force_auto: bool) -> Result<WeatherSnapshot, String> {
    let ko = is_korean(&state.env);
    let saved = if force_auto {
        None
    } else {
        state.settings.lock().ok().and_then(|s| s.weather_location.clone())
    };
    let dir = state.data_dir.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        let loc = match saved {
            Some(l) => l,
            None => weather::detect_ip_location()?,
        };
        weather::fetch_weather(loc, ko)
    })
    .await
    .map_err(|e| e.to_string())??;

    if let Ok(mut s) = state.settings.lock() {
        s.weather_location = Some(res.location.clone());
        let _ = s.save(&dir);
    }
    Ok(res)
}

#[tauri::command]
async fn set_weather_location(state: Shared<'_>, location: SavedLocation) -> Result<WeatherSnapshot, String> {
    let ko = is_korean(&state.env);
    let dir = state.data_dir.clone();
    if let Ok(mut s) = state.settings.lock() {
        s.weather_location = Some(location.clone());
        let _ = s.save(&dir);
    }
    tauri::async_runtime::spawn_blocking(move || weather::fetch_weather(location, ko))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn search_weather_cities(state: Shared<'_>, query: String) -> Result<Vec<GeoCandidate>, String> {
    let ko = is_korean(&state.env);
    tauri::async_runtime::spawn_blocking(move || weather::search_cities(&query, ko))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn get_open_ports() -> Result<Vec<OpenPortItem>, String> {
    tauri::async_runtime::spawn_blocking(extras::list_open_ports)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn scan_cleanup() -> Result<Vec<CleanupCategory>, String> {
    tauri::async_runtime::spawn_blocking(extras::scan_cleanup)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn run_cleanup(ids: Vec<String>) -> Result<CleanupResult, String> {
    tauri::async_runtime::spawn_blocking(move || extras::run_cleanup(&ids))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn start_speedtest(app: AppHandle, state: Shared<'_>) -> Result<SpeedTestProgress, String> {
    let cancel = Arc::new(AtomicBool::new(false));
    if let Ok(mut slot) = state.speedtest_cancel.lock() {
        if let Some(prev) = slot.replace(Arc::clone(&cancel)) {
            prev.store(true, Ordering::SeqCst);
        }
    }
    let handle = app.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        extras::run_speedtest(cancel, move |p| {
            let _ = handle.emit("speedtest-progress", p);
        })
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(res)
}

#[tauri::command]
fn cancel_speedtest(state: Shared<'_>) {
    if let Ok(slot) = state.speedtest_cancel.lock() {
        if let Some(flag) = slot.as_ref() {
            flag.store(true, Ordering::SeqCst);
        }
    }
}

// ------------------------------------------------------------------------- Background loops

fn spawn_telemetry_loop(app: AppHandle, state: Arc<AppState>) {
    std::thread::Builder::new()
        .name("mw-telemetry".into())
        .spawn(move || {
            let mut hw_engine = HardwareEngine::new();
            let mut ports_count = extras::list_open_ports().len();
            // Emit initial snapshot immediately before slower PDH/ETW collectors warm up.
            let initial = hw_engine.sample(true, None, ports_count);
            if let Ok(mut latest) = state.latest_hw.lock() {
                *latest = Some(initial.clone());
            }
            let _ = app.emit("hardware-update", &initial);

            let mut pdh_gpu: Option<PdhGpuProcessCollector> = None;
            let mut etw_net = EtwNetTracker::start();
            let mut proc_collector = ProcessCollector::new();

            let mut last_status_write = Instant::now() - Duration::from_secs(10);
            let mut tick: u64 = 0;

            loop {
                if state.shutting_down.load(Ordering::Relaxed) {
                    return;
                }

                let visible = app
                    .get_webview_window("main")
                    .and_then(|w| w.is_visible().ok())
                    .unwrap_or(true);
                let (expanded, compact) = state
                    .settings
                    .lock()
                    .map(|s| (s.expanded, s.compact))
                    .unwrap_or((true, false));
                let active_tab = state
                    .active_tab
                    .lock()
                    .map(|t| t.clone())
                    .unwrap_or_else(|_| "weather".into());

                let need_procs = visible
                    && expanded
                    && !compact
                    && matches!(active_tab.as_str(), "cpu" | "ram" | "vram" | "net");

                if tick % 4 == 0 {
                    ports_count = extras::list_open_ports().len();
                }

                let (gpu_map, vram_map, pdh_total_gpu) =
                    if (need_procs && active_tab == "vram") || (!initial.gpu.available && tick % 2 == 0) {
                        let col = pdh_gpu.get_or_insert_with(PdhGpuProcessCollector::new);
                        col.sample()
                    } else {
                        (Default::default(), Default::default(), None)
                    };

                let snapshot = hw_engine.sample(true, pdh_total_gpu, ports_count);
                let summary = snapshot.to_tray_summary();

                if let Ok(mut latest) = state.latest_hw.lock() {
                    *latest = Some(snapshot.clone());
                }
                if visible {
                    let _ = app.emit("hardware-update", &snapshot);
                }

                if need_procs {
                    let net_map = etw_net.drain_kbs();
                    let sort_by = match active_tab.as_str() {
                        "ram" => "ram",
                        "vram" => "gpu",
                        "net" => "net",
                        _ => "cpu",
                    };
                    let procs = proc_collector.sample(
                        &gpu_map,
                        &vram_map,
                        &net_map,
                        sort_by,
                        24,
                        etw_net.is_active(),
                    );
                    if let Ok(mut latest) = state.latest_procs.lock() {
                        *latest = Some(procs.clone());
                    }
                    let _ = app.emit("processes-update", &procs);
                } else if tick % 5 == 0 {
                    // Prevent unbounded growth in ETW byte map when process tab is hidden
                    let _ = etw_net.drain_kbs();
                }

                if last_status_write.elapsed() >= Duration::from_secs(3) {
                    last_status_write = Instant::now();
                    state.status_writer.write_running(Some(&summary));
                }

                tick = tick.wrapping_add(1);
                let sleep_ms = if visible { 1000 } else { 2500 };
                std::thread::sleep(Duration::from_millis(sleep_ms));
            }
        })
        .ok();
}

fn spawn_ipc_watcher(app: AppHandle, state: Arc<AppState>) {
    std::thread::Builder::new()
        .name("mw-ipc-watch".into())
        .spawn(move || loop {
            if state.shutting_down.load(Ordering::Relaxed) {
                return;
            }
            if let Some(cmd) = ipc::poll_command(&state.data_dir) {
                match cmd.as_str() {
                    "show" => {
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.unminimize();
                            let _ = w.show();
                            let _ = w.set_focus();
                        }
                    }
                    "toggle" => {
                        if let Some(w) = app.get_webview_window("main") {
                            if w.is_visible().unwrap_or(false) {
                                let _ = w.hide();
                            } else {
                                let _ = w.unminimize();
                                let _ = w.show();
                                let _ = w.set_focus();
                            }
                        }
                    }
                    "quit" => {
                        perform_shutdown(&state);
                        app.exit(0);
                        return;
                    }
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(250));
        })
        .ok();
}

// ------------------------------------------------------------------------- Self-test

fn run_self_test(env: &HubEnv) -> i32 {
    let data_dir = env.data_dir();
    let settings = Settings::load_or_migrate(&data_dir);
    if !(0.25..=1.0).contains(&settings.opacity) {
        log::error!("self-test failed: opacity out of range");
        return 1;
    }
    let mut hw = HardwareEngine::new();
    let ports = extras::list_open_ports().len();
    let snap = hw.sample(true, None, ports);
    if snap.cpu.logical_cores == 0 || snap.ram.total_gb <= 0.0 {
        log::error!("self-test failed: invalid CPU/RAM probe");
        return 1;
    }
    let _ = display::list_monitors();
    let _ = extras::list_open_ports();
    log::info!(
        "self-test ok: cpu={} ({} cores), ram={:.1}GB, gpu={}",
        snap.cpu.brand,
        snap.cpu.logical_cores,
        snap.ram.total_gb,
        snap.gpu.name
    );
    0
}

// ------------------------------------------------------------------------- Main

fn main() {
    let env = HubEnv::from_env(APP_ID);
    ctx_app::init_logging(&env);

    // 1. CI / build.ps1 smoke test (no UAC, no window)
    if env.self_test {
        std::process::exit(run_self_test(&env));
    }

    let args = ipc::parse_args();
    let data_dir = env.data_dir();

    // 2. Deliver --action to an already-running instance BEFORE UAC elevation
    if ipc::try_deliver_command(&data_dir, args.action.as_deref()) {
        return;
    }
    if args.action.as_deref() == Some("quit") {
        // Nothing is running to quit.
        return;
    }

    // 3. UAC elevation (relaunch as administrator if needed)
    if !win_util::ensure_elevated() {
        return;
    }

    // 4. Acquire single-instance mutex after elevation
    let Some(guard) = SingleInstanceGuard::acquire() else {
        let _ = ipc::try_deliver_command(&data_dir, args.action.as_deref());
        return;
    };

    // 5. Crash recovery: restore any brightness / refresh rate left modified by a crashed run
    display::restore_modified(&data_dir);

    let settings = Settings::load_or_migrate(&data_dir);
    let initial_tab = settings.active_tab.clone();
    let status_writer = Arc::new(StatusWriter::new(&env, args.hub_mode));
    status_writer.write_running(None);

    let state = Arc::new(AppState {
        env,
        data_dir,
        settings: Mutex::new(settings),
        active_tab: Mutex::new(initial_tab),
        proc_sort: Mutex::new("cpu".into()),
        latest_hw: Mutex::new(None),
        latest_procs: Mutex::new(None),
        status_writer,
        speedtest_cancel: Mutex::new(None),
        shutting_down: AtomicBool::new(false),
        _single_instance: Some(guard),
    });

    let state_setup = Arc::clone(&state);
    let state_event = Arc::clone(&state);

    tauri::Builder::default()
        .manage(state)
        .setup(move |app| {
            if let Some(win) = app.get_webview_window("main") {
                let s = state_setup.settings.lock().map(|g| g.clone()).unwrap_or_default();
                let _ = win.set_always_on_top(s.always_on_top);
                let size = if s.compact {
                    LogicalSize::new(SIDEBAR_WIDTH, COMPACT_HEIGHT)
                } else if s.expanded {
                    LogicalSize::new(EXPANDED_WIDTH, WINDOW_HEIGHT)
                } else {
                    LogicalSize::new(SIDEBAR_WIDTH, WINDOW_HEIGHT)
                };
                let _ = win.set_size(size);
                if let (Some(x), Some(y)) = (s.x, s.y) {
                    if (-2000..=10000).contains(&x) && (-2000..=10000).contains(&y) {
                        let _ = win.set_position(PhysicalPosition::new(x, y));
                    }
                }
                if let Ok(hwnd) = win.hwnd() {
                    win_util::set_window_opacity(hwnd.0 as isize, s.opacity);
                    win_util::install_edge_snap(hwnd.0 as isize);
                    win_util::clamp_to_monitor_work_area(hwnd.0 as isize);
                }
                if s.night_mode_enabled {
                    let _ = display::apply_night_mode(&state_setup.data_dir, true, s.night_mode_kelvin);
                }
            }
            spawn_telemetry_loop(app.handle().clone(), Arc::clone(&state_setup));
            spawn_ipc_watcher(app.handle().clone(), Arc::clone(&state_setup));
            Ok(())
        })
        .on_window_event(move |win, event| match event {
            WindowEvent::Moved(pos) => {
                if let Ok(mut s) = state_event.settings.lock() {
                    if pos.x > -10000 && pos.y > -10000 {
                        s.x = Some(pos.x);
                        s.y = Some(pos.y);
                    }
                }
            }
            WindowEvent::CloseRequested { .. } => {
                perform_shutdown(&state_event);
            }
            WindowEvent::Destroyed => {
                perform_shutdown(&state_event);
                let _ = win;
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            get_init,
            set_active_tab,
            set_process_sort,
            set_opacity,
            set_always_on_top,
            set_window_layout,
            hide_window,
            quit_app,
            get_processes,
            process_action,
            open_path,
            get_monitors,
            set_monitor_brightness,
            set_monitor_refresh,
            set_monitor_hdr,
            set_night_mode,
            monitor_power_off,
            restore_display_defaults,
            get_weather,
            set_weather_location,
            search_weather_cities,
            get_open_ports,
            scan_cleanup,
            run_cleanup,
            start_speedtest,
            cancel_speedtest,
        ])
        .run(tauri::generate_context!())
        .expect("failed to run monitor_widget");
}

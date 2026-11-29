// No console window in release builds; the hub still captures stderr through its pipes.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! The window around the library service: every command is a thin call into it.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use ctx_app::HubEnv;
use serde::Serialize;
use tauri::{Emitter, Manager, State};
use versus_up_core::library::capture::{self, Capture, Models};
use versus_up_core::library::error::{Error, Result};
use versus_up_core::library::import::{self, Report};
use versus_up_core::library::model::{Comparison, Product, Source};
use versus_up_core::library::store::{Accepted, ComparisonPatch, Library, Page, RemarkKind, Settings};
use versus_up_core::library::views::{self, ComparisonPage, Home, ProductPage};
use versus_up_core::library::units::Currency;
use versus_up_core::library::{templates, watch};

const APP_ID: &str = "versus_up";

struct App {
    env: HubEnv,
    library: Arc<Library>,
    /// Kept alive for as long as the app runs.
    watcher: Mutex<Option<Box<dyn std::any::Any + Send>>>,
    /// Stops the capture being read; only one is read at a time.
    reading: Mutex<Arc<AtomicBool>>,
}

impl App {
    /// A fresh stop flag; whatever was being read before is told to stop.
    fn next_reading(&self) -> Arc<AtomicBool> {
        let next = Arc::new(AtomicBool::new(false));
        let mut current = self.reading.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::replace(&mut *current, Arc::clone(&next)).store(true, Ordering::SeqCst);
        next
    }
}

type Shared<'a> = State<'a, App>;

#[derive(Serialize)]
struct AppInfo {
    version: &'static str,
    /// CTX_LANG from the hub ("ko", "en", …); the UI picks its strings and labels from it.
    lang: Option<String>,
    manual: String,
    downloads_dir: PathBuf,
    settings: Settings,
    /// Old VersusUp 2 projects waiting to be imported.
    old_projects: usize,
    /// A page to start on: "library", "product:<id>", "product:<id>:edit", "comparison:<id>".
    open: Option<String>,
}

fn downloads_dir() -> PathBuf {
    dirs::download_dir().or_else(|| dirs::home_dir().map(|h| h.join("Downloads"))).unwrap_or_else(|| PathBuf::from("."))
}

#[tauri::command]
fn app_info(app: Shared) -> AppInfo {
    AppInfo {
        version: env!("CARGO_PKG_VERSION"),
        lang: app.env.lang.clone(),
        manual: ctx_app::manual_text(&app.env),
        downloads_dir: downloads_dir(),
        settings: app.library.settings(),
        old_projects: import::legacy_dir().map_or(0, |dir| import::pending(&app.library, &dir)),
        open: std::env::var("VERSUSUP_OPEN").ok().filter(|v| !v.is_empty()),
    }
}

// Reading the pages loads pictures, so these run off the window's thread.

#[tauri::command(async)]
fn home(app: Shared) -> Home {
    views::home(&app.library)
}

#[tauri::command(async)]
fn product_page(app: Shared, id: String) -> Result<ProductPage> {
    views::product_page(&app.library, &id)
}

#[tauri::command(async)]
fn comparison_page(app: Shared, id: String) -> Result<ComparisonPage> {
    views::comparison_page(&app.library, &id)
}

// Changes run one after another on the window's thread, in the order they were made.

#[tauri::command]
fn create_product(app: Shared, template: String, name: String) -> Result<Product> {
    app.library.create_product(&template, &name)
}

#[tauri::command]
fn rename_product(app: Shared, id: String, name: String) -> Result<Product> {
    app.library.rename_product(&id, &name)
}

#[tauri::command]
fn set_spec(app: Shared, id: String, spec: String, input: String) -> Result<Product> {
    app.library.set_spec(&id, &spec, &input, Source::You, 1.0)
}

// Reading a capture takes the model tens of seconds, so it has a thread of its own.

#[tauri::command(async)]
fn capture_models(app: Shared) -> Result<Models> {
    capture::models(&app.library)
}

#[tauri::command]
async fn capture_read(app: Shared<'_>, id: String, path: PathBuf, model: String) -> Result<Capture> {
    let library = Arc::clone(&app.library);
    let cancel = app.next_reading();
    let job = tauri::async_runtime::spawn_blocking(move || {
        let capture = capture::read(&library, &id, &path, &model, &cancel)?;
        log::info!("read a capture with {}: {} values in {} s", capture.model, capture.readings.len(), capture.seconds);
        Ok(capture)
    });
    job.await.map_err(|e| Error::new("other", e.to_string()))?.inspect_err(|e: &Error| log::warn!("reading a capture: {}", e.code))
}

#[tauri::command]
fn capture_cancel(app: Shared) {
    app.next_reading();
}

#[tauri::command]
fn capture_apply(app: Shared, id: String, accepted: Vec<Accepted>) -> Result<Product> {
    app.library.apply_capture(&id, &accepted)
}

#[tauri::command]
fn set_notes(app: Shared, id: String, notes: String) -> Result<Product> {
    app.library.set_notes(&id, &notes)
}

#[tauri::command]
fn set_verdict(app: Shared, id: String, text: String) -> Result<Product> {
    app.library.set_verdict(&id, &text, Source::You)
}

#[tauri::command]
fn add_remark(app: Shared, id: String, kind: RemarkKind, text: String) -> Result<Product> {
    app.library.add_remark(&id, kind, &text, Source::You)
}

#[tauri::command]
fn remove_remark(app: Shared, id: String, kind: RemarkKind, index: usize, text: String) -> Result<Product> {
    app.library.remove_remark(&id, kind, index, &text)
}

#[tauri::command]
fn set_image(app: Shared, id: String, path: PathBuf) -> Result<Product> {
    app.library.set_image(&id, &path)
}

#[tauri::command]
fn remove_image(app: Shared, id: String) -> Result<Product> {
    app.library.remove_image(&id)
}

#[tauri::command]
fn delete_product(app: Shared, id: String) -> Result<()> {
    app.library.delete_product(&id)
}

#[tauri::command]
fn create_comparison(app: Shared, template: String, name: String, products: Vec<String>) -> Result<Comparison> {
    app.library.create_comparison(&template, &name, &products)
}

#[tauri::command]
fn update_comparison(app: Shared, id: String, patch: ComparisonPatch) -> Result<Comparison> {
    app.library.update_comparison(&id, patch)
}

#[tauri::command]
fn delete_comparison(app: Shared, id: String) -> Result<()> {
    app.library.delete_comparison(&id)
}

#[tauri::command]
fn import_old_projects(app: Shared) -> Result<Report> {
    let dir = import::legacy_dir().ok_or_else(|| Error::new("not_found", "APPDATA"))?;
    import::run(&app.library, &dir)
}

#[tauri::command]
fn dismiss_import(app: Shared) -> Result<()> {
    import::dismiss(&app.library)
}

#[tauri::command]
fn save_settings(app: Shared, settings: Settings) -> Result<()> {
    app.library.save_settings(&settings)
}

#[tauri::command]
fn export_page(app: Shared, name: String, page: Page, dir: PathBuf) -> Result<PathBuf> {
    let dir = if dir.as_os_str().is_empty() { downloads_dir() } else { dir };
    let path = app.library.export_page(&dir, &name, &page)?;
    log::info!("exported a page");
    Ok(path)
}

#[tauri::command]
fn open_in_browser(app: Shared, name: String, page: Page) -> Result<()> {
    let path = app.library.preview_page(&name, &page)?;
    open_with_default_app(&path)
}

#[tauri::command]
fn reveal_folder(path: PathBuf) -> Result<()> {
    let path = if path.as_os_str().is_empty() { downloads_dir() } else { path };
    ctx_app::reveal_folder(&path).map_err(Error::from)
}

#[tauri::command]
fn reveal_templates(app: Shared) -> Result<()> {
    ctx_app::reveal_folder(&app.library.templates_dir()).map_err(Error::from)
}

/// The first start picks the price currency from the hub's language: won for Korean, dollars
/// otherwise. After that it is the user's setting.
fn pick_currency(library: &Library, lang: Option<&str>) {
    let mut settings = library.settings();
    if settings.currency.is_some() {
        return;
    }
    let korean = lang.is_some_and(|l| l.to_lowercase().starts_with("ko"));
    settings.currency = Some(if korean { Currency::Krw } else { Currency::Usd });
    if let Err(e) = library.save_settings(&settings) {
        log::warn!("could not save the price currency: {e}");
    }
}

fn open_with_default_app(path: &Path) -> Result<()> {
    std::process::Command::new("explorer.exe").arg(path).spawn()?;
    Ok(())
}

fn main() {
    let env = HubEnv::from_env(APP_ID);
    ctx_app::init_logging(&env);
    if env.self_test {
        // A broken built-in template fails here (build.ps1 and CI run this); nothing is written.
        let count = templates::builtins().len();
        log::info!("self-test ok (v{}, {count} templates)", env!("CARGO_PKG_VERSION"));
        return;
    }
    log::info!("starting v{}", env!("CARGO_PKG_VERSION"));
    let library = match Library::open(env.data_dir()) {
        Ok(library) => Arc::new(library),
        Err(e) => {
            log::error!("cannot open the data folder: {e}");
            std::process::exit(1);
        }
    };
    pick_currency(&library, env.lang.as_deref());
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(App { env, library, watcher: Mutex::new(None), reading: Mutex::default() })
        .setup(|handle| {
            let app = handle.state::<App>();
            let emitter = handle.handle().clone();
            match watch::watch(Arc::clone(&app.library), move || {
                let _ = emitter.emit("library-changed", ());
            }) {
                Ok(watcher) => *app.watcher.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(watcher)),
                // The app still works; it just will not refresh by itself.
                Err(e) => log::warn!("not watching the library folder: {e}"),
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            home,
            product_page,
            comparison_page,
            create_product,
            rename_product,
            set_spec,
            capture_models,
            capture_read,
            capture_cancel,
            capture_apply,
            set_notes,
            set_verdict,
            add_remark,
            remove_remark,
            set_image,
            remove_image,
            delete_product,
            create_comparison,
            update_comparison,
            delete_comparison,
            import_old_projects,
            dismiss_import,
            save_settings,
            export_page,
            open_in_browser,
            reveal_folder,
            reveal_templates
        ])
        .run(tauri::generate_context!())
        .expect("error while running the Tauri application");
}

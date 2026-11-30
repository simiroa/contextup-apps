// No console window in release builds; the hub still captures stderr through its pipes.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod imaging;
mod session;
mod window;

use std::path::PathBuf;
use std::sync::Arc;

use ctx_app::HubEnv;
use serde::Serialize;
use tauri::ipc::Response;
use tauri::State;

use imaging::Edit;
use session::{Exported, PictureInfo, Problem, Session, SignatureInfo, Signing};

const APP_ID: &str = "doc_scan";

struct App {
    env: HubEnv,
    /// Files the hub passed on the command line.
    initial: Vec<PathBuf>,
    session: Session,
}

type Shared<'a> = State<'a, Arc<App>>;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AppInfo {
    version: String,
    /// CTX_LANG from the hub ("ko", "en", …); the UI picks its strings from it.
    lang: Option<String>,
    manual: String,
    /// The first file on the command line; one window edits one picture.
    initial: Option<String>,
    /// How many further files were passed and are not opened.
    ignored: usize,
    extensions: Vec<&'static str>,
}

#[tauri::command]
fn app_info(app: Shared) -> AppInfo {
    AppInfo {
        version: env!("CARGO_PKG_VERSION").into(),
        lang: app.env.lang.clone(),
        manual: ctx_app::manual_text(&app.env),
        initial: app.initial.first().map(|p| p.to_string_lossy().into_owned()),
        ignored: app.initial.len().saturating_sub(1),
        extensions: imaging::load::EXTENSIONS.to_vec(),
    }
}

/// Run image work off the window's thread.
async fn work<T: Send + 'static>(app: &Shared<'_>, job: impl FnOnce(&Session) -> Result<T, Problem> + Send + 'static) -> Result<T, Problem> {
    let app = Arc::clone(app);
    tauri::async_runtime::spawn_blocking(move || job(&app.session))
        .await
        .unwrap_or_else(|e| Err(Problem { kind: "unreadable", detail: e.to_string() }))
}

#[tauri::command]
async fn open_image(app: Shared<'_>, path: PathBuf) -> Result<PictureInfo, Problem> {
    work(&app, move |s| s.open(&path)).await
}

#[tauri::command]
async fn picture_pixels(app: Shared<'_>, id: u64) -> Result<Response, Problem> {
    work(&app, move |s| s.picture_jpeg(id)).await.map(Response::new)
}

#[tauri::command]
async fn page_pixels(app: Shared<'_>, id: u64, edit: Edit) -> Result<Response, Problem> {
    work(&app, move |s| s.page_jpeg(id, &edit)).await.map(Response::new)
}

#[tauri::command]
async fn load_signature(app: Shared<'_>, path: PathBuf) -> Result<SignatureInfo, Problem> {
    work(&app, move |s| s.load_signature(&path)).await
}

#[tauri::command]
async fn signature_pixels(app: Shared<'_>, id: u64) -> Result<Response, Problem> {
    work(&app, move |s| s.signature_png(id)).await.map(Response::new)
}

#[tauri::command]
fn remove_signature(app: Shared, id: u64) {
    app.session.remove_signature(id);
}

#[tauri::command]
async fn export_png(app: Shared<'_>, id: u64, edit: Edit, signing: Option<Signing>, path: PathBuf) -> Result<Exported, Problem> {
    work(&app, move |s| s.export(id, &edit, signing, &path)).await
}

#[tauri::command]
fn reveal_folder(path: PathBuf) -> Result<(), String> {
    // ctx_app::reveal_folder would create a folder that is gone.
    if !path.is_dir() {
        return Err(format!("{} does not exist", path.display()));
    }
    ctx_app::reveal_folder(&path).map_err(|e| e.to_string())
}

/// Proves the exe starts and the image code works, without opening a window.
fn self_test() -> bool {
    let source = image::RgbImage::from_fn(480, 640, |x, y| {
        image::Rgb(if (80..400).contains(&x) && (90..560).contains(&y) { [238, 238, 236] } else { [55, 50, 45] })
    });
    let found = imaging::detect::detect(&source);
    let edit = Edit { quarter_turns: 1, corners: found.corners, grayscale: true };
    found.found && imaging::page(&source, &edit).is_ok_and(|page| page.width() > page.height())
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
    let initial = std::env::args_os().skip(1).filter(|a| !a.is_empty()).map(PathBuf::from).collect();
    let data_dir = env.data_dir();
    let app = Arc::new(App { env, initial, session: Session::default() });
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(app)
        .setup(move |app| Ok(window::restore(app, &data_dir)?))
        .invoke_handler(tauri::generate_handler![
            app_info,
            open_image,
            picture_pixels,
            page_pixels,
            load_signature,
            signature_pixels,
            remove_signature,
            export_png,
            reveal_folder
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

//! The window comes back where it was left (1.0.3 kept this in QSettings): `window.json` in
//! the app's data folder.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use tauri::{Manager, PhysicalPosition, PhysicalSize, WebviewWindow, WindowEvent};

/// Position and size while not maximized, in physical pixels.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Geometry {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub maximized: bool,
}

pub fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("window.json")
}

pub fn read(path: &Path) -> Option<Geometry> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

/// Enough of the title bar lies on one of the screens (x, y, width, height) to drag it back.
pub fn reachable(geometry: &Geometry, screens: &[(i32, i32, u32, u32)]) -> bool {
    screens.iter().any(|&(x, y, w, h)| {
        let across = i64::from(geometry.x + geometry.width as i32).min(i64::from(x) + i64::from(w)) - i64::from(geometry.x.max(x));
        let top_inside = i64::from(geometry.y) >= i64::from(y) - 8 && i64::from(geometry.y) <= i64::from(y) + i64::from(h) - 40;
        across >= 120 && top_inside
    })
}

fn current(window: &WebviewWindow) -> Option<Geometry> {
    if window.is_minimized().unwrap_or(true) || window.is_maximized().unwrap_or(true) {
        return None;
    }
    let position = window.outer_position().ok()?;
    let size = window.inner_size().ok()?;
    Some(Geometry { x: position.x, y: position.y, width: size.width, height: size.height, maximized: false })
}

fn place(window: &WebviewWindow, saved: Geometry) -> tauri::Result<()> {
    let screens: Vec<(i32, i32, u32, u32)> = window
        .available_monitors()?
        .iter()
        .map(|m| (m.position().x, m.position().y, m.size().width, m.size().height))
        .collect();
    if reachable(&saved, &screens) {
        window.set_position(PhysicalPosition::new(saved.x, saved.y))?;
        window.set_size(PhysicalSize::new(saved.width.max(1), saved.height.max(1)))?;
        if saved.maximized {
            window.maximize()?;
        }
    }
    Ok(())
}

/// Put the window back, show it, and remember it again when it closes.
pub fn restore(app: &tauri::App, data_dir: &Path) -> tauri::Result<()> {
    let Some(window) = app.get_webview_window("main") else { return Ok(()) };
    let path = file(data_dir);
    let saved = read(&path);
    // The window starts hidden, so a failure here must not keep it from being shown.
    if let Some(saved) = saved {
        if let Err(error) = place(&window, saved) {
            log::warn!("could not restore the window position: {error}");
        }
    }
    window.show()?;
    if let Err(error) = window.set_focus() {
        log::warn!("could not focus the window: {error}");
    }

    let normal = Mutex::new(current(&window).or(saved));
    let watched = window.clone();
    window.on_window_event(move |event| {
        let mut normal = normal.lock().unwrap_or_else(PoisonError::into_inner);
        match event {
            WindowEvent::Moved(_) | WindowEvent::Resized(_) => *normal = current(&watched).or(*normal),
            WindowEvent::CloseRequested { .. } => {
                if let Some(mut geometry) = *normal {
                    geometry.maximized = watched.is_maximized().unwrap_or(false);
                    if let Ok(text) = serde_json::to_string(&geometry) {
                        if let Err(error) = std::fs::write(&path, text) {
                            log::warn!("could not save the window position: {error}");
                        }
                    }
                }
            }
            _ => {}
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_off_every_screen_is_not_restored() {
        let screens = [(0, 0, 2560, 1440), (-1920, 0, 1920, 1080)];
        let at = |x, y| Geometry { x, y, width: 1100, height: 800, maximized: false };
        assert!(reachable(&at(100, 100), &screens));
        assert!(reachable(&at(-1800, 20), &screens));
        assert!(!reachable(&at(5000, 100), &screens));
        assert!(!reachable(&at(100, -500), &screens));
        // Left over from a second monitor that is gone.
        assert!(!reachable(&at(-1800, 20), &screens[..1]));
    }

    #[test]
    fn a_damaged_file_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let path = file(dir.path());
        assert_eq!(read(&path), None);
        std::fs::write(&path, "{").unwrap();
        assert_eq!(read(&path), None);
        std::fs::write(&path, r#"{"x":1,"y":2,"width":3,"height":4}"#).unwrap();
        assert_eq!(read(&path), Some(Geometry { x: 1, y: 2, width: 3, height: 4, maximized: false }));
    }
}

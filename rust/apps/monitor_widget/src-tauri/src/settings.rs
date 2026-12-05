//! Persistent widget settings stored in `CTX_APP_DATA_DIR/settings.json`,
//! with one-time migration from legacy `HKCU\Software\MonitorWidget`.

use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};
use windows::core::PCWSTR;
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, REG_DWORD,
    REG_SZ, REG_VALUE_TYPE,
};

use crate::win_util;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SavedLocation {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
    pub manual: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub opacity: f64,
    pub always_on_top: bool,
    pub expanded: bool,
    pub compact: bool,
    pub active_tab: String,
    pub weather_location: Option<SavedLocation>,
    pub night_mode_enabled: bool,
    pub night_mode_kelvin: u32,
    pub migrated_from_registry: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            x: None,
            y: None,
            opacity: 0.96,
            always_on_top: true,
            expanded: true,
            compact: false,
            active_tab: "weather".into(),
            weather_location: None,
            night_mode_enabled: false,
            night_mode_kelvin: 4200,
            migrated_from_registry: false,
        }
    }
}

impl Settings {
    pub fn file_path(data_dir: &Path) -> std::path::PathBuf {
        data_dir.join("settings.json")
    }

    pub fn load_or_migrate(data_dir: &Path) -> Self {
        let path = Self::file_path(data_dir);
        if let Ok(text) = fs::read_to_string(&path) {
            if let Ok(mut parsed) = serde_json::from_str::<Settings>(&text) {
                parsed.opacity = parsed.opacity.clamp(0.25, 1.0);
                parsed.night_mode_kelvin = parsed.night_mode_kelvin.clamp(2500, 6500);
                if !matches!(
                    parsed.active_tab.as_str(),
                    "weather" | "cpu" | "ram" | "gpu" | "vram" | "disk" | "net" | "srv"
                ) {
                    parsed.active_tab = "weather".into();
                }
                return parsed;
            }
        }

        let mut settings = Settings::default();
        if import_legacy_registry(&mut settings) {
            settings.migrated_from_registry = true;
            log::info!("imported legacy settings from HKCU\\Software\\MonitorWidget");
        }
        let _ = settings.save(data_dir);
        settings
    }

    pub fn save(&self, data_dir: &Path) -> io::Result<()> {
        let bytes = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        win_util::atomic_write(&Self::file_path(data_dir), &bytes)
    }
}

fn read_reg_dword(hkey: HKEY, name: &str) -> Option<u32> {
    let name_w = win_util::wide(name);
    let mut ty = REG_VALUE_TYPE::default();
    let mut val = 0u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    let ok = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(name_w.as_ptr()),
            None,
            Some(&mut ty),
            Some((&mut val as *mut u32).cast()),
            Some(&mut size),
        )
    };
    (ok.is_ok() && ty == REG_DWORD).then_some(val)
}

fn read_reg_string(hkey: HKEY, name: &str) -> Option<String> {
    let name_w = win_util::wide(name);
    let mut ty = REG_VALUE_TYPE::default();
    let mut size = 0u32;
    let ok = unsafe {
        RegQueryValueExW(hkey, PCWSTR(name_w.as_ptr()), None, Some(&mut ty), None, Some(&mut size))
    };
    if ok.is_err() || ty != REG_SZ || size < 2 {
        return None;
    }
    let mut buf = vec![0u16; (size as usize).div_ceil(2)];
    let ok = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(name_w.as_ptr()),
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if ok.is_err() {
        return None;
    }
    while buf.last() == Some(&0) {
        buf.pop();
    }
    Some(String::from_utf16_lossy(&buf))
}

fn import_legacy_registry(out: &mut Settings) -> bool {
    let subkey = win_util::wide(r"Software\MonitorWidget");
    let mut hkey = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), Some(0), KEY_READ, &mut hkey) }.is_err() {
        return false;
    }
    let mut imported = false;
    if let Some(op) = read_reg_dword(hkey, "opacity") {
        let f = if op > 1 { f64::from(op) / 100.0 } else { f64::from(op) };
        out.opacity = f.clamp(0.35, 1.0);
        imported = true;
    } else if let Some(s) = read_reg_string(hkey, "opacity") {
        if let Ok(f) = s.parse::<f64>() {
            out.opacity = (if f > 1.0 { f / 100.0 } else { f }).clamp(0.35, 1.0);
            imported = true;
        }
    }
    if let (Some(x), Some(y)) = (read_reg_dword(hkey, "x"), read_reg_dword(hkey, "y")) {
        out.x = Some(x as i32);
        out.y = Some(y as i32);
        imported = true;
    }
    if let Some(aot) = read_reg_dword(hkey, "alwaysOnTop") {
        out.always_on_top = aot != 0;
        imported = true;
    }
    let _ = unsafe { RegCloseKey(hkey) };
    imported
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_roundtrip_and_clamping() {
        let dir = std::env::temp_dir().join(format!("mw-settings-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut s = Settings::default();
        s.opacity = 0.72;
        s.always_on_top = false;
        s.weather_location = Some(SavedLocation {
            name: "Seoul".into(),
            lat: 37.5665,
            lon: 126.9780,
            manual: true,
        });
        s.save(&dir).unwrap();
        let loaded = Settings::load_or_migrate(&dir);
        assert!((loaded.opacity - 0.72).abs() < 1e-6);
        assert!(!loaded.always_on_top);
        assert_eq!(loaded.weather_location.as_ref().unwrap().name, "Seoul");
        let _ = fs::remove_dir_all(&dir);
    }
}

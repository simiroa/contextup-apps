//! Display control: DDC/CI brightness, refresh rate, HDR toggle, night mode (gamma ramp),
//! monitor power off, and crash-safe restore of modified brightness & refresh rate.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use windows::core::{BOOL, PCWSTR};
use windows::Win32::Devices::Display::{
    DestroyPhysicalMonitors, DisplayConfigGetDeviceInfo, DisplayConfigSetDeviceInfo,
    GetDisplayConfigBufferSizes, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
    GetPhysicalMonitorsFromHMONITOR, QueryDisplayConfig, SetMonitorBrightness,
    DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_HEADER,
    DISPLAYCONFIG_DEVICE_INFO_SET_ADVANCED_COLOR_STATE, DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO,
    DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE,
    DISPLAYCONFIG_SOURCE_DEVICE_NAME, PHYSICAL_MONITOR, QDC_ONLY_ACTIVE_PATHS,
};
use windows::Win32::Foundation::{LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    ChangeDisplaySettingsExW, CreateDCW, DeleteDC, EnumDisplayDevicesW, EnumDisplayMonitors,
    EnumDisplaySettingsW, GetMonitorInfoW, CDS_TEST, CDS_UPDATEREGISTRY, DEVMODEW,
    DISPLAY_DEVICEW, DISP_CHANGE_SUCCESSFUL, DM_DISPLAYFREQUENCY, ENUM_CURRENT_SETTINGS, HDC,
    HMONITOR, MONITORINFOEXW,
};
use windows::Win32::UI::ColorSystem::SetDeviceGammaRamp;
use windows::Win32::UI::WindowsAndMessaging::{
    PostMessageW, HWND_BROADCAST, SC_MONITORPOWER, WM_SYSCOMMAND,
};

use crate::win_util;

#[derive(Debug, Clone, Serialize)]
pub struct MonitorInfoDto {
    pub device_name: String,
    pub friendly_name: String,
    pub is_primary: bool,
    pub width: u32,
    pub height: u32,
    pub current_hz: u32,
    pub available_hz: Vec<u32>,
    pub brightness: Option<u32>,
    pub ddc_supported: bool,
    pub hdr_supported: bool,
    pub hdr_enabled: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DisplayRestoreState {
    pub brightness: HashMap<String, u32>,
    pub refresh_hz: HashMap<String, u32>,
    pub night_mode_applied: bool,
}

impl DisplayRestoreState {
    fn path(data_dir: &Path) -> PathBuf {
        data_dir.join("display_restore.json")
    }

    pub fn load(data_dir: &Path) -> Self {
        fs::read_to_string(Self::path(data_dir))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, data_dir: &Path) {
        if self.brightness.is_empty() && self.refresh_hz.is_empty() && !self.night_mode_applied {
            let _ = fs::remove_file(Self::path(data_dir));
            return;
        }
        if let Ok(bytes) = serde_json::to_vec_pretty(self) {
            let _ = win_util::atomic_write(&Self::path(data_dir), &bytes);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.brightness.is_empty() && self.refresh_hz.is_empty() && !self.night_mode_applied
    }
}

struct RawMonitor {
    hmonitor: HMONITOR,
    device_name: String,
    is_primary: bool,
}

unsafe extern "system" fn enum_monitors_proc(
    hmonitor: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let list = &mut *(lparam.0 as *mut Vec<RawMonitor>);
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    if GetMonitorInfoW(hmonitor, &mut info.monitorInfo).as_bool() {
        let len = info.szDevice.iter().position(|&c| c == 0).unwrap_or(info.szDevice.len());
        let device_name = String::from_utf16_lossy(&info.szDevice[..len]);
        let is_primary = (info.monitorInfo.dwFlags & 1) != 0;
        list.push(RawMonitor { hmonitor, device_name, is_primary });
    }
    BOOL(1)
}

fn enumerate_raw_monitors() -> Vec<RawMonitor> {
    let mut list = Vec::new();
    let ptr = (&mut list as *mut Vec<RawMonitor>) as isize;
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(enum_monitors_proc), LPARAM(ptr));
    }
    list
}

fn friendly_monitor_name(device_name: &str) -> String {
    let dev_w = win_util::wide(device_name);
    let mut dd = DISPLAY_DEVICEW::default();
    dd.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;
    if unsafe { EnumDisplayDevicesW(PCWSTR(dev_w.as_ptr()), 0, &mut dd, 0) }.as_bool() {
        let len = dd.DeviceString.iter().position(|&c| c == 0).unwrap_or(dd.DeviceString.len());
        let s = String::from_utf16_lossy(&dd.DeviceString[..len]).trim().to_string();
        if !s.is_empty() {
            return s;
        }
    }
    device_name.to_string()
}

fn query_modes(device_name: &str) -> (u32, u32, u32, Vec<u32>) {
    let dev_w = win_util::wide(device_name);
    let mut cur = DEVMODEW::default();
    cur.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
    if !unsafe { EnumDisplaySettingsW(PCWSTR(dev_w.as_ptr()), ENUM_CURRENT_SETTINGS, &mut cur) }.as_bool() {
        return (0, 0, 60, vec![60]);
    }
    let w = cur.dmPelsWidth;
    let h = cur.dmPelsHeight;
    let cur_hz = cur.dmDisplayFrequency;

    let mut hz_list = Vec::new();
    let mut i = 0u32;
    loop {
        let mut mode = DEVMODEW::default();
        mode.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
        if !unsafe { EnumDisplaySettingsW(PCWSTR(dev_w.as_ptr()), windows::Win32::Graphics::Gdi::ENUM_DISPLAY_SETTINGS_MODE(i), &mut mode) }.as_bool() {
            break;
        }
        if mode.dmPelsWidth == w && mode.dmPelsHeight == h && mode.dmDisplayFrequency > 0 {
            if !hz_list.contains(&mode.dmDisplayFrequency) {
                hz_list.push(mode.dmDisplayFrequency);
            }
        }
        i += 1;
        if i > 2048 {
            break;
        }
    }
    hz_list.sort_unstable();
    (w, h, cur_hz, hz_list)
}

fn with_physical_monitors<T>(hmonitor: HMONITOR, f: impl FnOnce(&[PHYSICAL_MONITOR]) -> Option<T>) -> Option<T> {
    let mut count = 0u32;
    unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(hmonitor, &mut count) }.ok()?;
    if count == 0 {
        return None;
    }
    let mut mons = vec![PHYSICAL_MONITOR::default(); count as usize];
    if unsafe { GetPhysicalMonitorsFromHMONITOR(hmonitor, &mut mons) }.is_err() {
        return None;
    }
    let res = f(&mons);
    let _ = unsafe { DestroyPhysicalMonitors(&mons) };
    res
}

fn get_ddc_brightness(hmonitor: HMONITOR) -> Option<u32> {
    with_physical_monitors(hmonitor, |mons| {
        let mut min_b = 0u32;
        let mut cur_b = 0u32;
        let mut max_b = 0u32;
        let ok = unsafe { GetMonitorBrightness(mons[0].hPhysicalMonitor, &mut min_b, &mut cur_b, &mut max_b) };
        if ok == 0 || max_b <= min_b {
            return None;
        }
        let pct = ((cur_b.saturating_sub(min_b) as f64) / ((max_b - min_b) as f64) * 100.0).round() as u32;
        Some(pct.min(100))
    })
}

fn set_ddc_brightness_raw(hmonitor: HMONITOR, percent: u32) -> Result<(), String> {
    let pct = percent.min(100);
    with_physical_monitors(hmonitor, |mons| {
        let mut min_b = 0u32;
        let mut cur_b = 0u32;
        let mut max_b = 0u32;
        if unsafe { GetMonitorBrightness(mons[0].hPhysicalMonitor, &mut min_b, &mut cur_b, &mut max_b) } == 0
            || max_b <= min_b
        {
            return None;
        }
        let target = min_b + ((f64::from(max_b - min_b) * f64::from(pct) / 100.0).round() as u32);
        let ok = unsafe { SetMonitorBrightness(mons[0].hPhysicalMonitor, target.clamp(min_b, max_b)) };
        (ok != 0).then_some(())
    })
    .ok_or_else(|| "DDC/CI brightness not supported on this monitor".into())
}

/// Map GDI device name (`\\.\DISPLAY1`) -> `(hdr_supported, hdr_enabled, adapter_id, target_id)`.
fn query_hdr_map() -> HashMap<String, (bool, bool, windows::Win32::Foundation::LUID, u32)> {
    let mut map = HashMap::new();
    let mut path_count = 0u32;
    let mut mode_count = 0u32;
    if unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count) }.is_err() {
        return map;
    }
    let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
    let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
    if unsafe {
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut path_count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            None,
        )
    }
    .is_err()
    {
        return map;
    }
    paths.truncate(path_count as usize);

    for path in &paths {
        let mut src_name = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size: std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                adapterId: path.sourceInfo.adapterId,
                id: path.sourceInfo.id,
            },
            ..Default::default()
        };
        if unsafe { DisplayConfigGetDeviceInfo(&mut src_name.header) } != 0 {
            continue;
        }
        let len = src_name
            .viewGdiDeviceName
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(src_name.viewGdiDeviceName.len());
        let gdi_name = String::from_utf16_lossy(&src_name.viewGdiDeviceName[..len]);

        let mut color_info = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
                size: std::mem::size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() as u32,
                adapterId: path.targetInfo.adapterId,
                id: path.targetInfo.id,
            },
            ..Default::default()
        };
        let (supported, enabled) = if unsafe { DisplayConfigGetDeviceInfo(&mut color_info.header) } == 0 {
            let bits = unsafe { color_info.Anonymous.value };
            ((bits & 0x1) != 0, (bits & 0x2) != 0)
        } else {
            (false, false)
        };
        map.insert(gdi_name, (supported, enabled, path.targetInfo.adapterId, path.targetInfo.id));
    }
    map
}

pub fn list_monitors() -> Vec<MonitorInfoDto> {
    let raw = enumerate_raw_monitors();
    let hdr_map = query_hdr_map();
    raw.into_iter()
        .map(|m| {
            let (width, height, current_hz, available_hz) = query_modes(&m.device_name);
            let brightness = get_ddc_brightness(m.hmonitor);
            let (hdr_supported, hdr_enabled) = hdr_map
                .get(&m.device_name)
                .map(|&(s, e, _, _)| (s, e))
                .unwrap_or((false, false));
            MonitorInfoDto {
                friendly_name: friendly_monitor_name(&m.device_name),
                device_name: m.device_name,
                is_primary: m.is_primary,
                width,
                height,
                current_hz,
                available_hz,
                ddc_supported: brightness.is_some(),
                brightness,
                hdr_supported,
                hdr_enabled,
            }
        })
        .collect()
}

pub fn set_brightness(data_dir: &Path, device_name: &str, percent: u32) -> Result<(), String> {
    let raw = enumerate_raw_monitors();
    let mon = raw
        .iter()
        .find(|m| m.device_name == device_name)
        .ok_or_else(|| "Monitor not found".to_string())?;

    let mut restore = DisplayRestoreState::load(data_dir);
    if !restore.brightness.contains_key(device_name) {
        if let Some(orig) = get_ddc_brightness(mon.hmonitor) {
            restore.brightness.insert(device_name.to_string(), orig);
            restore.save(data_dir);
        }
    }
    set_ddc_brightness_raw(mon.hmonitor, percent)
}

pub fn set_refresh_rate(data_dir: &Path, device_name: &str, hz: u32) -> Result<(), String> {
    let dev_w = win_util::wide(device_name);
    let mut mode = DEVMODEW::default();
    mode.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
    if !unsafe { EnumDisplaySettingsW(PCWSTR(dev_w.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode) }.as_bool() {
        return Err("Failed to read current display settings".into());
    }
    let orig_hz = mode.dmDisplayFrequency;
    if orig_hz == hz {
        return Ok(());
    }

    mode.dmDisplayFrequency = hz;
    mode.dmFields = DM_DISPLAYFREQUENCY;

    let test = unsafe { ChangeDisplaySettingsExW(PCWSTR(dev_w.as_ptr()), Some(&mode), None, CDS_TEST, None) };
    if test != DISP_CHANGE_SUCCESSFUL {
        return Err(format!("Unsupported refresh rate {hz} Hz (code {})", test.0));
    }

    let mut restore = DisplayRestoreState::load(data_dir);
    restore.refresh_hz.entry(device_name.to_string()).or_insert(orig_hz);
    restore.save(data_dir);

    let apply = unsafe {
        ChangeDisplaySettingsExW(PCWSTR(dev_w.as_ptr()), Some(&mode), None, CDS_UPDATEREGISTRY, None)
    };
    if apply != DISP_CHANGE_SUCCESSFUL {
        return Err(format!("Failed to apply {hz} Hz (code {})", apply.0));
    }
    Ok(())
}

pub fn set_hdr(device_name: &str, enable: bool) -> Result<(), String> {
    let hdr_map = query_hdr_map();
    let &(supported, _, adapter_id, target_id) = hdr_map
        .get(device_name)
        .ok_or_else(|| "Monitor not found in DisplayConfig".to_string())?;
    if !supported {
        return Err("HDR is not supported on this display".into());
    }
    let mut set_state = DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_SET_ADVANCED_COLOR_STATE,
            size: std::mem::size_of::<DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE>() as u32,
            adapterId: adapter_id,
            id: target_id,
        },
        ..Default::default()
    };
    set_state.Anonymous.value = if enable { 1 } else { 0 };
    let res = unsafe { DisplayConfigSetDeviceInfo(&set_state.header) };
    if res != 0 {
        Err(format!("DisplayConfigSetDeviceInfo failed ({res})"))
    } else {
        Ok(())
    }
}

/// Apply night mode gamma ramp across all monitors (kelvin 2500..6500; 6500 = neutral).
pub fn apply_night_mode(data_dir: &Path, enabled: bool, kelvin: u32) -> Result<(), String> {
    let (r_mul, g_mul, b_mul) = if enabled {
        kelvin_to_rgb_multipliers(kelvin.clamp(2500, 6500))
    } else {
        (1.0, 1.0, 1.0)
    };

    let mut ramp = [0u16; 256 * 3];
    for i in 0..256 {
        let base = (i as f64 / 255.0) * 65535.0;
        ramp[i] = (base * r_mul).round().clamp(0.0, 65535.0) as u16;
        ramp[256 + i] = (base * g_mul).round().clamp(0.0, 65535.0) as u16;
        ramp[512 + i] = (base * b_mul).round().clamp(0.0, 65535.0) as u16;
    }

    let raw = enumerate_raw_monitors();
    let mut any_ok = false;
    for mon in &raw {
        let dev_w = win_util::wide(&mon.device_name);
        let dc = unsafe { CreateDCW(PCWSTR::null(), PCWSTR(dev_w.as_ptr()), PCWSTR::null(), None) };
        if !dc.is_invalid() {
            let ok = unsafe { SetDeviceGammaRamp(dc, ramp.as_ptr().cast()) };
            if ok.as_bool() {
                any_ok = true;
            }
            let _ = unsafe { DeleteDC(dc) };
        }
    }

    let mut restore = DisplayRestoreState::load(data_dir);
    restore.night_mode_applied = enabled;
    restore.save(data_dir);

    if any_ok || raw.is_empty() {
        Ok(())
    } else {
        Err("SetDeviceGammaRamp failed on active displays".into())
    }
}

fn kelvin_to_rgb_multipliers(kelvin: u32) -> (f64, f64, f64) {
    let t = (f64::from(kelvin) / 100.0).clamp(10.0, 66.0);
    let r = 1.0;
    let g = ((99.4708025861 * t.ln() - 161.1195681661) / 255.0).clamp(0.45, 1.0);
    let b = if t <= 19.0 {
        0.0
    } else {
        ((138.5177312231 * (t - 10.0).ln() - 305.0447927307) / 255.0).clamp(0.20, 1.0)
    };
    (r, g, b)
}

pub fn turn_monitor_off() {
    unsafe {
        let _ = PostMessageW(
            Some(HWND_BROADCAST),
            WM_SYSCOMMAND,
            WPARAM(SC_MONITORPOWER as usize),
            LPARAM(2),
        );
    }
}

/// Restore only the brightness, refresh rate, and night-mode gamma modified by this app.
/// Called both on clean exit and on startup (crash recovery).
pub fn restore_modified(data_dir: &Path) {
    let state = DisplayRestoreState::load(data_dir);
    if state.is_empty() {
        return;
    }
    let raw = enumerate_raw_monitors();
    for (dev, orig_b) in &state.brightness {
        if let Some(mon) = raw.iter().find(|m| &m.device_name == dev) {
            let _ = set_ddc_brightness_raw(mon.hmonitor, *orig_b);
        }
    }
    for (dev, orig_hz) in &state.refresh_hz {
        let dev_w = win_util::wide(dev);
        let mut mode = DEVMODEW::default();
        mode.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
        if unsafe { EnumDisplaySettingsW(PCWSTR(dev_w.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode) }.as_bool()
            && mode.dmDisplayFrequency != *orig_hz
        {
            mode.dmDisplayFrequency = *orig_hz;
            mode.dmFields = DM_DISPLAYFREQUENCY;
            let _ = unsafe {
                ChangeDisplaySettingsExW(PCWSTR(dev_w.as_ptr()), Some(&mode), None, CDS_UPDATEREGISTRY, None)
            };
        }
    }
    if state.night_mode_applied {
        let _ = apply_night_mode(data_dir, false, 6500);
    }
    let _ = fs::remove_file(DisplayRestoreState::path(data_dir));
}

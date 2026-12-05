//! Windows helpers: UAC elevation, layered-window opacity, atomic file replace, shell open.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use std::sync::atomic::{AtomicIsize, Ordering};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenProcessToken,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, GetCursorPos, GetWindowLongW, GetWindowRect, MessageBoxW,
    SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowLongW, SetWindowPos, GWL_EXSTYLE,
    GWLP_WNDPROC, LWA_ALPHA, MB_ICONERROR, MB_OK, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
    SW_SHOWNORMAL, WM_MOVING, WNDPROC, WS_EX_LAYERED,
};

pub fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain(std::iter::once(0)).collect()
}

pub fn session_id() -> u32 {
    let mut sid = 0u32;
    let ok = unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut sid) };
    if ok.is_ok() {
        sid
    } else {
        0
    }
}

pub fn is_elevated() -> bool {
    let mut token = HANDLE::default();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.is_err() {
        return false;
    }
    let mut elevation = TOKEN_ELEVATION::default();
    let mut size = 0u32;
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            Some((&mut elevation as *mut TOKEN_ELEVATION).cast()),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        )
    };
    let _ = unsafe { CloseHandle(token) };
    ok.is_ok() && elevation.TokenIsElevated != 0
}

fn quote_arg(arg: &str) -> String {
    if arg.is_empty() {
        return "\"\"".into();
    }
    if !arg.contains([' ', '\t', '"']) {
        return arg.into();
    }
    let mut out = String::from('"');
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        match ch {
            '\\' => backslashes += 1,
            '"' => {
                for _ in 0..(backslashes * 2 + 1) {
                    out.push('\\');
                }
                out.push('"');
                backslashes = 0;
            }
            _ => {
                for _ in 0..backslashes {
                    out.push('\\');
                }
                backslashes = 0;
                out.push(ch);
            }
        }
    }
    for _ in 0..(backslashes * 2) {
        out.push('\\');
    }
    out.push('"');
    out
}

pub fn relaunch_elevated() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let params: String = std::env::args().skip(1).map(|a| quote_arg(&a)).collect::<Vec<_>>().join(" ");
    let exe_w = wide(&exe);
    let params_w = (!params.is_empty()).then(|| wide(&params));
    let params_ptr = params_w.as_ref().map_or(PCWSTR::null(), |p| PCWSTR(p.as_ptr()));

    let res = unsafe {
        ShellExecuteW(None, w!("runas"), PCWSTR(exe_w.as_ptr()), params_ptr, None, SW_SHOWNORMAL)
    };
    (res.0 as isize) > 32
}

/// Ensure the process is running elevated. Returns `true` if we should continue running in this
/// process, or `false` if we relaunched (or the user cancelled UAC) and should exit.
pub fn ensure_elevated() -> bool {
    if std::env::var("CTX_SKIP_ELEVATE").ok().as_deref() == Some("1") {
        return true;
    }
    if is_elevated() {
        return true;
    }
    if !relaunch_elevated() {
        unsafe {
            MessageBoxW(
                None,
                w!("Administrator privileges are required to run Monitor Widget."),
                w!("Monitor Widget"),
                MB_OK | MB_ICONERROR,
            );
        }
    }
    false
}

/// Apply true OS-level window opacity (0.25..=1.0) using WS_EX_LAYERED + SetLayeredWindowAttributes.
pub fn set_window_opacity(hwnd_raw: isize, opacity: f64) {
    let clamped = opacity.clamp(0.25, 1.0);
    let alpha = (clamped * 255.0).round() as u8;
    let hwnd = HWND(hwnd_raw as *mut _);
    unsafe {
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
        if (ex as u32 & WS_EX_LAYERED.0) == 0 {
            SetWindowLongW(hwnd, GWL_EXSTYLE, ex | WS_EX_LAYERED.0 as i32);
        }
        let _ = SetLayeredWindowAttributes(hwnd, Default::default(), alpha, LWA_ALPHA);
    }
}

// ------------------------------------------------------------------------- Magnetic edge snap

static PREV_WNDPROC: AtomicIsize = AtomicIsize::new(0);
const SNAP_MARGIN_PX: i32 = 25;

unsafe extern "system" fn snap_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_MOVING && lparam.0 != 0 {
        let rect = &mut *(lparam.0 as *mut RECT);
        let w = rect.right - rect.left;
        let h = rect.bottom - rect.top;

        let mut pt = POINT::default();
        let hmon = if GetCursorPos(&mut pt).is_ok() {
            MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST)
        } else {
            MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST)
        };
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut info).as_bool() {
            let work = info.rcWork;
            if (rect.left - work.left).abs() < SNAP_MARGIN_PX {
                rect.left = work.left;
                rect.right = work.left + w;
            } else if (rect.right - work.right).abs() < SNAP_MARGIN_PX {
                rect.right = work.right;
                rect.left = work.right - w;
            }

            if (rect.top - work.top).abs() < SNAP_MARGIN_PX {
                rect.top = work.top;
                rect.bottom = work.top + h;
            } else if (rect.bottom - work.bottom).abs() < SNAP_MARGIN_PX {
                rect.bottom = work.bottom;
                rect.top = work.bottom - h;
            }
        }
    }

    let prev = PREV_WNDPROC.load(Ordering::Relaxed);
    if prev != 0 {
        let proc: WNDPROC = std::mem::transmute(prev);
        CallWindowProcW(proc, hwnd, msg, wparam, lparam)
    } else {
        LRESULT(0)
    }
}

/// Subclass the main window so dragging snaps magnetically to any monitor's work area edges.
pub fn install_edge_snap(hwnd_raw: isize) {
    let hwnd = HWND(hwnd_raw as *mut _);
    unsafe {
        let prev = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, snap_wndproc as *const () as isize);
        if prev != 0 {
            PREV_WNDPROC.store(prev, Ordering::SeqCst);
        }
    }
}

/// Keep the window inside its monitor's work area (e.g. after expanding 120px -> 400px near right edge).
pub fn clamp_to_monitor_work_area(hwnd_raw: isize) {
    let hwnd = HWND(hwnd_raw as *mut _);
    unsafe {
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return;
        }
        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(hmon, &mut info).as_bool() {
            return;
        }
        let work = info.rcWork;
        let w = rect.right - rect.left;
        let h = rect.bottom - rect.top;
        let mut nx = rect.left;
        let mut ny = rect.top;
        if rect.right > work.right {
            nx = (work.right - w).max(work.left);
        } else if rect.left < work.left {
            nx = work.left;
        }
        if rect.bottom > work.bottom {
            ny = (work.bottom - h).max(work.top);
        } else if rect.top < work.top {
            ny = work.top;
        }
        if nx != rect.left || ny != rect.top {
            let _ = SetWindowPos(hwnd, None, nx, ny, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

pub fn atomic_write(path: &Path, data: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!(
        "{}.tmp",
        path.extension().and_then(|e| e.to_str()).unwrap_or("dat")
    ));
    fs::write(&tmp, data)?;
    let src_w = wide(&tmp);
    let dst_w = wide(path);
    let moved = unsafe { MoveFileExW(PCWSTR(src_w.as_ptr()), PCWSTR(dst_w.as_ptr()), MOVEFILE_REPLACE_EXISTING) };
    if moved.is_err() {
        let _ = fs::remove_file(&tmp);
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn shell_open(target: &str) -> io::Result<()> {
    let target_w = wide(target);
    let res = unsafe { ShellExecuteW(None, w!("open"), PCWSTR(target_w.as_ptr()), None, None, SW_SHOWNORMAL) };
    if (res.0 as isize) > 32 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

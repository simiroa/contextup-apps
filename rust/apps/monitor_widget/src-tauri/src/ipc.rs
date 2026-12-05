//! Single-instance detection and Hub `--action` command forwarding.
//!
//! Runs BEFORE UAC elevation so tray / quick-launcher clicks (`--action show|toggle|quit`)
//! forward immediately to the running elevated instance without showing a second UAC prompt.

use std::fs;
use std::path::{Path, PathBuf};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows::Win32::System::Threading::{CreateMutexW, OpenMutexW};

const MUTEX_SYNCHRONIZE: u32 = 0x0010_0000;

use crate::win_util;

#[derive(Debug, Clone, Default)]
pub struct HubArgs {
    pub hub_mode: bool,
    pub action: Option<String>,
}

pub fn parse_args() -> HubArgs {
    let mut args = HubArgs::default();
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        if arg == "--hub" {
            args.hub_mode = true;
        } else if arg == "--action" {
            if let Some(cmd) = it.next() {
                args.action = Some(cmd.to_lowercase());
            }
        } else if let Some(cmd) = arg.strip_prefix("--action=") {
            args.action = Some(cmd.to_lowercase());
        }
    }
    args
}

fn mutex_name() -> String {
    format!("Local\\ContextUp_MonitorWidget_v2_{}", win_util::session_id())
}

fn command_file_path(data_dir: &Path) -> PathBuf {
    data_dir.join(format!("cmd_{}.txt", win_util::session_id()))
}

/// Check if an instance is already running in this session. If so, write the command file
/// and return `true` (caller should exit 0 immediately without elevating).
pub fn try_deliver_command(data_dir: &Path, action: Option<&str>) -> bool {
    let name_w = win_util::wide(mutex_name());
    let existing = unsafe {
        OpenMutexW(
            windows::Win32::System::Threading::SYNCHRONIZATION_ACCESS_RIGHTS(MUTEX_SYNCHRONIZE),
            false,
            PCWSTR(name_w.as_ptr()),
        )
    };
    let Ok(handle) = existing else {
        return false;
    };
    let _ = unsafe { CloseHandle(handle) };

    let cmd = action.unwrap_or("show");
    let _ = win_util::atomic_write(&command_file_path(data_dir), cmd.as_bytes());
    true
}

/// Held for the lifetime of the primary elevated instance.
pub struct SingleInstanceGuard {
    handle: HANDLE,
}

unsafe impl Send for SingleInstanceGuard {}
unsafe impl Sync for SingleInstanceGuard {}

impl SingleInstanceGuard {
    pub fn acquire() -> Option<Self> {
        let name_w = win_util::wide(mutex_name());
        let handle = unsafe { CreateMutexW(None, false, PCWSTR(name_w.as_ptr())) }.ok()?;
        let already = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        if already {
            let _ = unsafe { CloseHandle(handle) };
            return None;
        }
        Some(Self { handle })
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.handle.is_invalid() {
            let _ = unsafe { CloseHandle(self.handle) };
        }
    }
}

/// Poll and consume any pending command written by a second instance.
pub fn poll_command(data_dir: &Path) -> Option<String> {
    let path = command_file_path(data_dir);
    if !path.is_file() {
        return None;
    }
    let content = fs::read_to_string(&path).ok()?;
    let _ = fs::remove_file(&path);
    let trimmed = content.trim().to_lowercase();
    (!trimmed.is_empty()).then_some(trimmed)
}

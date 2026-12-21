//! Extras: Open TCP Ports (reusing local_servers' GetExtendedTcpTable pattern),
//! System Cleanup tool, and Internet Speed Test (Cloudflare public endpoints).

use std::collections::HashMap;
use std::ffi::c_void;
use std::fs;
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use windows::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
use windows::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCP6TABLE_OWNER_PID, MIB_TCPROW_OWNER_PID,
    MIB_TCPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
};
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};

// ------------------------------------------------------------------------- Open Ports

#[derive(Debug, Clone, Serialize)]
pub struct OpenPortItem {
    pub port: u16,
    pub protocol: String,
    pub address: String,
    pub pid: u32,
    pub process_name: String,
    pub exe: String,
}

fn tcp_table(family: u32) -> std::io::Result<Vec<u32>> {
    let mut size = 0u32;
    let mut buffer: Vec<u32> = Vec::new();
    for _ in 0..8 {
        let pointer = (!buffer.is_empty()).then(|| buffer.as_mut_ptr().cast::<c_void>());
        let code = unsafe { GetExtendedTcpTable(pointer, &mut size, false, family, TCP_TABLE_OWNER_PID_LISTENER, 0) };
        if code == 0 && !buffer.is_empty() {
            return Ok(buffer);
        }
        if code != 0 && code != ERROR_INSUFFICIENT_BUFFER.0 {
            return Err(std::io::Error::from_raw_os_error(code as i32));
        }
        buffer = vec![0; (size as usize + 4096).div_ceil(4)];
        size = (buffer.len() * 4) as u32;
    }
    Err(std::io::Error::other("TCP table kept resizing"))
}

fn table_rows<Row: Copy>(buffer: &[u32], offset: usize) -> Vec<Row> {
    let count = buffer.first().copied().unwrap_or(0) as usize;
    let bytes = buffer.len() * 4;
    let fits = bytes.saturating_sub(offset) / std::mem::size_of::<Row>();
    let base = buffer.as_ptr().cast::<u8>();
    (0..count.min(fits))
        .map(|i| unsafe { std::ptr::read_unaligned(base.add(offset + i * std::mem::size_of::<Row>()).cast::<Row>()) })
        .collect()
}

fn port_of(raw: u32) -> u16 {
    u16::from_be((raw & 0xFFFF) as u16)
}

/// Listening sockets as (address, port, pid), straight from the TCP tables.
fn listeners() -> Vec<(IpAddr, u16, u32)> {
    let mut raw: Vec<(IpAddr, u16, u32)> = Vec::new();
    if let Ok(v4) = tcp_table(u32::from(AF_INET.0)) {
        for row in table_rows::<MIB_TCPROW_OWNER_PID>(&v4, std::mem::offset_of!(MIB_TCPTABLE_OWNER_PID, table)) {
            let addr = IpAddr::V4(Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes()));
            raw.push((addr, port_of(row.dwLocalPort), row.dwOwningPid));
        }
    }
    if let Ok(v6) = tcp_table(u32::from(AF_INET6.0)) {
        for row in table_rows::<MIB_TCP6ROW_OWNER_PID>(&v6, std::mem::offset_of!(MIB_TCP6TABLE_OWNER_PID, table)) {
            let addr = IpAddr::V6(Ipv6Addr::from(row.ucLocalAddr));
            raw.push((addr, port_of(row.dwLocalPort), row.dwOwningPid));
        }
    }
    raw
}

/// What `list_open_ports().len()` would be, without looking up any process. The telemetry loop
/// calls this every few seconds, also while the window is hidden.
pub fn open_ports_count() -> usize {
    listeners().into_iter().map(|(_, port, pid)| (port, pid)).collect::<std::collections::HashSet<_>>().len()
}

pub fn list_open_ports() -> Vec<OpenPortItem> {
    let raw = listeners();
    let mut sys = System::new().unwrap_or_else(|_| panic!("sysinfo init failed"));
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet),
    );
    let proc_map: HashMap<u32, (String, String)> = sys
        .processes()
        .iter()
        .map(|(pid, p)| {
            (
                pid.as_u32(),
                (
                    p.name().to_string_lossy().to_string(),
                    p.exe().map(|e| e.to_string_lossy().to_string()).unwrap_or_default(),
                ),
            )
        })
        .collect();

    // Group identical (port, pid) so dual-stack listeners show cleanly.
    let mut seen: HashMap<(u16, u32), OpenPortItem> = HashMap::new();
    for (addr, port, pid) in raw {
        let entry = seen.entry((port, pid)).or_insert_with(|| {
            let (process_name, exe) = proc_map
                .get(&pid)
                .cloned()
                .unwrap_or_else(|| (format!("PID {pid}"), String::new()));
            OpenPortItem {
                port,
                protocol: "TCP".into(),
                address: addr.to_string(),
                pid,
                process_name,
                exe,
            }
        });
        let addr_s = addr.to_string();
        if !entry.address.contains(&addr_s) && entry.address.len() < 40 {
            entry.address = format!("{}, {}", entry.address, addr_s);
        }
    }

    let mut out: Vec<OpenPortItem> = seen.into_values().collect();
    out.sort_by_key(|item| (item.port, item.pid));
    out
}

// ------------------------------------------------------------------------- Cleanup Tool

#[derive(Debug, Clone, Serialize)]
pub struct CleanupCategory {
    pub id: String,
    pub bytes: u64,
    pub file_count: u64,
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CleanupResult {
    pub freed_bytes: u64,
    pub deleted_files: u64,
    pub skipped_files: u64,
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn cleanup_targets() -> Vec<(&'static str, Vec<PathBuf>)> {
    let mut targets: Vec<(&'static str, Vec<PathBuf>)> = Vec::new();

    if let Some(temp) = env_path("TEMP") {
        targets.push(("user_temp", vec![temp]));
    }
    targets.push(("win_temp", vec![PathBuf::from(r"C:\Windows\Temp")]));

    let mut shaders = Vec::new();
    if let Some(local) = env_path("LOCALAPPDATA") {
        shaders.push(local.join(r"NVIDIA\DXCache"));
        shaders.push(local.join(r"NVIDIA\GLCache"));
        shaders.push(local.join("D3DSCache"));
        shaders.push(local.join(r"AMD\DxCache"));
    }
    targets.push(("shader_cache", shaders));

    let mut dumps = vec![PathBuf::from(r"C:\Windows\Minidump")];
    if let Some(local) = env_path("LOCALAPPDATA") {
        dumps.push(local.join("CrashDumps"));
    }
    targets.push(("crash_dumps", dumps));

    targets.push((
        "win_logs",
        vec![
            PathBuf::from(r"C:\Windows\Logs\CBS"),
            PathBuf::from(r"C:\Windows\Logs\DISM"),
        ],
    ));

    targets
}

fn dir_stats(root: &Path, depth: u32) -> (u64, u64) {
    if depth > 6 || !root.exists() {
        return (0, 0);
    }
    let Ok(entries) = fs::read_dir(root) else {
        return (0, 0);
    };
    let mut bytes = 0u64;
    let mut files = 0u64;
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_file() {
            bytes = bytes.saturating_add(meta.len());
            files = files.saturating_add(1);
        } else if meta.is_dir() && !meta.file_type().is_symlink() {
            let (b, f) = dir_stats(&entry.path(), depth + 1);
            bytes = bytes.saturating_add(b);
            files = files.saturating_add(f);
        }
    }
    (bytes, files)
}

fn clean_dir(root: &Path, depth: u32, res: &mut CleanupResult) {
    if depth > 6 || !root.exists() {
        return;
    }
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            res.skipped_files += 1;
            continue;
        };
        if meta.is_file() {
            let len = meta.len();
            if fs::remove_file(&path).is_ok() {
                res.freed_bytes = res.freed_bytes.saturating_add(len);
                res.deleted_files += 1;
            } else {
                res.skipped_files += 1;
            }
        } else if meta.is_dir() && !meta.file_type().is_symlink() {
            clean_dir(&path, depth + 1, res);
            let _ = fs::remove_dir(&path);
        }
    }
}

pub fn scan_cleanup() -> Vec<CleanupCategory> {
    cleanup_targets()
        .into_iter()
        .map(|(id, dirs)| {
            let mut total_bytes = 0u64;
            let mut total_files = 0u64;
            let mut existing = Vec::new();
            for d in dirs {
                if d.is_dir() {
                    let (b, f) = dir_stats(&d, 0);
                    total_bytes = total_bytes.saturating_add(b);
                    total_files = total_files.saturating_add(f);
                    existing.push(d.to_string_lossy().to_string());
                }
            }
            CleanupCategory {
                id: id.into(),
                bytes: total_bytes,
                file_count: total_files,
                paths: existing,
            }
        })
        .collect()
}

pub fn run_cleanup(selected_ids: &[String]) -> CleanupResult {
    let mut res = CleanupResult {
        freed_bytes: 0,
        deleted_files: 0,
        skipped_files: 0,
    };
    for (id, dirs) in cleanup_targets() {
        if selected_ids.iter().any(|s| s == id) {
            for d in dirs {
                if d.is_dir() {
                    clean_dir(&d, 0, &mut res);
                }
            }
        }
    }
    res
}

// ------------------------------------------------------------------------- Speed Test

#[derive(Debug, Clone, Serialize)]
pub struct SpeedTestProgress {
    pub phase: String, // "ping" | "download" | "upload" | "done" | "cancelled" | "error"
    pub progress: f32, // 0.0..=1.0
    pub ping_ms: Option<f64>,
    pub download_mbps: Option<f64>,
    pub upload_mbps: Option<f64>,
    pub error: Option<String>,
}

pub fn run_speedtest(cancel: Arc<AtomicBool>, emit: impl Fn(SpeedTestProgress)) -> SpeedTestProgress {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .into();

    // 1. Ping (3 small requests, take median)
    emit(SpeedTestProgress {
        phase: "ping".into(),
        progress: 0.05,
        ping_ms: None,
        download_mbps: None,
        upload_mbps: None,
        error: None,
    });
    let mut pings = Vec::new();
    for _ in 0..3 {
        if cancel.load(Ordering::Relaxed) {
            return cancelled_state(None, None, None);
        }
        let t0 = Instant::now();
        if let Ok(mut r) = agent.get("https://speed.cloudflare.com/__down?bytes=0").call() {
            let _ = r.body_mut().read_to_vec();
            pings.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
    }
    pings.sort_by(|a, b| a.total_cmp(b));
    let ping_ms = pings.get(pings.len() / 2).copied();

    // 2. Download (20 MB stream)
    let dl_target: usize = 20 * 1024 * 1024;
    let t_dl = Instant::now();
    let mut dl_bytes = 0usize;
    let dl_resp = agent
        .get(&format!("https://speed.cloudflare.com/__down?bytes={dl_target}"))
        .call();
    let mut dl_mbps = None;
    match dl_resp {
        Ok(mut resp) => {
            let mut reader = resp.body_mut().as_reader();
            let mut buf = vec![0u8; 64 * 1024];
            let mut last_emit = Instant::now();
            loop {
                if cancel.load(Ordering::Relaxed) {
                    return cancelled_state(ping_ms, dl_mbps, None);
                }
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        dl_bytes += n;
                        let secs = t_dl.elapsed().as_secs_f64().max(0.05);
                        let cur = (dl_bytes as f64 * 8.0) / (secs * 1_000_000.0);
                        dl_mbps = Some(cur);
                        if last_emit.elapsed() >= Duration::from_millis(120) {
                            last_emit = Instant::now();
                            let p = 0.1 + 0.5 * (dl_bytes as f32 / dl_target as f32).min(1.0);
                            emit(SpeedTestProgress {
                                phase: "download".into(),
                                progress: p,
                                ping_ms,
                                download_mbps: dl_mbps,
                                upload_mbps: None,
                                error: None,
                            });
                        }
                    }
                    Err(e) => {
                        return SpeedTestProgress {
                            phase: "error".into(),
                            progress: 0.0,
                            ping_ms,
                            download_mbps: dl_mbps,
                            upload_mbps: None,
                            error: Some(format!("Download failed: {e}")),
                        };
                    }
                }
            }
        }
        Err(e) => {
            return SpeedTestProgress {
                phase: "error".into(),
                progress: 0.0,
                ping_ms,
                download_mbps: None,
                upload_mbps: None,
                error: Some(format!("Download request failed: {e}")),
            };
        }
    }

    if cancel.load(Ordering::Relaxed) {
        return cancelled_state(ping_ms, dl_mbps, None);
    }

    // 3. Upload (4 x 2 MB chunks for live progress)
    emit(SpeedTestProgress {
        phase: "upload".into(),
        progress: 0.62,
        ping_ms,
        download_mbps: dl_mbps,
        upload_mbps: None,
        error: None,
    });
    let chunk = vec![0x5Au8; 2 * 1024 * 1024];
    let chunks = 4usize;
    let t_ul = Instant::now();
    let mut ul_bytes = 0usize;
    let mut ul_mbps = None;
    for i in 0..chunks {
        if cancel.load(Ordering::Relaxed) {
            return cancelled_state(ping_ms, dl_mbps, ul_mbps);
        }
        match agent.post("https://speed.cloudflare.com/__up").send(&chunk[..]) {
            Ok(mut resp) => {
                let _ = resp.body_mut().read_to_vec();
                ul_bytes += chunk.len();
                let secs = t_ul.elapsed().as_secs_f64().max(0.05);
                ul_mbps = Some((ul_bytes as f64 * 8.0) / (secs * 1_000_000.0));
                let p = 0.62 + 0.36 * ((i + 1) as f32 / chunks as f32);
                emit(SpeedTestProgress {
                    phase: "upload".into(),
                    progress: p,
                    ping_ms,
                    download_mbps: dl_mbps,
                    upload_mbps: ul_mbps,
                    error: None,
                });
            }
            Err(e) => {
                return SpeedTestProgress {
                    phase: "error".into(),
                    progress: 0.0,
                    ping_ms,
                    download_mbps: dl_mbps,
                    upload_mbps: ul_mbps,
                    error: Some(format!("Upload failed: {e}")),
                };
            }
        }
    }

    let final_res = SpeedTestProgress {
        phase: "done".into(),
        progress: 1.0,
        ping_ms,
        download_mbps: dl_mbps,
        upload_mbps: ul_mbps,
        error: None,
    };
    emit(final_res.clone());
    final_res
}

fn cancelled_state(ping_ms: Option<f64>, download_mbps: Option<f64>, upload_mbps: Option<f64>) -> SpeedTestProgress {
    SpeedTestProgress {
        phase: "cancelled".into(),
        progress: 0.0,
        ping_ms,
        download_mbps,
        upload_mbps,
        error: None,
    }
}

//! Process list with per-process CPU, RAM, GPU/VRAM (PDH), and Network (ETW),
//! plus Kill, Suspend, and Resume actions.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::Serialize;
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use windows::core::{GUID, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, HANDLE};
use windows::Win32::System::Diagnostics::Etw::{
    CloseTrace, ControlTraceW, EnableTraceEx2, OpenTraceW, ProcessTrace, StartTraceW,
    CONTROLTRACE_HANDLE, EVENT_CONTROL_CODE_ENABLE_PROVIDER, EVENT_RECORD, EVENT_TRACE_CONTROL_STOP,
    EVENT_TRACE_LOGFILEW, EVENT_TRACE_PROPERTIES, EVENT_TRACE_REAL_TIME_MODE,
    PROCESS_TRACE_MODE_EVENT_RECORD, PROCESS_TRACE_MODE_REAL_TIME, TRACE_LEVEL_INFORMATION,
    WNODE_FLAG_TRACED_GUID,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhOpenQueryW, PDH_HCOUNTER,
    PDH_HQUERY,
};
use windows::Win32::System::Threading::{
    OpenProcess, TerminateProcess, PROCESS_SUSPEND_RESUME, PROCESS_TERMINATE,
};

use crate::sensors::disk::read_pdh_array;
use crate::win_util;

#[derive(Debug, Clone, Serialize)]
pub struct ProcessItem {
    pub pid: u32,
    pub name: String,
    pub exe: String,
    pub cpu_percent: f32,
    pub ram_mb: f64,
    pub gpu_percent: f32,
    pub vram_mb: f64,
    pub net_kbs: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProcessListSnapshot {
    pub items: Vec<ProcessItem>,
    pub total_count: usize,
    pub etw_active: bool,
}

// ------------------------------------------------------------------------- PDH per-process GPU

pub struct PdhGpuProcessCollector {
    query: PDH_HQUERY,
    util_counter: PDH_HCOUNTER,
    vram_counter: PDH_HCOUNTER,
    ready: bool,
    primed: bool,
}

unsafe impl Send for PdhGpuProcessCollector {}

impl PdhGpuProcessCollector {
    pub fn new() -> Self {
        let mut query = PDH_HQUERY::default();
        let mut util_counter = PDH_HCOUNTER::default();
        let mut vram_counter = PDH_HCOUNTER::default();
        let mut ready = false;
        unsafe {
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) == ERROR_SUCCESS.0 {
                let u = win_util::wide(r"\GPU Engine(*)\Utilization Percentage");
                let v = win_util::wide(r"\GPU Process Memory(*)\Dedicated Usage");
                let ok_u = PdhAddEnglishCounterW(query, PCWSTR(u.as_ptr()), 0, &mut util_counter) == ERROR_SUCCESS.0;
                let ok_v = PdhAddEnglishCounterW(query, PCWSTR(v.as_ptr()), 0, &mut vram_counter) == ERROR_SUCCESS.0;
                if ok_u || ok_v {
                    let _ = PdhCollectQueryData(query);
                    ready = true;
                } else {
                    let _ = PdhCloseQuery(query);
                    query = PDH_HQUERY::default();
                }
            }
        }
        Self { query, util_counter, vram_counter, ready, primed: false }
    }

    /// Returns `(per_pid_gpu_pct, per_pid_vram_mb, total_gpu_pct)`.
    pub fn sample(&mut self) -> (HashMap<u32, f32>, HashMap<u32, f64>, Option<f32>) {
        let mut gpu_map: HashMap<u32, f32> = HashMap::new();
        let mut vram_map: HashMap<u32, f64> = HashMap::new();
        if !self.ready {
            return (gpu_map, vram_map, None);
        }
        if unsafe { PdhCollectQueryData(self.query) } != ERROR_SUCCESS.0 {
            return (gpu_map, vram_map, None);
        }
        if !self.primed {
            self.primed = true;
            return (gpu_map, vram_map, None);
        }

        let mut total_gpu = 0.0f32;
        for (name, val) in read_pdh_array(self.util_counter) {
            if let Some(pid) = parse_pid_prefix(&name) {
                let entry = gpu_map.entry(pid).or_insert(0.0);
                *entry = (*entry + val as f32).min(100.0);
                total_gpu += val as f32;
            }
        }
        for (name, val) in read_pdh_array(self.vram_counter) {
            if let Some(pid) = parse_pid_prefix(&name) {
                let mb = val / (1024.0 * 1024.0);
                *vram_map.entry(pid).or_insert(0.0) += mb;
            }
        }
        let total = (total_gpu > 0.0).then(|| total_gpu.min(100.0));
        (gpu_map, vram_map, total)
    }
}

impl Drop for PdhGpuProcessCollector {
    fn drop(&mut self) {
        if self.ready {
            let _ = unsafe { PdhCloseQuery(self.query) };
        }
    }
}

fn parse_pid_prefix(instance: &str) -> Option<u32> {
    let rest = instance.strip_prefix("pid_")?;
    let end = rest.find('_').unwrap_or(rest.len());
    rest[..end].parse().ok()
}

// ------------------------------------------------------------------------- ETW per-process network

/// Microsoft-Windows-Kernel-Network provider GUID `{7dd42a49-5329-4832-8dfd-43d979153a88}`
const KERNEL_NETWORK_PROVIDER: GUID = GUID::from_u128(0x7dd42a49_5329_4832_8dfd_43d979153a88);
const ETW_SESSION_NAME: &str = "ContextUpMonitorWidgetNet";

static ETW_BYTES: Mutex<Option<HashMap<u32, u64>>> = Mutex::new(None);
static ETW_STOP: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn etw_event_callback(record: *mut EVENT_RECORD) {
    if ETW_STOP.load(Ordering::Relaxed) || record.is_null() {
        return;
    }
    let rec = &*record;
    let pid = rec.EventHeader.ProcessId;
    if pid == 0 {
        return;
    }
    // Event IDs 10..=14 (TCPv4), 26..=30 (TCPv6), 42..=43 (UDPv4), 58..=59 (UDPv6)
    // carry `size` (u32) at byte offset 4 in UserData (right after PID).
    let id = rec.EventHeader.EventDescriptor.Id;
    let is_transfer = matches!(id, 10 | 11 | 26 | 27 | 42 | 43 | 58 | 59);
    if !is_transfer || rec.UserData.is_null() || rec.UserDataLength < 8 {
        return;
    }
    let size = std::ptr::read_unaligned(rec.UserData.cast::<u8>().add(4).cast::<u32>()) as u64;
    if size > 0 && size < 100 * 1024 * 1024 {
        if let Ok(mut guard) = ETW_BYTES.try_lock() {
            if let Some(map) = guard.as_mut() {
                *map.entry(pid).or_insert(0) += size;
            }
        }
    }
}

pub struct EtwNetTracker {
    active: Arc<AtomicBool>,
    last_drain: Instant,
}

impl EtwNetTracker {
    pub fn start() -> Self {
        let active = Arc::new(AtomicBool::new(false));
        ETW_STOP.store(false, Ordering::SeqCst);
        if let Ok(mut g) = ETW_BYTES.lock() {
            *g = Some(HashMap::new());
        }

        let active_bg = Arc::clone(&active);
        std::thread::Builder::new()
            .name("mw-etw-net".into())
            .spawn(move || run_etw_session(active_bg))
            .ok();

        Self { active, last_drain: Instant::now() }
    }

    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Relaxed)
    }

    /// Returns per-PID KB/s since the last call.
    pub fn drain_kbs(&mut self) -> HashMap<u32, f64> {
        let elapsed = self.last_drain.elapsed().as_secs_f64().max(0.2);
        self.last_drain = Instant::now();
        let raw = ETW_BYTES
            .lock()
            .ok()
            .and_then(|mut g| g.as_mut().map(std::mem::take))
            .unwrap_or_default();
        raw.into_iter()
            .map(|(pid, bytes)| (pid, (bytes as f64 / elapsed) / 1024.0))
            .collect()
    }

    pub fn stop() {
        ETW_STOP.store(true, Ordering::SeqCst);
        stop_etw_session_by_name();
    }
}

fn build_trace_properties() -> (Vec<u8>, Vec<u16>) {
    let name_w = win_util::wide(ETW_SESSION_NAME);
    let props_size = std::mem::size_of::<EVENT_TRACE_PROPERTIES>();
    let total_size = props_size + name_w.len() * 2;
    let mut buf = vec![0u8; total_size];
    unsafe {
        let props = buf.as_mut_ptr().cast::<EVENT_TRACE_PROPERTIES>();
        (*props).Wnode.BufferSize = total_size as u32;
        (*props).Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        (*props).Wnode.ClientContext = 1; // QPC
        (*props).LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
        (*props).LoggerNameOffset = props_size as u32;
        std::ptr::copy_nonoverlapping(
            name_w.as_ptr().cast::<u8>(),
            buf.as_mut_ptr().add(props_size),
            name_w.len() * 2,
        );
    }
    (buf, name_w)
}

fn stop_etw_session_by_name() {
    let (mut buf, name_w) = build_trace_properties();
    let props = buf.as_mut_ptr().cast::<EVENT_TRACE_PROPERTIES>();
    let _ = unsafe {
        ControlTraceW(
            CONTROLTRACE_HANDLE::default(),
            PCWSTR(name_w.as_ptr()),
            props,
            EVENT_TRACE_CONTROL_STOP,
        )
    };
}

fn run_etw_session(active: Arc<AtomicBool>) {
    // Stop any stale session left over from a crash.
    stop_etw_session_by_name();

    let (mut buf, mut name_w) = build_trace_properties();
    let props = buf.as_mut_ptr().cast::<EVENT_TRACE_PROPERTIES>();
    let mut session_handle = CONTROLTRACE_HANDLE::default();

    let status = unsafe { StartTraceW(&mut session_handle, PCWSTR(name_w.as_ptr()), props) };
    if status != ERROR_SUCCESS && status != ERROR_ALREADY_EXISTS {
        log::warn!("ETW StartTraceW failed: {:?}", status);
        return;
    }

    let enable_status = unsafe {
        EnableTraceEx2(
            session_handle,
            &KERNEL_NETWORK_PROVIDER,
            EVENT_CONTROL_CODE_ENABLE_PROVIDER.0,
            TRACE_LEVEL_INFORMATION as u8,
            0x10 | 0x20 | 0x40 | 0x80, // KERNEL_NETWORK_KEYWORD_IPV4/IPV6
            0,
            0,
            None,
        )
    };
    if enable_status != ERROR_SUCCESS {
        log::warn!("ETW EnableTraceEx2 failed: {:?}", enable_status);
        stop_etw_session_by_name();
        return;
    }

    let mut logfile = EVENT_TRACE_LOGFILEW::default();
    logfile.LoggerName = windows::core::PWSTR(name_w.as_mut_ptr());
    logfile.Anonymous1.ProcessTraceMode =
        PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
    logfile.Anonymous2.EventRecordCallback = Some(etw_event_callback);

    let trace_handle = unsafe { OpenTraceW(&mut logfile) };
    if trace_handle.Value == u64::MAX {
        log::warn!("ETW OpenTraceW failed");
        stop_etw_session_by_name();
        return;
    }

    active.store(true, Ordering::SeqCst);
    let _ = unsafe { ProcessTrace(&[trace_handle], None, None) };
    active.store(false, Ordering::SeqCst);
    let _ = unsafe { CloseTrace(trace_handle) };
    stop_etw_session_by_name();
}

// ------------------------------------------------------------------------- ProcessCollector

pub struct ProcessCollector {
    sys: System,
    logical_cores: f32,
}

impl ProcessCollector {
    pub fn new() -> Self {
        let mut sys = System::new().unwrap_or_else(|_| panic!("sysinfo init failed"));
        sys.refresh_cpu_list(sysinfo::CpuRefreshKind::nothing());
        let logical_cores = sys.cpus().len().max(1) as f32;
        Self { sys, logical_cores }
    }

    pub fn sample(
        &mut self,
        gpu_map: &HashMap<u32, f32>,
        vram_map: &HashMap<u32, f64>,
        net_map: &HashMap<u32, f64>,
        sort_by: &str,
        limit: usize,
        etw_active: bool,
    ) -> ProcessListSnapshot {
        self.sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_cpu()
                .with_memory()
                .with_exe(UpdateKind::OnlyIfNotSet),
        );

        let mut items: Vec<ProcessItem> = self
            .sys
            .processes()
            .iter()
            .filter_map(|(pid, proc)| {
                let pid_u32 = pid.as_u32();
                if pid_u32 == 0 {
                    return None;
                }
                let cpu = (proc.cpu_usage() / self.logical_cores).clamp(0.0, 100.0);
                let ram_mb = proc.memory() as f64 / (1024.0 * 1024.0);
                let gpu = gpu_map.get(&pid_u32).copied().unwrap_or(0.0);
                let vram = vram_map.get(&pid_u32).copied().unwrap_or(0.0);
                let net = net_map.get(&pid_u32).copied().unwrap_or(0.0);
                Some(ProcessItem {
                    pid: pid_u32,
                    name: proc.name().to_string_lossy().to_string(),
                    exe: proc
                        .exe()
                        .map(|p| p.to_string_lossy().to_string())
                        .unwrap_or_default(),
                    cpu_percent: cpu,
                    ram_mb,
                    gpu_percent: gpu,
                    vram_mb: vram,
                    net_kbs: net,
                })
            })
            .collect();

        let total_count = items.len();
        match sort_by {
            "ram" => items.sort_by(|a, b| b.ram_mb.total_cmp(&a.ram_mb)),
            "gpu" => items.sort_by(|a, b| {
                b.gpu_percent
                    .total_cmp(&a.gpu_percent)
                    .then_with(|| b.vram_mb.total_cmp(&a.vram_mb))
            }),
            "net" => items.sort_by(|a, b| b.net_kbs.total_cmp(&a.net_kbs)),
            _ => items.sort_by(|a, b| b.cpu_percent.total_cmp(&a.cpu_percent)),
        }
        items.truncate(limit.clamp(10, 200));

        ProcessListSnapshot { items, total_count, etw_active }
    }
}

// ------------------------------------------------------------------------- Process Actions

pub fn kill_process(pid: u32) -> Result<(), String> {
    if pid == 0 || pid == std::process::id() {
        return Err("Cannot terminate this process".into());
    }
    let handle = unsafe { OpenProcess(PROCESS_TERMINATE, false, pid) }
        .map_err(|e| format!("OpenProcess failed: {e}"))?;
    let res = unsafe { TerminateProcess(handle, 1) };
    let _ = unsafe { CloseHandle(handle) };
    res.map_err(|e| format!("TerminateProcess failed: {e}"))
}

fn call_nt_process_fn(pid: u32, fn_name: &[u8]) -> Result<(), String> {
    if pid == 0 || pid == std::process::id() {
        return Err("Cannot control this process".into());
    }
    type NtProcFn = unsafe extern "system" fn(HANDLE) -> i32;
    let ntdll_w = win_util::wide("ntdll.dll");
    let module = unsafe { GetModuleHandleW(PCWSTR(ntdll_w.as_ptr())) }
        .map_err(|e| format!("GetModuleHandleW(ntdll) failed: {e}"))?;
    let sym = unsafe { GetProcAddress(module, windows::core::PCSTR(fn_name.as_ptr())) }
        .ok_or_else(|| "ntdll symbol not found".to_string())?;
    let func: NtProcFn = unsafe { std::mem::transmute(sym) };

    let handle = unsafe { OpenProcess(PROCESS_SUSPEND_RESUME, false, pid) }
        .map_err(|e| format!("OpenProcess failed: {e}"))?;
    let status = unsafe { func(handle) };
    let _ = unsafe { CloseHandle(handle) };
    if status < 0 {
        Err(format!("NTSTATUS 0x{:08X}", status as u32))
    } else {
        Ok(())
    }
}

pub fn suspend_process(pid: u32) -> Result<(), String> {
    call_nt_process_fn(pid, b"NtSuspendProcess\0")
}

pub fn resume_process(pid: u32) -> Result<(), String> {
    call_nt_process_fn(pid, b"NtResumeProcess\0")
}

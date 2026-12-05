//! Per-drive disk usage (sysinfo) and real-time read/write/active % (Windows PDH LogicalDisk).

use std::collections::HashMap;

use serde::Serialize;
use sysinfo::Disks;
use windows::core::PCWSTR;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhOpenQueryW, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
};

use crate::win_util;

#[derive(Debug, Clone, Default, Serialize)]
pub struct DiskSnapshot {
    pub mount: String,
    pub label: String,
    pub fs: String,
    pub used_gb: f64,
    pub total_gb: f64,
    pub usage_percent: f32,
    pub read_mbs: f64,
    pub write_mbs: f64,
    pub active_percent: f32,
}

#[derive(Default, Clone, Copy)]
struct DiskIo {
    read_mbs: f64,
    write_mbs: f64,
    active_percent: f32,
}

pub struct DiskCollector {
    disks: Disks,
    query: PDH_HQUERY,
    read_counter: PDH_HCOUNTER,
    write_counter: PDH_HCOUNTER,
    active_counter: PDH_HCOUNTER,
    pdh_ready: bool,
    primed: bool,
}

unsafe impl Send for DiskCollector {}

impl DiskCollector {
    pub fn new() -> Self {
        let disks = Disks::new_with_refreshed_list().unwrap_or_else(|_| panic!("Disks init failed"));
        let mut query = PDH_HQUERY::default();
        let mut read_counter = PDH_HCOUNTER::default();
        let mut write_counter = PDH_HCOUNTER::default();
        let mut active_counter = PDH_HCOUNTER::default();
        let mut pdh_ready = false;

        unsafe {
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) == ERROR_SUCCESS.0 {
                let r = win_util::wide(r"\LogicalDisk(*)\Disk Read Bytes/sec");
                let w = win_util::wide(r"\LogicalDisk(*)\Disk Write Bytes/sec");
                let a = win_util::wide(r"\LogicalDisk(*)\% Disk Time");
                if PdhAddEnglishCounterW(query, PCWSTR(r.as_ptr()), 0, &mut read_counter) == ERROR_SUCCESS.0
                    && PdhAddEnglishCounterW(query, PCWSTR(w.as_ptr()), 0, &mut write_counter) == ERROR_SUCCESS.0
                    && PdhAddEnglishCounterW(query, PCWSTR(a.as_ptr()), 0, &mut active_counter) == ERROR_SUCCESS.0
                {
                    let _ = PdhCollectQueryData(query);
                    pdh_ready = true;
                } else {
                    let _ = PdhCloseQuery(query);
                    query = PDH_HQUERY::default();
                }
            }
        }

        Self {
            disks,
            query,
            read_counter,
            write_counter,
            active_counter,
            pdh_ready,
            primed: false,
        }
    }

    pub fn sample(&mut self) -> Vec<DiskSnapshot> {
        self.disks.refresh(true);
        let mut io_map: HashMap<String, DiskIo> = HashMap::new();

        if self.pdh_ready {
            if unsafe { PdhCollectQueryData(self.query) } == ERROR_SUCCESS.0 && self.primed {
                for (name, val) in read_pdh_array(self.read_counter) {
                    io_map.entry(norm_drive(&name)).or_default().read_mbs = val / (1024.0 * 1024.0);
                }
                for (name, val) in read_pdh_array(self.write_counter) {
                    io_map.entry(norm_drive(&name)).or_default().write_mbs = val / (1024.0 * 1024.0);
                }
                for (name, val) in read_pdh_array(self.active_counter) {
                    io_map.entry(norm_drive(&name)).or_default().active_percent = (val as f32).clamp(0.0, 100.0);
                }
            }
            self.primed = true;
        }

        let gib = 1024.0 * 1024.0 * 1024.0;
        let mut out: Vec<DiskSnapshot> = self
            .disks
            .iter()
            .map(|d| {
                let mount = d.mount_point().to_string_lossy().to_string();
                let key = norm_drive(&mount);
                let total = d.total_space() as f64;
                let avail = d.available_space() as f64;
                let used = (total - avail).max(0.0);
                let usage_percent = if total > 0.0 {
                    ((used / total) * 100.0) as f32
                } else {
                    0.0
                };
                let io = io_map.get(&key).copied().unwrap_or_default();
                DiskSnapshot {
                    mount,
                    label: d.name().to_string_lossy().to_string(),
                    fs: d.file_system().to_string_lossy().to_string(),
                    used_gb: used / gib,
                    total_gb: total / gib,
                    usage_percent,
                    read_mbs: io.read_mbs,
                    write_mbs: io.write_mbs,
                    active_percent: io.active_percent,
                }
            })
            .collect();
        out.sort_by(|a, b| a.mount.cmp(&b.mount));
        out
    }
}

impl Drop for DiskCollector {
    fn drop(&mut self) {
        if self.pdh_ready {
            let _ = unsafe { PdhCloseQuery(self.query) };
        }
    }
}

fn norm_drive(s: &str) -> String {
    s.trim_end_matches(['\\', '/']).to_uppercase()
}

pub fn read_pdh_array(counter: PDH_HCOUNTER) -> Vec<(String, f64)> {
    let mut buf_size = 0u32;
    let mut item_count = 0u32;
    unsafe {
        let _ = PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut buf_size, &mut item_count, None);
        if buf_size == 0 || item_count == 0 {
            return Vec::new();
        }
        let mut buf = vec![0u8; buf_size as usize];
        let items_ptr = buf.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
        if PdhGetFormattedCounterArrayW(
            counter,
            PDH_FMT_DOUBLE,
            &mut buf_size,
            &mut item_count,
            Some(items_ptr),
        ) != ERROR_SUCCESS.0
        {
            return Vec::new();
        }
        let slice = std::slice::from_raw_parts(items_ptr, item_count as usize);
        let mut out = Vec::with_capacity(slice.len());
        for item in slice {
            if item.FmtValue.CStatus != 0 {
                continue;
            }
            let name = item.szName.to_string().unwrap_or_default();
            let val = item.FmtValue.Anonymous.doubleValue;
            if val.is_finite() && val >= 0.0 {
                out.push((name, val));
            }
        }
        out
    }
}

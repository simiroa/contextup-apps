//! CPU (usage, per-core, frequency, caches, temp/power) and RAM (used, total, speed) collector.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use serde::Serialize;
use sysinfo::System;
use windows::Win32::System::SystemInformation::{
    GetLogicalProcessorInformationEx, RelationCache, SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
};

use super::acpi::{self, AcpiThermalReader};
use super::hwinfo;

#[derive(Debug, Clone, Default, Serialize)]
pub struct CpuCaches {
    pub l1_kb: u32,
    pub l2_kb: u32,
    pub l3_kb: u32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct CpuSnapshot {
    pub brand: String,
    pub usage_percent: f32,
    pub per_core: Vec<f32>,
    pub physical_cores: usize,
    pub logical_cores: usize,
    pub frequency_mhz: u64,
    pub caches: CpuCaches,
    pub temp_c: Option<f32>,
    pub power_w: Option<f32>,
    pub sensor_source: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct RamSnapshot {
    pub used_gb: f64,
    pub total_gb: f64,
    pub usage_percent: f32,
    pub speed_mhz: Option<u32>,
}

pub struct CpuRamCollector {
    brand: String,
    physical_cores: usize,
    logical_cores: usize,
    caches: CpuCaches,
    ram_speed_mhz: Arc<AtomicU32>,
    acpi: Option<AcpiThermalReader>,
    acpi_ticks: u32,
    last_acpi_temp: Option<f32>,
}

impl CpuRamCollector {
    pub fn new(sys: &System) -> Self {
        let brand = sys
            .cpus()
            .first()
            .map(|c| c.brand().trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "CPU".into());
        let physical_cores = System::physical_core_count().unwrap_or(1);
        let logical_cores = sys.cpus().len().max(1);
        let caches = query_cpu_caches();
        let ram_speed_mhz = Arc::new(AtomicU32::new(0));
        let ram_slot = Arc::clone(&ram_speed_mhz);
        std::thread::Builder::new()
            .name("mw-wmi-ram".into())
            .spawn(move || {
                if let Some(mhz) = acpi::query_ram_speed_mhz() {
                    ram_slot.store(mhz, Ordering::Relaxed);
                }
            })
            .ok();
        let acpi = Some(AcpiThermalReader::new());
        Self {
            brand,
            physical_cores,
            logical_cores,
            caches,
            ram_speed_mhz,
            acpi,
            acpi_ticks: 0,
            last_acpi_temp: None,
        }
    }

    pub fn sample(&mut self, sys: &System) -> (CpuSnapshot, RamSnapshot) {
        let usage_percent = sys.global_cpu_usage();
        let per_core: Vec<f32> = sys.cpus().iter().map(|c| c.usage()).collect();
        let frequency_mhz = sys.cpus().first().map(|c| c.frequency()).unwrap_or(0);

        let (temp_c, power_w, sensor_source) = if let Some(hw) = hwinfo::read_cpu_sensors() {
            (hw.temp_c, hw.power_w, Some("hwinfo".into()))
        } else {
            // Poll ACPI every 3 ticks to keep WMI overhead near zero.
            if self.acpi_ticks % 3 == 0 {
                self.last_acpi_temp = self.acpi.as_ref().and_then(|a| a.read_temp_c());
            }
            self.acpi_ticks = self.acpi_ticks.wrapping_add(1);
            if let Some(t) = self.last_acpi_temp {
                (Some(t), None, Some("acpi".into()))
            } else {
                (None, None, None)
            }
        };

        let cpu = CpuSnapshot {
            brand: self.brand.clone(),
            usage_percent,
            per_core,
            physical_cores: self.physical_cores,
            logical_cores: self.logical_cores,
            frequency_mhz,
            caches: self.caches.clone(),
            temp_c,
            power_w,
            sensor_source,
        };

        let total_bytes = sys.total_memory() as f64;
        let used_bytes = sys.used_memory() as f64;
        let gib = 1024.0 * 1024.0 * 1024.0;
        let usage_pct = if total_bytes > 0.0 {
            ((used_bytes / total_bytes) * 100.0) as f32
        } else {
            0.0
        };
        let speed = self.ram_speed_mhz.load(Ordering::Relaxed);
        let ram = RamSnapshot {
            used_gb: used_bytes / gib,
            total_gb: total_bytes / gib,
            usage_percent: usage_pct,
            speed_mhz: (speed > 0).then_some(speed),
        };

        (cpu, ram)
    }
}

fn query_cpu_caches() -> CpuCaches {
    let mut len = 0u32;
    let _ = unsafe { GetLogicalProcessorInformationEx(RelationCache, None, &mut len) };
    if len == 0 {
        return CpuCaches::default();
    }
    let mut buf = vec![0u8; len as usize];
    if unsafe {
        GetLogicalProcessorInformationEx(
            RelationCache,
            Some(buf.as_mut_ptr().cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>()),
            &mut len,
        )
    }
    .is_err()
    {
        return CpuCaches::default();
    }

    let mut l1 = 0u64;
    let mut l2 = 0u64;
    let mut l3 = 0u64;
    let mut offset = 0usize;
    while offset + std::mem::size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>() <= len as usize {
        let info = unsafe {
            &*(buf.as_ptr().add(offset).cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>())
        };
        if info.Size == 0 {
            break;
        }
        if info.Relationship == RelationCache {
            let cache = unsafe { &info.Anonymous.Cache };
            let kb = u64::from(cache.CacheSize) / 1024;
            match cache.Level {
                1 => l1 += kb,
                2 => l2 += kb,
                3 => l3 += kb,
                _ => {}
            }
        }
        offset += info.Size as usize;
    }
    CpuCaches {
        l1_kb: l1 as u32,
        l2_kb: l2 as u32,
        l3_kb: l3 as u32,
    }
}

//! Unified hardware telemetry engine.

pub mod acpi;
pub mod cpu_ram;
pub mod disk;
pub mod gpu;
pub mod hwinfo;
pub mod network;

use serde::Serialize;
use sysinfo::{CpuRefreshKind, MemoryRefreshKind, RefreshKind, System};

use crate::status_writer::TraySummary;

use self::cpu_ram::{CpuRamCollector, CpuSnapshot, RamSnapshot};
use self::disk::{DiskCollector, DiskSnapshot};
use self::gpu::{GpuCollector, GpuSnapshot};
use self::network::{NetworkCollector, NetworkSnapshot};

#[derive(Debug, Clone, Default, Serialize)]
pub struct HardwareSnapshot {
    pub cpu: CpuSnapshot,
    pub ram: RamSnapshot,
    pub gpu: GpuSnapshot,
    pub disks: Vec<DiskSnapshot>,
    pub network: NetworkSnapshot,
    pub open_ports_count: usize,
    pub uptime_secs: u64,
}

impl HardwareSnapshot {
    pub fn to_tray_summary(&self) -> TraySummary {
        TraySummary {
            cpu_percent: self.cpu.usage_percent,
            cpu_temp_c: self.cpu.temp_c,
            cpu_power_w: self.cpu.power_w,
            gpu_percent: self.gpu.load_percent,
            gpu_temp_c: self.gpu.temp_c,
            vram_used_gb: self.gpu.vram_used_mb.map(|m| (m / 1024.0) as f32),
            vram_total_gb: self.gpu.vram_total_mb.map(|m| (m / 1024.0) as f32),
            net_down_mbs: self.network.down_mbs,
            net_up_mbs: self.network.up_mbs,
        }
    }
}

pub struct HardwareEngine {
    sys: System,
    cpu_ram: CpuRamCollector,
    gpu: GpuCollector,
    disks: DiskCollector,
    network: NetworkCollector,
}

impl HardwareEngine {
    pub fn new() -> Self {
        let mut sys = System::new_with_specifics(
            RefreshKind::nothing()
                .with_cpu(CpuRefreshKind::everything())
                .with_memory(MemoryRefreshKind::everything()),
        )
        .unwrap_or_else(|_| panic!("sysinfo init failed"));
        sys.refresh_cpu_all();
        sys.refresh_memory();
        let cpu_ram = CpuRamCollector::new(&sys);
        let gpu = GpuCollector::new();
        let disks = DiskCollector::new();
        let network = NetworkCollector::new();
        Self { sys, cpu_ram, gpu, disks, network }
    }

    pub fn sample(&mut self, include_disks: bool, pdh_gpu_load: Option<f32>, open_ports_count: usize) -> HardwareSnapshot {
        self.sys.refresh_cpu_all();
        self.sys.refresh_memory();
        let (cpu, ram) = self.cpu_ram.sample(&self.sys);
        let gpu = self.gpu.sample(pdh_gpu_load);
        let disks = if include_disks { self.disks.sample() } else { Vec::new() };
        let network = self.network.sample();
        HardwareSnapshot {
            cpu,
            ram,
            gpu,
            disks,
            network,
            open_ports_count,
            uptime_secs: System::uptime().unwrap_or(0),
        }
    }
}

//! GPU metrics: NVML for NVIDIA (load, temp, VRAM, clock, power, fan) with DXGI fallback
//! for AMD/Intel adapters.

use nvml_wrapper::enum_wrappers::device::{Clock, TemperatureSensor};
use nvml_wrapper::Nvml;
use serde::Serialize;
use windows::core::Interface;
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter3, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE,
    DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO,
};

#[derive(Debug, Clone, Default, Serialize)]
pub struct GpuSnapshot {
    pub available: bool,
    pub backend: String,
    pub name: String,
    pub load_percent: Option<f32>,
    pub temp_c: Option<f32>,
    pub vram_used_mb: Option<f64>,
    pub vram_total_mb: Option<f64>,
    pub clock_mhz: Option<u32>,
    pub power_w: Option<f32>,
    pub power_limit_w: Option<f32>,
    pub fan_percent: Option<u32>,
}

pub struct GpuCollector {
    nvml: Option<Nvml>,
    dxgi_name: Option<String>,
}

impl GpuCollector {
    pub fn new() -> Self {
        let nvml = Nvml::init().ok();
        let dxgi_name = if nvml.is_none() {
            probe_dxgi_adapter().map(|(name, _, _)| name)
        } else {
            None
        };
        Self { nvml, dxgi_name }
    }

    pub fn sample(&mut self, pdh_gpu_load: Option<f32>) -> GpuSnapshot {
        if let Some(nvml) = &self.nvml {
            if let Ok(dev) = nvml.device_by_index(0) {
                let name = dev.name().unwrap_or_else(|_| "NVIDIA GPU".into());
                let load_percent = dev.utilization_rates().ok().map(|u| u.gpu as f32).or(pdh_gpu_load);
                let temp_c = dev.temperature(TemperatureSensor::Gpu).ok().map(|t| t as f32);
                let (vram_used_mb, vram_total_mb) = match dev.memory_info() {
                    Ok(m) => (
                        Some(m.used as f64 / (1024.0 * 1024.0)),
                        Some(m.total as f64 / (1024.0 * 1024.0)),
                    ),
                    Err(_) => (None, None),
                };
                let clock_mhz = dev.clock_info(Clock::Graphics).ok();
                let power_w = dev.power_usage().ok().map(|mw| mw as f32 / 1000.0);
                let power_limit_w = dev.enforced_power_limit().ok().map(|mw| mw as f32 / 1000.0);
                let fan_percent = dev.fan_speed(0).ok();

                return GpuSnapshot {
                    available: true,
                    backend: "NVML".into(),
                    name,
                    load_percent,
                    temp_c,
                    vram_used_mb,
                    vram_total_mb,
                    clock_mhz,
                    power_w,
                    power_limit_w,
                    fan_percent,
                };
            }
        }

        if let Some((name, used_mb, total_mb)) = probe_dxgi_adapter() {
            return GpuSnapshot {
                available: true,
                backend: "DXGI".into(),
                name,
                load_percent: pdh_gpu_load,
                temp_c: None,
                vram_used_mb: Some(used_mb),
                vram_total_mb: Some(total_mb),
                clock_mhz: None,
                power_w: None,
                power_limit_w: None,
                fan_percent: None,
            };
        }

        if let Some(name) = &self.dxgi_name {
            return GpuSnapshot {
                available: true,
                backend: "DXGI".into(),
                name: name.clone(),
                load_percent: pdh_gpu_load,
                ..Default::default()
            };
        }

        GpuSnapshot::default()
    }
}

fn probe_dxgi_adapter() -> Option<(String, f64, f64)> {
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.ok()?;
    let mut best: Option<(String, f64, f64)> = None;
    for i in 0..8 {
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(i) }) else {
            break;
        };
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
            continue;
        };
        if (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0 {
            continue;
        }
        let end = desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len());
        let name = String::from_utf16_lossy(&desc.Description[..end]).trim().to_string();
        let total_mb = desc.DedicatedVideoMemory as f64 / (1024.0 * 1024.0);
        let used_mb = adapter
            .cast::<IDXGIAdapter3>()
            .ok()
            .and_then(|a3| {
                let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
                unsafe { a3.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info) }
                    .ok()
                    .map(|_| info.CurrentUsage as f64 / (1024.0 * 1024.0))
            })
            .unwrap_or(0.0);

        if best.as_ref().map_or(true, |(_, _, prev_total)| total_mb > *prev_total) {
            best = Some((name, used_mb, total_mb));
        }
    }
    best
}

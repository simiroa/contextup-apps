//! WMI queries for RAM speed (`Win32_PhysicalMemory`) and ACPI thermal zone fallback
//! (`root\WMI` `MSAcpi_ThermalZoneTemperature`).

use serde::Deserialize;
use wmi::{COMLibrary, WMIConnection};

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct PhysicalMemoryRow {
    speed: Option<u32>,
    configured_clock_speed: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ThermalZoneRow {
    current_temperature: Option<u32>,
}

/// Query RAM clock speed (MHz) once at startup. Returns the highest reported stick speed.
pub fn query_ram_speed_mhz() -> Option<u32> {
    let com = COMLibrary::new().ok()?;
    let wmi = WMIConnection::new(com).ok()?;
    let rows: Vec<PhysicalMemoryRow> = wmi
        .raw_query("SELECT Speed, ConfiguredClockSpeed FROM Win32_PhysicalMemory")
        .ok()?;
    rows.into_iter()
        .filter_map(|r| r.configured_clock_speed.filter(|&v| v > 0).or(r.speed.filter(|&v| v > 0)))
        .max()
}

/// Persistent WMI connection to `root\WMI` for low-overhead ACPI thermal zone polling.
pub struct AcpiThermalReader {
    conn: Option<WMIConnection>,
}

impl AcpiThermalReader {
    pub fn new() -> Self {
        let conn = COMLibrary::new()
            .ok()
            .and_then(|com| WMIConnection::with_namespace_path("ROOT\\WMI", com).ok());
        Self { conn }
    }

    pub fn read_temp_c(&self) -> Option<f32> {
        let conn = self.conn.as_ref()?;
        let rows: Vec<ThermalZoneRow> = conn
            .raw_query("SELECT CurrentTemperature FROM MSAcpi_ThermalZoneTemperature")
            .ok()?;
        let mut best: Option<f32> = None;
        for row in rows {
            if let Some(tenths_k) = row.current_temperature {
                let c = (tenths_k as f32 / 10.0) - 273.15;
                // Filter out common invalid/placeholder ACPI values (e.g. 0°C, 27.85°C static)
                if (10.0..=115.0).contains(&c) {
                    best = Some(best.map_or(c, |prev| prev.max(c)));
                }
            }
        }
        best
    }
}

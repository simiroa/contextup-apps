//! HWiNFO64 Shared Memory (`Global\HWiNFO_SENS_SM2`) reader.
//!
//! When the user has HWiNFO64 running with "Shared Memory Support" enabled, this reads
//! CPU Package / Tctl/Tdie temperature (°C) and CPU Package Power (W) with zero drivers.

use windows::core::PCWSTR;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Memory::{
    MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS,
};

use crate::win_util;

const HWINFO_SM_NAME: &str = "Global\\HWiNFO_SENS_SM2";
const HWINFO_SIGNATURE: u32 = 0x5369_5748; // "HWiS"
const SENSOR_TYPE_TEMP: u32 = 1;
const SENSOR_TYPE_POWER: u32 = 5;

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct SharedMemHeader {
    dw_signature: u32,
    dw_version: u32,
    dw_revision: u32,
    poll_time: i64,
    dw_offset_of_sensor_section: u32,
    dw_size_of_sensor_element: u32,
    dw_num_sensor_elements: u32,
    dw_offset_of_reading_section: u32,
    dw_size_of_reading_element: u32,
    dw_num_reading_elements: u32,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct ReadingElement {
    t_reading: u32,
    dw_sensor_index: u32,
    dw_reading_id: u32,
    sz_label_orig: [u8; 128],
    sz_label_user: [u8; 128],
    sz_unit: [u8; 16],
    value: f64,
    value_min: f64,
    value_max: f64,
    value_avg: f64,
}

#[derive(Debug, Clone, Default)]
pub struct HwInfoCpuReading {
    pub temp_c: Option<f32>,
    pub power_w: Option<f32>,
}

fn cstr_lossy(buf: &[u8]) -> String {
    let len = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..len]).trim().to_string()
}

pub fn read_cpu_sensors() -> Option<HwInfoCpuReading> {
    let name_w = win_util::wide(HWINFO_SM_NAME);
    let handle = unsafe { OpenFileMappingW(FILE_MAP_READ.0, false, PCWSTR(name_w.as_ptr())) }.ok()?;

    let view: MEMORY_MAPPED_VIEW_ADDRESS = unsafe { MapViewOfFile(handle, FILE_MAP_READ, 0, 0, 0) };
    if view.Value.is_null() {
        let _ = unsafe { CloseHandle(handle) };
        return None;
    }

    let result = parse_mapped_memory(view.Value.cast::<u8>());

    let _ = unsafe { UnmapViewOfFile(view) };
    let _ = unsafe { CloseHandle(handle) };
    result
}

fn parse_mapped_memory(base: *const u8) -> Option<HwInfoCpuReading> {
    // SAFETY: HWiNFO64 maps at least SharedMemHeader bytes when the mapping exists.
    let header = unsafe { std::ptr::read_unaligned(base.cast::<SharedMemHeader>()) };
    if header.dw_signature != HWINFO_SIGNATURE {
        return None;
    }
    let reading_size = header.dw_size_of_reading_element as usize;
    let reading_count = (header.dw_num_reading_elements as usize).min(4096);
    let reading_offset = header.dw_offset_of_reading_section as usize;
    if reading_size < std::mem::size_of::<ReadingElement>() || reading_count == 0 {
        return None;
    }

    let mut best_temp: Option<(u8, f32)> = None;
    let mut best_power: Option<(u8, f32)> = None;

    for i in 0..reading_count {
        let ptr = unsafe { base.add(reading_offset + i * reading_size) };
        let elem = unsafe { std::ptr::read_unaligned(ptr.cast::<ReadingElement>()) };
        let val = elem.value;
        if !val.is_finite() || val <= 0.0 {
            continue;
        }
        let label = cstr_lossy(&elem.sz_label_orig).to_lowercase();
        let reading_type = elem.t_reading;

        if reading_type == SENSOR_TYPE_TEMP && (5.0..=125.0).contains(&val) {
            let prio = if label.contains("tctl/tdie") || label == "cpu package" {
                3
            } else if label.contains("cpu die") || label.contains("core max") || label.contains("cpu (tdie)") {
                2
            } else if label == "cpu" || label.starts_with("cpu ") {
                1
            } else {
                0
            };
            if prio > 0 && best_temp.map_or(true, |(p, _)| prio > p) {
                best_temp = Some((prio, val as f32));
            }
        } else if reading_type == SENSOR_TYPE_POWER && (1.0..=600.0).contains(&val) {
            let prio = if label == "cpu package power" || label == "cpu package" {
                3
            } else if label.contains("cpu package") && label.contains("power") {
                2
            } else if label.contains("cpu") && label.contains("power") && !label.contains("gpu") {
                1
            } else {
                0
            };
            if prio > 0 && best_power.map_or(true, |(p, _)| prio > p) {
                best_power = Some((prio, val as f32));
            }
        }
    }

    let out = HwInfoCpuReading {
        temp_c: best_temp.map(|(_, v)| v),
        power_w: best_power.map(|(_, v)| v),
    };
    (out.temp_c.is_some() || out.power_w.is_some()).then_some(out)
}

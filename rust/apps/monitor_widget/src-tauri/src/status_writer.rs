//! ContextHub tray & sidebar widget integration via atomic `status.json`.
//!
//! `ContextUp.Host/Services/ProcessAppMonitor.cs` polls `<app_folder>/status.json` every 3 s
//! and projects `dynamic_tray_actions` into both the Hub tray submenu and `SidebarWidgetCard`.

use std::path::PathBuf;

use ctx_app::HubEnv;
use serde::Serialize;

use crate::win_util;

#[derive(Debug, Clone, Default)]
pub struct TraySummary {
    pub cpu_percent: f32,
    pub cpu_temp_c: Option<f32>,
    pub cpu_power_w: Option<f32>,
    pub gpu_percent: Option<f32>,
    pub gpu_temp_c: Option<f32>,
    pub vram_used_gb: Option<f32>,
    pub vram_total_gb: Option<f32>,
    pub net_down_mbs: f64,
    pub net_up_mbs: f64,
}

#[derive(Serialize)]
struct TrayAction {
    label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    command: Option<String>,
    target: &'static str,
}

#[derive(Serialize)]
struct RunningPayload {
    status: &'static str,
    pid: u32,
    dynamic_tray_actions: Vec<TrayAction>,
}

#[derive(Serialize)]
struct StoppedPayload {
    status: &'static str,
}

pub struct StatusWriter {
    path: Option<PathBuf>,
    is_korean: bool,
}

impl StatusWriter {
    pub fn new(env: &HubEnv, hub_mode: bool) -> Self {
        let is_korean = env
            .lang
            .as_deref()
            .map(|l| l.to_lowercase().starts_with("ko"))
            .unwrap_or(true);
        let dir = env
            .app_root
            .clone()
            .or_else(|| hub_mode.then(|| std::env::current_exe().ok()?.parent().map(PathBuf::from)).flatten());
        let path = dir.map(|d| d.join("status.json"));
        Self { path, is_korean }
    }

    pub fn write_running(&self, summary: Option<&TraySummary>) {
        let Some(path) = &self.path else {
            return;
        };
        let mut actions = Vec::new();
        if let Some(s) = summary {
            actions.push(TrayAction {
                label: format_cpu(s),
                command: Some("show".into()),
                target: "script",
            });
            actions.push(TrayAction {
                label: format_gpu(s),
                command: Some("show".into()),
                target: "script",
            });
            actions.push(TrayAction {
                label: format_net(s),
                command: Some("show".into()),
                target: "script",
            });
            actions.push(TrayAction {
                label: "---".into(),
                command: None,
                target: "none",
            });
        }
        actions.push(TrayAction {
            label: if self.is_korean { "열기/숨기기".into() } else { "Show / Hide".into() },
            command: Some("toggle".into()),
            target: "script",
        });
        actions.push(TrayAction {
            label: if self.is_korean { "종료".into() } else { "Quit".into() },
            command: Some("quit".into()),
            target: "script",
        });

        let payload = RunningPayload {
            status: "running",
            pid: std::process::id(),
            dynamic_tray_actions: actions,
        };
        if let Ok(bytes) = serde_json::to_vec(&payload) {
            let _ = win_util::atomic_write(path, &bytes);
        }
    }

    pub fn write_stopped(&self) {
        let Some(path) = &self.path else {
            return;
        };
        let payload = StoppedPayload { status: "stopped" };
        if let Ok(bytes) = serde_json::to_vec(&payload) {
            let _ = win_util::atomic_write(path, &bytes);
        }
    }
}

fn format_cpu(s: &TraySummary) -> String {
    let mut parts = vec![format!("{}%", s.cpu_percent.round() as i32)];
    if let Some(t) = s.cpu_temp_c {
        if t > 0.0 {
            parts.push(format!("{}°C", t.round() as i32));
        }
    }
    if let Some(w) = s.cpu_power_w {
        if w > 0.0 {
            parts.push(format!("{}W", w.round() as i32));
        }
    }
    format!("CPU  {}", parts.join(" · "))
}

fn format_gpu(s: &TraySummary) -> String {
    let mut parts = Vec::new();
    if let Some(load) = s.gpu_percent {
        parts.push(format!("{}%", load.round() as i32));
    }
    if let Some(t) = s.gpu_temp_c {
        if t > 0.0 {
            parts.push(format!("{}°C", t.round() as i32));
        }
    }
    if let (Some(used), Some(total)) = (s.vram_used_gb, s.vram_total_gb) {
        if total > 0.0 {
            parts.push(format!("{used:.1}/{total:.1}GB"));
        }
    }
    if parts.is_empty() {
        "GPU  N/A".into()
    } else {
        format!("GPU  {}", parts.join(" · "))
    }
}

fn format_net(s: &TraySummary) -> String {
    format!("NET  ↓{:.2} ↑{:.2} MB/s", s.net_down_mbs, s.net_up_mbs)
}

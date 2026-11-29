//! The scan as the window receives it.

use std::path::Path;

use serde::Serialize;

use crate::comfyui;
use crate::controller::{Controller, Plan};
use crate::model::{EntryState, EntryView, Message, ServerView};

#[derive(Debug, Clone, Serialize)]
pub struct ServerDto {
    pub key: String,
    pub pid: u32,
    pub port: u16,
    /// Creation time as text: it does not fit a JavaScript number.
    pub created: String,
    pub label: String,
    /// Process name.
    pub name: String,
    pub exe: String,
    pub command: String,
    /// What "Open folder" opens: the working folder, else the program's folder.
    pub folder: String,
    pub url: String,
    pub lan_url: Option<String>,
    pub is_web: bool,
    pub is_page: bool,
    pub probing: bool,
    pub can_pin: bool,
    pub launched: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct EntryDto {
    pub id: String,
    pub name: String,
    pub state: EntryState,
    pub message: Option<Message>,
    pub preset: bool,
    pub customized: bool,
    pub has_log: bool,
    pub expected_port: u16,
    /// Ports its running servers listen on.
    pub ports: Vec<u16>,
    /// Some of its servers were started here.
    pub launched: bool,
    pub url: Option<String>,
    pub lan_url: Option<String>,
    pub web: bool,
    pub folder: String,
    /// Servers not started here: stopping them needs the user's agreement.
    pub outside: Vec<ServerDto>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SnapshotDto {
    pub entries: Vec<EntryDto>,
    pub servers: Vec<ServerDto>,
    pub pages: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum PlanDto {
    Open,
    Start { port: Option<u16> },
    Conflict { port: u16, alternative: Option<u16>, holder: Option<ServerDto>, has_placeholder: bool },
    Unavailable { alternative: Option<u16>, message: Message, has_placeholder: bool },
    Cannot { message: Message },
}

pub fn server(view: &ServerView, lan_ip: Option<&str>, windows_dir: &str) -> ServerDto {
    let process = &view.process;
    let folder = if process.cwd.is_empty() {
        Path::new(&process.exe).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
    } else {
        process.cwd.clone()
    };
    ServerDto {
        key: format!("{}:{}", view.server.pid, view.server.port),
        pid: view.server.pid,
        port: view.server.port,
        created: process.created.to_string(),
        label: view.label(windows_dir),
        name: process.name.clone(),
        exe: process.exe.clone(),
        command: process.command_text(),
        folder,
        url: view.url(),
        lan_url: view.lan_url(lan_ip),
        is_web: view.is_web(),
        is_page: view.is_page(),
        probing: view.probe.is_none(),
        can_pin: !process.cmdline.is_empty(),
        launched: view.launched,
    }
}

fn entry(view: &EntryView, controller: &Controller, windows_dir: &str) -> EntryDto {
    let lan_ip = controller.lan_ip.as_deref();
    let primary = view.primary();
    let mut ports: Vec<u16> = view.servers.iter().map(|s| s.server.port).collect();
    ports.sort_unstable();
    ports.dedup();
    let folder = if view.entry.cwd.is_empty() {
        primary.map(|p| p.process.cwd.clone()).unwrap_or_default()
    } else {
        view.entry.cwd.clone()
    };
    EntryDto {
        id: view.entry.id.clone(),
        name: view.entry.name.clone(),
        state: view.state,
        message: view.message.clone(),
        preset: view.entry.preset == comfyui::PRESET_ID,
        customized: view.entry.customized,
        has_log: controller.log_path(&view.entry.id).is_file(),
        expected_port: view.entry.port,
        ports,
        launched: view.servers.iter().any(|s| s.launched),
        url: primary.map(ServerView::url),
        lan_url: primary.and_then(|p| p.lan_url(lan_ip)),
        web: primary.is_some_and(ServerView::is_web),
        folder,
        outside: view.servers.iter().filter(|s| !s.launched).map(|s| server(s, lan_ip, windows_dir)).collect(),
    }
}

pub fn snapshot(controller: &Controller, windows_dir: &str) -> SnapshotDto {
    let lan_ip = controller.lan_ip.as_deref();
    let state = &controller.snapshot;
    SnapshotDto {
        entries: state.entries.iter().map(|e| entry(e, controller, windows_dir)).collect(),
        servers: state.servers.iter().map(|s| server(s, lan_ip, windows_dir)).collect(),
        pages: state.servers.iter().filter(|s| s.is_page()).count(),
        total: state.servers.len(),
    }
}

pub fn plan(plan: Plan, has_placeholder: bool, lan_ip: Option<&str>, windows_dir: &str) -> PlanDto {
    match plan {
        Plan::Open => PlanDto::Open,
        Plan::Start { port } => PlanDto::Start { port },
        Plan::Conflict { port, alternative, holder } => PlanDto::Conflict {
            port,
            alternative,
            holder: holder.map(|h| server(&h, lan_ip, windows_dir)),
            has_placeholder,
        },
        Plan::Unavailable { alternative, message } => PlanDto::Unavailable { alternative, message, has_placeholder },
        Plan::Cannot { message } => PlanDto::Cannot { message },
    }
}

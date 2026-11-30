# Plan: monitor_widget 2.0.0 in Rust + Tauri (wave 3)

This is a plan, not an approved brief. The owner decides the open questions at the end before any code is written. Report to the owner in Korean.

## Decisions already made

- `monitor_widget` is rewritten in Rust + Tauri + Svelte inside this repo, under `rust/apps/monitor_widget` (owner, 2026-11-30). The C++/Qt6 source is not moved in. Today's app stays as it is (an external zip from `simiroa/Monitor_widget`) until the rewrite replaces it.
- Why: memory safety (the C++ app has a heap corruption that was never solved), 44 MB of Qt DLLs go away, and one toolchain for every native app.
- It follows `agent-docs/native-apps.md`:
  - `ctx_app` for environment, logging and data folder;
  - `rust/web-shell` for the look;
  - the manifest switches from `external_zip_url` to `native_build`, version 2.0.0, and the market folder moves from `external_apps/` to a category (see the open questions).

## What exists today (1.0.1)

From `external_apps/monitor_widget/manifest.json` and `manual.md`:

- **Hardware:**
  - CPU use, cores, clock and caches;
  - GPU load, temperature, VRAM, clock and power (NVML on NVIDIA, DXGI/DXCore elsewhere);
  - RAM used and speed;
  - disk use, read/write and active time per drive;
  - network up/down;
  - open ports with their processes.
- **Processes:** top processes by CPU, RAM, GPU or network, with kill, suspend and resume. Per-process GPU comes from PDH/DXCore, per-process network from an ETW kernel trace.
- **Display:**
  - brightness over DDC/CI;
  - refresh rate;
  - HDR toggle;
  - night mode (gamma ramp);
  - monitor off.
  - On exit it restores only the brightness and refresh rate it changed.
- **Weather:**
  - IP-based location, or chosen by hand;
  - now, hourly and daily;
  - PM10/PM2.5;
  - alerts (cold, heat, yellow dust).
  - The provider and whether it needs a key are unknown; find them in the C++ source.
- **Extras:**
  - a cleanup tool (temp files, shader cache, crash dumps, Windows logs);
  - an internet speed test.
- **Hub integration:**
  - launched with `--hub`;
  - `single_instance: true`;
  - a hub tray menu shows live CPU/GPU/NET every 3 s, with open/hide and quit;
  - a hub sidebar card, 160 px high.
  - How the numbers reach the hub is unknown; find it in the hub repo and the C++ source.
- **Constraints:**
  - It asks for admin (UAC) on every start. Without admin, sensors, per-process GPU/network and refresh rate do not work.
  - A .NET 8 helper `sensor_host.exe` (LibreHardwareMonitor) reads CPU temperature and power. Windows 11's vulnerable-driver blocklist stops its driver, so those values show 0 anyway.
  - Settings are in `HKCU\Software\MonitorWidget`. Logs are in the app folder, which breaks the native-app rule: data must go to `CTX_APP_DATA_DIR`.

## Proposed shape

- **One unelevated app.** Admin-only work goes to an optional elevated helper started on demand, not a UAC prompt on every start (see question 1).
- Crates to try first; check each in a spike:
  - `windows` for PDH, DXGI/DXCore, DisplayConfig (refresh rate, HDR), gamma ramps and `SC_MONITORPOWER`;
  - `nvml-wrapper` for NVIDIA;
  - `ferrisetw` for ETW;
  - the Dxva2 monitor-configuration API through `windows`, or `ddc-winapi`, for DDC/CI;
  - `wmi` for RAM speed.
- **Ports:** reuse `local_servers`' TCP table code instead of writing it again, unless the section is dropped (question 3).
- **Small resident cost:** sample on a timer in Rust, push only changed values to the web view, and stop sampling hidden panels.

## Phases

0. **Inventory spike.**
   - Read the C++ source and the hub code that talks to it.
   - Write down the hub protocol (tray values, open/hide/quit, sidebar card) and the weather API.
   - Find which features truly need admin.
   - Measure the C++ app's CPU and RAM cost as the target to beat.
1. **Core.**
   - Window, tray and hub integration.
   - CPU, GPU, RAM, disk and network totals.
   - Settings moved from the registry into `CTX_APP_DATA_DIR`, with a one-time import of the old values.
2. **Processes:** list and sort; kill, suspend and resume, each only after confirmation.
3. **Display control,** with restore on exit and on crash. Record the changed values in the data folder so the next start can undo them.
4. Weather.
5. Extras that survive question 3.
6. **Release.**
   - Manifest 2.0.0 with `native_build`.
   - Remove `external_apps/monitor_widget`.
   - Release notes for users of the C++ app.

## Open questions for the owner

1. **Admin:** keep per-process network and the other admin-only parts behind an on-demand elevated helper, drop them, or keep a UAC prompt on every start?
2. **CPU temperature and power:** drop the .NET `sensor_host` and LibreHardwareMonitor, which already show 0 on Windows 11 and need .NET 8? Recommended: yes.
3. **Overlaps:** keep the ports section? It overlaps `local_servers`. Keep the cleanup tool and the speed test?
4. **Weather:** keep it? Which provider, and is an API key acceptable?
5. **Category:** move it under `utilities/monitor_widget`, or keep an `external_apps`-style category for resident widgets?
6. **Look:** keep the always-on-top, adjustable-opacity widget style, or follow the regular hub window style?

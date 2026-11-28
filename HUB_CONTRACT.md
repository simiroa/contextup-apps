# Hub ↔ App Contract

This document is the canonical contract between the **ContextUp hub** (the
host launcher, C#, repo `simiroa/Contexthub`, project `src/ContextUp.Host/`)
and the apps in this repository.

It captures **(a) what hub already guarantees**, **(b) what apps may assume**,
and **(c) the planned extension points** that the apps repo declares but hub
may not yet implement. Both sides should treat this file as the source of
truth and link to it from their READMEs.

> Hub-side implementation today lives in `src/ContextUp.Host/Services/`:
> `ProcessRunner.cs`, `ProcessRunner.LaunchPlanning.cs` (launch plan and env),
> `ProcessRunner.PathResolution.cs` (placeholders), `ConfigEnvironmentBuilder.cs`
> (injected env, PATH) and `AppDeploymentService.cs` (generation copy).
> Anything described as "Planned" below is a hub-side TODO.

---

## 1. App launch flow

When the user invokes an app from hub:

1. Hub runs a Python app from a copied **generation**, not from the source
   folder (native `.exe` apps run from their installed folder).
   The generation holds the app folder, the category root files
   (`requirements.txt`, `python_version.txt`, …), the category's `_*`
   directories (e.g. `_engine/`) and the catalog-root `runtime_bootstrap.py`,
   all taken from `Apps_market`. On a normal install that catalog is empty,
   so only the ZIP contents reach the generation (§5).
2. For a Python app, hub checks the category Python environment (creating or
   repairing it when needed) and takes the interpreter from the app's
   deployment snapshot. An entry point ending in `.exe` (or category
   `native`) is started directly instead.
3. For `execution.mode == "gui"`, hub prefers `pythonw.exe` (no console window).
4. Hub spawns the app with `UseShellExecute = false`,
   `CreateNoWindow = (mode != "console")`, stdout/stderr redirected.
5. Hub builds the env-var set described in §2 for the child process.
6. Hub sets the working directory to `manifest.execution.working_directory`
   (resolved relative to the app folder).
7. Hub tracks PID and updates app status (`starting` → `running`).
8. stdout/stderr is buffered and flushed to the hub's per-app log.

If `execution.single_instance` is true and hub already tracks a running
process for the app, hub does not start a second one
(`SystemAppLaunchContract.ShouldLaunchProcess`).

### 1.1 Path placeholders

`execution.entry_point`, `execution.arguments`, `execution.working_directory`
and every `execution.env_vars` value may use these placeholders
(`ProcessRunner.PathResolution.cs`):

| Placeholder   | Resolves to                                                        |
| ------------- | ------------------------------------------------------------------ |
| `${ROOT}`     | Hub root                                                           |
| `${APP_ROOT}` | App folder (the generation copy for Python apps)                   |
| `${BIN}`      | `{ROOT}/Runtimes/bin` (dev fallback: SystemC `bin/Debug` build dir) |

---

## 2. Environment variables

### 2.1 Guaranteed (hub always sets)

| Variable              | Value                                                          |
| --------------------- | -------------------------------------------------------------- |
| `CTX_APP_ID`          | App id                                                         |
| `CTX_APP_ROOT`        | Absolute path to the app folder (the generation copy for Python apps) |
| `CTX_ROOT`            | Hub root                                                       |
| `CTX_SHARED_ROOT`     | `{CTX_ROOT}/Runtimes/Shared/contextup` (the python package). Set when `Runtimes/Shared` exists. `contexthub` is a compatibility alias package that will be removed. |
| `CTX_THEME`           | User theme                                                     |
| `CTX_LANG`            | User language                                                  |
| `CTX_SINGLE_INSTANCE` | `"1"` or `"0"` from `execution.single_instance`                |
| `CTX_OPERATION_ID`    | New GUID (32 hex chars) per launch                             |
| `CTX_LOG_SINK`        | `host-stderr-json-v1` (log protocol name; hub SystemC apps use it) |
| `PYTHONPATH`          | Python apps: **replaced** with `{CTX_ROOT}/Runtimes/Shared;<generation category dir>`. Native apps: `{CTX_ROOT}/Runtimes/Shared` prepended to the hub's own value. |
| `PYTHONNOUSERSITE`    | `"1"` (Python apps only; user site-packages are ignored)       |
| `VIRTUAL_ENV`         | Parent of the interpreter's directory (Python apps only)       |
| `PATH`                | Tool overrides first, then each `{CTX_ROOT}/Externals/*` dir and its `bin/`, then the hub's PATH |

### 2.2 Conditional

| Variable                    | When set                                |
| --------------------------- | --------------------------------------- |
| `PYTHON_PATH`, `FFMPEG_PATH`, `GIT_PATH` | The configured override when it is a valid path; otherwise auto-detected (bundled `Externals`, then system PATH). Not set if nothing is found. |
| `<TOOL>_PATH`               | Each `Config.Paths.ToolOverrides` entry |
| `manifest.execution.env_vars[*]` | Per-app declared env vars, applied last (placeholders resolved) |

### 2.3 Planned (apps may read; hub will inject in a future version)

These names are reserved. Apps may read them now (default to a sensible
fallback) and hub will populate them later without breaking apps.

| Variable             | Purpose                                                   |
| -------------------- | --------------------------------------------------------- |
| `CTX_APP_DATA_DIR`   | Per-app userdata dir (`{CTX_ROOT}/userdata/{app_id}/`)    |
| `CTX_LOG_DIR`        | Per-app log dir (`{CTX_ROOT}/Logs/{app_id}/`)             |
| `CTX_CACHE_DIR`      | Per-app cache dir (`{CTX_ROOT}/cache/{app_id}/`)          |
| `CTX_HUB_VERSION`    | Hub version string                                        |
| `CTX_ENGINE_VERSION` | Engine (shared runtime) version string                    |
| `CTX_DEV_MODE`       | `"1"` if launched from source repo (no hub)               |
| `CTX_RUNTIME_ROOT`   | `{CTX_ROOT}/Runtimes` (the runtime dir parent of Shared)  |

### 2.4 Dev / capture / headless

These exist for development and the GUI-capture tooling. Hub does not set
them in production launches.

| Variable               | Source                       | Used by                                 |
| ---------------------- | ---------------------------- | --------------------------------------- |
| `CTX_CAPTURE_MODE`     | GUI capture launcher         | Apps suppress popups, optimize for screenshot |
| `CTX_HEADLESS`         | Capture / CI                 | Apps run minimal-UI flow                |
| `CTX_DEV_RUNTIME_ROOT` | Dev override (runtime root)  | `runtime_bootstrap` dev fallback        |
| `CTX_SHARED_RUNTIME_ROOT` | Force-inject shared runtime root | `runtime_bootstrap` override        |
| `CTX_STARTUP_TRACE`    | `1` to log startup timings    | Image apps' `main.py` print `[startup] {label} t+{ms}ms` to stderr |

---

## 3. App responsibilities

An app shipped in this repo MUST:

1. **Have a `manifest.json` v1.2+** at the app folder root (see §4).
2. **Have a `manual.md`** (packaging fails without it).
3. **Have an `icon.png`** (preferred) or `icon.ico` at the folder root.
4. **Have the declared `execution.entry_point` file in the app folder**.
   Refactors may move implementation into `_engine` or `shared`, but the
   app-level entry point remains the hub-facing adapter.
5. **Read `CTX_APP_ROOT` for resource paths**, not the script's `__file__`
   parent (capture mode relies on this).
6. **Read `CTX_SHARED_ROOT` (or rely on `PYTHONPATH`)** to import
   `contextup.*` packages (`contexthub.*` still resolves through the alias
   until it is removed). Do not probe filesystem for the shared runtime
   when these are set.
7. **Not write outside `CTX_APP_DATA_DIR`** (when set). Until hub provides
   it, apps may use `%LOCALAPPDATA%/Contexthub/{app_id}/` as a transitional
   fallback.
8. **Respect `CTX_CAPTURE_MODE` / `CTX_HEADLESS`** by suppressing modal
   popups and auto-confirm dialogs when these are set.

An app SHOULD:

- Use `shared/_engine/runtime/splash.py` for a self-painted splash in dev /
  legacy launch (hub will eventually own this).
- Leave "don't start twice" to hub (`execution.single_instance`, §1). Apps
  that hand new targets to an already open window use
  `shared/_engine/runtime/single_instance.py` (`QLocalServer`).
- Use `contextup.utils.external_tools.get_ffmpeg()` etc., which already
  prefer the `*_PATH` env vars hub injects.

---

## 4. Manifest schema

Current `schema_version` shipped by all apps: **`"1.2"`**.

### 4.1 Required fields

`validate_apps.py` fails without: `id`, `name`, `version`,
`runtime.category` (must equal the category folder), `execution.entry_point`
(must exist unless it uses a placeholder) and `execution.mode`
(`gui` | `console` | `background` | `service`), plus `manual.md`.

### 4.2 Fields hub reads

```jsonc
{
  "schema_version": "1.2",
  "id": "auto_lod",
  "name": "Auto LOD",
  "description": "...",
  "author": "...",
  "version": "1.0.1",
  "icon": "icon.png",              // or null
  "runtime": {
    "category": "3d",
    "environment_id": null,
    "python_version": "3.11",
    "required_binaries": [],       // launch fails if a listed tool is missing
    "optional_binaries": []
  },
  "execution": {
    "entry_point": "main.py",      // placeholders allowed (§1.1)
    "arguments": "",
    "mode": "gui",
    "working_directory": "./",
    "single_instance": false,
    "env_vars": {}
  },
  "monitoring": { "on_active": null },   // on_active.tray_actions feed the tray menu
  "triggers": { "...": "..." }
}
```

Other keys found in current manifests (`execution.auto_start`,
`execution.run_as_admin`, the rest of `monitoring`) are kept as extension
data.

### 4.3 Fields only this repo's tooling reads

- `external_zip_url` — read by `package_apps.py`: no ZIP is built and this
  URL becomes the `market.json` `zip_url` (`external_apps/monitor_widget`).
  Must be `https://` and end in `.zip`.
- `ui` (`enabled`, `framework`, `shared_theme`, `template`) — read by the
  GUI capture scripts and `dev-tools/check-gui-theme-contract.py`. Not
  required by hub.

### 4.4 Proposed v2 fields (not in any manifest; hub ignores them)

```jsonc
{
  "compatibility": {
    "engine_min": "1.0.0",      // min shared runtime version
    "engine_max": null,         // null = no upper bound
    "hub_min": "1.0.0",         // min hub version
    "os": ["windows"]           // supported OS list
  },
  "dependencies": {
    "external_binaries": [],    // e.g. ["ffmpeg", "git"]
    "python_packages": [],      // declared imports (informational)
    "models": []                // e.g. ["RealESRGAN-x4plus"]
  },
  "lifecycle": {
    "graceful_shutdown_timeout_ms": 3000
  },
  "permissions": {
    "filesystem": "user-files", // "user-files" | "app-data-only" | "any"
    "network": "none"           // "none" | "local" | "any"
  }
}
```

`schema_version` will bump to `"2.0"` once these are required.

---

## 5. Packaging contract

A normal hub deploys only what the ZIP holds: it snapshots category helpers
from `Apps_market/<category>`, which is empty outside a developer checkout.
So each ZIP is self-contained. `package_apps.py` puts at the ZIP root, beside
`manifest.json`:

- the app folder, a merged category+app `requirements.txt` and, if the app
  has none, the category `python_version.txt`;
- the category `_engine/` when `main.py` uses `"_engine"`;
- `shared/_engine/`, always: besides the apps, seven modules of the hub's own
  `contextup/ui/qt` (export, preview, queue panels) import `shared._engine`;
- `runtime_bootstrap.py`.

`main.py` prefers `<app>/_engine` over `<category>/_engine`; the app folder is
`sys.path[0]`, so the bundled `shared` and `runtime_bootstrap` resolve without
import changes. Files that deflate more than 100x are stored uncompressed
because the hub rejects entries above 250x (`PackageTransferLimits`).

Every Python app sets `execution.self_test: true`. On install and repair the
hub runs the entry point with `CTX_SELF_TEST=1`; `main.py` then imports its
feature module, opens no window and exits 0 through `os._exit(0)`: the hub
pipes only stderr, so a normal exit that flushes buffered stdout fails with
`OSError: [Errno 22]` and exit code 120 (seen with youtube_downloader and
the since-removed doc_convert). A failing import keeps the previous version active.

- The hub still provides the shared runtime (`contextup`) on `PYTHONPATH`.
- Engine API stability matters: a change to `contextup.ui.qt.shell` can
  break shipped apps if engine and apps drift apart. `compatibility.engine_min`
  is the planned guard.
- Releases: each CI run creates a new `assets-<run_number>` release (newest
  5 kept). `zip_url` is `…/releases/latest/download/{id}.zip`, so
  `market.json` always points at the latest bundle. Per-app version tags for
  rollback are not implemented.

---

## 6. Versioning

- **App version** (`manifest.version`): semver. Bump on any behavioral
  change. CI will eventually fail builds where source changed but version
  did not.
- **Engine version** (shared runtime): semver. Owned by hub repo. Apps
  declare `compatibility.engine_min`.
- **Hub version**: semver. Apps may declare `compatibility.hub_min`.
- **Schema version** (`manifest.schema_version`): bumped only when fields
  become required. Adding optional fields does not bump it.

---

## 7. Open questions / hub-side TODOs

Tracked so the hub team can pick these up.

- [ ] Inject `CTX_APP_DATA_DIR`, `CTX_LOG_DIR`, `CTX_CACHE_DIR`, `CTX_HUB_VERSION`, `CTX_ENGINE_VERSION`, `CTX_RUNTIME_ROOT`.
- [ ] Single-instance: focus the running app's main window (hub already skips the second launch).
- [ ] Paint splash at click time (needs a ready signal; none is defined today).
- [ ] Validate `manifest.compatibility` against current engine/hub before launch.
- [ ] Validate `manifest.dependencies.external_binaries` (warn + prompt to install).
- [ ] Developer mode: a generation lacks the catalog-root `shared/`, so apps staged as source
      fail to import `shared._engine`. Copy it like `runtime_bootstrap.py`, or stage packages
      with `dev-tools/stage_hub_catalog.py`.
- [ ] `contextup/ui/qt` (`export_foldout_panel.py`, `export_panel_base.py`, `export_run_panel.py`,
      `preview_list_panel.py`, `queue_manager_panel.py`, `video_preview_card.py`) imports this
      repo's `shared._engine.components`. Move `icon_button`/`icon_utils` into `contextup`.
- [ ] Self-test (`PythonEnvironmentService.SelfTest.cs`) pipes stderr only; give stdout a
      pipe or NUL too, so an app that prints while importing does not fail with exit 120.
- [ ] Model preload looks for `_engine/setup/download_models.py` beside the app (category
      folder); a ZIP install has it at `<app>/_engine/setup/`.
- [ ] Missing-tool warnings read `Apps_market/<category>/external_libraries.txt`, which a
      normal install does not have; only `runtime.required_binaries` reaches users.
- [ ] Per-app version release tags in addition to the per-run `assets-*` releases.
- [ ] Optional: pre-warmed Python interpreter pool with PySide6 + `contextup` preloaded.

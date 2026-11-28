"""ComfyUI as a pinned entry, built from the ComfyUI path the hub already knows."""
from __future__ import annotations

import json
import os
from dataclasses import dataclass, field
from pathlib import Path

from .entries import PORT_PLACEHOLDER, Entry

PRESET_ID = "comfyui"
DEFAULT_PORT = 8190
GPU_FLAGS = {
    "windows_standalone": "--windows-standalone-build",
    "sage_attention": "--use-sage-attention",
    "fp16_fast_accumulation": "--fast",
    "low_vram": "--lowvram",
    "cpu_only": "--cpu",
}
DEFAULT_GPU_OPTIONS = {"windows_standalone": True}
# Folders that may hold the Python environment for a ComfyUI checkout: venv and uv
# (.venv) keep python.exe under Scripts, conda keeps it at the environment root.
ENV_FOLDERS = ("venv", ".venv", "env", ".conda", "conda_env")


@dataclass
class ComfySetup:
    configured_path: str = ""
    source: str = ""
    comfy_dir: Path | None = None
    python: Path | None = None
    launcher: Path | None = None
    gpu_options: dict = field(default_factory=dict)
    problem: str = ""

    @property
    def ok(self) -> bool:
        return not self.problem


def _read_json(path: Path) -> dict:
    try:
        return json.loads(path.read_text(encoding="utf-8-sig"))
    except (OSError, ValueError):
        return {}


def _hub_root() -> Path | None:
    root = os.environ.get("CTX_ROOT")
    if root and Path(root).is_dir():
        return Path(root)
    try:
        from core.paths import ROOT_DIR  # shared runtime
        return Path(ROOT_DIR)
    except Exception:
        return None


def configured_path(hub_root: Path | None = None) -> tuple[str, str, dict]:
    """Return (path, where it came from, settings) using the hub's own order: the path the
    hub exports, then the ComfyUI key in user settings, then the hub config override."""
    hub_root = hub_root if hub_root is not None else _hub_root()
    settings = _read_json(hub_root / "userdata" / "settings.json") if hub_root else {}
    env_path = os.environ.get("COMFYUI_PATH", "").strip()
    if env_path:
        return env_path, "hub (COMFYUI_PATH)", settings
    if str(settings.get("COMFYUI_PATH") or "").strip():
        return str(settings["COMFYUI_PATH"]).strip(), "settings.json", settings
    if hub_root:
        config = _read_json(hub_root / "config.json")
        override = ((config.get("paths") or {}).get("tool_overrides") or {}).get("comfyui")
        if isinstance(override, dict):
            override = override.get("path") or override.get("value")
        if isinstance(override, str) and override.strip():
            return override.strip(), "config.json", settings
    return "", "", settings


def find_python(comfy_dir: Path) -> Path | None:
    portable = comfy_dir.parent / "python_embeded" / "python.exe"
    if portable.is_file():
        return portable
    for folder in ENV_FOLDERS:
        for candidate in (comfy_dir / folder / "Scripts" / "python.exe", comfy_dir / folder / "python.exe"):
            if candidate.is_file():
                return candidate
    return None


def resolve(hub_root: Path | None = None) -> ComfySetup:
    raw, source, settings = configured_path(hub_root)
    setup = ComfySetup(configured_path=raw, source=source)
    gpu = settings.get("COMFYUI_GPU_OPTIONS")
    setup.gpu_options = gpu if isinstance(gpu, dict) else dict(DEFAULT_GPU_OPTIONS)
    if not raw:
        setup.problem = "No ComfyUI path is set. Set it in ContextUp settings, or edit this entry."
        return setup
    path = Path(os.path.expandvars(raw))
    if path.is_file():
        # Like the old dashboard: a .bat runs only when the hub's COMFYUI_USE_LAUNCHER is
        # on. Otherwise its folder is used and ComfyUI is started with the GPU options.
        if path.suffix.lower() in (".bat", ".cmd") and settings.get("COMFYUI_USE_LAUNCHER"):
            setup.launcher = path
        base = path.parent
    elif path.is_dir():
        base = path
    else:
        setup.problem = f"ComfyUI path not found: {raw}"
        return setup
    for candidate in (base, base / "ComfyUI"):
        if (candidate / "main.py").is_file():
            setup.comfy_dir = candidate
            break
    if setup.comfy_dir is None:
        setup.problem = f"main.py was not found in {base} or {base / 'ComfyUI'}."
        return setup
    setup.python = find_python(setup.comfy_dir)
    if setup.python is None and setup.launcher is None:
        setup.problem = ("No Python environment found next to ComfyUI (python_embeded, venv, .venv, "
                         "or conda). Edit this entry to set the Python command.")
    return setup


def gpu_flags(options: dict) -> list[str]:
    return [flag for key, flag in GPU_FLAGS.items() if options.get(key)]


def build_entry(setup: ComfySetup, entry_id: str = PRESET_ID) -> Entry:
    entry = Entry(id=entry_id, name="ComfyUI", port=DEFAULT_PORT, preset=PRESET_ID)
    if setup.comfy_dir is None:
        return entry
    comfy_dir = setup.comfy_dir
    # Recognise ComfyUI however it was started (this app, its .bat launcher, or a
    # terminal): python running main.py from this install. The portable build runs from
    # the folder above ComfyUI with a relative path, so only it widens the match to that
    # folder; for other installs the parent may hold unrelated tools.
    portable = (comfy_dir.parent / "python_embeded" / "python.exe").is_file()
    entry.match = ["main.py", str(comfy_dir.parent if portable else comfy_dir)]
    if setup.launcher is not None:
        entry.command = f'"{setup.launcher}"'
        entry.cwd = str(setup.launcher.parent)
        # The .bat chooses its own port; the real one is found from the process tree.
        entry.port = 0
        return entry
    if setup.python is None:
        entry.cwd = str(comfy_dir)
        return entry
    parts = [f'"{setup.python}"', "-s", f'"{comfy_dir / "main.py"}"',
             "--listen", "127.0.0.1", "--port", PORT_PLACEHOLDER]
    parts += gpu_flags(setup.gpu_options)
    entry.command = " ".join(parts)
    entry.cwd = str(comfy_dir)
    return entry


def refresh_preset(entry: Entry, hub_root: Path | None = None) -> tuple[Entry, str]:
    """Rebuild an uncustomised preset from the current hub settings. Returns the entry
    and a problem message ("" when ComfyUI can start)."""
    setup = resolve(hub_root)
    if entry.customized:
        return entry, ""
    fresh = build_entry(setup, entry.id)
    fresh.name = entry.name or fresh.name
    return fresh, setup.problem


def is_comfy_title(title: str) -> bool:
    return title.strip().casefold() == "comfyui"

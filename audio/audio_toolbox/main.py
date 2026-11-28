import os
import sys
from pathlib import Path


APP_ROOT = Path(__file__).resolve().parent
# A market ZIP carries the category _engine inside the app folder; the source tree keeps it beside the app.
ENGINE_ROOT = APP_ROOT / "_engine" if (APP_ROOT / "_engine").is_dir() else APP_ROOT.parent / "_engine"
REPO_ROOT = APP_ROOT.parents[1]

if str(REPO_ROOT) not in sys.path:
    sys.path.insert(0, str(REPO_ROOT))

from runtime_bootstrap import resolve_shared_runtime

SHARED_ROOT, SHARED_PACKAGE_ROOT = resolve_shared_runtime(APP_ROOT)
for entry in (ENGINE_ROOT, SHARED_ROOT, SHARED_PACKAGE_ROOT):
    if entry.exists():
        sys.path.insert(0, str(entry))

if not os.environ.get("CTX_APP_ROOT"):
    os.environ["CTX_APP_ROOT"] = str(APP_ROOT)


def _capture_mode() -> bool:
    return os.environ.get("CTX_CAPTURE_MODE") == "1" or os.environ.get("CTX_HEADLESS") == "1"


def _pick_targets() -> list[Path]:
    return [Path(arg) for arg in sys.argv[1:] if arg and Path(arg).exists()]


def _load_locales() -> None:
    try:
        from utils.i18n import load_extra_strings

        loc_file = ENGINE_ROOT / "locales.json"
        if loc_file.exists():
            load_extra_strings(loc_file)
    except Exception:
        pass


def main() -> int:
    _load_locales()
    targets = _pick_targets()
    if not targets and _capture_mode():
        targets = [ENGINE_ROOT / "manuals" / "headless_inputs" / "sample.wav"]

    from features.audio.audio_toolbox_qt_app import start_app

    return start_app(targets, APP_ROOT)


if __name__ == "__main__":
    # Hub install check (execution.self_test): import everything, open no window, exit 0.
    if os.environ.get("CTX_SELF_TEST") == "1":
        import importlib

        importlib.import_module("features.audio.audio_toolbox_qt_app")
        # os._exit: the hub gives the self-test no stdout, so a normal exit can fail flushing it (exit 120).
        try:
            sys.stdout.flush()
        except (OSError, ValueError, AttributeError):
            pass
        os._exit(0)
    raise SystemExit(main())

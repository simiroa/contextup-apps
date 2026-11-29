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
        path_str = str(entry)
        if path_str not in sys.path:
            sys.path.insert(0, path_str)

# Only importable once the shared runtime is on sys.path (a direct launch has no PYTHONPATH).
from contexthub.utils.startup_errors import format_startup_error  # noqa: E402

if not os.environ.get("CTX_APP_ROOT"):
    os.environ["CTX_APP_ROOT"] = str(APP_ROOT)


def _pick_targets() -> list[str]:
    return [arg for arg in sys.argv[1:] if arg and Path(arg).exists()]


def _load_locales() -> None:
    try:
        loc_file = ENGINE_ROOT / "locales.json"
        if loc_file.exists():
            from utils.i18n import load_extra_strings

            load_extra_strings(loc_file)
    except Exception:
        pass


def _show_dependency_error(message: str) -> None:
    print(message, file=sys.stderr)


def _run_qt(targets: list[str]) -> int:
    try:
        from features.mesh.auto_lod_qt_app import start_app
    except ImportError as exc:
        _show_dependency_error(format_startup_error(exc))
        return 1
    return start_app(APP_ROOT, targets)


def main() -> int:
    _load_locales()
    return _run_qt(_pick_targets())


if __name__ == "__main__":
    # Hub install check (execution.self_test): import everything, open no window, exit 0.
    if os.environ.get("CTX_SELF_TEST") == "1":
        import importlib

        importlib.import_module("features.mesh.auto_lod_qt_app")
        # os._exit: the hub gives the self-test no stdout, so a normal exit can fail flushing it (exit 120).
        try:
            sys.stdout.flush()
        except (OSError, ValueError, AttributeError):
            pass
        os._exit(0)
    raise SystemExit(main())

import os
import sys
import time
from pathlib import Path

_T0 = time.perf_counter()


def _log_startup(label: str) -> None:
    if os.environ.get("CTX_STARTUP_TRACE"):
        print(f"[startup] {label} t+{(time.perf_counter() - _T0) * 1000:.0f}ms", file=sys.stderr)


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


def _show_confirm(targets: list[Path]) -> bool:
    from contexthub.ui.qt.confirm_dialog import ConfirmRequest, run_confirm_dialog

    request = ConfirmRequest(
        app_root=APP_ROOT,
        title="Split EXR",
        subtitle="Confirm the selected EXR files, then continue in a console progress flow.",
        item_count=len(targets),
        item_label="files",
        output_rule="Creates a <name>_split folder and writes PNG layers by default.",
        confirm_label="Split",
    )
    return run_confirm_dialog(request) is not None


def main() -> int:
    _log_startup("entering main")
    targets = _pick_targets()
    if not targets and not _capture_mode():
        return 0
    if not _show_confirm(targets):
        return 0
    if _capture_mode():
        return 0

    from features.image.split_exr_console import run_split_exr_console

    return run_split_exr_console(targets, output_format="png")


if __name__ == "__main__":
    # Hub install check (execution.self_test): import everything, open no window, exit 0.
    if os.environ.get("CTX_SELF_TEST") == "1":
        import importlib

        importlib.import_module("features.image.split_exr_console")
        # os._exit: the hub gives the self-test no stdout, so a normal exit can fail flushing it (exit 120).
        try:
            sys.stdout.flush()
        except (OSError, ValueError, AttributeError):
            pass
        os._exit(0)
    raise SystemExit(main())

from __future__ import annotations

import os
import sys
from pathlib import Path

APP_ROOT = Path(__file__).resolve().parent
REPO_ROOT = APP_ROOT.parents[1]
for path in (APP_ROOT, REPO_ROOT):
    if str(path) not in sys.path:
        sys.path.insert(0, str(path))

from runtime_bootstrap import resolve_shared_runtime

SHARED_ROOT, SHARED_PACKAGE_ROOT = resolve_shared_runtime(APP_ROOT)
for path in (SHARED_ROOT, SHARED_PACKAGE_ROOT):
    if path.exists() and str(path) not in sys.path:
        sys.path.insert(0, str(path))


def _data_paths() -> tuple[Path, Path, Path | None]:
    """Pinned entries live in the hub's userdata folder, logs in its logs folder."""
    try:
        from core.paths import LOGS_DIR, ROOT_DIR, USERDATA_DIR
        return USERDATA_DIR / "local_servers.json", LOGS_DIR / "local_servers", ROOT_DIR
    except Exception:
        base = Path(os.environ.get("LOCALAPPDATA") or Path.home()) / "ContextUp" / "local_servers"
        return base / "local_servers.json", base / "logs", None


def _report_startup_error(exc: Exception) -> None:
    """The hub starts GUI apps with pythonw, where stderr goes nowhere: show a dialog too."""
    try:
        from contextup.utils.startup_errors import format_startup_error
    except ImportError:
        try:
            from contexthub.utils.startup_errors import format_startup_error
        except ImportError:
            def format_startup_error(error):  # type: ignore[misc]
                return f"Local Servers could not start: {error}"
    message = format_startup_error(exc)
    print(message, file=sys.stderr)
    try:
        from PySide6.QtWidgets import QApplication, QMessageBox
        app = QApplication.instance() or QApplication([])
        QMessageBox.critical(None, "Local Servers", message)
    except Exception:
        pass


def main() -> int:
    try:
        from localsrv.window import run
    except ImportError as exc:
        _report_startup_error(exc)
        return 1
    store_path, log_dir, hub_root = _data_paths()
    return run(APP_ROOT, store_path, log_dir, hub_root)


if __name__ == "__main__":
    # Hub install check (execution.self_test): import everything, open no window, exit 0.
    if os.environ.get("CTX_SELF_TEST") == "1":
        import importlib

        importlib.import_module("localsrv.window")
        # os._exit: the hub gives the self-test no stdout, so a normal exit can fail flushing it (exit 120).
        try:
            sys.stdout.flush()
        except (OSError, ValueError, AttributeError):
            pass
        os._exit(0)
    sys.exit(main())

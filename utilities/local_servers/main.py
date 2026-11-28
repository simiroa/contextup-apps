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


def main() -> int:
    try:
        from localsrv.window import run
    except ImportError as exc:
        try:
            from contextup.utils.startup_errors import format_startup_error
        except ImportError:
            from contexthub.utils.startup_errors import format_startup_error
        print(format_startup_error(exc), file=sys.stderr)
        return 1
    store_path, log_dir, hub_root = _data_paths()
    return run(APP_ROOT, store_path, log_dir, hub_root)


if __name__ == "__main__":
    sys.exit(main())

from __future__ import annotations

import os
from pathlib import Path


# Hub checkouts looked for next to this repo, newest name first: the hub repository is
# `contextup` now; `Contexthub` is the older checkout name and is kept as a fallback.
HUB_CHECKOUT_NAMES = ("contextup", "Contexthub")


def _hub_checkouts(app_root: Path) -> list[Path]:
    repo_root = app_root.parents[1]
    bases = (repo_root.parent, app_root.parent.parent)
    return [base / name for name in HUB_CHECKOUT_NAMES for base in bases]


def _candidate_shared_roots(app_root: Path) -> list[Path | None]:
    repo_root = app_root.parents[1]
    env_shared_runtime_root = os.environ.get("CTX_SHARED_RUNTIME_ROOT")
    env_shared_root = os.environ.get("CTX_SHARED_ROOT")
    return [
        Path(env_shared_runtime_root) if env_shared_runtime_root else None,
        Path(env_shared_root).parent if env_shared_root else None,
        *(hub / "Runtimes" / "Shared" for hub in _hub_checkouts(app_root)),
        app_root / "Runtimes" / "Shared",
        repo_root / "dev-tools" / "runtime" / "Shared",
    ]


def _candidate_runtime_roots(app_root: Path) -> list[Path | None]:
    repo_root = app_root.parents[1]
    env_runtime_root = os.environ.get("CTX_RUNTIME_ROOT")
    env_dev_runtime_root = os.environ.get("CTX_DEV_RUNTIME_ROOT")
    return [
        Path(env_runtime_root) if env_runtime_root else None,
        Path(env_dev_runtime_root) if env_dev_runtime_root else None,
        *(hub / "Runtimes" for hub in _hub_checkouts(app_root)),
        repo_root / "dev-tools" / "runtime",
    ]


def resolve_shared_runtime(app_root: str | Path) -> tuple[Path, Path]:
    """Resolve the shared runtime root for an app launch.

    Resolution order (see HUB_CONTRACT.md §2 for the variable contract):

    1. **Hub fast path** — when the host launches us (or runs the install
       self-test), it sets `CTX_SHARED_ROOT` to the `contextup` python package
       (`contexthub` on hubs before 2.0). Its parent is the `Shared` runtime
       root. Zero filesystem probing.
    2. **Session cache** — `CTX_RESOLVED_SHARED_ROOT` exported by a prior call
       within the same shell session (multi-app dev workflow).
    3. **Dev override** — `CTX_SHARED_RUNTIME_ROOT` / `CTX_DEV_RUNTIME_ROOT`
       for capture or local-mirror tooling.
    4. **Fallback probing** — well-known repo-relative paths. Dev-only.
    """
    app_root = Path(app_root).resolve()
    os.environ.setdefault("CTX_APP_ROOT", str(app_root))

    # (1) Hub fast path. CTX_SHARED_ROOT points at the shared package itself;
    # the runtime "Shared" dir is its parent.
    hub_shared = os.environ.get("CTX_SHARED_ROOT")
    if hub_shared:
        try:
            pkg_root = Path(hub_shared)
            shared_root = pkg_root.parent
            if pkg_root.exists():
                # Surface CTX_RUNTIME_ROOT for downstream code, even though
                # the hub doesn't set it directly today.
                os.environ.setdefault("CTX_RUNTIME_ROOT", str(shared_root.parent))
                os.environ.setdefault("CTX_RESOLVED_SHARED_ROOT", str(shared_root))
                return shared_root, pkg_root
        except Exception:
            pass

    # (2) Session cache from an earlier dev launch.
    cached_runtime = os.environ.get("CTX_RESOLVED_RUNTIME_ROOT")
    cached_shared = os.environ.get("CTX_RESOLVED_SHARED_ROOT")
    if cached_runtime and cached_shared:
        try:
            shared_root = Path(cached_shared)
            if shared_root.exists():
                return shared_root, _package_root(shared_root)
        except Exception:
            pass

    # (3) + (4) Dev fallbacks.
    runtime_root: Path | None = None
    for candidate in _candidate_runtime_roots(app_root):
        if candidate is not None and candidate.exists():
            runtime_root = candidate.resolve()
            break

    if runtime_root is None:
        runtime_root = app_root.parents[1] / "dev-tools" / "runtime"

    shared_root: Path | None = None
    for candidate in _candidate_shared_roots(app_root):
        if candidate is not None and candidate.exists():
            shared_root = candidate.resolve()
            break

    if shared_root is None:
        shared_root = runtime_root / "Shared"

    # Flag this as dev mode so app code can opt into dev-only behaviour
    # (splash, single-instance via lock files, capture mode, etc.).
    os.environ.setdefault("CTX_DEV_MODE", "1")

    # Export for subsequent child app launches in the same shell/session.
    os.environ.setdefault("CTX_RESOLVED_RUNTIME_ROOT", str(runtime_root))
    os.environ.setdefault("CTX_RESOLVED_SHARED_ROOT", str(shared_root))

    return shared_root, _package_root(shared_root)


def _package_root(shared_root: Path) -> Path:
    # Hubs from 2.0 ship `contextup` (plus a `contexthub` alias); older hubs only `contexthub`.
    current = shared_root / "contextup"
    return current if current.is_dir() else shared_root / "contexthub"

"""Start a pinned entry, follow the processes it spawns, and stop them together."""
from __future__ import annotations

import os
import subprocess
import sys
import time
from dataclasses import dataclass, field
from pathlib import Path

import psutil

from .entries import Entry

CREATE_NO_WINDOW = 0x08000000
CREATE_NEW_PROCESS_GROUP = 0x00000200
# A server that dies this soon without ever listening is reported as "failed to start".
EARLY_EXIT_SECONDS = 20.0
# Our own environment variables that must not leak into the server we start: the hub
# runs this app inside its own Python environment, and another Python inheriting
# PYTHONPATH or VIRTUAL_ENV from it imports the wrong packages.
_STRIP_ENV = ("PYTHONPATH", "PYTHONHOME", "PYTHONNOUSERSITE", "PYTHONEXECUTABLE",
              "VIRTUAL_ENV", "VIRTUAL_ENV_PROMPT", "__PYVENV_LAUNCHER__", "QT_QPA_PLATFORM",
              "QT_PLUGIN_PATH", "QML2_IMPORT_PATH")


@dataclass
class Launch:
    entry_id: str
    popen: subprocess.Popen
    log_path: Path
    started_at: float
    port: int | None
    known_pids: set[int] = field(default_factory=set)
    seen_listening: bool = False

    @property
    def pid(self) -> int:
        return self.popen.pid

    def exit_code(self) -> int | None:
        return self.popen.poll()

    def refresh_tree(self) -> set[int]:
        """Remember every descendant while it is alive, so a launcher script that exits
        after starting the real server does not lose track of it."""
        alive = set()
        for pid in list(self.known_pids) + [self.pid]:
            try:
                proc = psutil.Process(pid)
                alive.add(pid)
                alive.update(child.pid for child in proc.children(recursive=True))
            except (psutil.NoSuchProcess, psutil.AccessDenied, OSError):
                continue
        self.known_pids = alive
        return alive

    def is_gone(self) -> bool:
        """The process and everything it started have exited."""
        return self.exit_code() is not None and not (self.known_pids - {self.pid})

    def failed_to_start(self) -> bool:
        return self.is_gone() and not self.seen_listening

    def still_starting(self) -> bool:
        return not self.seen_listening and not self.is_gone() and time.time() - self.started_at < EARLY_EXIT_SECONDS


def clean_environment() -> dict[str, str]:
    env = {k: v for k, v in os.environ.items() if k.upper() not in _STRIP_ENV and not k.upper().startswith("CTX_")}
    if sys.prefix != sys.base_prefix:
        # Running inside a venv: drop its Scripts folder from PATH so `python` in the
        # server's command means the user's Python, not ours.
        venv = os.path.normcase(os.path.abspath(sys.prefix))
        kept = []
        for part in env.get("PATH", "").split(os.pathsep):
            norm = os.path.normcase(os.path.abspath(part)) if part else ""
            if norm and (norm == venv or norm.startswith(venv + os.sep)):
                continue
            kept.append(part)
        env["PATH"] = os.pathsep.join(kept)
    env["PYTHONUNBUFFERED"] = "1"
    return env


def build_argv(command: str) -> str | list[str]:
    """Windows passes a command string to CreateProcess unchanged, so quoting stays the
    user's. Batch files need cmd.exe."""
    stripped = command.strip()
    first = stripped[1:].split('"', 1)[0] if stripped.startswith('"') else stripped.split(" ", 1)[0]
    if first.lower().endswith((".bat", ".cmd")):
        return f'cmd.exe /d /c "{stripped}"'
    return stripped


def start(entry: Entry, port: int | None, log_dir: Path) -> Launch:
    if not entry.can_start:
        raise ValueError("This entry has no start command.")
    cwd = entry.cwd or None
    if cwd and not Path(cwd).is_dir():
        raise FileNotFoundError(f"Working folder not found: {cwd}")
    log_dir.mkdir(parents=True, exist_ok=True)
    log_path = log_dir / f"{entry.id}.log"
    command = entry.command_for(port)
    log = open(log_path, "a", encoding="utf-8", errors="replace")
    try:
        log.write(f"\n===== {time.strftime('%Y-%m-%d %H:%M:%S')} start: {command}\n")
        log.flush()
        popen = subprocess.Popen(
            build_argv(command),
            cwd=cwd,
            env=clean_environment(),
            stdin=subprocess.DEVNULL,
            stdout=log,
            stderr=subprocess.STDOUT,
            creationflags=CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP,
        )
    finally:
        log.close()
    return Launch(entry_id=entry.id, popen=popen, log_path=log_path, started_at=time.time(), port=port,
                  known_pids={popen.pid})


def stop_tree(pids: set[int], timeout: float = 5.0) -> list[int]:
    """Stop the given processes and all their children. Returns pids still alive."""
    procs: dict[int, psutil.Process] = {}
    for pid in pids:
        try:
            proc = psutil.Process(pid)
            procs[pid] = proc
            for child in proc.children(recursive=True):
                procs[child.pid] = child
        except (psutil.NoSuchProcess, psutil.AccessDenied, OSError):
            continue
    # Children first, so a parent cannot respawn one we already stopped.
    ordered = sorted(procs.values(), key=lambda p: p.pid not in pids)
    for proc in ordered:
        try:
            proc.terminate()
        except (psutil.NoSuchProcess, psutil.AccessDenied, OSError):
            pass
    _, alive = psutil.wait_procs(list(procs.values()), timeout=timeout)
    for proc in alive:
        try:
            proc.kill()
        except (psutil.NoSuchProcess, psutil.AccessDenied, OSError):
            pass
    _, alive = psutil.wait_procs(alive, timeout=2.0)
    return [p.pid for p in alive]


def stop_one(pid: int, create_time: float, timeout: float = 5.0) -> bool:
    """Stop exactly this process (a server this app did not start). The create_time check
    keeps a reused pid from killing an unrelated process."""
    try:
        proc = psutil.Process(pid)
        if proc.create_time() != create_time:
            return False
        proc.terminate()
        try:
            proc.wait(timeout)
        except psutil.TimeoutExpired:
            proc.kill()
            proc.wait(2.0)
        return True
    except psutil.NoSuchProcess:
        return True
    except (psutil.AccessDenied, psutil.TimeoutExpired, OSError):
        return False


def tail(path: Path, lines: int = 40, max_bytes: int = 64 * 1024) -> str:
    try:
        with open(path, "rb") as handle:
            handle.seek(0, os.SEEK_END)
            size = handle.tell()
            handle.seek(max(0, size - max_bytes))
            data = handle.read().decode("utf-8", errors="replace")
    except OSError:
        return ""
    return "\n".join(data.splitlines()[-lines:])

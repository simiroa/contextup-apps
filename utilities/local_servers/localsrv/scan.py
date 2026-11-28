"""Listening TCP sockets and the processes that own them."""
from __future__ import annotations

import functools
import os
import socket
import time
from dataclasses import dataclass, field

import psutil


@dataclass(frozen=True)
class Listener:
    port: int
    address: str
    family: int
    pid: int


@dataclass
class ProcInfo:
    pid: int
    create_time: float = 0.0
    name: str = ""
    exe: str = ""
    cwd: str = ""
    cmdline: list[str] = field(default_factory=list)
    readable: bool = True
    _haystack: str | None = field(default=None, repr=False, compare=False)

    @property
    def folder_name(self) -> str:
        return os.path.basename(os.path.normpath(self.cwd)) if self.cwd else ""

    @property
    def command_text(self) -> str:
        return " ".join(self.cmdline)

    def haystack(self) -> str:
        """Lower-cased text that pinned-entry match tokens are searched in. Folder and exe
        are added both as reported and resolved, so a token written either way matches."""
        if self._haystack is None:
            parts = [self.cwd, canonical_path(self.cwd), self.exe, canonical_path(self.exe), self.command_text]
            parts += self._resolved_relative_args()
            self._haystack = normalize_text(" ".join(p for p in parts if p))
        return self._haystack

    def _resolved_relative_args(self) -> list[str]:
        """Relative paths in the command line, resolved against the working folder:
        `python ComfyUI\\main.py` run from the install root also mentions the full path.
        (A Windows venv's python.exe re-launches the base interpreter, so the exe path
        alone does not point into the project.)"""
        if not self.cwd:
            return []
        resolved = []
        for arg in self.cmdline[1:]:
            if not arg or arg.startswith("-") or os.path.isabs(arg) or not ("\\" in arg or "/" in arg or "." in arg):
                continue
            candidate = os.path.join(self.cwd, arg)
            try:
                if os.path.exists(candidate):
                    resolved.append(canonical_path(candidate))
            except (OSError, ValueError):
                continue
        return resolved


def normalize_text(text: str) -> str:
    return text.replace("/", "\\").casefold()


@functools.lru_cache(maxsize=512)
def canonical_path(path: str) -> str:
    """The same folder written the same way: 8.3 short names (HG_MAI~1), junctions and
    letter case all resolve to one long path. Text that is not an existing path is only
    normalised."""
    if not path:
        return ""
    try:
        if os.path.isabs(path) and os.path.exists(path):
            path = os.path.realpath(path)
    except (OSError, ValueError):
        pass
    return normalize_text(os.path.normpath(path)).rstrip("\\")


@dataclass
class Server:
    """One process listening on one port, possibly on several addresses."""
    port: int
    pid: int
    addresses: tuple[str, ...]
    families: tuple[int, ...]

    @property
    def key(self) -> tuple[int, int]:
        return (self.pid, self.port)


def scan_listeners() -> list[Listener]:
    found: dict[tuple[int, str, int], Listener] = {}
    for conn in psutil.net_connections(kind="tcp"):
        if conn.status != psutil.CONN_LISTEN or not conn.laddr:
            continue
        pid = conn.pid or 0
        key = (conn.laddr.port, conn.laddr.ip, pid)
        found[key] = Listener(conn.laddr.port, conn.laddr.ip, int(conn.family), pid)
    return sorted(found.values(), key=lambda item: (item.port, item.address))


def group_servers(listeners: list[Listener]) -> list[Server]:
    grouped: dict[tuple[int, int], list[Listener]] = {}
    for item in listeners:
        grouped.setdefault((item.pid, item.port), []).append(item)
    servers = []
    for (pid, port), items in grouped.items():
        servers.append(Server(
            port=port,
            pid=pid,
            addresses=tuple(sorted({i.address for i in items})),
            families=tuple(sorted({i.family for i in items})),
        ))
    return sorted(servers, key=lambda s: (s.port, s.pid))


class ProcessCache:
    """Process details keyed by pid and checked against create_time, so a reused pid
    never shows the details of the process that had it before.

    Opening a process costs about 10 ms on Windows, so a cached entry is re-checked only
    every RECHECK_SECONDS while its pid stays alive. Stopping a process always checks
    create_time again (launcher.stop_one), so a stale entry can only mislabel, not kill."""

    RECHECK_SECONDS = 15.0

    def __init__(self) -> None:
        self._cache: dict[int, tuple[ProcInfo, float]] = {}
        self._alive: set[int] = set()

    def begin_scan(self) -> None:
        self._alive = set(psutil.pids())

    def get(self, pid: int) -> ProcInfo:
        if pid <= 0:
            return ProcInfo(pid=pid, name="System Idle" if pid == 0 else "", readable=False)
        now = time.monotonic()
        cached = self._cache.get(pid)
        if cached is not None and pid in self._alive and now - cached[1] < self.RECHECK_SECONDS:
            return cached[0]
        try:
            proc = psutil.Process(pid)
            created = proc.create_time()
        except (psutil.NoSuchProcess, psutil.AccessDenied, OSError):
            return ProcInfo(pid=pid, readable=False)
        if cached is not None and cached[0].create_time == created:
            self._cache[pid] = (cached[0], now)
            return cached[0]
        info = read_process(proc, created)
        self._cache[pid] = (info, now)
        return info

    def prune(self, alive_pids: set[int]) -> None:
        for pid in list(self._cache):
            if pid not in alive_pids:
                del self._cache[pid]


def read_process(proc: psutil.Process, created: float) -> ProcInfo:
    info = ProcInfo(pid=proc.pid, create_time=created)
    try:
        info.name = proc.name()
    except (psutil.NoSuchProcess, psutil.AccessDenied, OSError):
        info.readable = False
    for attr in ("exe", "cwd", "cmdline"):
        try:
            value = getattr(proc, attr)()
        except (psutil.NoSuchProcess, psutil.AccessDenied, OSError):
            info.readable = False
            continue
        setattr(info, attr, value or ([] if attr == "cmdline" else ""))
    return info


def process_tree(pid: int) -> set[int]:
    try:
        root = psutil.Process(pid)
        return {pid} | {child.pid for child in root.children(recursive=True)}
    except (psutil.NoSuchProcess, psutil.AccessDenied, OSError):
        return set()


def is_alive(pid: int, create_time: float | None = None) -> bool:
    try:
        proc = psutil.Process(pid)
        if create_time is not None and proc.create_time() != create_time:
            return False
        return proc.status() != psutil.STATUS_ZOMBIE
    except (psutil.NoSuchProcess, psutil.AccessDenied, OSError):
        return False


def lan_ipv4() -> str | None:
    """This PC's address on the network it reaches the internet through, for "Copy LAN URL".
    Connecting a UDP socket sends nothing; it only asks Windows which interface the default
    route uses, which skips Hyper-V, WSL and VPN adapters that are listed first."""
    try:
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sock:
            sock.connect(("192.0.2.1", 9))  # TEST-NET-1: never routed anywhere
            ip = sock.getsockname()[0]
            if ip and not ip.startswith(("127.", "0.", "169.254.")):
                return ip
    except OSError:
        pass
    return _first_interface_ipv4()


def _first_interface_ipv4() -> str | None:
    try:
        stats = psutil.net_if_stats()
        for name, addrs in psutil.net_if_addrs().items():
            if name in stats and not stats[name].isup:
                continue
            for addr in addrs:
                if addr.family != socket.AF_INET:
                    continue
                ip = addr.address
                if ip.startswith(("127.", "169.254.")):
                    continue
                return ip
    except Exception:
        return None
    return None

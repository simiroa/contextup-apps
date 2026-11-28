"""Why a port cannot be used: another process, or a range Windows has reserved."""
from __future__ import annotations

import re
import socket
import subprocess
import time
from dataclasses import dataclass

from .scan import Listener

CREATE_NO_WINDOW = 0x08000000
_RANGE_RE = re.compile(r"^\s*(\d+)\s+(\d+)\b")
_cache: tuple[float, list[tuple[int, int]]] = (0.0, [])
CACHE_SECONDS = 60.0


def parse_excluded_ranges(text: str) -> list[tuple[int, int]]:
    """Parse `netsh interface ipv4 show excludedportrange` output. Header lines are
    localized, so only lines that start with two numbers are read."""
    ranges = []
    for line in text.splitlines():
        match = _RANGE_RE.match(line)
        if match:
            start, end = int(match.group(1)), int(match.group(2))
            if 0 < start <= end <= 65535:
                ranges.append((start, end))
    return ranges


def excluded_ranges(refresh: bool = False) -> list[tuple[int, int]]:
    """Ports Windows reserves (Hyper-V, WSL, Docker). Nothing listens on them, yet binding fails."""
    global _cache
    stamp, ranges = _cache
    if not refresh and stamp and time.monotonic() - stamp < CACHE_SECONDS:
        return ranges
    found: list[tuple[int, int]] = []
    for family in ("ipv4", "ipv6"):
        try:
            out = subprocess.run(
                ["netsh", "interface", family, "show", "excludedportrange", "protocol=tcp"],
                capture_output=True, text=True, timeout=5, creationflags=CREATE_NO_WINDOW,
            )
            found.extend(parse_excluded_ranges(out.stdout))
        except (OSError, subprocess.SubprocessError):
            continue
    _cache = (time.monotonic(), sorted(set(found)))
    return _cache[1]


def is_reserved(port: int, ranges: list[tuple[int, int]]) -> bool:
    return any(start <= port <= end for start, end in ranges)


def can_bind(port: int) -> bool:
    """Try the port the way a server would. Exclusive use, so a shared bind does not
    report a port as free when it is not."""
    for family, host in ((socket.AF_INET, "127.0.0.1"), (socket.AF_INET, "0.0.0.0")):
        sock = socket.socket(family, socket.SOCK_STREAM)
        try:
            if hasattr(socket, "SO_EXCLUSIVEADDRUSE"):
                sock.setsockopt(socket.SOL_SOCKET, socket.SO_EXCLUSIVEADDRUSE, 1)
            sock.bind((host, port))
        except OSError:
            return False
        finally:
            sock.close()
    return True


@dataclass(frozen=True)
class PortState:
    kind: str  # "free", "listening", "reserved", "blocked"
    pid: int = 0


def port_state(port: int, listeners: list[Listener], ranges: list[tuple[int, int]] | None = None) -> PortState:
    for item in listeners:
        if item.port == port:
            return PortState("listening", item.pid)
    ranges = excluded_ranges() if ranges is None else ranges
    if is_reserved(port, ranges):
        return PortState("reserved")
    if not can_bind(port):
        return PortState("blocked")
    return PortState("free")


def next_free_port(start: int, listeners: list[Listener], ranges: list[tuple[int, int]] | None = None,
                   span: int = 200) -> int | None:
    ranges = excluded_ranges() if ranges is None else ranges
    busy = {item.port for item in listeners}
    for port in range(start + 1, min(start + 1 + span, 65536)):
        if port in busy or is_reserved(port, ranges):
            continue
        if can_bind(port):
            return port
    return None

"""State the window works with: pinned entries, processes started here, and probe results.
No Qt here, so it can be driven from tests."""
from __future__ import annotations

import threading
import time
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from pathlib import Path
from typing import Callable

from . import comfyui, launcher, winports
from .entries import Entry, EntryStore
from .launcher import Launch
from .model import EntryView, ServerView, Snapshot, build, is_dev_runtime, is_system_process
from .probe import TIMEOUT as PROBE_TIMEOUT
from .probe import ProbeResult, connect_host, probe
from .scan import Listener, ProcessCache, group_servers, lan_ipv4, scan_listeners

# A port that accepted the connection but did not answer in time is asked again with
# longer waits while it is new; dev servers compile their first page on that request.
RETRY_TIMEOUTS = (1.5, 3.0, 6.0)
RETRY_WINDOW = 90.0


@dataclass
class StartPlan:
    """What happens when the user presses Start, decided before anything is launched."""
    action: str  # "open", "start", "conflict", "reserved", "blocked", "cannot"
    port: int | None = None
    alternative: int | None = None
    holder: ServerView | None = None
    message: str = ""


class Controller:
    def __init__(self, store_path: Path, log_dir: Path, hub_root: Path | None = None) -> None:
        self.store = EntryStore(store_path)
        self.log_dir = log_dir
        self.hub_root = hub_root
        self.procs = ProcessCache()
        self.launches: dict[str, Launch] = {}
        self.problems: dict[str, str] = {}
        self._probes: dict[tuple[int, int, float], ProbeResult] = {}
        self._probing: set[tuple[int, int, float]] = set()
        # (attempts so far, when the port was first seen) for ports that answered slowly.
        self._probe_meta: dict[tuple[int, int, float], tuple[int, float]] = {}
        self._lock = threading.Lock()
        self._executor = ThreadPoolExecutor(max_workers=16, thread_name_prefix="probe")
        self.last_listeners: list[Listener] = []
        self.lan_ip = lan_ipv4()
        self.store.load()
        self._ensure_comfy_preset()

    # ----- entries -----
    def _ensure_comfy_preset(self) -> None:
        existing = next((e for e in self.store.entries if e.preset == comfyui.PRESET_ID), None)
        if existing is None and not self.store.path.exists():
            existing = comfyui.build_entry(comfyui.resolve(self.hub_root))
            self.store.entries.insert(0, existing)
            self.store.save()
        self.refresh_presets()

    def refresh_presets(self) -> None:
        for index, entry in enumerate(self.store.entries):
            if entry.preset == comfyui.PRESET_ID:
                fresh, problem = comfyui.refresh_preset(entry, self.hub_root)
                self.store.entries[index] = fresh
                self.problems[entry.id] = problem

    @property
    def entries(self) -> list[Entry]:
        return self.store.entries

    def save_entry(self, entry: Entry) -> None:
        self.store.upsert(entry)
        self.problems.pop(entry.id, None)

    def remove_entry(self, entry_id: str) -> None:
        self.store.remove(entry_id)
        self.launches.pop(entry_id, None)
        self.problems.pop(entry_id, None)

    # ----- scanning -----
    def scan(self, on_probe_done: Callable[[], None] | None = None) -> Snapshot:
        listeners = scan_listeners()
        self.last_listeners = listeners
        servers = group_servers(listeners)
        self.procs.begin_scan()
        procs = {s.pid: self.procs.get(s.pid) for s in servers}
        self.procs.prune(set(procs))
        trees = {}
        for entry_id, launch in list(self.launches.items()):
            trees[entry_id] = launch.refresh_tree()
            if launch.is_gone() and launch.seen_listening:
                # It ran and has now exited (stopped elsewhere): nothing left to follow.
                self.launches.pop(entry_id, None)
                trees.pop(entry_id, None)

        probes: dict[tuple[int, int], ProbeResult] = {}
        # Dev runtimes first: they are what the default view is for.
        ordered = sorted(servers, key=lambda s: not is_dev_runtime(procs[s.pid]))
        now = time.monotonic()
        with self._lock:
            for server in ordered:
                key = (server.pid, server.port, procs[server.pid].create_time)
                if key in self._probes:
                    result = self._probes[key]
                    probes[server.key] = result
                    if result.slow and key not in self._probing:
                        attempts, first_seen = self._probe_meta.get(key, (1, now))
                        if attempts <= len(RETRY_TIMEOUTS) and now - first_seen < RETRY_WINDOW:
                            self._probe_meta[key] = (attempts + 1, first_seen)
                            self._probing.add(key)
                            self._executor.submit(self._probe_one, key, connect_host(server), server.port,
                                                  on_probe_done, RETRY_TIMEOUTS[attempts - 1])
                elif is_system_process(procs[server.pid]):
                    self._probes[key] = probes[server.key] = ProbeResult(False)
                elif key not in self._probing:
                    self._probing.add(key)
                    self._probe_meta[key] = (1, now)
                    self._executor.submit(self._probe_one, key, connect_host(server), server.port, on_probe_done)
            live = {(s.pid, s.port, procs[s.pid].create_time) for s in servers}
            for store in (self._probes, self._probe_meta):
                for key in list(store):
                    if key not in live:
                        del store[key]
        return build(servers, procs, probes, self.entries, self.launches, trees, self.problems)

    def _probe_one(self, key, host: str, port: int, on_done: Callable[[], None] | None,
                   timeout: float = PROBE_TIMEOUT) -> None:
        try:
            result = probe(host, port, timeout)
        except Exception:
            result = ProbeResult(False)
        with self._lock:
            self._probes[key] = result
            self._probing.discard(key)
        if on_done is not None:
            on_done()

    def wait_for_probes(self, timeout: float) -> None:
        """Used once at startup so the first paint already knows which ports are web pages."""
        import time
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            with self._lock:
                if not self._probing:
                    return
            time.sleep(0.02)

    def forget_probes(self) -> None:
        with self._lock:
            self._probes.clear()
            self._probe_meta.clear()

    # ----- starting -----
    def plan_start(self, view: EntryView) -> StartPlan:
        entry = view.entry
        if view.state == "running":
            return StartPlan("open")
        if view.state == "starting":
            return StartPlan("cannot", message="It is already starting.")
        if not entry.can_start:
            return StartPlan("cannot", message=view.message or "This entry has no start command.")
        port = entry.port or None
        if port is None:
            return StartPlan("start")
        state = winports.port_state(port, self.last_listeners)
        alternative = None
        if state.kind != "free" and entry.has_port_placeholder:
            alternative = winports.next_free_port(port, self.last_listeners)
        if state.kind == "listening":
            return StartPlan("conflict", port=port, alternative=alternative, holder=view.blocker)
        if state.kind == "reserved":
            return StartPlan("reserved", port=port, alternative=alternative,
                             message=f"Windows has reserved port {port} (Hyper-V, WSL or Docker), "
                                     "so nothing can listen on it.")
        if state.kind == "blocked":
            return StartPlan("blocked", port=port, alternative=alternative,
                             message=f"Port {port} cannot be opened right now.")
        return StartPlan("start", port=port)

    def start(self, entry: Entry, port: int | None) -> Launch:
        launch = launcher.start(entry, port, self.log_dir)
        self.launches[entry.id] = launch
        return launch

    def log_path(self, entry_id: str) -> Path:
        return self.log_dir / f"{entry_id}.log"

    # ----- stopping -----
    def stop_entry(self, view: EntryView) -> list[int]:
        """Stop an entry's servers. Processes this app launched go with their whole tree;
        a server recognised by process only is stopped by its own pid."""
        launch = self.launches.get(view.entry.id)
        pids: set[int] = set()
        if launch is not None:
            pids |= launch.refresh_tree()
        survivors = launcher.stop_tree(pids) if pids else []
        for server in view.servers:
            if server.server.pid in pids:
                continue
            if not launcher.stop_one(server.server.pid, server.proc.create_time):
                survivors.append(server.server.pid)
        self.launches.pop(view.entry.id, None)
        return survivors

    def stop_server(self, view: ServerView) -> bool:
        return launcher.stop_one(view.server.pid, view.proc.create_time)

    def dismiss_failure(self, entry_id: str) -> None:
        launch = self.launches.get(entry_id)
        if launch is not None and launch.is_gone():
            self.launches.pop(entry_id, None)

    def close(self) -> None:
        self._executor.shutdown(wait=False, cancel_futures=True)

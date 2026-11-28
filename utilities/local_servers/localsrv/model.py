"""Combine one scan with the pinned entries into what the window shows. No Qt here."""
from __future__ import annotations

import os
from dataclasses import dataclass, field

from . import comfyui
from .entries import Entry
from .launcher import Launch
from .probe import ProbeResult, is_lan_reachable, server_url
from .scan import ProcInfo, Server


# Processes that run code the user wrote or started: their servers are shown even when
# the root page has no title (an API answering 404 at "/", a Jupyter redirect).
# wslrelay and Docker forward servers running inside WSL and containers.
DEV_RUNTIMES = frozenset({
    "python.exe", "pythonw.exe", "py.exe", "node.exe", "deno.exe", "bun.exe", "java.exe", "javaw.exe",
    "dotnet.exe", "ruby.exe", "php.exe", "php-cgi.exe", "uvicorn.exe", "hugo.exe", "caddy.exe",
    "nginx.exe", "httpd.exe", "wslrelay.exe", "com.docker.backend.exe", "docker-proxy.exe",
    "vpnkit.exe", "streamlit.exe", "jupyter.exe", "jupyter-lab.exe", "gradio.exe",
})
# Never web pages the user opens; not worth an HTTP request.
SYSTEM_PROCESSES = frozenset({
    "", "system", "system idle", "svchost.exe", "lsass.exe", "wininit.exe", "services.exe",
    "spoolsv.exe", "smss.exe", "csrss.exe", "winlogon.exe", "mdnsresponder.exe",
})


def is_dev_runtime(proc: ProcInfo) -> bool:
    return proc.name.casefold() in DEV_RUNTIMES


def is_system_process(proc: ProcInfo) -> bool:
    return proc.pid in (0, 4) or proc.name.casefold() in SYSTEM_PROCESSES


def _meaningful_folder(proc: ProcInfo) -> str:
    """The working folder name, unless it says nothing: Windows folders, or the folder the
    program itself is installed in."""
    if not proc.cwd:
        return ""
    cwd = os.path.normcase(os.path.normpath(proc.cwd))
    windir = os.path.normcase(os.environ.get("WINDIR", r"C:\Windows"))
    if cwd == windir or cwd.startswith(windir + os.sep):
        return ""
    if proc.exe and os.path.normcase(os.path.dirname(proc.exe)) == cwd:
        return ""
    return proc.folder_name


@dataclass
class ServerView:
    server: Server
    proc: ProcInfo
    probe: ProbeResult | None
    entry_id: str | None = None
    launched: bool = False

    @property
    def is_web(self) -> bool:
        return bool(self.probe and self.probe.is_web)

    @property
    def probing(self) -> bool:
        return self.probe is None

    @property
    def is_page(self) -> bool:
        """Shown in the default view: a real page, or any HTTP answer from a dev runtime.
        Background apps that happen to answer HTTP (license servers, launchers, VPNs)
        stay behind the "All ports" toggle."""
        if not self.is_web:
            return False
        if is_dev_runtime(self.proc):
            return True
        return 200 <= self.probe.status < 400 and bool(self.probe.title)

    @property
    def label(self) -> str:
        title = self.probe.title if self.probe and self.probe.title else ""
        folder = _meaningful_folder(self.proc)
        if title and folder and folder.casefold() not in title.casefold():
            return f"{title} · {folder}"
        if title:
            return title
        name = self.proc.name or f"PID {self.server.pid}"
        if folder:
            return f"{name} · {folder}"
        if self.probe and self.probe.is_web and self.probe.status:
            return f"{name} (HTTP {self.probe.status})"
        return name

    @property
    def url(self) -> str:
        scheme = self.probe.scheme if self.probe and self.probe.is_web else "http"
        return server_url(self.server, scheme)

    def lan_url(self, lan_ip: str | None) -> str | None:
        if not lan_ip or not is_lan_reachable(self.server):
            return None
        scheme = self.probe.scheme if self.probe and self.probe.is_web else "http"
        return f"{scheme}://{lan_ip}:{self.server.port}/"


@dataclass
class EntryView:
    entry: Entry
    state: str  # running, starting, stopped, failed, unconfigured
    servers: list[ServerView] = field(default_factory=list)
    message: str = ""
    blocker: ServerView | None = None
    launch: Launch | None = None

    @property
    def primary(self) -> ServerView | None:
        web = [s for s in self.servers if s.is_web]
        pool = web or self.servers
        if not pool:
            return None
        if self.entry.port:
            for view in pool:
                if view.server.port == self.entry.port:
                    return view
        return pool[0]


@dataclass
class Snapshot:
    entries: list[EntryView]
    servers: list[ServerView]


def build(servers: list[Server], procs: dict[int, ProcInfo], probes: dict[tuple[int, int], ProbeResult],
          entries: list[Entry], launches: dict[str, Launch], launch_trees: dict[str, set[int]],
          problems: dict[str, str]) -> Snapshot:
    views = [ServerView(s, procs.get(s.pid) or ProcInfo(pid=s.pid, readable=False), probes.get(s.key))
             for s in servers]

    # 1. Servers started from this app: anything listening inside the launched process tree.
    for entry_id, tree in launch_trees.items():
        for view in views:
            if view.entry_id is None and view.server.pid in tree:
                view.entry_id = entry_id
                view.launched = True
                launch = launches.get(entry_id)
                if launch is not None:
                    launch.seen_listening = True

    # 2. Servers started elsewhere: recognise them by process (folder, exe, command line).
    # An entry known only by its folder would also claim a debugger or language server
    # started in that folder, so it takes a listener only if it is a web page or sits on
    # the entry's own port.
    for entry in entries:
        by_folder_only = not entry.match_tokens()
        for view in views:
            if view.entry_id is not None or not entry.matches(view.proc):
                continue
            if by_folder_only and not (view.is_web or (entry.port and view.server.port == entry.port)):
                continue
            view.entry_id = entry.id

    # 3. Last resort for the ComfyUI preset: a page titled "ComfyUI".
    claimed = {v.entry_id for v in views if v.entry_id}
    for entry in entries:
        if entry.preset == comfyui.PRESET_ID and entry.id not in claimed:
            for view in views:
                if view.entry_id is None and view.probe and comfyui.is_comfy_title(view.probe.title):
                    view.entry_id = entry.id

    entry_views = []
    for entry in entries:
        own = [v for v in views if v.entry_id == entry.id]
        launch = launches.get(entry.id)
        ev = EntryView(entry=entry, state="stopped", servers=own, launch=launch)
        problem = problems.get(entry.id, "")
        if own:
            ev.state = "running"
        elif launch is not None and launch.failed_to_start():
            code = launch.exit_code()
            ev.state = "failed"
            ev.message = f"Exited before it started listening (code {code})."
        elif launch is not None and launch.still_starting():
            ev.state = "starting"
        elif not entry.can_start:
            ev.state = "unconfigured"
            ev.message = problem or "No start command."
        else:
            ev.message = problem
        if not own and entry.port:
            holder = next((v for v in views if v.server.port == entry.port), None)
            if holder is not None:
                ev.blocker = holder
                if ev.state in ("stopped", "failed"):
                    ev.message = f"Port {entry.port} is in use by {holder.proc.name or f'PID {holder.server.pid}'}."
        entry_views.append(ev)

    free = [v for v in views if v.entry_id is None]
    return Snapshot(entries=entry_views, servers=free)

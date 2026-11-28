"""yt-dlp and Deno as standalone executables in the hub's Externals folder.

Why not the yt-dlp Python package: the hub checks that an app's Python environment still
matches what it installed, so `pip install -U yt-dlp` at launch made every new yt-dlp
release look like a damaged environment and rebuilt it. Since 2025.11 YouTube also needs
a JavaScript runtime (Deno) and the yt-dlp-ejs scripts; the official yt-dlp.exe ships
those scripts, the pip package does not.

Both programs come from their official GitHub releases and are checked against the
SHA-256 sums published in the same release before they are used. yt-dlp then updates
itself (`yt-dlp -U`, which verifies its own download) at most once a day.
"""
from __future__ import annotations

import hashlib
import os
import re
import shutil
import subprocess
import tempfile
import threading
import time
import urllib.request
import zipfile
from dataclasses import dataclass
from pathlib import Path
from typing import Callable, Optional

CREATE_NO_WINDOW = 0x08000000
USER_AGENT = "ContextUp-VideoDownloader/1.0"
YTDLP_URL = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe"
YTDLP_SUMS_URL = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/SHA2-256SUMS"
DENO_ZIP = "deno-x86_64-pc-windows-msvc.zip"
DENO_URL = f"https://github.com/denoland/deno/releases/latest/download/{DENO_ZIP}"
DENO_SUM_URL = f"{DENO_URL}.sha256sum"
UPDATE_INTERVAL = 24 * 3600
_HEX64 = re.compile(r"\b([0-9a-fA-F]{64})\b")

Progress = Optional[Callable[[str], None]]


def externals_dir() -> Path:
    """<hub root>/Externals, where the hub keeps its other tools (7-Zip). The hub puts every
    folder in it on PATH for the apps it starts."""
    root = os.environ.get("CTX_ROOT")
    if root and Path(root).is_dir():
        return Path(root) / "Externals"
    try:
        from core.paths import ROOT_DIR  # shared runtime
        return Path(ROOT_DIR) / "Externals"
    except Exception:
        return Path(os.environ.get("LOCALAPPDATA") or Path.home()) / "ContextUp" / "Externals"


def ytdlp_path() -> Path:
    return externals_dir() / "yt-dlp" / "yt-dlp.exe"


def deno_path() -> Path:
    return externals_dir() / "deno" / "deno.exe"


def ffmpeg_location() -> str | None:
    """FFMPEG_PATH from the hub (file or folder), otherwise ffmpeg on PATH."""
    env = os.environ.get("FFMPEG_PATH", "").strip().strip('"')
    if env and Path(env).exists():
        return env
    return shutil.which("ffmpeg")


def child_environment() -> dict[str, str]:
    env = {k: v for k, v in os.environ.items()
           if k.upper() not in ("PYTHONPATH", "PYTHONHOME", "VIRTUAL_ENV")}
    env["PYTHONIOENCODING"] = "utf-8"
    env["PYTHONUTF8"] = "1"
    return env


# --------------------------------------------------------------------------- downloads
def _fetch_text(url: str, timeout: float = 30) -> str:
    req = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        return resp.read().decode("utf-8", errors="replace")


def _download(url: str, dest: Path, label: str, progress: Progress) -> str:
    """Download to dest and return its SHA-256."""
    req = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    digest = hashlib.sha256()
    with urllib.request.urlopen(req, timeout=60) as resp, open(dest, "wb") as out:
        total = int(resp.headers.get("Content-Length") or 0)
        done = 0
        last = 0.0
        while True:
            chunk = resp.read(256 * 1024)
            if not chunk:
                break
            out.write(chunk)
            digest.update(chunk)
            done += len(chunk)
            now = time.monotonic()
            if progress and total and now - last > 0.25:
                last = now
                progress(f"Downloading {label}… {done * 100 // total}%")
    return digest.hexdigest()


def expected_ytdlp_sum(sums_text: str) -> str:
    for line in sums_text.splitlines():
        parts = line.split()
        if len(parts) == 2 and parts[1].lstrip("*") == "yt-dlp.exe" and _HEX64.fullmatch(parts[0]):
            return parts[0].lower()
    raise RuntimeError("yt-dlp.exe is missing from the release's SHA2-256SUMS.")


def expected_deno_sum(sum_text: str) -> str:
    """Deno publishes the output of PowerShell Get-FileHash; take the one hex digest in it."""
    found = _HEX64.findall(sum_text)
    if len(found) != 1:
        raise RuntimeError("Could not read the checksum published for the Deno release.")
    return found[0].lower()


def install_ytdlp(progress: Progress = None) -> Path:
    target = ytdlp_path()
    target.parent.mkdir(parents=True, exist_ok=True)
    expected = expected_ytdlp_sum(_fetch_text(YTDLP_SUMS_URL))
    fd, tmp_name = tempfile.mkstemp(prefix="yt-dlp-", suffix=".part", dir=target.parent)
    os.close(fd)
    tmp = Path(tmp_name)
    try:
        actual = _download(YTDLP_URL, tmp, "yt-dlp", progress)
        if actual != expected:
            raise RuntimeError("The downloaded yt-dlp.exe does not match its published checksum; "
                               "it was not installed.")
        os.replace(tmp, target)
    finally:
        tmp.unlink(missing_ok=True)
    _write_stamp()
    return target


def install_deno(progress: Progress = None) -> Path:
    target = deno_path()
    target.parent.mkdir(parents=True, exist_ok=True)
    expected = expected_deno_sum(_fetch_text(DENO_SUM_URL))
    fd, tmp_name = tempfile.mkstemp(prefix="deno-", suffix=".zip.part", dir=target.parent)
    os.close(fd)
    tmp = Path(tmp_name)
    try:
        actual = _download(DENO_URL, tmp, "Deno (needed for YouTube)", progress)
        if actual != expected:
            raise RuntimeError("The downloaded Deno archive does not match its published checksum; "
                               "it was not installed.")
        with zipfile.ZipFile(tmp) as archive:
            member = next((n for n in archive.namelist() if n.lower().endswith("deno.exe")), None)
            if member is None:
                raise RuntimeError("deno.exe was not found in the Deno archive.")
            staged = target.with_suffix(".exe.part")
            with archive.open(member) as src, open(staged, "wb") as dst:
                shutil.copyfileobj(src, dst)
            os.replace(staged, target)
    finally:
        tmp.unlink(missing_ok=True)
    return target


# --------------------------------------------------------------------------- updates
def _stamp_path() -> Path:
    return ytdlp_path().parent / ".last-update-check"


def _write_stamp() -> None:
    try:
        _stamp_path().write_text(str(int(time.time())), encoding="ascii")
    except OSError:
        pass


def update_due(now: float | None = None) -> bool:
    try:
        last = float(_stamp_path().read_text(encoding="ascii").strip())
    except (OSError, ValueError):
        return True
    return (now or time.time()) - last >= UPDATE_INTERVAL


def self_update(exe: Path) -> str:
    """`yt-dlp -U`: downloads and verifies the newest release itself. Returns its last line."""
    result = subprocess.run([str(exe), "-U"], capture_output=True, text=True, encoding="utf-8",
                            errors="replace", timeout=180, creationflags=CREATE_NO_WINDOW,
                            env=child_environment())
    _write_stamp()
    lines = [l.strip() for l in (result.stdout + "\n" + result.stderr).splitlines() if l.strip()]
    if result.returncode != 0:
        raise RuntimeError(lines[-1] if lines else f"yt-dlp -U exited with {result.returncode}")
    return lines[-1] if lines else "yt-dlp is up to date"


def version(exe: Path) -> str:
    try:
        out = subprocess.run([str(exe), "--version"], capture_output=True, text=True, timeout=30,
                             creationflags=CREATE_NO_WINDOW, env=child_environment())
        return out.stdout.strip()
    except (OSError, subprocess.SubprocessError):
        return ""


# --------------------------------------------------------------------------- engine
@dataclass
class EngineState:
    ytdlp: Path | None = None
    deno: Path | None = None
    version: str = ""
    message: str = ""
    error: str = ""


class Engine:
    """Makes sure the executables exist before anything runs them. prepare() runs once in
    the background at startup; analyze and download call ensure(), which waits for it."""

    def __init__(self) -> None:
        self._lock = threading.Lock()
        self.state = EngineState()
        self._prepared = False

    def prepare(self, progress: Progress = None, allow_update: bool = True) -> EngineState:
        with self._lock:
            if self._prepared and not allow_update and self.state.ytdlp and self.state.ytdlp.is_file():
                return self.state  # prepared while this call waited for the lock
            state = EngineState()
            exe = ytdlp_path()
            try:
                if not exe.is_file():
                    exe = install_ytdlp(progress)
                elif allow_update and update_due():
                    if progress:
                        progress("Checking for a yt-dlp update…")
                    try:
                        state.message = self_update(exe)
                    except Exception as exc:  # an offline check must not block downloads
                        state.message = f"Update check skipped: {exc}"
                state.ytdlp = exe
            except Exception as exc:
                state.error = f"Could not install yt-dlp: {exc}"
                self.state = state
                return state
            deno = deno_path()
            try:
                if not deno.is_file():
                    deno = install_deno(progress)
                state.deno = deno
            except Exception as exc:
                # Other sites still work without Deno; YouTube needs it.
                state.message = f"Deno could not be installed ({exc}); YouTube downloads may fail."
            state.version = version(exe)
            self.state = state
            self._prepared = True
            return state

    def ensure(self, progress: Progress = None) -> EngineState:
        if self._prepared and self.state.ytdlp and self.state.ytdlp.is_file():
            return self.state
        state = self.prepare(progress, allow_update=False)
        if state.error or state.ytdlp is None:
            raise RuntimeError(state.error or "yt-dlp is not available.")
        return state

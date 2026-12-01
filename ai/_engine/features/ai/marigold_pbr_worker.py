from __future__ import annotations

import json
import os
import subprocess
import threading
from collections import deque

from PySide6.QtCore import QThread, Signal

from shared._engine.runtime.subprocess_runner import CREATE_NO_WINDOW


class ChildJob(QThread):
    """Runs one child script off the UI thread.

    JSON lines become `progress`; `ended(ok, error)` fires once, after the child is gone."""

    progress = Signal(str, object)  # message, percent (int or None)
    ended = Signal(bool, str)

    def __init__(self, args: list[str], parent=None) -> None:
        super().__init__(parent)
        self._args = args
        self._process: subprocess.Popen | None = None
        self._lock = threading.Lock()
        self.cancelled = False
        self.notices: list[str] = []  # things the user should still read after success

    def run(self) -> None:
        # UTF-8: the scripts and libraries print characters a Korean console codepage cannot.
        env = dict(os.environ, PYTHONUTF8="1", PYTHONUNBUFFERED="1", HF_HUB_DISABLE_PROGRESS_BARS="1")
        tail: deque[str] = deque(maxlen=12)
        error = ""
        try:
            with self._lock:
                if self.cancelled:
                    self.ended.emit(False, "")
                    return
                # stderr joins stdout: an unread pipe would stall the child.
                self._process = subprocess.Popen(
                    self._args,
                    stdout=subprocess.PIPE,
                    stderr=subprocess.STDOUT,
                    encoding="utf-8",
                    errors="replace",
                    env=env,
                    creationflags=CREATE_NO_WINDOW,
                )
            for line in self._process.stdout:
                line = line.strip()
                if not line:
                    continue
                try:
                    event = json.loads(line) if line.startswith("{") else None
                except ValueError:
                    event = None
                if not isinstance(event, dict):
                    # Kept for the error text only. Never echo it: the hub may give this
                    # process a stdout that fails or blocks.
                    tail.append(line)
                    continue
                message = str(event.get("message", ""))
                if event.get("status") == "error":
                    error = message
                    continue
                if event.get("status") == "notice":
                    self.notices.append(message)
                else:
                    self.progress.emit(message, event.get("percent"))
            code = self._process.wait()
        except Exception as exc:
            self._kill_tree()  # an unread child would stall and keep the GPU memory
            self.ended.emit(False, f"Launch error: {exc}")
            return
        if code == 0 and not error:
            self.ended.emit(True, "")
        else:
            self.ended.emit(False, error or "\n".join(tail) or f"The process exited with code {code}.")

    def cancel(self) -> None:
        """Kill the child and everything it started (a venv python.exe starts a second process)."""
        with self._lock:
            self.cancelled = True
        self._kill_tree()

    def _kill_tree(self) -> None:
        process = self._process
        if process is None or process.poll() is not None:
            return
        if os.name == "nt":
            subprocess.run(
                ["taskkill", "/PID", str(process.pid), "/T", "/F"],
                capture_output=True,
                creationflags=CREATE_NO_WINDOW,
            )
        else:
            process.kill()

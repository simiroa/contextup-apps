"""Pinned entries: servers the user starts from here, recognised by process, not by port."""
from __future__ import annotations

import json
import os
import uuid
from dataclasses import asdict, dataclass, field, fields
from pathlib import Path

from .scan import ProcInfo, canonical_path

PORT_PLACEHOLDER = "{port}"


@dataclass
class Entry:
    id: str
    name: str
    command: str = ""
    cwd: str = ""
    port: int = 0
    # Every token must appear in the process's folder, exe path or command line.
    # Empty means "recognise by working folder".
    match: list[str] = field(default_factory=list)
    preset: str = ""
    # A preset entry follows the hub's settings until the user edits it.
    customized: bool = False

    @property
    def has_port_placeholder(self) -> bool:
        return PORT_PLACEHOLDER in self.command

    @property
    def can_start(self) -> bool:
        return bool(self.command.strip())

    def command_for(self, port: int | None) -> str:
        if port and self.has_port_placeholder:
            return self.command.replace(PORT_PLACEHOLDER, str(port))
        return self.command.replace(PORT_PLACEHOLDER, str(self.port or ""))

    def match_tokens(self) -> list[str]:
        # Path tokens are resolved (8.3 names, junctions) to match the resolved paths in
        # ProcInfo.haystack; other text is only lower-cased.
        return [canonical_path(t.strip()) for t in self.match if t.strip()]

    def matches(self, proc: ProcInfo) -> bool:
        tokens = self.match_tokens()
        if tokens:
            hay = proc.haystack()
            return bool(hay) and all(token in hay for token in tokens)
        if self.cwd and proc.cwd:
            own = canonical_path(self.cwd)
            theirs = canonical_path(proc.cwd)
            return theirs == own or theirs.startswith(own + "\\")
        return False


def new_entry_id() -> str:
    return uuid.uuid4().hex[:10]


class EntryStore:
    def __init__(self, path: Path) -> None:
        self.path = path
        self.entries: list[Entry] = []
        self.load_error = ""

    def load(self) -> list[Entry]:
        self.entries = []
        if not self.path.exists():
            return self.entries
        try:
            data = json.loads(self.path.read_text(encoding="utf-8-sig"))
        except (OSError, ValueError) as exc:
            self.load_error = f"Could not read {self.path.name}: {exc}"
            return self.entries
        known = {f.name for f in fields(Entry)}
        for raw in data.get("entries", []):
            if not isinstance(raw, dict) or not raw.get("id") or not raw.get("name"):
                continue
            clean = {k: v for k, v in raw.items() if k in known}
            if isinstance(clean.get("match"), str):
                clean["match"] = [clean["match"]]
            try:
                clean["port"] = int(clean.get("port") or 0)
            except (TypeError, ValueError):
                clean["port"] = 0
            self.entries.append(Entry(**clean))
        return self.entries

    def save(self) -> None:
        self.path.parent.mkdir(parents=True, exist_ok=True)
        payload = {"version": 1, "entries": [asdict(e) for e in self.entries]}
        tmp = self.path.with_suffix(self.path.suffix + ".tmp")
        tmp.write_text(json.dumps(payload, indent=2, ensure_ascii=False), encoding="utf-8")
        os.replace(tmp, self.path)

    def get(self, entry_id: str) -> Entry | None:
        return next((e for e in self.entries if e.id == entry_id), None)

    def upsert(self, entry: Entry) -> None:
        for index, existing in enumerate(self.entries):
            if existing.id == entry.id:
                self.entries[index] = entry
                break
        else:
            self.entries.append(entry)
        self.save()

    def remove(self, entry_id: str) -> None:
        self.entries = [e for e in self.entries if e.id != entry_id]
        self.save()


def entry_from_process(proc: ProcInfo, name: str, port: int) -> Entry:
    """Pin a server that is already running: reuse its command line and folder."""
    port_text = str(port) if port else None

    def swap(part: str) -> str:
        if port_text and part == port_text:
            return PORT_PLACEHOLDER
        if port_text and part.endswith(("=" + port_text, ":" + port_text)):
            return _quote(part[: -len(port_text)] + PORT_PLACEHOLDER)
        return _quote(part)

    command = " ".join(swap(part) for part in proc.cmdline)
    return Entry(id=new_entry_id(), name=name, command=command, cwd=proc.cwd, port=port)


def _quote(part: str) -> str:
    return f'"{part}"' if (" " in part and not part.startswith('"')) else part

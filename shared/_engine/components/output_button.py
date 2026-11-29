"""Output target as one button in the window's bottom row.

The rules (agent-docs/gui-runtime-contract.md) keep output settings out of the body: the
bottom row shows where results go, e.g. "→ Next to source · WAV ▾", next to the primary
action. Clicking opens a menu with the save places, an optional format list, an optional
"open folder when done" toggle and an optional "open output folder" action.

Ships inside every app ZIP (shared/_engine), so it works on any hub version.
"""
from __future__ import annotations

from collections.abc import Callable, Sequence
from pathlib import Path

from PySide6.QtCore import QPoint, Qt, Signal
from PySide6.QtGui import QAction, QActionGroup, QFontMetrics
from PySide6.QtWidgets import QFileDialog, QMenu, QPushButton, QWidget

from contexthub.ui.qt.shell import set_button_role

ARROW = "→"
CHEVRON = "▾"
MAX_SUMMARY_WIDTH = 280


class OutputButton(QPushButton):
    """Shows and changes where an app writes its results.

    places: (key, label) pairs for fixed places, e.g. [("source_folder", "Next to source"),
        ("task_folder", "Task folder")]. Their meaning stays with the app.
    custom_key: key used for a folder the user picks; None hides "Choose folder…".
    formats: output formats to offer; empty hides the format menu.
    open_when_done: initial value of the "Open folder when done" toggle; None hides it.
    reveal: callback for "Open output folder"; None hides it.
    """

    changed = Signal()

    def __init__(
        self,
        places: Sequence[tuple[str, str]],
        *,
        place: str | None = None,
        custom_key: str | None = "custom_folder",
        custom_dir: str | Path | None = None,
        formats: Sequence[str] = (),
        format: str | None = None,  # noqa: A002 - the app's word for it
        open_when_done: bool | None = None,
        reveal: Callable[[], None] | None = None,
        tooltip_prefix: str = "Output",
        parent: QWidget | None = None,
    ) -> None:
        super().__init__(parent)
        self._places = list(places)
        self._custom_key = custom_key
        self._custom_dir = Path(custom_dir) if custom_dir else None
        self._place = place or (self._places[0][0] if self._places else (custom_key or ""))
        self._formats = [str(f) for f in formats]
        self._format = format if format in self._formats else (self._formats[0] if self._formats else None)
        self._open_when_done = open_when_done
        self._reveal = reveal
        self._tooltip_prefix = tooltip_prefix
        set_button_role(self, "ghost")
        self.clicked.connect(self._show_menu)
        self._refresh()

    # ----- state the app reads and sets -----
    def place(self) -> str:
        return self._place

    def set_place(self, key: str) -> None:
        if key != self._place:
            self._place = key
            self._refresh()

    def custom_dir(self) -> Path | None:
        return self._custom_dir

    def set_custom_dir(self, folder: str | Path | None) -> None:
        self._custom_dir = Path(folder) if folder else None
        self._refresh()

    def format(self) -> str | None:  # noqa: A003
        return self._format

    def set_formats(self, formats: Sequence[str], current: str | None = None) -> None:
        self._formats = [str(f) for f in formats]
        keep = current if current in self._formats else self._format
        self._format = keep if keep in self._formats else (self._formats[0] if self._formats else None)
        self._refresh()

    def open_when_done(self) -> bool:
        return bool(self._open_when_done)

    def set_open_when_done(self, value: bool) -> None:
        if self._open_when_done is not None:
            self._open_when_done = bool(value)

    # ----- display -----
    def _place_label(self) -> str:
        if self._custom_key and self._place == self._custom_key:
            if self._custom_dir is None:
                return "Choose folder"
            return self._custom_dir.name or str(self._custom_dir)
        return dict(self._places).get(self._place, self._place)

    def summary(self) -> str:
        parts = [f"{ARROW} {self._place_label()}"]
        if self._format:
            parts.append(self._format.upper())
        return " · ".join(parts)

    def _refresh(self) -> None:
        text = QFontMetrics(self.font()).elidedText(self.summary(), Qt.ElideRight, MAX_SUMMARY_WIDTH)
        self.setText(f"{text}  {CHEVRON}")
        where = str(self._custom_dir) if (self._custom_key and self._place == self._custom_key and self._custom_dir) else self._place_label()
        self.setToolTip(f"{self._tooltip_prefix}: {where}" + (f" ({self._format.upper()})" if self._format else ""))

    # ----- menu -----
    def _show_menu(self) -> None:
        self.build_menu().exec(self.mapToGlobal(QPoint(0, self.height())))

    def build_menu(self) -> QMenu:
        """The menu for the current state (separate from showing it, so tests can grab it)."""
        menu = QMenu(self)
        self._header(menu, "Save to")
        group = QActionGroup(menu)
        group.setExclusive(True)
        for key, label in self._places:
            action = QAction(label, menu, checkable=True, checked=(key == self._place))
            action.triggered.connect(lambda _=False, k=key: self._choose_place(k))
            group.addAction(action)
            menu.addAction(action)
        if self._custom_key:
            if self._custom_dir is not None:
                label = QFontMetrics(menu.font()).elidedText(str(self._custom_dir), Qt.ElideMiddle, 320)
                action = QAction(label, menu, checkable=True, checked=(self._place == self._custom_key))
                action.setToolTip(str(self._custom_dir))
                action.triggered.connect(lambda: self._choose_place(self._custom_key))
                group.addAction(action)
                menu.addAction(action)
            menu.addAction("Choose folder…", self._choose_folder)
        if self._formats:
            menu.addSeparator()
            self._header(menu, "Format")
            fmt_group = QActionGroup(menu)
            fmt_group.setExclusive(True)
            for fmt in self._formats:
                action = QAction(fmt.upper(), menu, checkable=True, checked=(fmt == self._format))
                action.triggered.connect(lambda _=False, f=fmt: self._choose_format(f))
                fmt_group.addAction(action)
                menu.addAction(action)
        if self._open_when_done is not None or self._reveal is not None:
            menu.addSeparator()
        if self._open_when_done is not None:
            toggle = QAction("Open folder when done", menu, checkable=True, checked=bool(self._open_when_done))
            toggle.toggled.connect(self._toggle_open_when_done)
            menu.addAction(toggle)
        if self._reveal is not None:
            menu.addAction("Open output folder", self._reveal)
        return menu

    @staticmethod
    def _header(menu: QMenu, text: str) -> None:
        # QMenu.addSection draws only a line under a stylesheet; a disabled item shows the
        # title in the dimmed menu colour instead.
        title = QAction(text, menu)
        title.setEnabled(False)
        menu.addAction(title)

    def _choose_place(self, key: str) -> None:
        if key == self._custom_key and self._custom_dir is None:
            self._choose_folder()
            return
        self._place = key
        self._refresh()
        self.changed.emit()

    def _choose_folder(self) -> None:
        start = str(self._custom_dir) if self._custom_dir else ""
        folder = QFileDialog.getExistingDirectory(self.window(), "Choose output folder", start)
        if not folder:
            return
        self._custom_dir = Path(folder)
        self._place = self._custom_key or self._place
        self._refresh()
        self.changed.emit()

    def _choose_format(self, fmt: str) -> None:
        self._format = fmt
        self._refresh()
        self.changed.emit()

    def _toggle_open_when_done(self, value: bool) -> None:
        self._open_when_done = bool(value)
        self.changed.emit()


__all__ = ["OutputButton"]

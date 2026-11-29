"""Local Servers window: pinned entries on top, running web servers below."""
from __future__ import annotations

import os
import threading
import webbrowser
from pathlib import Path

from PySide6.QtCore import QObject, QTimer, Qt, Signal
from PySide6.QtGui import QAction, QBrush, QColor, QFont, QGuiApplication, QIcon, QTextCursor
from PySide6.QtWidgets import (
    QApplication,
    QCheckBox,
    QDialog,
    QFileDialog,
    QFrame,
    QHBoxLayout,
    QHeaderView,
    QLabel,
    QLineEdit,
    QMainWindow,
    QMenu,
    QMessageBox,
    QPlainTextEdit,
    QPushButton,
    QScrollArea,
    QSpinBox,
    QTreeWidget,
    QTreeWidgetItem,
    QVBoxLayout,
    QWidget,
)

from .controller import Controller, StartPlan
from .entries import Entry, entry_from_process, new_entry_id
from .launcher import tail
from .model import EntryView, ServerView, Snapshot

try:
    from contextup.ui.qt.shell import (
        ElidedLabel, build_shell_stylesheet, get_shell_metrics, get_shell_palette, qt_t, set_button_role,
    )
except ImportError:  # hubs released before the contexthub -> contextup rename
    from contexthub.ui.qt.shell import (  # type: ignore[no-redef]
        ElidedLabel, build_shell_stylesheet, get_shell_metrics, get_shell_palette, qt_t, set_button_role,
    )
# Shared app helpers (shipped in this app's ZIP): window frame, flat sections and spacing slots
# on any hub version.
from shared._engine.components.shell_layout import build_frame, field, row, section, space, well

APP_TITLE = qt_t("local_servers.title", "Local Servers")
APP_SUBTITLE = qt_t("local_servers.subtitle", "Web servers running on this PC. Click to open.")
REFRESH_MS = 2000
MAX_VISIBLE_ROWS = 4
# Hubs from before the shared shell rebuild draw sections as cards and have no styles for
# trees, menus or check boxes and no font family; _legacy_stylesheet() fills those in there.
LEGACY_SHELL = not hasattr(get_shell_metrics(), "section_padding")
# The tree's two outer columns were spacers for the old card layout; they stay (column 0
# holds each row's key) but are hidden.
SPACER_COLUMNS = (0, 4)
STATE_TEXT = {
    "running": "Running",
    "starting": "Starting…",
    "stopped": "Stopped",
    "failed": "Failed to start",
    "unconfigured": "Not set up",
}


class Bridge(QObject):
    snapshot = Signal(object)
    probe_done = Signal()
    stopped = Signal(object, object)  # (label, pids still alive)
    start_entry = Signal(object, object)  # (entry, port) once the port holder has stopped


# --------------------------------------------------------------------------- dialogs
def _dialog_frame(dialog: QDialog, title: str, app_root: Path):
    """The shell's window frame on a dialog: title bar with only the close button, body,
    and a bottom row for [Cancel][primary]. The × closes, which rejects the dialog."""
    dialog.setWindowTitle(title)
    dialog.setWindowFlags(Qt.Dialog | Qt.FramelessWindowHint)
    dialog.setAttribute(Qt.WA_TranslucentBackground, True)
    frame = build_frame(dialog, title, "", app_root)
    for name in ("minimize_btn", "maximize_btn"):
        button = getattr(frame.header, name, None)
        if button is not None:
            button.hide()
    if hasattr(frame.header, "set_manual_visible"):
        frame.header.set_manual_visible(False)
    return frame


def _hint(text: str) -> QLabel:
    label = QLabel(text)
    label.setWordWrap(True)
    label.setObjectName("summaryText")
    return label


def _field_with_hint(label: str, control: QWidget, hint: str) -> QWidget:
    """A field (label above its control) with an explanation under the control."""
    box = field(label, control)
    box.layout().addWidget(_hint(hint))
    return box


def _inline_host(*widgets: QWidget) -> QWidget:
    """Controls on one line, as one widget for field(); the first one stretches."""
    host = QWidget()
    host.setProperty("transparentSurface", True)
    line = row()
    host.setLayout(line)
    for index, widget in enumerate(widgets):
        line.addWidget(widget, 1 if index == 0 else 0)
    return host


class EntryDialog(QDialog):
    def __init__(self, parent: QWidget, entry: Entry, title: str) -> None:
        super().__init__(parent)
        frame = _dialog_frame(self, title, parent.app_root)
        self.entry = entry
        self.name_edit = QLineEdit(entry.name)
        self.command_edit = QLineEdit(entry.command)
        self.command_edit.setPlaceholderText('e.g. npm run dev -- --port {port}')
        self.cwd_edit = QLineEdit(entry.cwd)
        browse = QPushButton("Browse…")
        set_button_role(browse, "secondary")
        browse.clicked.connect(self._browse)
        self.port_spin = QSpinBox()
        self.port_spin.setRange(0, 65535)
        self.port_spin.setSpecialValueText("Any")
        self.port_spin.setValue(entry.port)
        self.match_edit = QLineEdit("; ".join(entry.match))
        self.match_edit.setPlaceholderText("Empty: recognise by working folder")

        body, layout = section()
        layout.addWidget(field("Name", self.name_edit))
        layout.addWidget(_field_with_hint(
            "Start command", self.command_edit,
            "{port} is replaced by the port when the app starts it, so it can "
            "move to a free port if this one is taken."))
        layout.addWidget(field("Working folder", _inline_host(self.cwd_edit, browse)))
        layout.addWidget(field("Port", self.port_spin))
        layout.addWidget(_field_with_hint(
            "Recognise by", self.match_edit,
            "Text that must appear in the server's folder, program path or "
            "command line (separate several with ;). This is how a server "
            "started elsewhere is still matched to this entry."))
        frame.add_section(body)

        cancel_btn = QPushButton("Cancel")
        set_button_role(cancel_btn, "ghost")
        cancel_btn.clicked.connect(self.reject)
        save_btn = QPushButton("Save")
        set_button_role(save_btn, "primary")
        save_btn.setDefault(True)
        save_btn.clicked.connect(self._accept)
        frame.add_footer_buttons(cancel_btn, save_btn)
        frame.size_grip.hide()  # a short form: no need to resize, and the grip crowds Save
        self.setMinimumWidth(520)
        self.resize(600, self.sizeHint().height())

    def _browse(self) -> None:
        folder = QFileDialog.getExistingDirectory(self, "Working folder", self.cwd_edit.text())
        if folder:
            self.cwd_edit.setText(os.path.normpath(folder))

    def _accept(self) -> None:
        if not self.name_edit.text().strip():
            QMessageBox.warning(self, self.windowTitle(), "Give the entry a name.")
            return
        cwd = self.cwd_edit.text().strip()
        if cwd and not Path(cwd).is_dir():
            QMessageBox.warning(self, self.windowTitle(), f"Folder not found:\n{cwd}")
            return
        self.entry.name = self.name_edit.text().strip()
        self.entry.command = self.command_edit.text().strip()
        self.entry.cwd = cwd
        self.entry.port = self.port_spin.value()
        self.entry.match = [t.strip() for t in self.match_edit.text().split(";") if t.strip()]
        if self.entry.preset:
            self.entry.customized = True
        self.accept()


class LogDialog(QDialog):
    def __init__(self, parent: QWidget, title: str, path: Path) -> None:
        super().__init__(parent)
        frame = _dialog_frame(self, title, parent.app_root)
        self.resize(760, 480)
        self.path = path
        text = QPlainTextEdit(tail(path, 200) or "(empty)")
        text.setReadOnly(True)
        text.moveCursor(QTextCursor.End)
        if not LEGACY_SHELL:
            well(text)  # read-only output, like a preview
        frame.add_section(text, 1)
        open_btn = QPushButton("Open log file")
        set_button_role(open_btn, "secondary")
        open_btn.clicked.connect(lambda: _open_path(path))
        close_btn = QPushButton("Close")
        set_button_role(close_btn, "primary")
        close_btn.setDefault(True)
        close_btn.clicked.connect(self.accept)
        frame.add_footer_buttons(open_btn, close_btn)


def _app_stylesheet() -> str:
    """What the shared shell does not draw for this window: lines between the pinned rows
    (the table below splits its rows the same way), and a window background for message
    boxes, which the shell leaves to the system palette. On old hubs, see _legacy_stylesheet."""
    p = get_shell_palette()
    rules = f"""
        QFrame#entryRow {{ background: transparent; border: none; }}
        QFrame#entryRow[divider="true"] {{ border-top: 1px solid {getattr(p, "divider", p.border)}; }}
        QMessageBox {{ background: {getattr(p, "app_bg", p.window_shell_bg)}; }}
    """
    return rules + (_legacy_stylesheet() if LEGACY_SHELL else "")


def _legacy_stylesheet() -> str:
    """Old hubs only. Their shell has no styles for trees, menus or check boxes yet; these
    follow its palette. New hubs style all of this themselves."""
    p = get_shell_palette()
    m = get_shell_metrics()
    radius = getattr(m, "inner_radius", 4)
    return f"""
        QTreeWidget {{
            background: transparent;
            color: {p.text};
            border: none;
            outline: 0;
        }}
        QTreeWidget::item {{ padding: 6px 8px; border: none; border-bottom: 1px solid {p.border}; }}
        QTreeWidget::item:hover {{ background: {p.button_hover}; }}
        QTreeWidget::item:selected {{ background: {p.accent_soft}; color: {p.text}; }}
        QHeaderView {{ background: transparent; border: none; }}
        QHeaderView::section {{
            background: transparent;
            color: {p.text_muted};
            border: none;
            border-bottom: 1px solid {p.border};
            padding: 6px 8px;
        }}
        QMenu {{
            background: {p.card_bg};
            color: {p.text};
            border: 1px solid {p.border};
            padding: 4px;
        }}
        QMenu::item {{ padding: 6px 18px; border-radius: {radius}px; }}
        QMenu::item:selected {{ background: {p.accent_soft}; }}
        QMenu::item:disabled {{ color: {p.text_muted}; }}
        QMenu::separator {{ height: 1px; background: {p.border}; margin: 4px 6px; }}
        QCheckBox {{ color: {p.text}; spacing: 6px; }}
        QCheckBox::indicator {{
            width: 14px; height: 14px; border-radius: {radius}px;
            border: 1px solid {p.control_border}; background: {p.field_bg};
        }}
        QCheckBox::indicator:checked {{ background: {p.accent}; border-color: {p.accent}; }}
    """


def _open_path(path: Path | str) -> None:
    try:
        os.startfile(str(path))  # noqa: S606 - opening a folder or log the user asked for
    except OSError:
        pass


def _copy(text: str) -> None:
    QGuiApplication.clipboard().setText(text)


def _process_line(view: ServerView, with_path: bool = True) -> str:
    """Process name and pid; the exe path too where it matters (confirming a stop). The
    table leaves the path to the tooltip so the server name stays the line to read."""
    proc = view.proc
    parts = [proc.name or "unknown", f"PID {view.server.pid}"]
    if with_path and proc.exe:
        parts.append(proc.exe)
    return " · ".join(parts)


# --------------------------------------------------------------------------- entry row
class EntryRow(QFrame):
    def __init__(self, window: "MainWindow", entry_id: str) -> None:
        super().__init__()
        self.window_ref = window
        self.entry_id = entry_id
        self.view: EntryView | None = None
        self.setObjectName("entryRow")
        self.setAttribute(Qt.WA_StyledBackground, True)
        self.setProperty("divider", False)
        layout = QHBoxLayout(self)
        # Text starts where the table's cell text starts; buttons end at the section edge.
        pad = space("inline_gap")
        layout.setContentsMargins(window.row_inset, pad, 0, pad)
        layout.setSpacing(space("inline_gap"))
        text_col = QVBoxLayout()
        text_col.setSpacing(0)
        self.name_label = QLabel()
        self.name_label.setObjectName("title")
        # One line, elided, full text in the tooltip: a wrapping message made rows uneven.
        self.detail_label = ElidedLabel("")
        self.detail_label.setObjectName("summaryText")
        text_col.addWidget(self.name_label)
        text_col.addWidget(self.detail_label)
        layout.addLayout(text_col, 1)
        # Every row has the same actions, so none of them is the window's primary action.
        self.log_btn = QPushButton("Log")
        set_button_role(self.log_btn, "secondary")
        self.main_btn = QPushButton("Start")
        set_button_role(self.main_btn, "secondary")
        self.stop_btn = QPushButton("Stop")
        set_button_role(self.stop_btn, "secondary")
        self.more_btn = QPushButton("⋯")
        self.more_btn.setToolTip("More")
        self.more_btn.setAccessibleName("More")
        set_button_role(self.more_btn, "icon")
        size = space("icon_button_size")
        self.more_btn.setFixedSize(size, size)
        # The menu is opened by hand, not with setMenu(): a QPushButton menu under the
        # shell's pixel font sizes makes Qt log "QFont::setPointSize: Point size <= 0".
        self.more_menu = QMenu(self)
        for btn in (self.log_btn, self.main_btn, self.stop_btn, self.more_btn):
            layout.addWidget(btn)
        self.main_btn.clicked.connect(lambda: self.window_ref.on_entry_main(self.entry_id))
        self.stop_btn.clicked.connect(lambda: self.window_ref.on_entry_stop(self.entry_id))
        self.log_btn.clicked.connect(lambda: self.window_ref.show_log(self.entry_id))
        self.more_btn.clicked.connect(self._show_menu)
        self.more_menu.aboutToShow.connect(self._fill_menu)

    def _show_menu(self) -> None:
        self.more_menu.exec(self.more_btn.mapToGlobal(self.more_btn.rect().bottomLeft()))

    def update_view(self, view: EntryView, lan_ip: str | None) -> None:
        self.view = view
        entry = view.entry
        self.name_label.setText(entry.name)
        state = STATE_TEXT.get(view.state, view.state)
        primary = view.primary
        if view.state == "running" and primary is not None:
            ports = ", ".join(str(p) for p in sorted({s.server.port for s in view.servers}))
            moved = f" (expected {entry.port})" if entry.port and entry.port not in {s.server.port for s in view.servers} else ""
            where = "started here" if any(s.launched for s in view.servers) else "started elsewhere"
            detail = f"{state} on port {ports}{moved} · {where} · {primary.url}"
        else:
            detail = state + (f" · {view.message}" if view.message else "")
        self.detail_label.setText(detail)
        self.detail_label.setToolTip(detail)
        self.main_btn.setText("Open" if view.state == "running" else "Start")
        self.main_btn.setEnabled(view.state in ("running", "stopped", "failed"))
        self.stop_btn.setVisible(view.state in ("running", "starting"))
        self.log_btn.setVisible(self.window_ref.controller.log_path(entry.id).exists())

    def _fill_menu(self) -> None:
        menu = self.more_menu
        menu.clear()
        view = self.view
        if view is None:
            return
        primary = view.primary
        lan = primary.lan_url(self.window_ref.controller.lan_ip) if primary else None
        if primary is not None:
            menu.addAction("Copy URL", lambda: _copy(primary.url))
            if lan:
                menu.addAction("Copy LAN URL", lambda: _copy(lan))
        folder = view.entry.cwd or (primary.proc.cwd if primary else "")
        if folder:
            menu.addAction("Open folder", lambda: _open_path(folder))
        menu.addSeparator()
        menu.addAction("Edit…", lambda: self.window_ref.edit_entry(self.entry_id))
        if view.entry.preset and view.entry.customized:
            menu.addAction("Reset to hub settings", lambda: self.window_ref.reset_preset(self.entry_id))
        menu.addAction("Remove", lambda: self.window_ref.remove_entry(self.entry_id))


# --------------------------------------------------------------------------- window
class MainWindow(QMainWindow):
    def __init__(self, app_root: Path, controller: Controller, first: Snapshot | None = None) -> None:
        super().__init__()
        self.app_root = app_root
        self.controller = controller
        self.bridge = Bridge()
        self.bridge.snapshot.connect(self._apply_snapshot)
        self.bridge.probe_done.connect(self._schedule_rescan)
        self.bridge.stopped.connect(self._after_stop)
        self.bridge.start_entry.connect(self._start)
        self._scanning = False
        self._rescan_pending = False
        self._rows: dict[str, EntryRow] = {}
        self._snapshot: Snapshot | None = None
        self._open_when_running: set[str] = set()
        self._muted_brush = QBrush(QColor(get_shell_palette().text_muted))
        # Left inset of a pinned row's text, so it lines up with the table's cell text.
        self.row_inset = space("group_padding")

        self.setWindowTitle(APP_TITLE)
        self.setWindowFlags(Qt.Window | Qt.FramelessWindowHint)
        self.setAttribute(Qt.WA_TranslucentBackground, True)
        self.resize(780, 660)
        self.setMinimumSize(560, 420)
        self.setWindowIcon(_app_icon(app_root))
        self.setStyleSheet(build_shell_stylesheet() + _app_stylesheet())
        self._build_ui()

        self.timer = QTimer(self)
        self.timer.setInterval(REFRESH_MS)
        self.timer.timeout.connect(self.rescan)
        self.timer.start()
        if first is not None:
            self._apply_snapshot(first)
        else:
            self.rescan()

    # ----- layout -----
    def _build_ui(self) -> None:
        frame = build_frame(self, APP_TITLE, APP_SUBTITLE, self.app_root)
        self.frame = frame
        self.header = frame.header
        self.status = frame.status
        if not isinstance(self.status, ElidedLabel):
            # Older hubs give a plain label: wrap long messages instead of widening the window.
            self.status.setWordWrap(True)

        # Pinned: rows split by lines, no box around each.
        pinned, pinned_layout = section()
        head = self._section_head("Pinned")
        add_btn = QPushButton("Add…")
        set_button_role(add_btn, "secondary")
        add_btn.clicked.connect(self.add_entry)
        head.addWidget(add_btn)
        pinned_layout.addLayout(head)
        # Rows scroll once there are more than a few, so the server list keeps its room.
        rows_host = QWidget()
        self.rows_layout = QVBoxLayout(rows_host)
        self.rows_layout.setContentsMargins(0, 0, 0, 0)
        self.rows_layout.setSpacing(0)
        self.rows_scroll = QScrollArea()
        self.rows_scroll.setWidgetResizable(True)
        self.rows_scroll.setFrameShape(QFrame.NoFrame)
        self.rows_scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarAlwaysOff)
        self.rows_scroll.setWidget(rows_host)
        pinned_layout.addWidget(self.rows_scroll)
        self.no_entries = QLabel("Nothing pinned. Right-click a server below and choose Pin, or use Add.")
        self.no_entries.setObjectName("summaryText")
        self.no_entries.setWordWrap(True)
        pinned_layout.addWidget(self.no_entries)
        frame.add_section(pinned)

        # Running: a flat table with row dividers.
        running, list_layout = section()
        head = self._section_head("Running")
        self.count_label = QLabel("")
        self.count_label.setObjectName("summaryText")
        head.insertWidget(1, self.count_label)
        self.all_ports = QCheckBox("All ports")
        self.all_ports.setToolTip("Also show background programs and ports that are not web pages.")
        self.all_ports.toggled.connect(lambda _: self._render_list())
        head.addWidget(self.all_ports)
        refresh = QPushButton("Refresh")
        set_button_role(refresh, "secondary")
        refresh.clicked.connect(self.full_refresh)
        head.addWidget(refresh)
        list_layout.addLayout(head)
        self.tree = QTreeWidget()
        self.tree.setColumnCount(5)
        self.tree.setHeaderLabels(["", "Name", "Port", "Process", ""])
        self.tree.setRootIsDecorated(False)
        self.tree.setIndentation(0)
        self.tree.setUniformRowHeights(True)
        self.tree.setFrameShape(QFrame.NoFrame)
        header = self.tree.header()
        header.setStretchLastSection(False)
        for col, mode in ((1, QHeaderView.Stretch), (2, QHeaderView.ResizeToContents), (3, QHeaderView.Stretch)):
            header.setSectionResizeMode(col, mode)
        for col in SPACER_COLUMNS:
            self.tree.setColumnHidden(col, True)
        self.tree.setContextMenuPolicy(Qt.CustomContextMenu)
        self.tree.customContextMenuRequested.connect(self._tree_menu)
        self.tree.itemDoubleClicked.connect(lambda item, _col: self._open_item(item))
        self.tree.itemActivated.connect(lambda item, _col: self._open_item(item))
        list_layout.addWidget(self.tree, 1)
        self.empty_label = QLabel("No local web pages right now. Turn on All ports to see everything that is listening.")
        self.empty_label.setObjectName("summaryText")
        self.empty_label.setWordWrap(True)
        list_layout.addWidget(self.empty_label)
        frame.add_section(running, 1)
        # No window-level primary action: Start/Open belong to each pinned row.

    @staticmethod
    def _section_head(text: str) -> QHBoxLayout:
        """Section title on the left, the section's own controls on the right."""
        head = row()
        title = QLabel(text)
        title.setObjectName("sectionTitle")
        head.addWidget(title)
        head.addStretch(1)
        return head

    # ----- scanning -----
    def rescan(self) -> None:
        if self._scanning or self.isMinimized():
            return
        self._scanning = True

        def work() -> None:
            try:
                snap = self.controller.scan(on_probe_done=self.bridge.probe_done.emit)
            except Exception as exc:  # keep the window alive; show why the scan failed
                snap = exc
            self.bridge.snapshot.emit(snap)

        threading.Thread(target=work, name="scan", daemon=True).start()

    def full_refresh(self) -> None:
        self.controller.forget_probes()
        self.controller.refresh_presets()
        self.rescan()

    def _schedule_rescan(self) -> None:
        if not self._rescan_pending:
            self._rescan_pending = True
            QTimer.singleShot(150, self._run_pending_rescan)

    def _run_pending_rescan(self) -> None:
        self._rescan_pending = False
        if self._scanning:
            self._schedule_rescan()
            return
        self.rescan()

    def _apply_snapshot(self, snap) -> None:
        self._scanning = False
        if isinstance(snap, Exception):
            self.status.setText(f"Could not read the port list: {snap}")
            return
        self._snapshot = snap
        self._render_entries()
        self._render_list()
        for view in snap.entries:
            if view.entry.id in self._open_when_running and view.state == "running" and view.primary:
                if view.primary.is_web:
                    self._open_when_running.discard(view.entry.id)
                    webbrowser.open(view.primary.url)
                    self.status.setText(f"{view.entry.name} is running at {view.primary.url}")
            elif view.entry.id in self._open_when_running and view.state == "failed":
                self._open_when_running.discard(view.entry.id)
                self.status.setText(f"{view.entry.name} failed to start. {view.message} See Log.")

    def _render_entries(self) -> None:
        snap = self._snapshot
        if snap is None:
            return
        wanted = [v.entry.id for v in snap.entries]
        for entry_id in list(self._rows):
            if entry_id not in wanted:
                row = self._rows.pop(entry_id)
                row.setParent(None)
                row.deleteLater()
        for index, view in enumerate(snap.entries):
            row = self._rows.get(view.entry.id)
            if row is None:
                row = EntryRow(self, view.entry.id)
                self._rows[view.entry.id] = row
            if self.rows_layout.indexOf(row) != index:
                self.rows_layout.insertWidget(index, row)
            divider = index > 0
            if row.property("divider") != divider:
                row.setProperty("divider", divider)
                row.style().unpolish(row)
                row.style().polish(row)
            row.update_view(view, self.controller.lan_ip)
        self.no_entries.setVisible(not snap.entries)
        self.rows_scroll.setVisible(bool(snap.entries))
        rows = list(self._rows.values())
        if rows:
            ordered = sorted(rows, key=self.rows_layout.indexOf)[:MAX_VISIBLE_ROWS]
            self.rows_scroll.setFixedHeight(sum(r.sizeHint().height() for r in ordered))

    def _visible_servers(self) -> list[ServerView]:
        snap = self._snapshot
        if snap is None:
            return []
        if self.all_ports.isChecked():
            # Pages first, then anything else answering HTTP, then the rest, each by port.
            return sorted(snap.servers, key=lambda v: (not v.is_page, not v.is_web, v.server.port))
        return [v for v in snap.servers if v.is_page]

    def _render_list(self) -> None:
        servers = self._visible_servers()
        selected = self._selected_key()
        scroll = self.tree.verticalScrollBar().value()
        self.tree.setUpdatesEnabled(False)
        self.tree.clear()
        for view in servers:
            name = view.label if (view.probe is not None or not self.all_ports.isChecked()) else f"{view.label} …"
            item = QTreeWidgetItem(["", name, str(view.server.port), _process_line(view, with_path=False), ""])
            item.setData(0, Qt.UserRole, view.server.key)
            item.setToolTip(1, view.url if view.is_web else "Not a web page")
            item.setToolTip(3, "\n".join(p for p in (view.proc.exe, view.proc.command_text) if p))
            # One strong text level per row: the name. Port and process are secondary, and
            # rows that are not pages (shown under All ports) are secondary throughout.
            for col in ((1, 2, 3) if not view.is_page else (2, 3)):
                item.setForeground(col, self._muted_brush)
            self.tree.addTopLevelItem(item)
            if view.server.key == selected:
                item.setSelected(True)
                self.tree.setCurrentItem(item)
        self.tree.setUpdatesEnabled(True)
        self.tree.verticalScrollBar().setValue(scroll)
        self.empty_label.setVisible(not servers)
        total = len(self._snapshot.servers) if self._snapshot else 0
        pages = len([v for v in (self._snapshot.servers if self._snapshot else []) if v.is_page])
        # Next to the section title: the hub's title bar shows no count badges.
        self.count_label.setText(f"{pages} pages · {total} ports")

    def _selected_key(self):
        item = self.tree.currentItem()
        return item.data(0, Qt.UserRole) if item is not None else None

    def _view_for(self, item: QTreeWidgetItem | None) -> ServerView | None:
        if item is None or self._snapshot is None:
            return None
        key = item.data(0, Qt.UserRole)
        return next((v for v in self._snapshot.servers if v.server.key == key), None)

    def _entry_view(self, entry_id: str) -> EntryView | None:
        if self._snapshot is None:
            return None
        return next((v for v in self._snapshot.entries if v.entry.id == entry_id), None)

    # ----- list actions -----
    def _open_item(self, item: QTreeWidgetItem) -> None:
        view = self._view_for(item)
        if view is None:
            return
        if not view.is_web:
            self.status.setText(f"Port {view.server.port} did not answer as a web page.")
            return
        webbrowser.open(view.url)

    def _tree_menu(self, pos) -> None:
        item = self.tree.itemAt(pos)
        view = self._view_for(item)
        if view is None:
            return
        menu = QMenu(self)
        open_action = QAction("Open in browser", menu)
        open_action.setEnabled(view.is_web)
        open_action.triggered.connect(lambda: webbrowser.open(view.url))
        menu.addAction(open_action)
        menu.addAction("Copy URL", lambda: _copy(view.url))
        lan = view.lan_url(self.controller.lan_ip)
        if lan:
            menu.addAction("Copy LAN URL", lambda: _copy(lan))
        folder = view.proc.cwd or (os.path.dirname(view.proc.exe) if view.proc.exe else "")
        if folder:
            menu.addAction("Open folder", lambda: _open_path(folder))
        if view.proc.cmdline:
            menu.addAction("Copy command line", lambda: _copy(view.proc.command_text))
        menu.addSeparator()
        pin = QAction("Pin…", menu)
        pin.setEnabled(bool(view.proc.cmdline))
        pin.triggered.connect(lambda: self.pin_server(view))
        menu.addAction(pin)
        menu.addAction("Stop process…", lambda: self.stop_server(view))
        menu.exec(self.tree.viewport().mapToGlobal(pos))

    def pin_server(self, view: ServerView) -> None:
        entry = entry_from_process(view.proc, view.label, view.server.port)
        if EntryDialog(self, entry, "Pin server").exec() == QDialog.Accepted:
            self.controller.save_entry(entry)
            self.rescan()

    def stop_server(self, view: ServerView) -> None:
        if not self._confirm_stop([view]):
            return
        label = view.label

        def work() -> None:
            ok = self.controller.stop_server(view)
            self.bridge.stopped.emit(label, [] if ok else [view.server.pid])

        threading.Thread(target=work, name="stop", daemon=True).start()
        self.status.setText(f"Stopping {label}…")

    def _confirm_stop(self, views: list[ServerView]) -> bool:
        lines = "\n".join(f"• {_process_line(v)}" for v in views)
        answer = QMessageBox.question(
            self, APP_TITLE,
            "This server was not started from Local Servers. Stop this process?\n\n"
            f"{lines}\n\nOnly this process is stopped. Unsaved work in it is lost.",
            QMessageBox.Yes | QMessageBox.No, QMessageBox.No,
        )
        return answer == QMessageBox.Yes

    def _after_stop(self, label, survivors) -> None:
        if survivors:
            self.status.setText(f"Could not stop {label} (PID {', '.join(map(str, survivors))}). "
                                "It may need administrator rights.")
        else:
            self.status.setText(f"Stopped {label}.")
        self.rescan()

    # ----- entry actions -----
    def on_entry_main(self, entry_id: str) -> None:
        view = self._entry_view(entry_id)
        if view is None:
            return
        if view.state == "running":
            if view.primary is not None:
                webbrowser.open(view.primary.url)
            return
        self.controller.dismiss_failure(entry_id)
        plan = self.controller.plan_start(view)
        self._carry_out(view, plan)

    def _carry_out(self, view: EntryView, plan: StartPlan) -> None:
        entry = view.entry
        if plan.action == "open":
            if view.primary is not None:
                webbrowser.open(view.primary.url)
            return
        if plan.action == "cannot":
            QMessageBox.information(self, entry.name, plan.message)
            return
        if plan.action == "start":
            self._start(entry, plan.port)
            return
        box = QMessageBox(self)
        box.setWindowTitle(entry.name)
        box.setIcon(QMessageBox.Warning)
        alt_btn = stop_btn = None
        if plan.action == "conflict":
            holder = plan.holder
            who = _process_line(holder) if holder is not None else "another program"
            box.setText(f"Port {plan.port} is already in use by:\n{who}")
            if holder is not None:
                stop_btn = box.addButton(f"Stop it and start {entry.name}", QMessageBox.DestructiveRole)
        else:
            box.setText(plan.message)
        if plan.alternative:
            alt_btn = box.addButton(f"Start on port {plan.alternative}", QMessageBox.AcceptRole)
        elif not entry.has_port_placeholder:
            box.setInformativeText("Add {port} to the start command (Edit) to let it move to a free port.")
        box.addButton(QMessageBox.Cancel)
        box.exec()
        clicked = box.clickedButton()
        if clicked is not None and clicked is alt_btn:
            self._start(entry, plan.alternative)
        elif clicked is not None and clicked is stop_btn and plan.holder is not None:
            if not plan.holder.launched and not self._confirm_stop([plan.holder]):
                return
            holder = plan.holder

            def work() -> None:
                ok = self.controller.stop_server(holder)
                self.bridge.stopped.emit(holder.label, [] if ok else [holder.server.pid])
                if ok:
                    self.bridge.start_entry.emit(entry, plan.port)

            threading.Thread(target=work, name="stop", daemon=True).start()

    def _start(self, entry: Entry, port: int | None) -> None:
        try:
            self.controller.start(entry, port)
        except Exception as exc:
            QMessageBox.warning(self, entry.name, f"Could not start:\n{exc}")
            return
        self._open_when_running.add(entry.id)
        self.status.setText(f"Starting {entry.name}" + (f" on port {port}…" if port else "…"))
        self.rescan()

    def on_entry_stop(self, entry_id: str) -> None:
        view = self._entry_view(entry_id)
        if view is None:
            return
        outside = [s for s in view.servers if not s.launched]
        if outside and not self._confirm_stop(outside):
            return
        self._open_when_running.discard(entry_id)

        def work() -> None:
            survivors = self.controller.stop_entry(view)
            self.bridge.stopped.emit(view.entry.name, survivors)

        threading.Thread(target=work, name="stop", daemon=True).start()
        self.status.setText(f"Stopping {view.entry.name}…")

    def show_log(self, entry_id: str) -> None:
        entry = self.controller.store.get(entry_id)
        if entry is not None:
            LogDialog(self, f"{entry.name} log", self.controller.log_path(entry_id)).exec()

    def add_entry(self) -> None:
        entry = Entry(id=new_entry_id(), name="")
        if EntryDialog(self, entry, "Add server").exec() == QDialog.Accepted:
            self.controller.save_entry(entry)
            self.rescan()

    def edit_entry(self, entry_id: str) -> None:
        entry = self.controller.store.get(entry_id)
        if entry is None:
            return
        draft = Entry(**{**entry.__dict__, "match": list(entry.match)})
        if EntryDialog(self, draft, f"Edit {entry.name}").exec() == QDialog.Accepted:
            self.controller.save_entry(draft)
            self.rescan()

    def reset_preset(self, entry_id: str) -> None:
        entry = self.controller.store.get(entry_id)
        if entry is None:
            return
        entry.customized = False
        self.controller.refresh_presets()
        self.controller.store.save()
        self.rescan()

    def remove_entry(self, entry_id: str) -> None:
        entry = self.controller.store.get(entry_id)
        if entry is None:
            return
        answer = QMessageBox.question(self, APP_TITLE, f"Remove {entry.name} from Pinned? "
                                      "A running server keeps running.", QMessageBox.Yes | QMessageBox.No)
        if answer == QMessageBox.Yes:
            self.controller.remove_entry(entry_id)
            self.rescan()

    def closeEvent(self, event) -> None:
        self.timer.stop()
        self.controller.close()
        super().closeEvent(event)


APP_USER_MODEL_ID = "ContextUp.LocalServers"


def _set_taskbar_identity() -> None:
    """Started through pythonw, Windows groups the window under python and shows Python's
    icon (or none). Its own AppUserModelID makes the taskbar use this app's icon."""
    if os.name != "nt":
        return
    try:
        import ctypes
        ctypes.windll.shell32.SetCurrentProcessExplicitAppUserModelID(APP_USER_MODEL_ID)
    except Exception:
        pass


def ui_font(base: QFont) -> QFont:
    """Old hubs only (new hubs set the font family in the shell stylesheet).
    Segoe UI for Latin text, Malgun Gothic for Hangul. Korean Windows defaults the whole
    UI to Malgun Gothic, whose Latin letters are less crisp and which draws the path
    separator "\\" as "₩"; this window is mostly paths, ports and process names."""
    font = QFont(base)
    font.setFamilies(["Segoe UI", "Malgun Gothic"])
    font.setHintingPreference(QFont.PreferFullHinting)
    return font


def _app_icon(app_root: Path) -> QIcon:
    icon = QIcon()
    for name in ("icon.ico", "icon.png"):
        path = app_root / name
        if path.exists():
            icon.addFile(str(path))
    return icon


def run(app_root: Path, store_path: Path, log_dir: Path, hub_root: Path | None) -> int:
    _set_taskbar_identity()
    app = QApplication.instance() or QApplication([])
    app.setApplicationName("Local Servers")
    if not hasattr(get_shell_metrics(), "font_family"):
        app.setFont(ui_font(app.font()))
    icon = _app_icon(app_root)
    if not icon.isNull():
        app.setWindowIcon(icon)
    controller = Controller(store_path, log_dir, hub_root)
    # One scan before the window is shown, so it opens with the list already filled.
    try:
        controller.scan()
        controller.wait_for_probes(0.7)
        first = controller.scan()
    except Exception:
        first = None
    window = MainWindow(app_root, controller, first)
    if controller.store.load_error:
        window.status.setText(controller.store.load_error)
    window.show()
    return app.exec()

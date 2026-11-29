from __future__ import annotations

from pathlib import Path
from typing import Any

from contexthub.ui.qt.shell import (
    build_shell_stylesheet,
    qt_t,
    resolve_app_icon,
    set_button_role,
)
from shared._engine.components.icon_button import build_icon_button
from shared._engine.components.shell_layout import build_frame, space, well

try:
    from PySide6.QtCore import QPoint, Qt, Signal
    from PySide6.QtGui import QIcon
    from PySide6.QtWidgets import (
        QAbstractItemView,
        QDialog,
        QFileDialog,
        QFrame,
        QHBoxLayout,
        QLabel,
        QListWidget,
        QListWidgetItem,
        QPushButton,
        QVBoxLayout,
        QWidget,
    )
except ImportError as exc:  # pragma: no cover
    raise ImportError("PySide6 is required for subtitle_qc components.") from exc


class ServiceBridge(QWidget):
    updated = Signal(dict)


class MediaPreviewHost(QFrame):
    """The video preview: a well (darker, with a border) that the video fills."""

    def __init__(self, video_widget: QWidget | None = None) -> None:
        super().__init__()
        well(self)
        self._video_widget = video_widget
        if self._video_widget is not None:
            self._video_widget.setParent(self)
            self._video_widget.hide()
        self.placeholder = QLabel(qt_t("meeting_notes.no_media", "Select a meeting file"), self)
        self.placeholder.setObjectName("summaryText")
        self.placeholder.setAlignment(Qt.AlignCenter)
        self.placeholder.setWordWrap(True)

    def set_video_mode(self, enabled: bool) -> None:
        has_video = enabled and self._video_widget is not None
        if self._video_widget is not None:
            self._video_widget.setVisible(has_video)
        self.placeholder.setVisible(not has_video)

    def set_placeholder_text(self, text: str) -> None:
        self.placeholder.setText(text)

    def resizeEvent(self, event) -> None:  # noqa: N802
        super().resizeEvent(event)
        # Inset by the well's 1px border so the video never paints over it.
        rect = self.rect().adjusted(1, 1, -1, -1)
        if self._video_widget is not None:
            self._video_widget.setGeometry(rect)
        self.placeholder.setGeometry(rect)


class QueueDialog(QDialog):
    def __init__(self, parent: QWidget, service: Any, app_title: str) -> None:
        super().__init__(parent)
        self.service = service
        self.app_title = app_title
        self._drag_offset: QPoint | None = None
        self.setWindowTitle("Meeting Queue")
        self.setModal(True)
        self.resize(540, 600)
        self.setMinimumSize(440, 420)
        self.setObjectName("queueDialog")
        self.setWindowFlags(Qt.Dialog | Qt.FramelessWindowHint)
        self.setAttribute(Qt.WA_TranslucentBackground, True)
        self.setStyleSheet(build_shell_stylesheet())

        app_root = Path(parent.app_root) if hasattr(parent, "app_root") else None
        icon_path = resolve_app_icon(app_root) if app_root else None
        icon = QIcon(str(icon_path)) if icon_path else QIcon()
        if not icon.isNull():
            self.setWindowIcon(icon)

        # Same frame as the main window: title bar, body, bottom row. No gutter around it.
        frame = build_frame(self, "Meeting Queue", "", app_root or Path.cwd())
        self.app_frame = frame
        header = frame.header
        header.open_webui_btn.hide()
        if hasattr(header, "set_manual_visible"):
            header.set_manual_visible(False)
        else:
            header.header_action_btn.hide()
        # A modal dialog has nothing to minimize to; keep only the close button.
        header.minimize_btn.hide()
        header.maximize_btn.hide()
        self.min_btn = header.minimize_btn
        self.max_btn = header.maximize_btn
        self.title_close_btn = header.close_btn

        hint = QLabel("Select recordings for batch transcription or switch the current meeting.")
        hint.setObjectName("summaryText")
        hint.setWordWrap(True)
        frame.add_section(hint)

        list_row = QHBoxLayout()
        list_row.setContentsMargins(0, 0, 0, 0)
        list_row.setSpacing(space("inline_gap"))
        self.list_widget = QListWidget()  # a well, from the shell's list style
        self.list_widget.setSelectionMode(QAbstractItemView.SingleSelection)
        list_row.addWidget(self.list_widget, 1)
        list_actions = QVBoxLayout()
        list_actions.setContentsMargins(0, 0, 0, 0)
        list_actions.setSpacing(space("inline_gap"))
        self.add_btn = build_icon_button("Import recordings", "plus", "icon", is_icon_only=True)
        self.remove_btn = build_icon_button("Remove selected recording", "trash-2", "icon", is_icon_only=True)
        list_actions.addWidget(self.add_btn)
        list_actions.addWidget(self.remove_btn)
        list_actions.addStretch(1)
        list_row.addLayout(list_actions)
        frame.body.addLayout(list_row, 1)

        self.action_close_btn = QPushButton("Close")
        set_button_role(self.action_close_btn, "secondary")
        frame.add_footer_buttons(self.action_close_btn)

        self.add_btn.clicked.connect(self._add_files)
        self.remove_btn.clicked.connect(self._remove_selected)
        self.list_widget.itemSelectionChanged.connect(self._apply_selection)
        self.action_close_btn.clicked.connect(self.accept)
        self.refresh()

    def refresh(self) -> None:
        self.list_widget.blockSignals(True)
        self.list_widget.clear()
        selected = self.service.state.selected_asset
        selected_row = -1
        for index, asset in enumerate(self.service.state.queued_assets):
            item = QListWidgetItem(f"{asset.path.name}\n{asset.status.capitalize()} · {asset.confidence_summary}")
            item.setToolTip(str(asset.path))
            self.list_widget.addItem(item)
            if selected is not None and asset.path == selected:
                selected_row = index
        if selected_row >= 0:
            self.list_widget.setCurrentRow(selected_row)
        self.list_widget.blockSignals(False)
        count = self.list_widget.count()
        self.app_frame.status.setText(f"{count} recording{'s' if count != 1 else ''}" if count else "No recordings yet")
        self.remove_btn.setEnabled(count > 0)

    def _apply_selection(self) -> None:
        row = self.list_widget.currentRow()
        if 0 <= row < len(self.service.state.queued_assets):
            self.service.set_selected_asset(self.service.state.queued_assets[row].path)

    def _add_files(self) -> None:
        filters = "Media Files (*.mp4 *.mov *.avi *.mkv *.webm *.mp3 *.wav *.m4a *.flac *.ogg)"
        paths, _ = QFileDialog.getOpenFileNames(self, self.app_title, str(Path.home()), filters)
        if paths:
            self.service.add_inputs([Path(path) for path in paths])
            self.refresh()

    def _remove_selected(self) -> None:
        row = self.list_widget.currentRow()
        if row >= 0:
            self.service.remove_input_at(row)
            self.refresh()

    def mousePressEvent(self, event) -> None:  # noqa: N802
        if event.button() == Qt.LeftButton:
            self._drag_offset = event.globalPosition().toPoint() - self.frameGeometry().topLeft()
            event.accept()
            return
        super().mousePressEvent(event)

    def mouseMoveEvent(self, event) -> None:  # noqa: N802
        if self._drag_offset is not None and event.buttons() & Qt.LeftButton and not self.isMaximized():
            self.move(event.globalPosition().toPoint() - self._drag_offset)
            event.accept()
            return
        super().mouseMoveEvent(event)

    def mouseReleaseEvent(self, event) -> None:  # noqa: N802
        self._drag_offset = None
        super().mouseReleaseEvent(event)

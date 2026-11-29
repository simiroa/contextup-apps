from __future__ import annotations

try:
    from PySide6.QtCore import Signal
    from PySide6.QtWidgets import (
        QCheckBox,
        QComboBox,
        QHBoxLayout,
        QLabel,
        QLineEdit,
        QPushButton,
        QVBoxLayout,
        QWidget,
    )
except ImportError as exc:  # pragma: no cover
    raise ImportError("PySide6 is required for audio_toolbox run widget.") from exc

from contexthub.ui.qt.shell import set_button_role, set_transparent_surface
from shared._engine.components.icon_button import build_icon_button
from shared._engine.components.shell_layout import field, section, space


def _strip(*widgets: QWidget, stretches: tuple[int, ...] = ()) -> QWidget:
    """Controls on one line, wrapped in a transparent widget so a field() can hold them."""
    host = QWidget()
    set_transparent_surface(host)
    layout = QHBoxLayout(host)
    layout.setContentsMargins(0, 0, 0, 0)
    layout.setSpacing(space("inline_gap"))
    for index, widget in enumerate(widgets):
        layout.addWidget(widget, stretches[index] if index < len(stretches) else 0)
    return host


def _segment(text: str, tooltip: str) -> QPushButton:
    """One cell of the output-location switch (checked = selected)."""
    button = QPushButton(text)
    button.setToolTip(tooltip)
    button.setCheckable(True)
    set_button_role(button, "segment")
    return button


class AudioRunWidget(QWidget):
    """The Output section: where results go, the export format and the trim range.

    It is always shown (it used to fold out behind a small chevron button). Run task is
    the window's primary button in the frame's bottom row, next to the status text.
    """

    browse_requested = Signal()
    source_requested = Signal()
    task_folder_requested = Signal()
    custom_requested = Signal()

    def __init__(self) -> None:
        super().__init__()
        set_transparent_surface(self)
        outer = QVBoxLayout(self)
        outer.setContentsMargins(0, 0, 0, 0)
        outer.setSpacing(0)
        card, layout = section("Output")
        outer.addWidget(card)

        self.source_btn = _segment("Source folder", "Next to each input file")
        self.task_folder_btn = _segment("Task folder", "In a Separated_Audio folder next to each input file")
        self.custom_btn = _segment("Custom", "In the folder below")
        self.source_btn.clicked.connect(self.source_requested.emit)
        self.task_folder_btn.clicked.connect(self.task_folder_requested.emit)
        self.custom_btn.clicked.connect(self.custom_requested.emit)
        modes = _strip(self.source_btn, self.task_folder_btn, self.custom_btn, stretches=(1, 1, 1))

        self.export_format_combo = QComboBox()
        self.export_format_combo.setMinimumWidth(120)
        self.format_field = field("Format", self.export_format_combo)

        top = QHBoxLayout()
        top.setContentsMargins(0, 0, 0, 0)
        top.setSpacing(space("row_gap"))
        top.addWidget(field("Save to", modes), 1)
        top.addWidget(self.format_field, 0)
        layout.addLayout(top)

        self.output_dir_edit = QLineEdit()
        self.output_dir_edit.setPlaceholderText("Choose a folder or type a path")
        self.browse_btn = build_icon_button("Browse", icon_name="folder-open", role="secondary")
        self.browse_btn.setToolTip("Choose the custom output folder")
        self.browse_btn.clicked.connect(self.browse_requested.emit)
        layout.addWidget(field("Custom folder", _strip(self.output_dir_edit, self.browse_btn, stretches=(1, 0))))

        self.trim_check = QCheckBox("Trim selection")
        self.trim_start_edit = QLineEdit()
        self.trim_start_edit.setPlaceholderText("Start 0:00")
        self.trim_end_edit = QLineEdit()
        self.trim_end_edit.setPlaceholderText("End 0:30")
        trim_row = QHBoxLayout()
        trim_row.setContentsMargins(0, 0, 0, 0)
        trim_row.setSpacing(space("inline_gap"))
        trim_row.addWidget(self.trim_check, 0)
        trim_row.addWidget(self.trim_start_edit, 1)
        trim_row.addWidget(self.trim_end_edit, 1)
        layout.addLayout(trim_row)

        self.trim_hint = QLabel("Leave blank for start or end. Example: 0:12.5 or 1:02:03")
        self.trim_hint.setObjectName("summaryText")
        self.trim_hint.setWordWrap(True)
        layout.addWidget(self.trim_hint)

        self.set_trim_enabled(False)

    def set_trim_enabled(self, enabled: bool) -> None:
        self.trim_check.setChecked(enabled)
        self.trim_start_edit.setEnabled(enabled)
        self.trim_end_edit.setEnabled(enabled)
        self.trim_hint.setVisible(enabled)

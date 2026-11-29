from __future__ import annotations

try:
    from PySide6.QtWidgets import QCheckBox, QHBoxLayout, QLabel, QLineEdit, QVBoxLayout, QWidget
except ImportError as exc:  # pragma: no cover
    raise ImportError("PySide6 is required for audio_toolbox run widget.") from exc

from contexthub.ui.qt.shell import set_transparent_surface
from shared._engine.components.shell_layout import space


class AudioTrimWidget(QWidget):
    """The trim range, part of the task settings.

    Where results go and in which format is not set here: the window's bottom row holds an
    output button (shared/_engine/components/output_button.py) next to Run task.
    """

    def __init__(self) -> None:
        super().__init__()
        set_transparent_surface(self)
        layout = QVBoxLayout(self)
        layout.setContentsMargins(0, 0, 0, 0)
        layout.setSpacing(space("label_gap"))

        self.trim_check = QCheckBox("Trim selection")
        self.trim_start_edit = QLineEdit()
        self.trim_start_edit.setPlaceholderText("Start 0:00")
        self.trim_end_edit = QLineEdit()
        self.trim_end_edit.setPlaceholderText("End 0:30")
        row = QHBoxLayout()
        row.setContentsMargins(0, 0, 0, 0)
        row.setSpacing(space("inline_gap"))
        row.addWidget(self.trim_check, 0)
        row.addWidget(self.trim_start_edit, 1)
        row.addWidget(self.trim_end_edit, 1)
        layout.addLayout(row)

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


# Older name kept for anything that still imports it.
AudioRunWidget = AudioTrimWidget

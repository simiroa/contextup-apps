from __future__ import annotations

from dataclasses import dataclass

from contexthub.ui.qt.shell import set_transparent_surface
from features.audio.audio_toolbox_tasks import (
    SEPARATOR_MODELS,
    SEPARATOR_STEM_MODES,
)

try:
    from PySide6.QtCore import Qt
    from PySide6.QtWidgets import (
        QComboBox,
        QFrame,
        QScrollArea,
        QSizePolicy,
        QSpinBox,
        QStackedWidget,
        QVBoxLayout,
        QWidget,
        QLabel,
    )
except ImportError as exc:  # pragma: no cover
    raise ImportError("PySide6 is required for audio_toolbox panels.") from exc


@dataclass
class AudioToolboxPanels:
    task_stack: QStackedWidget
    model_combo: QComboBox
    stem_mode_combo: QComboBox
    chunk_spin: QSpinBox


def build_option_panels() -> AudioToolboxPanels:
    task_stack = QStackedWidget()

    model_combo = QComboBox()
    model_combo.addItems(SEPARATOR_MODELS)
    stem_mode_combo = QComboBox()
    stem_mode_combo.addItems(SEPARATOR_STEM_MODES)
    chunk_spin = QSpinBox()
    chunk_spin.setRange(0, 3600)
    chunk_spin.setSingleStep(60)
    chunk_spin.setSuffix(" sec")
    chunk_spin.setToolTip("Use a chunk duration for long files to reduce peak memory usage.")
    task_stack.addWidget(
        _build_scroll_panel(
            (
                ("Model", model_combo),
                ("Stem Mode", stem_mode_combo),
                ("Chunking", chunk_spin),
            )
        )
    )

    return AudioToolboxPanels(
        task_stack=task_stack,
        model_combo=model_combo,
        stem_mode_combo=stem_mode_combo,
        chunk_spin=chunk_spin,
    )


def _build_scroll_panel(fields: tuple[tuple[str, QWidget], ...], extra_widgets: tuple[QWidget, ...] = ()) -> QWidget:
    panel = QWidget()
    set_transparent_surface(panel)
    layout = QVBoxLayout(panel)
    layout.setContentsMargins(0, 0, 0, 0)
    layout.setSpacing(10)
    for label, widget in fields:
        layout.addWidget(_field_block(label, widget))
    for widget in extra_widgets:
        layout.addWidget(widget)
    layout.addStretch(1)

    scroll = QScrollArea()
    scroll.setWidgetResizable(True)
    scroll.setFrameShape(QFrame.NoFrame)
    scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarAlwaysOff)
    set_transparent_surface(scroll.viewport())
    set_transparent_surface(panel)
    scroll.setWidget(panel)
    return scroll


def _field_block(label: str, widget: QWidget) -> QWidget:
    block = QWidget()
    set_transparent_surface(block)
    block.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Maximum)
    layout = QVBoxLayout(block)
    layout.setContentsMargins(0, 0, 0, 0)
    layout.setSpacing(6)
    title = QLabel(label)
    title.setObjectName("eyebrow")
    title.setMinimumHeight(16)
    layout.addWidget(title)
    widget.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Fixed)
    widget.setMinimumHeight(max(widget.minimumHeight(), 38))
    layout.addWidget(widget)
    return block

from __future__ import annotations

from dataclasses import dataclass

from contexthub.ui.qt.shell import set_transparent_surface
from features.audio.audio_toolbox_tasks import (
    SEPARATOR_MODELS,
    SEPARATOR_STEM_MODES,
)
from shared._engine.components.shell_layout import field, space

try:
    from PySide6.QtWidgets import (
        QComboBox,
        QHBoxLayout,
        QSpinBox,
        QStackedWidget,
        QVBoxLayout,
        QWidget,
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
    # The shell's spin box comes out 40 tall (its step buttons); match the combos beside it.
    chunk_spin.setFixedHeight(space("control_height"))
    task_stack.addWidget(_build_separation_page(model_combo, stem_mode_combo, chunk_spin))

    return AudioToolboxPanels(
        task_stack=task_stack,
        model_combo=model_combo,
        stem_mode_combo=stem_mode_combo,
        chunk_spin=chunk_spin,
    )


def _build_separation_page(model_combo: QComboBox, stem_mode_combo: QComboBox, chunk_spin: QSpinBox) -> QWidget:
    """Model on its own row (the names are long), stem mode and chunking side by side."""
    page = QWidget()
    # The page sits in a flat section, so it shows the window surface behind it.
    set_transparent_surface(page)
    layout = QVBoxLayout(page)
    layout.setContentsMargins(0, 0, 0, 0)
    layout.setSpacing(space("row_gap"))
    layout.addWidget(field("Model", model_combo))

    pair = QHBoxLayout()
    pair.setContentsMargins(0, 0, 0, 0)
    pair.setSpacing(space("row_gap"))  # the gap between fields, across as well as down
    pair.addWidget(field("Stem mode", stem_mode_combo), 1)
    pair.addWidget(field("Chunking", chunk_spin), 1)
    layout.addLayout(pair)
    return page

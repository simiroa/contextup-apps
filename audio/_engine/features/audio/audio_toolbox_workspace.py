from __future__ import annotations

from PySide6.QtCore import Qt
from PySide6.QtWidgets import QHBoxLayout, QLabel, QListWidget, QSizePolicy, QSlider, QVBoxLayout

from contexthub.ui.qt.shell import ElidedLabel, qt_t
from shared._engine.components.icon_button import build_icon_button
from shared._engine.components.shell_layout import panel, section, space


def _elided(text: str, object_name: str) -> ElidedLabel:
    label = ElidedLabel(text)
    label.setObjectName(object_name)
    # Ignored: the layout gives the label its width instead of the label asking for its full text.
    label.setSizePolicy(QSizePolicy.Ignored, QSizePolicy.Preferred)
    return label


def build_player_card() -> dict[str, object]:
    """The selected file and its transport, as a flat section around one panel."""
    card, layout = section("Selected audio")

    player, player_layout = panel()
    names = QVBoxLayout()
    names.setContentsMargins(0, 0, 0, 0)
    names.setSpacing(space("label_gap"))
    now_playing = _elided("No selection", "title")
    audio_path = _elided("", "summaryText")
    names.addWidget(now_playing)
    names.addWidget(audio_path)
    player_layout.addLayout(names)

    transport = QHBoxLayout()
    transport.setContentsMargins(0, 0, 0, 0)
    transport.setSpacing(space("inline_gap"))
    play_btn = build_icon_button("Play", icon_name="play", role="icon", is_icon_only=True)
    pause_btn = build_icon_button("Pause", icon_name="pause", role="icon", is_icon_only=True)
    position_slider = QSlider(Qt.Horizontal)
    position_slider.setRange(0, 0)
    time_label = QLabel("0:00 / 0:00")
    time_label.setObjectName("muted")
    transport.addWidget(play_btn, 0)
    transport.addWidget(pause_btn, 0)
    transport.addWidget(position_slider, 1)
    transport.addWidget(time_label, 0)
    player_layout.addLayout(transport)
    layout.addWidget(player)

    return {
        "card": card,
        "now_playing": now_playing,
        "audio_path": audio_path,
        "play_btn": play_btn,
        "pause_btn": pause_btn,
        "time_label": time_label,
        "position_slider": position_slider,
    }


def build_queue_card() -> dict[str, object]:
    """The input list (a well, from the shell's list style) and its actions."""
    card, layout = section("Queued audio")

    file_list = QListWidget()
    file_list.setMinimumHeight(120)
    layout.addWidget(file_list, 1)

    action_row = QHBoxLayout()
    action_row.setContentsMargins(0, 0, 0, 0)
    action_row.setSpacing(space("inline_gap"))
    add_btn = build_icon_button(qt_t("audio_toolbox.add", "Add"), icon_name="plus", role="secondary")
    add_btn.setToolTip("Add audio files")
    remove_btn = build_icon_button(qt_t("audio_toolbox.remove", "Remove"), icon_name="x", role="secondary")
    remove_btn.setToolTip("Remove the selected file")
    clear_btn = build_icon_button(qt_t("audio_toolbox.clear", "Clear"), icon_name="trash-2", role="secondary")
    clear_btn.setToolTip("Remove every file")
    for button in (add_btn, remove_btn, clear_btn):
        action_row.addWidget(button)
    action_row.addStretch(1)
    layout.addLayout(action_row)

    return {
        "card": card,
        "file_list": file_list,
        "add_btn": add_btn,
        "remove_btn": remove_btn,
        "clear_btn": clear_btn,
    }

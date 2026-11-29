from __future__ import annotations

import sys
from pathlib import Path

from contexthub.ui.qt.shell import (
    build_shell_stylesheet,
    qt_t,
    set_transparent_surface,
)
from shared._engine.components.icon_button import build_icon_button
from shared._engine.components.shell_layout import build_frame, field, section, space
from shared._engine.runtime.base_window import BaseAppWindow
from shared._engine.runtime.service_bridge import ServiceBridge
from features.audio.audio_toolbox_panels import build_option_panels
from features.audio.audio_toolbox_run_widget import AudioRunWidget
from features.audio.audio_toolbox_workspace import build_player_card, build_queue_card
from features.audio.audio_toolbox_service import AudioToolboxService
from features.audio.audio_toolbox_state import AudioToolboxState
from features.audio.audio_toolbox_tasks import (
    TASK_EXTRACT_BGM,
    TASK_EXTRACT_VOICE,
    TASK_LABELS,
    export_formats_for_task,
)

try:
    from PySide6.QtCore import Qt
    from PySide6.QtWidgets import (
        QApplication,
        QComboBox,
        QFileDialog,
        QFrame,
        QHBoxLayout,
        QListWidgetItem,
        QMessageBox,
        QScrollArea,
        QSizePolicy,
        QVBoxLayout,
        QWidget,
    )
    from PySide6.QtCore import QUrl
    from PySide6.QtMultimedia import QAudioOutput, QMediaPlayer
except ImportError as exc:  # pragma: no cover
    raise ImportError("PySide6 is required for audio_toolbox.") from exc


APP_ID = "audio_toolbox"
APP_TITLE = qt_t("audio_toolbox.title", "Audio Toolbox")
APP_SUBTITLE = qt_t(
    "audio_toolbox.subtitle",
    "Unified audio processing shell for separation, normalization, and conversion.",
)
FILTER_TEXT = "Audio Files (*.wav *.mp3 *.ogg *.flac *.m4a *.aac *.wma);;All Files (*.*)"


class AudioToolboxWindow(BaseAppWindow):
    APP_ID = "audio_toolbox"

    def __init__(self, state: AudioToolboxState, app_root: str | Path) -> None:
        super().__init__(app_root, frameless=False)
        self.state = state
        self.bridge = ServiceBridge()
        self.bridge.updated.connect(self._on_service_update)
        self.service = AudioToolboxService(self.state, on_update=self.bridge.emit_update)
        self.media_player = QMediaPlayer(self)
        self.audio_output = QAudioOutput(self)
        self.media_player.setAudioOutput(self.audio_output)
        self.audio_output.setVolume(0.8)
        self._duration_ms = 0

        self.setWindowTitle(APP_TITLE)
        self.setWindowFlags(Qt.Window | Qt.FramelessWindowHint | Qt.NoDropShadowWindowHint)
        self.resize(1180, 780)
        self.setMinimumSize(860, 600)
        self.setStyleSheet(build_shell_stylesheet())

        self._build_ui()
        self._bind_actions()
        self._sync_controls_from_state()
        self._refresh_all()

    def _build_ui(self) -> None:
        frame = build_frame(self, APP_TITLE, APP_SUBTITLE, self.app_root)
        self.frame = frame
        self.header_surface = frame.header
        self.window_shell = frame.shell
        self.size_grip = frame.size_grip
        # The file count and run state live in the bottom row's status text, not in title-bar
        # badges (older hubs show those badges only when asked to, so ask for none).
        self.header_surface.set_header_visibility(show_asset_count=False, show_runtime_status=False)

        columns = QHBoxLayout()
        columns.setContentsMargins(0, 0, 0, 0)
        columns.setSpacing(space("section_gap"))
        columns.addWidget(self._build_left_panel(), 10)
        columns.addWidget(self._build_right_panel(), 13)
        frame.body.addLayout(columns, 1)

        # Status on the left of the bottom row, the one primary action on the right.
        self.status_label = frame.status
        # Ignored: a long status never widens the window (older hubs use a plain QLabel here).
        self.status_label.setSizePolicy(QSizePolicy.Ignored, QSizePolicy.Preferred)
        self.run_btn = build_icon_button(qt_t("audio_toolbox.run", "Run task"), icon_name="play", role="primary")
        frame.add_footer_buttons(self.run_btn)

    def _build_left_panel(self) -> QWidget:
        panel = QWidget()
        set_transparent_surface(panel)
        layout = QVBoxLayout(panel)
        layout.setContentsMargins(0, 0, 0, 0)
        layout.setSpacing(space("section_gap"))

        player = build_player_card()
        self.now_playing = player["now_playing"]
        self.audio_path = player["audio_path"]
        self.play_btn = player["play_btn"]
        self.pause_btn = player["pause_btn"]
        self.time_label = player["time_label"]
        self.position_slider = player["position_slider"]
        layout.addWidget(player["card"], 0)

        queue = build_queue_card()
        self.file_list = queue["file_list"]
        self.add_btn = queue["add_btn"]
        self.remove_btn = queue["remove_btn"]
        self.clear_btn = queue["clear_btn"]
        layout.addWidget(queue["card"], 1)
        return panel

    def _build_right_panel(self) -> QWidget:
        """Task settings and Output, two flat sections that scroll when the window is short."""
        content = QWidget()
        set_transparent_surface(content)
        layout = QVBoxLayout(content)
        layout.setContentsMargins(0, 0, 0, 0)
        layout.setSpacing(space("section_gap"))

        task_section, task_layout = section(qt_t("audio_toolbox.task_settings", "Task settings"))
        self.task_combo = QComboBox()
        for task_id, label in TASK_LABELS.items():
            self.task_combo.addItem(label, task_id)
        task_layout.addWidget(field("Task", self.task_combo))

        panels = build_option_panels()
        self.task_stack = panels.task_stack
        self.model_combo = panels.model_combo
        self.stem_mode_combo = panels.stem_mode_combo
        self.chunk_spin = panels.chunk_spin
        task_layout.addWidget(self.task_stack)
        layout.addWidget(task_section)

        self.output_settings = AudioRunWidget()
        layout.addWidget(self.output_settings)
        layout.addStretch(1)

        scroll = QScrollArea()
        scroll.setWidgetResizable(True)
        scroll.setFrameShape(QFrame.NoFrame)
        scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarAlwaysOff)
        set_transparent_surface(scroll.viewport())
        scroll.setWidget(content)
        # Never squeeze the fields narrower than they fit (there is no horizontal scroll bar).
        scroll.setMinimumWidth(content.minimumSizeHint().width() + scroll.verticalScrollBar().sizeHint().width())
        return scroll

    def _bind_actions(self) -> None:
        self.add_btn.clicked.connect(self._pick_inputs)
        self.remove_btn.clicked.connect(self._remove_selected)
        self.clear_btn.clicked.connect(self._clear_inputs)
        self.file_list.currentRowChanged.connect(self._on_row_changed)
        self.play_btn.clicked.connect(self._play_current)
        self.pause_btn.clicked.connect(self._pause_current)
        self.position_slider.sliderMoved.connect(self._seek_current)
        self.media_player.positionChanged.connect(self._on_position_changed)
        self.media_player.durationChanged.connect(self._on_duration_changed)
        self.task_combo.currentIndexChanged.connect(self._on_task_changed)
        self.model_combo.currentTextChanged.connect(self._on_model_changed)
        self.stem_mode_combo.currentTextChanged.connect(self._on_stem_mode_changed)
        self.chunk_spin.valueChanged.connect(self._on_chunk_changed)
        output = self.output_settings
        output.output_dir_edit.textChanged.connect(self._on_output_dir_text_changed)
        output.export_format_combo.currentTextChanged.connect(self._on_export_format_changed)
        output.browse_requested.connect(self._browse_output_dir)
        output.source_requested.connect(lambda: self._set_output_mode("source_folder"))
        output.task_folder_requested.connect(lambda: self._set_output_mode("task_folder"))
        output.custom_requested.connect(lambda: self._set_output_mode("custom_folder"))
        output.trim_check.toggled.connect(self._on_trim_toggled)
        output.trim_start_edit.textChanged.connect(self._on_trim_start_changed)
        output.trim_end_edit.textChanged.connect(self._on_trim_end_changed)
        self.run_btn.clicked.connect(self._run_task)

    def _sync_controls_from_state(self) -> None:
        self.task_combo.setCurrentIndex(max(0, self.task_combo.findData(self.state.task_type)))
        self.model_combo.setCurrentText(self.state.model)
        self.stem_mode_combo.setCurrentText(self.state.stem_mode)
        self.chunk_spin.setValue(self.state.chunk_duration)
        self.output_settings.output_dir_edit.setText(str(self.state.custom_output_dir or ""))
        self.output_settings.trim_start_edit.setText(self.state.trim_start)
        self.output_settings.trim_end_edit.setText(self.state.trim_end)
        self.output_settings.set_trim_enabled(self.state.trim_enabled)
        self._refresh_export_format_controls()

    def _refresh_all(self) -> None:
        self._refresh_list()
        self._refresh_preview()
        self._refresh_task_stack()
        self._refresh_export_format_controls()
        self._refresh_output_mode()
        self._refresh_status()

    def _refresh_list(self) -> None:
        self.file_list.blockSignals(True)
        self.file_list.clear()
        for path in self.state.files:
            item = QListWidgetItem(path.name)
            item.setToolTip(str(path))
            self.file_list.addItem(item)
        if 0 <= self.state.selected_index < len(self.state.files):
            self.file_list.setCurrentRow(self.state.selected_index)
        self.file_list.blockSignals(False)
        self.header_surface.set_asset_count(len(self.state.files))

    def _refresh_preview(self) -> None:
        current = self._current_path()
        if current is None:
            self.now_playing.setText("No selection")
            self.audio_path.setText("")
            self.position_slider.setRange(0, 0)
            self.time_label.setText("0:00 / 0:00")
            return
        self.now_playing.setText(current.name)
        self.audio_path.setText(str(current))
        self.media_player.setSource(QUrl.fromLocalFile(str(current)))

    def _refresh_task_stack(self) -> None:
        self.task_stack.setCurrentIndex(0)

    def _refresh_export_format_controls(self) -> None:
        combo = self.output_settings.export_format_combo
        combo.blockSignals(True)
        combo.clear()
        task = self.state.task_type
        formats = export_formats_for_task(task)
        combo.addItems(formats)
        if task in {TASK_EXTRACT_VOICE, TASK_EXTRACT_BGM}:
            combo.setCurrentText(self.state.separator_output_format)
        combo.blockSignals(False)
        self.output_settings.format_field.setVisible(bool(formats))

    def _refresh_output_mode(self) -> None:
        self.output_settings.source_btn.setChecked(self.state.output_mode == "source_folder")
        self.output_settings.task_folder_btn.setChecked(self.state.output_mode == "task_folder")
        self.output_settings.custom_btn.setChecked(self.state.output_mode == "custom_folder")
        self.output_settings.output_dir_edit.setEnabled(self.state.output_mode == "custom_folder")
        self.output_settings.set_trim_enabled(self.state.trim_enabled)

    def _status_text(self) -> str:
        """One line for the bottom row: the run state, then the queue count or progress."""
        parts = [self.state.status_text or "Ready"]
        if not self.state.is_processing:
            count = len(self.state.files)
            parts.append(f"{count} file{'s' if count != 1 else ''} queued")
        return " · ".join(parts)

    def _refresh_status(self) -> None:
        self.status_label.setText(self._status_text())
        # The detail (current file, first error) goes in the tooltip, not the one-line status.
        detail = self.state.detail_text or self.state.error_message or ""
        self.status_label.setToolTip("\n".join(part for part in (self._status_text(), detail) if part))
        can_run = bool(self.state.files) and not self.state.is_processing
        self.run_btn.setEnabled(can_run)
        self.remove_btn.setEnabled(self._current_path() is not None and not self.state.is_processing)
        self.clear_btn.setEnabled(bool(self.state.files) and not self.state.is_processing)
        self.run_btn.setToolTip(self._build_summary_tooltip())
        self.output_settings.export_format_combo.setToolTip("Export format")

    def _current_path(self) -> Path | None:
        if 0 <= self.state.selected_index < len(self.state.files):
            return self.state.files[self.state.selected_index]
        return None

    def _pick_inputs(self) -> None:
        files, _ = QFileDialog.getOpenFileNames(self, APP_TITLE, "", FILTER_TEXT)
        if files:
            self.service.add_inputs(files)

    def _remove_selected(self) -> None:
        self.service.remove_input_at(self.file_list.currentRow())

    def _clear_inputs(self) -> None:
        self.service.clear_inputs()

    def _browse_output_dir(self) -> None:
        folder = QFileDialog.getExistingDirectory(self, "Choose output folder")
        if not folder:
            return
        self.state.custom_output_dir = Path(folder)
        self.output_settings.output_dir_edit.setText(folder)
        self._set_output_mode("custom_folder")

    def _on_row_changed(self, index: int) -> None:
        self.state.selected_index = index
        self._refresh_preview()
        self._refresh_status()

    def _on_task_changed(self, index: int) -> None:
        self.state.task_type = str(self.task_combo.itemData(index))
        self._refresh_task_stack()
        self._refresh_export_format_controls()
        self._refresh_output_mode()
        self._refresh_preview()
        self._refresh_status()

    def _on_model_changed(self, value: str) -> None:
        self.state.model = value

    def _on_stem_mode_changed(self, value: str) -> None:
        self.state.stem_mode = value

    def _on_chunk_changed(self, value: int) -> None:
        self.state.chunk_duration = int(value)

    def _on_export_format_changed(self, value: str) -> None:
        if self.state.task_type in {TASK_EXTRACT_VOICE, TASK_EXTRACT_BGM}:
            self.state.separator_output_format = value.lower()

    def _on_trim_toggled(self, checked: bool) -> None:
        self.state.trim_enabled = checked
        self.output_settings.set_trim_enabled(checked)
        self._refresh_status()

    def _on_trim_start_changed(self, value: str) -> None:
        self.state.trim_start = value.strip()
        self._refresh_status()

    def _on_trim_end_changed(self, value: str) -> None:
        self.state.trim_end = value.strip()
        self._refresh_status()

    def _set_output_mode(self, mode: str) -> None:
        self.state.output_mode = mode
        if mode != "custom_folder":
            self.state.custom_output_dir = None
            self.output_settings.output_dir_edit.blockSignals(True)
            self.output_settings.output_dir_edit.setText("")
            self.output_settings.output_dir_edit.blockSignals(False)
        elif not self.output_settings.output_dir_edit.text().strip() and self.state.custom_output_dir:
            self.output_settings.output_dir_edit.blockSignals(True)
            self.output_settings.output_dir_edit.setText(str(self.state.custom_output_dir))
            self.output_settings.output_dir_edit.blockSignals(False)
        self._refresh_output_mode()
        self._refresh_preview()

    def _on_output_dir_text_changed(self) -> None:
        if self.state.output_mode != "custom_folder":
            return
        raw_path = self.output_settings.output_dir_edit.text().strip()
        self.state.custom_output_dir = Path(raw_path) if raw_path else None
        self._refresh_status()

    def _run_task(self) -> None:
        if self.state.output_mode == "custom_folder":
            raw_path = self.output_settings.output_dir_edit.text().strip()
            if not raw_path:
                QMessageBox.warning(self, APP_TITLE, "Choose a custom output folder first.")
                return
            self.state.custom_output_dir = Path(raw_path)
        self.service.start()

    def _on_service_update(self, payload: dict) -> None:
        self._refresh_all()
        if payload.get("finished"):
            errors = payload.get("errors") or []
            if errors:
                QMessageBox.warning(self, APP_TITLE, "\n".join(errors[:5]))
            elif self.state.last_output_path is not None:
                QMessageBox.information(self, APP_TITLE, f"Finished.\nLast output:\n{self.state.last_output_path}")

    def _build_summary_tooltip(self) -> str:
        current = self._current_path()
        current_text = str(current) if current is not None else "No file selected"
        backend_text = f"Backend: {self.state.active_backend}" if self.state.active_backend else "Backend: auto"
        trim_text = "Trim: off"
        if self.state.trim_enabled:
            trim_text = f"Trim: {self.state.trim_start or 'start'} -> {self.state.trim_end or 'end'}"
        return "\n".join(
            [
                current_text,
                self.service.output_summary(),
                trim_text,
                self.service.runtime_summary(),
                backend_text,
            ]
        )

    def _play_current(self) -> None:
        if self._current_path() is not None:
            self.media_player.play()

    def _pause_current(self) -> None:
        self.media_player.pause()

    def _seek_current(self, value: int) -> None:
        self.media_player.setPosition(value)

    def _on_position_changed(self, position: int) -> None:
        self.position_slider.blockSignals(True)
        self.position_slider.setValue(position)
        self.position_slider.blockSignals(False)
        self.time_label.setText(f"{self._format_time(position)} / {self._format_time(self._duration_ms)}")

    def _on_duration_changed(self, duration: int) -> None:
        self._duration_ms = duration
        self.position_slider.setRange(0, duration)
        self.time_label.setText(f"{self._format_time(0)} / {self._format_time(duration)}")

    @staticmethod
    def _format_time(ms: int) -> str:
        total_seconds = max(0, int(ms / 1000))
        minutes, seconds = divmod(total_seconds, 60)
        hours, minutes = divmod(minutes, 60)
        if hours:
            return f"{hours}:{minutes:02d}:{seconds:02d}"
        return f"{minutes}:{seconds:02d}"



def start_app(targets: list[Path] | None, app_root: str | Path) -> int:
    state = AudioToolboxState(files=[Path(item) for item in (targets or [])])
    if state.files:
        state.selected_index = 0
    
    # Check for existing instance before creating a new one
    existing_instance = QApplication.instance()
    app = existing_instance or QApplication(sys.argv)
    
    window = AudioToolboxWindow(state, app_root)
    window.show()
    
    # Only execute the event loop if we created the app instance here
    if not existing_instance:
        return app.exec()
    return 0

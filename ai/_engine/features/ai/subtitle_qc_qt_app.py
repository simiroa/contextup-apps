from __future__ import annotations

import sys
from pathlib import Path

from contexthub.ui.qt.shell import (
    ElidedLabel,
    apply_app_icon,
    build_shell_stylesheet,
    get_shell_metrics,
    get_shell_palette,
    qt_t,
    refresh_runtime_preferences,
    runtime_settings_signature,
    set_badge_role,
    set_button_role,
)
from features.ai.subtitle_qc_document_logic import format_timestamp
from features.ai.subtitle_qc_qt_components import MediaPreviewHost, QueueDialog, ServiceBridge
from features.ai.subtitle_qc_service import SubtitleQcService
from shared._engine.components.icon_button import build_icon_button
from shared._engine.components.shell_layout import build_frame, field, panel, row, section, space
from shared._engine.runtime.base_window import BaseAppWindow

try:
    from PySide6.QtCore import Qt, QSettings, QSize, QTimer, QUrl, Slot
    from PySide6.QtGui import QAction, QColor, QTextCursor
    from PySide6.QtWidgets import (
        QApplication,
        QComboBox,
        QFileDialog,
        QLabel,
        QLineEdit,
        QMenu,
        QPushButton,
        QSizePolicy,
        QSlider,
        QSplitter,
        QTextEdit,
        QToolButton,
        QVBoxLayout,
        QWidget,
    )
except ImportError as exc:  # pragma: no cover
    raise ImportError("PySide6 is required for subtitle_qc.") from exc

try:
    from PySide6.QtMultimedia import QAudioOutput, QMediaPlayer
    from PySide6.QtMultimediaWidgets import QVideoWidget

    HAS_MULTIMEDIA = True
except Exception:  # pragma: no cover
    HAS_MULTIMEDIA = False
    QAudioOutput = None
    QMediaPlayer = None
    QVideoWidget = None


APP_ID = "subtitle_qc"
APP_TITLE = qt_t("meeting_notes.title", "Meeting Notes AI")
APP_SUBTITLE = qt_t("meeting_notes.subtitle", "Transcribe meetings, review playback, and organize summary, decisions, and actions.")


def _format_ms(milliseconds: int) -> str:
    total = max(0, int(milliseconds))
    seconds = total // 1000
    minutes = seconds // 60
    hours = minutes // 60
    return f"{hours:02d}:{minutes % 60:02d}:{seconds % 60:02d}.{total % 1000:03d}"


def _document_has_timestamps(document) -> bool:
    return any(float(segment.end) > float(segment.start) for segment in getattr(document, "segments", []))


def _hint_label(text: str) -> QLabel:
    """Muted text that takes the free width of its row and elides, so a long file name
    never raises the window's minimum width."""
    label = ElidedLabel(text)
    label.setObjectName("summaryText")
    label.setSizePolicy(QSizePolicy.Ignored, QSizePolicy.Preferred)
    return label


def _inline_label(text: str) -> QLabel:
    label = QLabel(text)
    label.setObjectName("fieldLabel")
    return label


class _TitleLabel(ElidedLabel):
    """A heading that asks for its full text width, and elides when its row is too short."""

    def sizeHint(self) -> QSize:  # noqa: N802
        margins = self.contentsMargins()
        width = self.fontMetrics().horizontalAdvance(self.full_text()) + margins.left() + margins.right()
        return QSize(width + 1, super().sizeHint().height())

    def minimumSizeHint(self) -> QSize:  # noqa: N802
        return QSize(0, super().minimumSizeHint().height())


class MeetingNotesWindow(BaseAppWindow):
    APP_ID = "subtitle_qc"

    def __init__(self, service: SubtitleQcService, app_root: str | Path, targets: list[str | Path] | None = None) -> None:
        super().__init__(app_root)
        self.service = service
        self._bridge = ServiceBridge()
        self._bridge.updated.connect(self._on_service_update)
        self.service._on_update = self._bridge.updated.emit
        self.queue_dialog: QueueDialog | None = None
        self._is_scrubbing = False
        self._suppress_transcript_change = False
        self._suppress_ai_summary_change = False
        self._transcript_dirty_local = False
        self._ai_summary_dirty_local = False
        self._last_transcript_asset: str | None = None
        self._last_ai_summary_asset: str | None = None
        self._search_matches: list[tuple[int, int]] = []
        self._search_match_index = -1
        self._flash_token = 0
        self._flash_active = False

        self.media_available = HAS_MULTIMEDIA
        if self.media_available:
            self.media_player = QMediaPlayer(self)
            self.audio_output = QAudioOutput(self)
            self.media_player.setAudioOutput(self.audio_output)
        else:
            self.media_player = None
            self.audio_output = None

        self.setWindowTitle(APP_TITLE)
        # Wide default; the minimum fits a laptop. BaseAppWindow restores the saved geometry.
        self.resize(1240, 780)
        self.setMinimumSize(960, 640)
        self.setStyleSheet(build_shell_stylesheet())

        self._build_ui()
        self._apply_styles()
        self._restore_window_state()
        self._bind_actions()

        if targets:
            self.service.add_inputs([str(path) for path in targets])
        self._populate_provider_defaults()
        self._sync_from_state()
        self._runtime_timer.start()

    def _build_ui(self) -> None:
        frame = build_frame(self, APP_TITLE, APP_SUBTITLE, self.app_root)
        self.app_frame = frame
        self.header = frame.header
        self.header.open_webui_btn.hide()
        self.window_shell = frame.shell
        self.size_grip = frame.size_grip

        splitter = QSplitter(Qt.Horizontal)
        splitter.setChildrenCollapsible(False)
        splitter.setHandleWidth(space("section_gap"))
        splitter.addWidget(self._build_center_panel())
        splitter.addWidget(self._build_right_panel())
        splitter.setStretchFactor(0, 10)
        splitter.setStretchFactor(1, 4)
        splitter.setSizes([820, 380])
        frame.add_section(splitter, 1)

        # Bottom row: status text on the left; the transcription run (the window's one
        # primary action) and its Cancel on the right.
        self.status_label = frame.status
        self.cancel_btn = QPushButton("Cancel")
        set_button_role(self.cancel_btn, "secondary")
        self.cancel_btn.setToolTip("Stop the running transcription.")
        self.run_btn = QPushButton("Run Selected")
        set_button_role(self.run_btn, "primary")
        frame.add_footer_buttons(self.cancel_btn, self.run_btn)

    def _build_center_panel(self) -> QWidget:
        column, layout = section()

        header_row = row()
        self.preview_name = _TitleLabel("Processing")
        self.preview_name.setObjectName("sectionTitle")
        self.summary_status = QLabel("Ready")
        self.summary_mode = QLabel("Selected")
        self.summary_focus = _hint_label("No meeting selected")
        self.files_btn = QPushButton("Queue")
        set_button_role(self.files_btn, "secondary")
        self.files_btn.setToolTip("Open the meeting queue to add, remove, or switch recordings.")
        for widget in (self.summary_status, self.summary_mode):
            set_badge_role(widget, "muted")
        header_row.addWidget(self.preview_name, 0)
        header_row.addWidget(self.summary_status, 0)
        header_row.addWidget(self.summary_mode, 0)
        header_row.addWidget(self.summary_focus, 1)
        header_row.addWidget(self.files_btn, 0)
        layout.addLayout(header_row)

        layout.addWidget(self._build_media_strip())

        self.preview_host = MediaPreviewHost(QVideoWidget() if self.media_available and QVideoWidget is not None else None)
        self.preview_host.setMinimumHeight(56)
        self.preview_host.setMaximumHeight(220)
        if self.media_player is not None and self.preview_host._video_widget is not None:
            self.media_player.setVideoOutput(self.preview_host._video_widget)
        layout.addWidget(self.preview_host)

        transcript_title = QLabel("Transcript")
        transcript_title.setObjectName("sectionTitle")
        self.transcript_status = _hint_label("No transcript yet")
        self.search_edit = QLineEdit()
        self.search_edit.setPlaceholderText("Search transcript")
        self.search_edit.setClearButtonEnabled(True)
        self.search_count_label = QLabel("0")
        self.search_count_label.setObjectName("summaryText")
        self.search_prev_btn = build_icon_button("Find previous match", "chevron-up", "icon", is_icon_only=True)
        self.search_next_btn = build_icon_button("Find next match", "chevron-down", "icon", is_icon_only=True)
        self.insert_time_btn = build_icon_button(
            "Insert the current playback time into the transcript.", "history", "icon", is_icon_only=True
        )
        self.sync_transcript_btn = QPushButton("Sync")
        set_button_role(self.sync_transcript_btn, "secondary")
        self.export_btn = QToolButton()
        self.export_btn.setText("Export")
        self.export_btn.setPopupMode(QToolButton.InstantPopup)
        set_button_role(self.export_btn, "secondary")
        self.export_btn.setFixedHeight(space("control_height"))  # a text QToolButton is 3px taller otherwise
        self.export_menu = QMenu(self)
        self.copy_transcript_action = QAction("Copy Transcript", self)
        self.open_folder_action = QAction("Open Folder", self)
        self.save_txt_action = QAction("Save TXT", self)
        self.save_md_action = QAction("Save MD", self)
        for action in (
            self.copy_transcript_action,
            self.open_folder_action,
            self.save_txt_action,
            self.save_md_action,
        ):
            self.export_menu.addAction(action)
        self.export_btn.setMenu(self.export_menu)
        self.sync_transcript_btn.setToolTip("Apply your edited transcript text back into the structured transcript before running AI summary or saving.")
        self.export_btn.setToolTip("Copy or save the current transcript and notes.")

        editor_toolbar = row()
        editor_toolbar.addWidget(transcript_title)
        editor_toolbar.addWidget(self.transcript_status, 1)
        editor_toolbar.addWidget(self.search_edit, 1)
        editor_toolbar.addWidget(self.search_count_label)
        editor_toolbar.addWidget(self.search_prev_btn)
        editor_toolbar.addWidget(self.search_next_btn)
        editor_toolbar.addWidget(self.insert_time_btn)
        editor_toolbar.addWidget(self.sync_transcript_btn)
        editor_toolbar.addWidget(self.export_btn)
        layout.addLayout(editor_toolbar)

        self.transcript_edit = QTextEdit()
        self.transcript_edit.setPlaceholderText(
            "Transcription will appear here.\n\nYou can edit the text directly.\nUse [00:12:34] or [00:12:34-00:12:58] at the start of a line to keep manual time markers."
        )
        layout.addWidget(self.transcript_edit, 1)
        return column

    def _build_media_strip(self) -> QWidget:
        card, layout = panel()

        self.current_file_label = _hint_label("No media loaded")
        self.mode_combo = QComboBox()
        self.mode_combo.addItem("Selected", userData="selected")
        self.mode_combo.addItem("Queue", userData="batch")
        self.language_combo = QComboBox()
        self.language_combo.addItems(["Auto", "ko", "en", "ja", "zh", "es", "fr", "de", "ru", "it"])
        self.task_combo = QComboBox()
        self.task_combo.addItems(["transcribe", "translate"])
        self.provider_combo = QComboBox()
        self.provider_combo.addItems(self.service.available_generation_providers())
        self.model_combo = QComboBox()
        self.model_combo.setEditable(True)
        self.device_combo = QComboBox()
        self.device_combo.addItems(["cuda", "cpu"])
        self.rate_combo = QComboBox()
        self.rate_combo.addItem("0.75x", userData=0.75)
        self.rate_combo.addItem("1.0x", userData=1.0)
        self.rate_combo.addItem("1.25x", userData=1.25)
        self.rate_combo.addItem("1.5x", userData=1.5)
        self.advanced_toggle_btn = QPushButton("Advanced")
        self.advanced_toggle_btn.setCheckable(True)
        set_button_role(self.advanced_toggle_btn, "secondary")
        for combo in (self.language_combo, self.rate_combo):
            combo.setMinimumWidth(92)

        # A one-line toolbar: labels sit beside their combos so the strip stays one row.
        top = row()
        top.addWidget(self.current_file_label, 1)
        top.addWidget(_inline_label("Language"))
        top.addWidget(self.language_combo)
        top.addSpacing(space("inline_gap"))
        top.addWidget(_inline_label("Playback"))
        top.addWidget(self.rate_combo)
        top.addSpacing(space("inline_gap"))
        top.addWidget(self.advanced_toggle_btn)
        layout.addLayout(top)

        self.play_btn = build_icon_button("Play", "play", "icon", is_icon_only=True)
        self.pause_btn = build_icon_button("Pause", "pause", "icon", is_icon_only=True)
        if not self.media_available:
            self.play_btn.setEnabled(False)
            self.pause_btn.setEnabled(False)
        self.seek = QSlider(Qt.Horizontal)
        self.time_label = QLabel("00:00:00.000 / 00:00:00.000")
        self.time_label.setObjectName("summaryText")
        controls = row(self.play_btn, self.pause_btn)
        controls.addWidget(self.seek, 1)
        controls.addWidget(self.time_label)
        layout.addLayout(controls)

        self.advanced_panel = QWidget()
        advanced_layout = QVBoxLayout(self.advanced_panel)
        advanced_layout.setContentsMargins(0, 0, 0, 0)
        advanced_layout.setSpacing(space("row_gap"))
        advanced_row_1 = row()
        advanced_row_1.addWidget(field("Mode", self.mode_combo), 1)
        advanced_row_1.addWidget(field("Task", self.task_combo), 1)
        advanced_row_1.addWidget(field("Provider", self.provider_combo), 1)
        advanced_row_2 = row()
        advanced_row_2.addWidget(field("Model", self.model_combo), 2)
        advanced_row_2.addWidget(field("Device", self.device_combo), 1)
        advanced_layout.addLayout(advanced_row_1)
        advanced_layout.addLayout(advanced_row_2)
        self.advanced_panel.setVisible(False)
        layout.addWidget(self.advanced_panel)
        return card

    def _build_right_panel(self) -> QWidget:
        column, layout = section(
            "Ollama summary",
            "Generate a meeting summary from the edited transcript. Select a local Ollama model and run when the transcript is ready.",
        )
        self.run_hint = column.description_label
        # As tall as the Queue row on the left, so the two column headings line up.
        column.title_label.setMinimumHeight(space("control_height"))

        self.ollama_model_combo = QComboBox()
        self.ollama_model_combo.setSizeAdjustPolicy(QComboBox.AdjustToMinimumContentsLengthWithIcon)
        self.ollama_model_combo.setMinimumContentsLength(10)
        self.refresh_ollama_btn = build_icon_button("Refresh Ollama models", "refresh-cw", "icon", is_icon_only=True)
        self.summarize_btn = QPushButton("Summarize")
        set_button_role(self.summarize_btn, "secondary")
        model_box = QWidget()
        model_row = row()
        model_box.setLayout(model_row)
        model_row.addWidget(self.ollama_model_combo, 1)
        model_row.addWidget(self.refresh_ollama_btn)
        model_row.addWidget(self.summarize_btn)
        layout.addWidget(field("Model", model_box))

        self.ai_summary_edit = QTextEdit()
        self.ai_summary_edit.setPlaceholderText("Ollama summary will appear here.")
        layout.addWidget(self.ai_summary_edit, 1)

        self.copy_summary_btn = QPushButton("Copy Summary")
        self.save_summary_btn = QPushButton("Save Summary")
        set_button_role(self.copy_summary_btn, "secondary")
        set_button_role(self.save_summary_btn, "secondary")
        note_actions = row()
        note_actions.addStretch(1)
        note_actions.addWidget(self.copy_summary_btn)
        note_actions.addWidget(self.save_summary_btn)
        layout.addLayout(note_actions)
        return column

    def _apply_styles(self) -> None:
        # The shell styles the preview well and both editors. Only one fix stays here: the
        # shell's secondary-role padding outranks its menu-button padding, so the Export
        # chevron would sit on the text. Keep room for it on this button only.
        pad = int(getattr(get_shell_metrics(), "button_padding_x", 12)) * 2
        self.export_btn.setStyleSheet(f"QToolButton {{ padding-right: {pad}px; }}")

    def _bind_actions(self) -> None:
        self.files_btn.clicked.connect(self._show_files_dialog)
        self.play_btn.clicked.connect(self._play_media)
        self.pause_btn.clicked.connect(self._pause_media)
        self.seek.sliderPressed.connect(self._on_slider_pressed)
        self.seek.sliderReleased.connect(self._seek_released)
        self.seek.valueChanged.connect(self._seek)
        if self.media_player is not None:
            self.media_player.positionChanged.connect(self._on_position)
            self.media_player.durationChanged.connect(self._on_duration)

        self.mode_combo.currentIndexChanged.connect(self._sync_generation_options)
        self.provider_combo.currentIndexChanged.connect(self._on_provider_changed)
        self.model_combo.currentTextChanged.connect(self._sync_generation_options)
        self.task_combo.currentTextChanged.connect(self._sync_generation_options)
        self.device_combo.currentTextChanged.connect(self._sync_generation_options)
        self.language_combo.currentTextChanged.connect(self._sync_generation_options)
        self.rate_combo.currentIndexChanged.connect(self._sync_playback_rate)

        self.run_btn.clicked.connect(self._run)
        self.cancel_btn.clicked.connect(self._cancel)
        self.copy_transcript_action.triggered.connect(self._copy_transcript)
        self.open_folder_action.triggered.connect(self._reveal_output_dir)
        self.save_txt_action.triggered.connect(self._save_transcript_txt)
        self.save_md_action.triggered.connect(self._save_meeting_markdown)
        self.advanced_toggle_btn.toggled.connect(self._toggle_advanced_options)
        self.insert_time_btn.clicked.connect(self._insert_timestamp)
        self.sync_transcript_btn.clicked.connect(self._apply_transcript_edits)
        self.transcript_edit.textChanged.connect(self._on_transcript_changed)
        self.search_edit.textChanged.connect(self._update_search_matches)
        self.search_next_btn.clicked.connect(self._find_next_match)
        self.search_prev_btn.clicked.connect(self._find_previous_match)
        self.refresh_ollama_btn.clicked.connect(self._refresh_ollama_models)
        self.summarize_btn.clicked.connect(self._summarize_with_ollama)
        self.copy_summary_btn.clicked.connect(self._copy_ai_summary)
        self.save_summary_btn.clicked.connect(self._save_ai_summary)
        self.ai_summary_edit.textChanged.connect(self._on_ai_summary_changed)
        self.run_btn.setToolTip("Run transcription for the current meeting or the full queue, depending on the selected mode.")
        self.summarize_btn.setToolTip("Generate an Ollama summary from the current transcript.")
        self.advanced_toggle_btn.setToolTip("Show or hide provider, task, model, and device options.")

    def _populate_provider_defaults(self) -> None:
        if self.provider_combo.count() == 0:
            self.provider_combo.addItem("whisper")
        current = self.provider_combo.currentText() or "whisper"
        self._set_model_defaults(current)
        self._refresh_ollama_models()

    def _set_model_defaults(self, provider: str) -> None:
        defaults = {
            "whisper": "small",
            "cohere": "CohereLabs/cohere-transcribe-03-2026",
        }
        value = defaults.get(provider, "small")
        self.model_combo.blockSignals(True)
        self.model_combo.clear()
        self.model_combo.addItem(value)
        self.model_combo.setCurrentText(value)
        self.model_combo.blockSignals(False)

    def _show_files_dialog(self) -> None:
        if self.queue_dialog is None:
            self.queue_dialog = QueueDialog(self, self.service, APP_TITLE)
        self.queue_dialog.refresh()
        self.queue_dialog.exec()
        self._sync_from_state()

    def _run_mode_is_batch(self) -> bool:
        return self.mode_combo.currentData() == "batch"

    def _sync_generation_options(self) -> None:
        self.service.update_generation_options(
            provider=self.provider_combo.currentText(),
            model=self.model_combo.currentText(),
            task=self.task_combo.currentText(),
            device=self.device_combo.currentText(),
            language=self.language_combo.currentText(),
            output_formats=["txt"],
        )

    def _sync_playback_rate(self) -> None:
        if self.media_player is not None:
            self.media_player.setPlaybackRate(float(self.rate_combo.currentData()))

    def _sync_from_state(self) -> None:
        state = self.service.state
        self.summary_status.setText(f"{state.generation_status} · {int(state.progress * 100)}%")
        self.summary_mode.setText("Queue" if self._run_mode_is_batch() else "Selected")
        set_badge_role(self.summary_status, state.generation_status_tone if state.generation_status_tone in {"accent", "success", "warning", "error"} else "muted")
        set_badge_role(self.summary_mode, "accent" if self._run_mode_is_batch() else "muted")
        self.run_btn.setText("Run Queue" if self._run_mode_is_batch() else "Run Selected")
        self.cancel_btn.setEnabled(state.is_processing)
        if self.queue_dialog is not None and self.queue_dialog.isVisible():
            self.queue_dialog.refresh()
        self._refresh_status_line()

        self._sync_options_panel()
        self._sync_preview()
        self._sync_transcript()
        self._sync_ai_summary()

    def _sync_options_panel(self) -> None:
        options = self.service.state.generation_options
        self.provider_combo.blockSignals(True)
        if self.provider_combo.findText(options.provider) < 0:
            self.provider_combo.addItem(options.provider)
        self.provider_combo.setCurrentText(options.provider)
        self.provider_combo.blockSignals(False)
        self.model_combo.blockSignals(True)
        self.model_combo.setCurrentText(options.model)
        self.model_combo.blockSignals(False)
        self.task_combo.blockSignals(True)
        self.language_combo.blockSignals(True)
        self.device_combo.blockSignals(True)
        self.task_combo.setCurrentText(options.task)
        self.language_combo.setCurrentText(options.language)
        self.device_combo.setCurrentText(options.device)
        self.task_combo.blockSignals(False)
        self.language_combo.blockSignals(False)
        self.device_combo.blockSignals(False)

    def _sync_preview(self) -> None:
        asset = self.service.get_selected_asset()
        # The heading carries the file name once a meeting is selected; the hint beside the
        # chips is only for the empty state, so the name is not shown twice in one row.
        self.summary_focus.setText("" if asset else "No meeting selected")
        self.current_file_label.setText(asset.path.name if asset else "No media loaded")
        if asset is None:
            if self.media_player is not None:
                self.media_player.setSource(QUrl())
            self.preview_host.set_video_mode(False)
            self.preview_name.setText("Processing")
            self.preview_name.setToolTip("")
            self.time_label.setText("00:00:00.000 / 00:00:00.000")
            self.preview_host.hide()
            return

        self.preview_name.setText(asset.path.name)
        self.preview_name.setToolTip(str(asset.path))
        if self.media_player is not None:
            self.media_player.setSource(QUrl.fromLocalFile(str(asset.path)))
            self.media_player.setPlaybackRate(float(self.rate_combo.currentData()))

        if asset.kind == "video" and self.preview_host._video_widget is not None:
            self.preview_host.show()
            self.preview_host.set_video_mode(True)
            self.preview_host.set_placeholder_text("")
        else:
            self.preview_host.hide()

    def _sync_transcript(self) -> None:
        document = self.service.get_document()
        asset = self.service.get_selected_asset()
        asset_key = str(asset.path) if asset else None
        if document is None:
            self.transcript_status.setText("No transcript yet")
            self.search_count_label.setText("0")
            if self._transcript_dirty_local and self._last_transcript_asset == asset_key:
                return
            self._last_transcript_asset = asset_key
            if not self.transcript_edit.toPlainText().strip():
                return
            self._suppress_transcript_change = True
            self.transcript_edit.clear()
            self._suppress_transcript_change = False
            self._transcript_dirty_local = False
            self._clear_search_highlights()
            return

        has_timestamps = _document_has_timestamps(document)
        transcript = self.service.get_transcript_text(include_timestamps=has_timestamps)
        should_replace = asset_key != self._last_transcript_asset or not self._transcript_dirty_local
        if should_replace and self.transcript_edit.toPlainText() != transcript:
            self._suppress_transcript_change = True
            self.transcript_edit.setPlainText(transcript)
            self._suppress_transcript_change = False
            self._transcript_dirty_local = False
        self._last_transcript_asset = asset_key
        if has_timestamps:
            self.transcript_status.setText(f"{len(document.segments)} entries · time markers available")
        else:
            self.transcript_status.setText(f"{len(document.segments)} paragraphs · add manual time markers if needed")
        self._update_search_matches(self.search_edit.text())

    def _sync_ai_summary(self) -> None:
        summary = self.service.get_ai_summary()
        asset = self.service.get_selected_asset()
        asset_key = str(asset.path) if asset else None
        should_replace = asset_key != self._last_ai_summary_asset or not self._ai_summary_dirty_local
        if not should_replace or self.ai_summary_edit.toPlainText() == summary:
            self._last_ai_summary_asset = asset_key
            return
        self._suppress_ai_summary_change = True
        self.ai_summary_edit.blockSignals(True)
        self.ai_summary_edit.setPlainText(summary)
        self.ai_summary_edit.blockSignals(False)
        self._suppress_ai_summary_change = False
        self._ai_summary_dirty_local = False
        self._last_ai_summary_asset = asset_key

    def _refresh_ollama_models(self) -> None:
        models = self.service.list_ollama_models()
        current = self.ollama_model_combo.currentText()
        self.ollama_model_combo.blockSignals(True)
        self.ollama_model_combo.clear()
        if models:
            self.ollama_model_combo.addItems(models)
            if current and current in models:
                self.ollama_model_combo.setCurrentText(current)
        else:
            self.ollama_model_combo.addItem("No models found")
        self.ollama_model_combo.blockSignals(False)

    def _summarize_with_ollama(self) -> None:
        model = self.ollama_model_combo.currentText().strip()
        if not model or model == "No models found":
            self._flash("No Ollama model available", 3000)
            return
        self._apply_transcript_edits()
        try:
            summary = self.service.summarize_transcript_with_ollama(model=model)
        except Exception as exc:
            self._flash(f"Ollama summary failed: {exc}", 4000)
            return
        self._suppress_ai_summary_change = True
        self.ai_summary_edit.setPlainText(summary)
        self._suppress_ai_summary_change = False
        self._ai_summary_dirty_local = False
        self._flash("Ollama summary generated", 2000)

    def _apply_transcript_edits(self) -> None:
        text = self.transcript_edit.toPlainText().strip()
        if not text:
            self._flash("Nothing to save", 2000)
            return
        try:
            self.service.update_transcript_text(text)
        except Exception as exc:
            self._flash(f"Transcript parse failed: {exc}", 4000)
            return
        self._transcript_dirty_local = False
        self._flash("Transcript edits applied", 2000)

    def _insert_timestamp(self) -> None:
        cursor = self.transcript_edit.textCursor()
        if self.media_player is not None:
            stamp = format_timestamp(self.media_player.position() / 1000.0, "vtt").split(".")[0]
        else:
            stamp = "00:00:00"
        cursor.insertText(f"[{stamp}] ")
        self.transcript_edit.setTextCursor(cursor)
        self.transcript_edit.setFocus()

    def _copy_transcript(self) -> None:
        QApplication.clipboard().setText(self.transcript_edit.toPlainText())
        self._flash("Transcript copied", 2000)

    def _save_transcript_txt(self) -> None:
        self._apply_transcript_edits()
        asset = self.service.get_selected_asset()
        suggested = f"{asset.path.stem if asset else 'meeting'}.txt"
        path, _ = QFileDialog.getSaveFileName(self, "Save Transcript", str(Path.home() / suggested), "Text Files (*.txt)")
        if not path:
            return
        Path(path).write_text(self.transcript_edit.toPlainText(), encoding="utf-8")
        self._flash("Transcript saved", 2000)

    def _build_meeting_markdown(self) -> str:
        asset = self.service.get_selected_asset()
        title = asset.path.stem if asset else "Meeting"
        transcript = self.transcript_edit.toPlainText().strip()
        summary = self.ai_summary_edit.toPlainText().strip()
        return "\n\n".join(
            [
                f"# {title}",
                "## Ollama Summary\n" + (summary or "-"),
                "## Transcript\n" + (transcript or "-"),
            ]
        )

    def _copy_ai_summary(self) -> None:
        QApplication.clipboard().setText(self.ai_summary_edit.toPlainText())
        self._flash("AI summary copied", 2000)

    def _save_meeting_markdown(self) -> None:
        self._apply_transcript_edits()
        asset = self.service.get_selected_asset()
        suggested = f"{asset.path.stem if asset else 'meeting'}.md"
        path, _ = QFileDialog.getSaveFileName(self, "Save Meeting Notes", str(Path.home() / suggested), "Markdown Files (*.md)")
        if not path:
            return
        Path(path).write_text(self._build_meeting_markdown(), encoding="utf-8")
        self._flash("Meeting markdown saved", 2000)

    def _save_ai_summary(self) -> None:
        asset = self.service.get_selected_asset()
        suggested = f"{asset.path.stem if asset else 'meeting'}.summary.md"
        path, _ = QFileDialog.getSaveFileName(self, "Save AI Summary", str(Path.home() / suggested), "Markdown Files (*.md)")
        if not path:
            return
        Path(path).write_text(self.ai_summary_edit.toPlainText(), encoding="utf-8")
        self._flash("AI summary saved", 2000)

    def _run(self) -> None:
        if self.service.state.is_processing:
            return
        self._sync_generation_options()
        if self._run_mode_is_batch():
            self.service.run_batch()
        else:
            self.service.run_selected()

    def _cancel(self) -> None:
        self.service.cancel_generation()

    def _reveal_output_dir(self) -> None:
        self.service.reveal_output_dir()

    def _on_provider_changed(self) -> None:
        self._set_model_defaults(self.provider_combo.currentText())
        self._sync_generation_options()

    def _toggle_advanced_options(self, checked: bool) -> None:
        # The button's checked (grey) look shows the state, so its text stays "Advanced".
        self.advanced_panel.setVisible(checked)

    def _clear_search_highlights(self) -> None:
        self.transcript_edit.setExtraSelections([])

    def _update_search_matches(self, text: str) -> None:
        query = text.strip()
        content = self.transcript_edit.toPlainText()
        if not query or not content:
            self._search_matches = []
            self._search_match_index = -1
            self.search_count_label.setText("0")
            self._clear_search_highlights()
            return

        lower_content = content.lower()
        lower_query = query.lower()
        matches: list[tuple[int, int]] = []
        start = 0
        while True:
            index = lower_content.find(lower_query, start)
            if index < 0:
                break
            matches.append((index, len(query)))
            start = index + len(query)
        self._search_matches = matches
        if not matches:
            self._search_match_index = -1
        elif self._search_match_index >= len(matches):
            self._search_match_index = 0
        self.search_count_label.setText(str(len(matches)))

        selections: list[QTextEdit.ExtraSelection] = []
        if matches:
            highlight = QColor(get_shell_palette().accent)
            highlight.setAlpha(55)
            for offset, length in matches:
                cursor = self.transcript_edit.textCursor()
                cursor.setPosition(offset)
                cursor.setPosition(offset + length, QTextCursor.KeepAnchor)
                selection = QTextEdit.ExtraSelection()
                selection.cursor = cursor
                selection.format.setBackground(highlight)
                selections.append(selection)
        self.transcript_edit.setExtraSelections(selections)

    def _find_match(self, backward: bool = False) -> None:
        if not self._search_matches:
            return
        if self._search_match_index < 0:
            self._search_match_index = len(self._search_matches) - 1 if backward else 0
        else:
            step = -1 if backward else 1
            self._search_match_index = (self._search_match_index + step) % len(self._search_matches)
        offset, length = self._search_matches[self._search_match_index]
        cursor = self.transcript_edit.textCursor()
        cursor.setPosition(offset)
        cursor.setPosition(offset + length, QTextCursor.KeepAnchor)
        self.transcript_edit.setTextCursor(cursor)
        self.transcript_edit.ensureCursorVisible()

    def _find_next_match(self) -> None:
        self._find_match(backward=False)

    def _find_previous_match(self) -> None:
        self._find_match(backward=True)

    def _on_transcript_changed(self) -> None:
        if self._suppress_transcript_change:
            return
        self._transcript_dirty_local = True
        self.transcript_status.setText("Unsaved edits")
        self._update_search_matches(self.search_edit.text())

    def _on_ai_summary_changed(self) -> None:
        if self._suppress_ai_summary_change:
            return
        self._ai_summary_dirty_local = True
        self.service.update_ai_summary(self.ai_summary_edit.toPlainText())

    def _play_media(self) -> None:
        if self.media_player is not None:
            self.media_player.play()

    def _pause_media(self) -> None:
        if self.media_player is not None:
            self.media_player.pause()

    def _on_slider_pressed(self) -> None:
        self._is_scrubbing = True

    def _seek(self, value: int) -> None:
        if self.media_player is None:
            return
        if self._is_scrubbing:
            self.time_label.setText(f"{_format_ms(value)} / {_format_ms(self.media_player.duration())}")
            return
        self.media_player.setPosition(value)

    def _seek_released(self) -> None:
        if self.media_player is None:
            return
        self._is_scrubbing = False
        self.media_player.setPosition(self.seek.value())

    def _on_position(self, position: int) -> None:
        if self.media_player is None:
            return
        self.seek.blockSignals(True)
        self.seek.setValue(position)
        self.seek.blockSignals(False)
        self.time_label.setText(f"{_format_ms(position)} / {_format_ms(self.media_player.duration())}")

    def _on_duration(self, duration: int) -> None:
        self.seek.setRange(0, duration)

    @Slot(dict)
    def _on_service_update(self, _payload: dict) -> None:
        QTimer.singleShot(0, self._sync_from_state)

    def _refresh_status_line(self) -> None:
        """The bottom row's resting text: how many recordings the queue holds."""
        if self._flash_active:
            return
        count = len(self.service.state.queued_assets)
        if count == 0:
            text = "Queue is empty. Use Queue to add recordings."
        else:
            text = f"{count} recording{'s' if count != 1 else ''} in queue"
        self.app_frame.status.setText(text)

    def _flash(self, message: str, timeout_ms: int = 3000) -> None:
        """Shows a short message in the bottom row, then returns to the resting text."""
        self._flash_token += 1
        token = self._flash_token
        self._flash_active = True
        self.app_frame.status.setText(message)
        QTimer.singleShot(timeout_ms, lambda: self._end_flash(token))

    def _end_flash(self, token: int) -> None:
        if token != self._flash_token:
            return
        self._flash_active = False
        self._refresh_status_line()

    def on_runtime_preferences_changed(self) -> None:
        # BaseAppWindow has already refreshed prefs + stylesheet; reapply
        # the app's one style fix on top.
        self._apply_styles()

    def closeEvent(self, event) -> None:  # noqa: N802
        if self._transcript_dirty_local and self.transcript_edit.toPlainText().strip():
            self._apply_transcript_edits()
        self.service.export_session()
        super().closeEvent(event)  # base handles geometry/maximized persistence


def start_app(targets: list[str] | None = None, app_root: str | Path | None = None) -> int:
    app = QApplication.instance() or QApplication(sys.argv)
    root = Path(app_root) if app_root else Path(__file__).resolve().parents[3] / "ai" / APP_ID
    window = MeetingNotesWindow(SubtitleQcService(), root, targets)
    window.show()
    return app.exec()

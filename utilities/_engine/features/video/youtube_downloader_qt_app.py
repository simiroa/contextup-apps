from __future__ import annotations

import sys
import threading
import time
from pathlib import Path

from contexthub.ui.qt.shell import (
    ElidedLabel,
    build_shell_stylesheet,
    get_shell_metrics,
    qt_t,
    set_surface_role,
)
from shared._engine.components.icon_button import build_icon_button
from shared._engine.components.output_button import OutputButton
from shared._engine.components.shell_layout import build_frame, field, row, section, space, well
from shared._engine.runtime.base_window import BaseAppWindow
from features.video.youtube_downloader_service import DownloadItem, YoutubeDownloaderService

try:
    from PySide6.QtCore import QByteArray, QObject, QRectF, QSize, Qt, QTimer, Signal
    from PySide6.QtGui import QPainter, QPainterPath, QPixmap
    from PySide6.QtWidgets import (
        QApplication,
        QCheckBox,
        QComboBox,
        QFrame,
        QLabel,
        QLineEdit,
        QScrollArea,
        QSizePolicy,
        QVBoxLayout,
        QWidget,
        QProgressBar,
    )
except ImportError as exc:
    raise ImportError("PySide6 is required for youtube_downloader.") from exc


APP_ID = "youtube_downloader"
APP_TITLE = qt_t("youtube_downloader.title", "Video Downloader")
APP_SUBTITLE = qt_t("youtube_downloader.subtitle", "Download videos from YouTube and other sites.")
THUMB_SIZE = QSize(224, 126)  # 16:9 preview
QUEUE_MIN_HEIGHT = 140  # about two download rows
DEFAULT_OUTPUT_DIR = Path.home() / "Downloads"  # the service's default download folder
DEFAULT_PLACE = "downloads"
CUSTOM_PLACE = "custom_folder"


def _as_well(widget: QWidget) -> QWidget:
    """A well on hubs that have the role; older hubs only know the "subtle" panel."""
    if hasattr(get_shell_metrics(), "section_padding"):
        return well(widget)
    set_surface_role(widget, "subtle")
    return widget


def _rounded(pix: QPixmap) -> QPixmap:
    """The thumbnail clipped to the well's corner radius (less its 1px border)."""
    if pix.isNull():
        return pix
    radius = max(0, int(getattr(get_shell_metrics(), "panel_radius", 8)) - 1)
    out = QPixmap(pix.size())
    out.fill(Qt.transparent)
    painter = QPainter(out)
    painter.setRenderHint(QPainter.Antialiasing)
    path = QPainterPath()
    path.addRoundedRect(QRectF(out.rect()), radius, radius)
    painter.setClipPath(path)
    painter.drawPixmap(0, 0, pix)
    painter.end()
    return out


class WorkerSignals(QObject):
    progress = Signal(int, str, float)
    finished = Signal(int, bool, str)
    analyzed = Signal(bool, str)
    thumb_ready = Signal(str)
    engine_progress = Signal(str)
    engine_ready = Signal(bool, str)


class YoutubeDownloaderWindow(BaseAppWindow):
    APP_ID = "youtube_downloader"

    def __init__(self, service: YoutubeDownloaderService, app_root: str | Path, targets: list[str] | None = None) -> None:
        super().__init__(app_root)
        self.service = service
        self._default_window_size = QSize(520, 820)
        self._queue_widgets: dict[int, dict[str, QWidget]] = {}
        self._engine_prepare_started = False

        self.signals = WorkerSignals()
        self.signals.progress.connect(self._on_download_progress)
        self.signals.finished.connect(self._on_download_finished)
        self.signals.analyzed.connect(self._on_analysis_finished)
        self.signals.thumb_ready.connect(self._on_thumb_ready)
        self.signals.engine_progress.connect(self._set_download_status)
        self.signals.engine_ready.connect(self._on_engine_ready)

        self.setWindowTitle(APP_TITLE)
        self.resize(self._default_window_size)
        self.setMinimumSize(460, 780)

        self.setStyleSheet(build_shell_stylesheet())
        self._build_ui()
        # Older hubs pad their cards more: never let the window be smaller than its content.
        # sizeHint, measured after polishing, includes wrapped text; minimumSizeHint does not.
        self.ensurePolished()
        self.setMinimumSize(self.minimumSize().expandedTo(self.sizeHint()))
        self._default_window_size = self._default_window_size.expandedTo(self.minimumSize())
        self.resize(self._default_window_size)
        self._restore_window_state()
        self._bind_actions()
        self._refresh_form()
        self._restore_preview_placeholder()
        self._runtime_timer.start()
        QTimer.singleShot(0, self._prepare_engine)

        if targets:
            initial_url = next((str(target).strip() for target in targets if str(target).strip()), "")
            if initial_url:
                self.url_edit.setText(initial_url)
                QTimer.singleShot(0, self._on_analyze_clicked)

    def _build_ui(self) -> None:
        frame = build_frame(self, APP_TITLE, APP_SUBTITLE, self.app_root)
        self.frame = frame
        self.window_shell = frame.shell
        self.size_grip = frame.size_grip
        self.header_surface = frame.header
        self.header_surface.set_header_visibility(
            show_subtitle=False,
            show_asset_count=False,
            show_runtime_status=False,
        )

        frame.add_section(self._build_source_section())
        frame.add_section(self._build_download_section())
        frame.add_section(self._build_queue_section(), 1)

        # Overall progress ends the body; status and the one primary action share the bottom row.
        self.download_progress = QProgressBar()
        self.download_progress.setRange(0, 100)
        self.download_progress.setValue(0)
        self.download_progress.setTextVisible(False)
        frame.body.addWidget(self.download_progress)
        self.download_status_label = frame.status
        if not isinstance(self.download_status_label, ElidedLabel):
            # Older hubs give a plain label: wrap long yt-dlp messages instead of widening the window.
            self.download_status_label.setWordWrap(True)
        self.download_status_label.setText(qt_t("youtube_downloader.status_ready", "Ready"))
        # Where downloads go, as one button beside the primary action.
        current = Path(self.service.state.output_options.output_dir)
        is_default = current == DEFAULT_OUTPUT_DIR
        self.output_btn = OutputButton(
            [(DEFAULT_PLACE, DEFAULT_OUTPUT_DIR.name or str(DEFAULT_OUTPUT_DIR))],
            place=DEFAULT_PLACE if is_default else CUSTOM_PLACE,
            custom_key=CUSTOM_PLACE,
            custom_dir=None if is_default else current,
            reveal=self.service.reveal_output_dir,
        )
        self.download_btn = build_icon_button(qt_t("youtube_downloader.download_now", "Download"), icon_name="download", role="primary")
        frame.add_footer_buttons(self.output_btn, self.download_btn)

    def _build_source_section(self) -> QWidget:
        card, layout = section(qt_t("youtube_downloader.url_title", "Source URL"))

        url_row = row()
        self.url_edit = QLineEdit()
        self.url_edit.setPlaceholderText(qt_t("youtube_downloader.url_placeholder", "Paste a video URL and analyze it"))
        self.analyze_btn = build_icon_button(qt_t("youtube_downloader.search_btn", "Analyze"), icon_name="search", role="secondary")
        url_row.addWidget(self.url_edit, 1)
        url_row.addWidget(self.analyze_btn)
        layout.addLayout(url_row)

        # What the analysis found: thumbnail (a well) beside the title and details.
        preview_row = row()
        self.thumb_label = QLabel()
        self.thumb_label.setObjectName("summaryText")
        self.thumb_label.setFixedSize(THUMB_SIZE)
        self.thumb_label.setAlignment(Qt.AlignCenter)
        _as_well(self.thumb_label)
        preview_row.addWidget(self.thumb_label, 0, Qt.AlignTop)

        info = QVBoxLayout()
        info.setContentsMargins(0, 0, 0, 0)
        info.setSpacing(space("label_gap"))
        self.video_title_label = QLabel(qt_t("youtube_downloader.title_placeholder", "Analyze a link to inspect the media"))
        self.video_title_label.setObjectName("title")
        self.video_title_label.setWordWrap(True)
        self.video_meta_label = QLabel("")
        self.video_meta_label.setObjectName("summaryText")
        self.video_meta_label.setWordWrap(True)
        self.analysis_status_label = QLabel(qt_t("youtube_downloader.status_ready", "Ready"))
        self.analysis_status_label.setObjectName("summaryText")
        self.analysis_status_label.setWordWrap(True)
        info.addWidget(self.video_title_label)
        info.addWidget(self.video_meta_label)
        info.addWidget(self.analysis_status_label)
        info.addStretch(1)
        preview_row.addLayout(info, 1)
        layout.addLayout(preview_row)
        return card

    def _build_download_section(self) -> QWidget:
        card, layout = section(qt_t("youtube_downloader.export_and_run", "Download"))

        self.format_combo = QComboBox()
        self.format_combo.addItems(self.service.get_workflow_names())
        layout.addWidget(field(qt_t("youtube_downloader.format_label", "Format"), self.format_combo))

        self.subs_check = QCheckBox(qt_t("youtube_downloader.subs", "Download subtitles"))
        layout.addWidget(self.subs_check)

        return card

    def _build_queue_section(self) -> QWidget:
        card, layout = section()

        head = row()
        self.queue_title_label = QLabel(qt_t("youtube_downloader.downloads", "Queue"))
        self.queue_title_label.setObjectName("sectionTitle")
        self.queue_count_label = QLabel("0")
        self.queue_count_label.setObjectName("summaryText")
        self.clear_queue_btn = build_icon_button(qt_t("common.clear", "Clear"), icon_name="trash-2", role="ghost")
        head.addWidget(self.queue_title_label)
        head.addWidget(self.queue_count_label)
        head.addStretch(1)
        head.addWidget(self.clear_queue_btn)
        layout.addLayout(head)

        # One well holds the rows; the rows themselves have no surface of their own.
        self.queue_scroll = QScrollArea()
        self.queue_scroll.setWidgetResizable(True)
        self.queue_scroll.setFrameShape(QFrame.NoFrame)
        self.queue_scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarAlwaysOff)
        # Older hubs pad every section card more; one row keeps the window within a laptop screen.
        new_shell = hasattr(get_shell_metrics(), "section_padding")
        self.queue_scroll.setMinimumHeight(QUEUE_MIN_HEIGHT if new_shell else QUEUE_MIN_HEIGHT // 2)
        _as_well(self.queue_scroll)
        self.queue_container = QWidget()
        self.queue_layout = QVBoxLayout(self.queue_container)
        pad = space("group_padding")
        self.queue_layout.setContentsMargins(pad, pad, pad, pad)
        self.queue_layout.setSpacing(space("row_gap"))
        self.queue_empty_label = QLabel(qt_t("youtube_downloader.queue_hint", "Downloads you start appear here."))
        self.queue_empty_label.setObjectName("summaryText")
        self.queue_empty_label.setAlignment(Qt.AlignCenter)
        # Rows are inserted at the top; with no rows the hint sits in the middle of the well.
        self.queue_layout.addStretch(1)
        self.queue_layout.addWidget(self.queue_empty_label)
        self.queue_layout.addStretch(1)
        self.queue_scroll.setWidget(self.queue_container)
        layout.addWidget(self.queue_scroll, 1)
        return card

    def _bind_actions(self) -> None:
        self.url_edit.returnPressed.connect(self._on_analyze_clicked)
        self.analyze_btn.clicked.connect(self._on_analyze_clicked)
        self.clear_queue_btn.clicked.connect(self._clear_queue)
        self.format_combo.currentTextChanged.connect(self._on_quality_changed)
        self.subs_check.stateChanged.connect(lambda state: self.service.update_parameter("subs", bool(state)))
        self.download_btn.clicked.connect(self._on_download_clicked)
        self.output_btn.changed.connect(self._sync_output_options)

    def _refresh_form(self) -> None:
        quality = str(self.service.state.parameter_values.get("quality", self.service.get_workflow_names()[0]))
        index = self.format_combo.findText(quality)
        if index >= 0:
            self.format_combo.setCurrentIndex(index)
        self.subs_check.setChecked(bool(self.service.state.parameter_values.get("subs", False)))

    def _sync_output_options(self) -> None:
        """The output button changed place or folder: copy it into the service."""
        button = self.output_btn
        folder = button.custom_dir() if button.place() == CUSTOM_PLACE else DEFAULT_OUTPUT_DIR
        if folder is None:
            return
        self.service.update_output_options(
            str(folder),
            self.service.state.output_options.file_prefix,
            self.service.state.output_options.open_folder_after_run,
            self.service.state.output_options.export_session_json,
        )

    def _restore_preview_placeholder(self) -> None:
        self.thumb_label.setPixmap(QPixmap())
        self.thumb_label.setText(qt_t("youtube_downloader.no_media", "No Media"))

    def _on_quality_changed(self, text: str) -> None:
        self.service.update_parameter("quality", text)

    def _on_analyze_clicked(self) -> None:
        url = self.url_edit.text().strip()
        if not url:
            return

        self.analyze_btn.setEnabled(False)
        self.analysis_status_label.setText(qt_t("youtube_downloader.analyzing", "Analyzing..."))
        self.video_title_label.setText(qt_t("youtube_downloader.analyzing_title", "Inspecting media"))
        self.video_meta_label.setText(url)
        self._restore_preview_placeholder()

        def worker() -> None:
            try:
                info = self.service.analyze_url(url)
                thumb_url = str(info.get("thumbnail") or "").strip()
                if thumb_url:
                    b64 = self.service.fetch_thumbnail_base64(thumb_url)
                    if b64:
                        self.signals.thumb_ready.emit(b64)
                self.signals.analyzed.emit(True, "")
            except Exception as exc:
                self.signals.analyzed.emit(False, str(exc))

        threading.Thread(target=worker, daemon=True).start()

    def _on_analysis_finished(self, success: bool, message: str) -> None:
        self.analyze_btn.setEnabled(True)
        info = self.service.state.video_info or {}

        if success and info:
            title = str(info.get("title") or qt_t("youtube_downloader.unknown_title", "Unknown title"))
            uploader = str(info.get("uploader") or qt_t("youtube_downloader.unknown_uploader", "Unknown uploader"))
            duration = str(info.get("duration_string") or "??:??")
            extractor = str(info.get("extractor_key") or info.get("extractor") or "")
            self.video_title_label.setText(title)
            meta_parts = [uploader, duration]
            if extractor:
                meta_parts.append(extractor)
            self.video_meta_label.setText(" / ".join(part for part in meta_parts if part))
            self.analysis_status_label.setText(qt_t("youtube_downloader.analysis_ok", "Ready to queue"))
            return

        self.video_title_label.setText(qt_t("youtube_downloader.analysis_failed", "Analysis failed"))
        self.video_meta_label.setText(message)
        self.analysis_status_label.setText(qt_t("youtube_downloader.analysis_retry", "Check the URL or yt-dlp state and try again"))
        self._restore_preview_placeholder()

    def _on_thumb_ready(self, b64: str) -> None:
        pix = QPixmap()
        pix.loadFromData(QByteArray.fromBase64(b64.encode()))
        # Inside the well's border, with corners rounded to match it.
        scaled = pix.scaled(self.thumb_label.contentsRect().size(), Qt.KeepAspectRatio, Qt.SmoothTransformation)
        self.thumb_label.setPixmap(_rounded(scaled))
        self.thumb_label.setText("")

    def _on_download_clicked(self) -> None:
        self._sync_output_options()
        item = self.service.add_to_queue()
        if item is None:
            self._set_download_status(qt_t("youtube_downloader.queue_empty", "Analyze a video before downloading"))
            return

        self._add_queue_widget(item)
        self._set_download_status(qt_t("youtube_downloader.queued", "Added to queue"))
        if not self.service.state.is_queue_running:
            threading.Thread(target=self._queue_worker, daemon=True).start()

    def _add_queue_widget(self, item: DownloadItem) -> None:
        # A plain row inside the queue well: no surface of its own. Rows keep their height and
        # the well scrolls, instead of rows being squeezed into each other.
        widget = QWidget()
        widget.setSizePolicy(QSizePolicy.Preferred, QSizePolicy.Fixed)
        layout = QVBoxLayout(widget)
        layout.setContentsMargins(0, 0, 0, 0)
        layout.setSpacing(space("label_gap"))

        header = row()
        # One line, elided, full title in the tooltip, so every row has the same height.
        title = ElidedLabel(item.title)
        title.setObjectName("title")
        status = QLabel(qt_t("youtube_downloader.status_queued", "Queued"))
        status.setObjectName("summaryText")
        header.addWidget(title, 1)
        header.addWidget(status, 0)

        meta = QLabel(f"{item.quality} / {'subs' if item.subs else 'no subs'}")
        meta.setObjectName("summaryText")
        meta.setWordWrap(True)

        progress = QProgressBar()
        progress.setRange(0, 100)
        progress.setValue(0)
        progress.setTextVisible(False)

        layout.addLayout(header)
        layout.addWidget(meta)
        layout.addWidget(progress)
        self.queue_layout.insertWidget(0, widget)
        self._queue_widgets[item.id] = {"widget": widget, "status": status, "progress": progress}
        self._update_queue_summary()

    def _on_download_progress(self, item_id: int, status_text: str, progress: float) -> None:
        widgets = self._queue_widgets.get(item_id)
        if widgets is None:
            return
        widgets["status"].setText(status_text)
        widgets["progress"].setValue(int(progress * 100))
        self.download_progress.setValue(int(progress * 100))
        self._set_download_status(status_text)

    def _on_download_finished(self, item_id: int, success: bool, message: str) -> None:
        widgets = self._queue_widgets.get(item_id)
        if widgets is None:
            return
        widgets["status"].setText(qt_t("youtube_downloader.complete", "Complete") if success else qt_t("youtube_downloader.failed", "Failed"))
        widgets["progress"].setValue(100 if success else 0)
        self.download_progress.setValue(100 if success else 0)
        self._set_download_status(message)

    def _queue_worker(self) -> None:
        self.service.state.is_queue_running = True
        while self.service.state.downloads:
            item = next((entry for entry in self.service.state.downloads if entry.status == "queued"), None)
            if item is None:
                break

            item.status = "starting"
            self.signals.progress.emit(item.id, qt_t("youtube_downloader.status_starting", "Starting..."), 0.0)

            def hook(data: dict) -> None:
                if data.get("status") != "downloading":
                    return
                percent_str = str(data.get("_percent_str") or "0%").strip().replace("%", "")
                try:
                    percent = float(percent_str) / 100.0
                except ValueError:
                    percent = 0.0
                self.signals.progress.emit(item.id, str(data.get("_percent_str") or "0%"), percent)

            try:
                self.service.download_item(item, hook)
                item.status = "complete"
                self.signals.finished.emit(item.id, True, f"Finished: {item.title}")
            except Exception as exc:
                item.status = "failed"
                self.signals.finished.emit(item.id, False, str(exc))

            time.sleep(0.25)

        self.service.state.is_queue_running = False

    def _clear_queue(self) -> None:
        for widgets in self._queue_widgets.values():
            self.queue_layout.removeWidget(widgets["widget"])
            widgets["widget"].deleteLater()
        self._queue_widgets.clear()
        self.service.state.downloads.clear()
        self.download_progress.setValue(0)
        self._set_download_status(qt_t("youtube_downloader.status_ready", "Ready"))
        self._update_queue_summary()

    def _update_queue_summary(self) -> None:
        self.queue_count_label.setText(str(len(self._queue_widgets)))
        self.queue_empty_label.setVisible(not self._queue_widgets)

    def _prepare_engine(self) -> None:
        """Install yt-dlp/Deno on first use and let yt-dlp update itself once a day, in the
        background. Analyze and Download wait for this if they are pressed meanwhile."""
        if self._engine_prepare_started:
            return
        self._engine_prepare_started = True
        self._set_download_status(qt_t("youtube_downloader.engine_checking", "Preparing the downloader…"))

        def worker() -> None:
            state = self.service.prepare_engine(self.signals.engine_progress.emit)
            if state.error:
                self.signals.engine_ready.emit(False, state.error)
                return
            ready = qt_t("youtube_downloader.engine_ready", "Ready")
            detail = f"yt-dlp {state.version}" if state.version else ""
            message = " · ".join(part for part in (ready, detail) if part)
            # Show only messages the user can act on: an update check that failed, or no Deno.
            if state.message and ("skipped" in state.message.lower() or state.deno is None):
                message = f"{message} · {state.message}"
            self.signals.engine_ready.emit(True, message)

        threading.Thread(target=worker, daemon=True).start()

    def _on_engine_ready(self, success: bool, message: str) -> None:
        self._set_download_status(message)
        if not success:
            self.analysis_status_label.setText(qt_t("youtube_downloader.engine_failed",
                                                    "The downloader could not be installed. Check the connection and reopen."))

    def _set_download_status(self, text: str) -> None:
        self.download_status_label.setText(text)

    def on_runtime_preferences_changed(self) -> None:
        self._restore_preview_placeholder()

    def _restore_window_state(self) -> None:
        # Override base: clamp oversized restored geometries back to default.
        geometry = self._settings.value("geometry")
        if geometry:
            self.restoreGeometry(geometry)
            if self.width() > self._default_window_size.width() + 40 or self.height() > self._default_window_size.height() + 80:
                restored_pos = self.pos()
                self.resize(self._default_window_size)
                self.move(restored_pos)
        if self._settings.value("is_maximized", False, bool):
            self.showMaximized()


def start_app(targets: list[str] | None = None) -> int:
    app = QApplication.instance() or QApplication(sys.argv)
    window = YoutubeDownloaderWindow(YoutubeDownloaderService(), Path(__file__).resolve().parents[3] / "youtube_downloader", targets)
    window.show()
    return app.exec()

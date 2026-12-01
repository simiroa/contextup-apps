from __future__ import annotations

import sys
from pathlib import Path

from contextup.ui.qt.panels import ExportFoldoutPanel, FixedParameterPanel
from contextup.ui.qt.shell import build_shell_stylesheet, qt_t, set_button_role
from shared._engine.components.output_button import OutputButton
from features.ai.marigold_pbr_service import MODEL_OPTION_KEYS, MarigoldPBRService
from features.ai.marigold_pbr_worker import ChildJob
from shared._engine.components.shell_layout import build_frame, field, panel, row, section, space, well
from shared._engine.runtime.base_window import BaseAppWindow

try:
    from PySide6.QtCore import QEvent, Qt, Signal
    from PySide6.QtGui import QImage, QPixmap
    from PySide6.QtWidgets import (
        QApplication,
        QButtonGroup,
        QCheckBox,
        QComboBox,
        QFileDialog,
        QFrame,
        QGridLayout,
        QHBoxLayout,
        QLabel,
        QLineEdit,
        QPushButton,
        QScrollArea,
        QSizePolicy,
        QSplitter,
        QVBoxLayout,
        QWidget,
    )
except ImportError as exc:
    raise ImportError("PySide6 is required for marigold_pbr.") from exc

APP_ID = "marigold_pbr"
APP_TITLE = qt_t("marigold_gui.title", "Marigold PBR")
APP_SUBTITLE = qt_t("marigold_gui.header", "Generate depth, normal, and material maps from a single image.")


# Preview segment label -> file suffix next to the source image.
MAP_VIEWS = {
    "Depth": "depth",
    "Normal": "normal",
    "Albedo": "albedo",
    "Roughness": "roughness",
    "Metallicity": "metallicity",
    "ORM": "orm",
    "Lit albedo": "lighting_albedo",
    "Shading": "shading",
    "Residual": "residual",
}


class MapSwitcher(QFrame):
    """View switch under the preview: one checkable segment per map that exists on disk.

    Wraps into as many rows as the width needs: with every map there are ten segments."""

    map_selected = Signal(str)

    def __init__(self) -> None:
        super().__init__()
        self.layout = QGridLayout(self)
        self.layout.setContentsMargins(0, 0, 0, 0)
        self.layout.setSpacing(space("inline_gap"))
        self.layout.setAlignment(Qt.AlignLeft | Qt.AlignTop)
        # Its own minimum, so the current row length never stops the window from shrinking.
        self.setMinimumWidth(1)
        self._columns = 0
        self.buttons: dict[str, QPushButton] = {}
        self._group: QButtonGroup | None = None

    def set_available_maps(self, labels: list[str], current: str | None = None) -> None:
        while self.layout.count():
            item = self.layout.takeAt(0)
            if item.widget():
                item.widget().hide()  # gone now, not when the event loop deletes it
                item.widget().deleteLater()
        self.buttons.clear()
        if self._group is not None:
            self._group.deleteLater()
        self._group = QButtonGroup(self)
        self._group.setExclusive(True)

        for label in labels:
            btn = QPushButton(label)
            set_button_role(btn, "segment")
            btn.setCheckable(True)
            btn.clicked.connect(lambda _=False, l=label: self.map_selected.emit(l))
            self._group.addButton(btn)
            self.buttons[label] = btn
        self._columns = 0
        self._reflow()
        self.set_current(current if current in self.buttons else (labels[0] if labels else None))

    def _reflow(self) -> None:
        if not self.buttons:
            return
        gap = self.layout.spacing()
        cell = max(button.sizeHint().width() for button in self.buttons.values())
        columns = max(1, min(len(self.buttons), (self.width() + gap) // (cell + gap)))
        if columns == self._columns:
            return
        self._columns = columns
        while self.layout.count():
            self.layout.takeAt(0)
        for index, button in enumerate(self.buttons.values()):
            self.layout.addWidget(button, index // columns, index % columns)

    def resizeEvent(self, event) -> None:  # noqa: N802
        super().resizeEvent(event)
        self._reflow()

    def set_current(self, label: str | None) -> None:
        button = self.buttons.get(label) if label else None
        if button is not None:
            button.setChecked(True)


class MarigoldPBRWindow(BaseAppWindow):
    APP_ID = "marigold_pbr"
    map_selected = Signal(str) # "Original", "Depth", "Normal", etc.

    def __init__(self, service: MarigoldPBRService, app_root: Path, targets: list[str] | None = None) -> None:
        super().__init__(app_root)
        self.service = service
        self.targets = targets
        self._field_widgets: dict[str, QWidget] = {}
        self.current_preview_kind = "Original"
        self._job: ChildJob | None = None
        self._staging: Path | None = None

        self.setWindowTitle(APP_TITLE)
        self.resize(1240, 840)
        self.setMinimumSize(960, 640)

        self.setStyleSheet(build_shell_stylesheet())
        self._build_ui()
        self._restore_window_state()
        self._bind_actions()

        if targets:
            self.service.add_inputs(targets)
        self._refresh_presets()
        self._refresh_parameter_form()
        self._refresh_all()
        self._runtime_timer.start()

    def _build_ui(self) -> None:
        frame = build_frame(self, APP_TITLE, APP_SUBTITLE, self.app_root)
        self.frame = frame
        self.window_shell = frame.shell
        self.size_grip = frame.size_grip
        self.header_surface = frame.header
        self.header_surface.open_webui_btn.hide()
        # The title bar no longer lays out badges: runtime and run status go to the bottom row.
        self.runtime_status_badge = self.header_surface.runtime_status_badge
        self.status_label = frame.status

        self.main_split = QSplitter(Qt.Horizontal)
        self.main_split.setChildrenCollapsible(False)
        self.main_split.setHandleWidth(space("section_gap"))

        # Left: the preview well, then the image and map-view controls under it.
        self.workspace = QWidget()
        self.workspace.setMinimumWidth(400)
        workspace_layout = QVBoxLayout(self.workspace)
        workspace_layout.setContentsMargins(0, 0, 0, 0)
        workspace_layout.setSpacing(space("row_gap"))

        self.viewer_card = QFrame()
        # A well on current hubs; the "card" name keeps a frame on hubs without the well role.
        self.viewer_card.setObjectName("card")
        well(self.viewer_card)
        viewer_layout = QVBoxLayout(self.viewer_card)
        pad = space("group_padding")
        viewer_layout.setContentsMargins(pad, pad, pad, pad)
        self.viewer_label = QLabel(qt_t("ai_common.drop_hint", "Drop an image here to start"))
        self.viewer_label.setObjectName("summaryText")
        self.viewer_label.setAlignment(Qt.AlignCenter)
        # Ignored, so the scaled pixmap never sets the window's minimum size.
        self.viewer_label.setSizePolicy(QSizePolicy.Ignored, QSizePolicy.Ignored)
        # Rescale on every label resize (window resize and splitter drag alike).
        self.viewer_label.installEventFilter(self)
        viewer_layout.addWidget(self.viewer_label)
        workspace_layout.addWidget(self.viewer_card, 1)

        # Why the last download or run failed; hidden until something does.
        self.error_label = QLabel()
        self.error_label.setObjectName("summaryText")
        self.error_label.setTextFormat(Qt.PlainText)
        self.error_label.setWordWrap(True)
        self.error_label.setTextInteractionFlags(Qt.TextSelectableByMouse)
        self.error_label.setSizePolicy(QSizePolicy.Ignored, QSizePolicy.Maximum)
        self.error_label.hide()
        workspace_layout.addWidget(self.error_label)

        self.add_btn = QPushButton(qt_t("common.add", "Add image"))
        set_button_role(self.add_btn, "secondary")
        self.switcher = MapSwitcher()
        self.footer_row = row(self.add_btn, self.switcher, stretch_last=True)
        self.footer_row.setAlignment(self.add_btn, Qt.AlignTop)
        workspace_layout.addLayout(self.footer_row)

        # Right: flat sections in a scroll area, so nothing overlaps at small heights.
        self.settings_scroll = QScrollArea()
        self.settings_scroll.setWidgetResizable(True)
        self.settings_scroll.setFrameShape(QFrame.NoFrame)
        self.settings_scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarAlwaysOff)
        self.settings_scroll.setMinimumWidth(340)
        self.settings_container = QWidget()
        settings_layout = QVBoxLayout(self.settings_container)
        settings_layout.setContentsMargins(0, 0, 0, 0)
        settings_layout.setSpacing(space("section_gap"))

        self.param_panel = FixedParameterPanel(
            title=qt_t("marigold_gui.settings", "Generation control"),
            description="",
            preset_label=qt_t("marigold_gui.quality_label", "Quality preset"),
        )
        self.workflow_description = self.param_panel.description_label
        # The parameter groups are sections of their own below, so the panel's field area stays empty.
        fields_container = getattr(self.param_panel, "fields_container", None)
        if fields_container is not None:
            fields_container.hide()
        settings_layout.addWidget(self.param_panel)

        self.groups_host = QWidget()
        self.groups_layout = QVBoxLayout(self.groups_host)
        self.groups_layout.setContentsMargins(0, 0, 0, 0)
        self.groups_layout.setSpacing(space("section_gap"))
        settings_layout.addWidget(self.groups_host)

        # Kept for its signals and status widgets, but not shown: the service never reads its
        # output folder, file name or open-folder fields (maps are written next to the source
        # image and the folder opens after every run). Run and reveal are footer buttons now.
        self.export_panel = ExportFoldoutPanel(qt_t("marigold_gui.export", "Export options"))
        self.export_panel.hide()
        settings_layout.addWidget(self.export_panel)
        settings_layout.addStretch(1)
        self.settings_scroll.setWidget(self.settings_container)
        # Keep the inputs off the scroll bar while it shows; flush with the footer otherwise.
        self.settings_scroll.verticalScrollBar().rangeChanged.connect(
            lambda low, high: settings_layout.setContentsMargins(0, 0, space("inline_gap") if high > low else 0, 0)
        )

        self.main_split.addWidget(self.workspace)
        self.main_split.addWidget(self.settings_scroll)
        self.main_split.setStretchFactor(0, 1)
        self.main_split.setStretchFactor(1, 0)
        self.main_split.setSizes([800, 400])
        frame.add_section(self.main_split, 1)

        # Bottom row: status on the left, the one primary action at the right.
        self.download_btn = QPushButton(qt_t("marigold_gui.download_models", "Check models"))
        set_button_role(self.download_btn, "secondary")
        self.download_btn.setToolTip(qt_t("marigold_gui.download_models_tip", "Download or check the Marigold models"))
        # Maps are always written next to the source image: one place, shown in the bottom row.
        self.output_btn = OutputButton(
            [("source_folder", "Next to source")],
            place="source_folder",
            custom_key=None,
            reveal=self.service.reveal_output_dir,
        )
        self.cancel_button = QPushButton(qt_t("common.cancel", "Cancel"))
        set_button_role(self.cancel_button, "secondary")
        self.cancel_button.hide()
        self.run_button = QPushButton(qt_t("marigold_gui.run", "Generate maps"))
        set_button_role(self.run_button, "primary")
        frame.add_footer_buttons(self.download_btn, self.output_btn, self.cancel_button, self.run_button)

    def _bind_actions(self) -> None:
        self.add_btn.clicked.connect(self._pick_inputs)
        self.switcher.map_selected.connect(self._switch_preview)
        self.param_panel.preset_combo.currentTextChanged.connect(self._on_workflow_changed)
        self.download_btn.clicked.connect(self._download_models)
        self.cancel_button.clicked.connect(self._cancel_job)
        # The footer buttons drive the export panel's signals, so its wiring stays the single path.
        self.run_button.clicked.connect(self.export_panel.run_requested.emit)
        self.export_panel.run_requested.connect(self._run_workflow)
        self.export_panel.reveal_requested.connect(self.service.reveal_output_dir)
        self.export_panel.toggle_requested.connect(lambda: self.export_panel.set_expanded(not self.export_panel.details.isVisible()))

    def _refresh_presets(self) -> None:
        combo = self.param_panel.preset_combo
        combo.blockSignals(True)
        combo.clear()
        combo.addItems(self.service.get_workflow_names())
        if self.service.state.workflow_name:
            combo.setCurrentText(self.service.state.workflow_name)
        combo.blockSignals(False)

    @staticmethod
    def _two_column_grid() -> QGridLayout:
        grid = QGridLayout()
        grid.setContentsMargins(0, 0, 0, 0)
        grid.setHorizontalSpacing(space("inline_gap"))
        grid.setVerticalSpacing(space("row_gap"))
        grid.setColumnStretch(0, 1)
        grid.setColumnStretch(1, 1)
        return grid

    def _refresh_parameter_form(self) -> None:
        self.param_panel.clear_fields()
        while self.groups_layout.count():
            item = self.groups_layout.takeAt(0)
            if item.widget() is not None:
                item.widget().deleteLater()
        self._field_widgets.clear()
        description = self.service.state.workflow_description
        self.workflow_description.setText(description)
        self.workflow_description.setVisible(bool(description))

        # Each parameter group is a flat section whose controls sit in one panel:
        # text fields two to a row with their label above, check boxes in two columns.
        for section_def in self.service.get_ui_definition():
            group, group_layout = section(str(section_def["section"]))
            box, box_layout = panel()
            group_layout.addWidget(box)
            fields = self._two_column_grid()
            checks = self._two_column_grid()
            field_count = check_count = 0

            for item in section_def["items"]:
                key, label, kind = str(item["key"]), str(item["label"]), str(item.get("type", "string"))
                value = self.service.state.parameter_values.get(key, item.get("default"))

                if kind == "bool":
                    widget = QCheckBox(label)
                    widget.setChecked(bool(value))
                    widget.toggled.connect(lambda v, k=key: self._on_option_toggled(k, v))
                    checks.addWidget(widget, check_count // 2, check_count % 2)
                    check_count += 1
                    continue
                if kind == "choice":
                    widget = QComboBox()
                    widget.addItems([str(o) for o in item.get("options", [])])
                    widget.setCurrentText(str(value))
                    widget.currentTextChanged.connect(lambda v, k=key: self.service.update_parameter(k, v))
                else:
                    widget = QLineEdit(str(value))
                    widget.textChanged.connect(lambda v, k=key: self.service.update_parameter(k, v))
                fields.addWidget(field(label, widget), field_count // 2, field_count % 2)
                field_count += 1
                self._field_widgets[key] = widget

            if field_count:
                box_layout.addLayout(fields)
            if check_count:
                box_layout.addLayout(checks)
            self.groups_layout.addWidget(group)

    def _on_option_toggled(self, key: str, value: bool) -> None:
        self.service.update_parameter(key, value)
        # Say so right away when an option needs a model that is not on this PC yet.
        if key in MODEL_OPTION_KEYS or key == "gen_depth":
            status, _mode = self.service.probe_runtime()
            self.runtime_status_badge.setText(status)
            self._set_status(status)

    def _pick_inputs(self) -> None:
        path, _ = QFileDialog.getOpenFileName(self, "Open Image", "", "Images (*.png *.jpg *.jpeg *.webp *.bmp)")
        if path:
            self.service.add_inputs([path])
            self.current_preview_kind = "Original"
            self._refresh_all()

    def _set_status(self, text: str) -> None:
        """Status text in the bottom row (the export panel's label is kept in step for older code)."""
        self.status_label.setText(text)
        self.status_label.setToolTip(text)
        self.export_panel.status_label.setText(text)

    def _refresh_all(self) -> None:
        state = self.service.state

        # Switcher labels: Original plus each map that exists next to the source image.
        labels = ["Original"]
        if state.preview_path:
            p = state.preview_path
            for label, suffix in MAP_VIEWS.items():
                if (p.parent / f"{p.stem}_{suffix}.png").exists():
                    labels.append(label)
        if self.current_preview_kind not in labels:
            self.current_preview_kind = "Original"
        self.switcher.set_available_maps(labels, self.current_preview_kind)
        self._sync_preview()

        status, mode = self.service.probe_runtime()
        self.runtime_status_badge.setText(status)
        self._set_status(status)
        self.export_panel.refresh_summary()

    def _sync_preview(self) -> None:
        path = self.service.state.preview_path
        if not path:
            self.viewer_label.setPixmap(QPixmap())
            self.viewer_label.setText(qt_t("ai_common.drop_hint", "Add an image to start"))
            return
            
        target_path = path
        if self.current_preview_kind != "Original":
            suffix = MAP_VIEWS[self.current_preview_kind]
            candidate = path.parent / f"{path.stem}_{suffix}.png"
            if candidate.exists():
                target_path = candidate

        image = QImage(str(target_path))
        if not image.isNull():
            pixmap = QPixmap.fromImage(image).scaled(
                self.viewer_label.size(), Qt.KeepAspectRatio, Qt.SmoothTransformation
            )
            self.viewer_label.setPixmap(pixmap)
            self.viewer_label.setText("")

    def _switch_preview(self, kind: str) -> None:
        self.current_preview_kind = kind
        self._sync_preview()

    def _on_workflow_changed(self, name: str) -> None:
        if name:
            self.service.select_workflow(name)
            self._refresh_parameter_form()

    def _download_models(self) -> None:
        if self._job is not None:
            return
        self._start_job(self.service.download_command(), "Checking models...", self._on_download_ended)

    def _run_workflow(self) -> None:
        if self._job is not None:
            return
        problem = self.service.check_run()
        if problem:
            self._set_status(problem)
            return
        try:
            self._staging = self.service.create_staging_dir()
        except OSError as exc:
            self._show_error("Cannot write next to the source image.", str(exc))
            return
        name = self.service.state.input_assets[0].path.name
        self._start_job(self.service.inference_command(self._staging), f"Generating maps for {name}...", self._on_run_ended)

    def _start_job(self, args: list[str], status: str, on_ended) -> None:
        self.error_label.hide()
        self._set_busy(True)
        self._set_status(status)
        self._job = ChildJob(args, self)
        self._job.progress.connect(self._on_job_progress)
        self._job.ended.connect(on_ended)
        self._job.start()

    def _set_busy(self, busy: bool) -> None:
        for widget in (self.add_btn, self.settings_container, self.download_btn, self.run_button, self.export_panel.run_btn):
            widget.setEnabled(not busy)
        self.cancel_button.setEnabled(busy)
        self.cancel_button.setVisible(busy)

    def _on_job_progress(self, message: str, percent: object) -> None:
        if self._job is None or self._job.cancelled:
            return
        self._set_status(message if percent is None else f"{message} · {percent}%")

    def _cancel_job(self) -> None:
        if self._job is None:
            return
        self.cancel_button.setEnabled(False)
        self._set_status("Cancelling...")
        self._job.cancel()

    def _finish_job(self) -> bool:
        """Back to idle. True when the job was cancelled."""
        job, self._job = self._job, None
        job.wait()
        job.deleteLater()
        self._set_busy(False)
        return job.cancelled

    def _show_error(self, status: str, detail: str) -> None:
        self._set_status(status)
        # The end of a long message names the cause.
        self.error_label.setText(detail if len(detail) <= 600 else "..." + detail[-600:])
        self.error_label.show()

    def _on_download_ended(self, ok: bool, error: str) -> None:
        cancelled = self._finish_job()
        self._refresh_all()
        if cancelled:
            self._set_status("Download cancelled. It resumes from here next time.")
        elif ok:
            self._set_status("Marigold models ready.")
        else:
            self._show_error("Model download failed.", error)

    def _on_run_ended(self, ok: bool, error: str) -> None:
        notices = list(self._job.notices)
        cancelled = self._finish_job()
        staging, self._staging = self._staging, None
        saved = 0
        try:
            if ok and not cancelled:
                saved = self.service.publish_outputs(staging)
        except OSError as exc:
            ok, error = False, f"Could not save the maps: {exc}"
        finally:
            self.service.discard_staging(staging)
        self._refresh_all()
        if cancelled:
            self._set_status("Cancelled. No maps were written.")
        elif not ok:
            self._show_error("Generation failed.", error)
        else:
            self._set_status(f"Saved {saved} map(s) next to the source image.")
            if notices:
                # The bottom row is too narrow for these; they go under the preview.
                self.error_label.setText(" ".join(notices))
                self.error_label.show()
            if self.service.state.output_options.open_folder_after_run:
                self.service.reveal_output_dir()

    def closeEvent(self, event) -> None:  # noqa: N802
        # A child left running would keep the GPU memory.
        if self._job is not None:
            self._job.ended.disconnect()
            self._job.cancel()
            self._job.wait(10000)
            self._job = None
        if self._staging is not None:
            self.service.discard_staging(self._staging)
            self._staging = None
        super().closeEvent(event)

    def eventFilter(self, watched, event) -> bool:  # noqa: N802
        if watched is getattr(self, "viewer_label", None) and event.type() == QEvent.Resize:
            self._sync_preview()
        return super().eventFilter(watched, event)

    def resizeEvent(self, event) -> None:
        self._sync_preview()
        super().resizeEvent(event)


def start_app(targets: list[str] | None = None) -> int:
    app = QApplication.instance() or QApplication(sys.argv)
    window = MarigoldPBRWindow(MarigoldPBRService(), Path(__file__).resolve().parents[3] / "marigold_pbr", targets)
    window.show()
    return app.exec()

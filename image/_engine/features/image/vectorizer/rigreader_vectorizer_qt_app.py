from __future__ import annotations

import sys
from pathlib import Path
from typing import List, Optional, Dict, Callable

from shared._engine.components.output_button import OutputButton
from contexthub.ui.qt.panels import ExportFoldoutPanel, FixedParameterPanel, ComparativePreviewWidget
from contexthub.ui.qt.shell import (
    build_shell_stylesheet,
    get_shell_metrics,
    get_shell_palette,
    qt_t,
    set_button_role,
)
from features.image.vectorizer.rigreader_vectorizer_service import RigreaderVectorizerService
from shared._engine.components.shell_layout import build_frame, section, space, well
from shared._engine.runtime.base_window import BaseAppWindow

try:
    from PySide6.QtCore import Qt, QPoint, QRect, Signal
    from PySide6.QtGui import QPixmap, QPainter, QColor, QPen, QFont, QFontMetrics
    from PySide6.QtWidgets import (
        QApplication,
        QFileDialog,
        QFrame,
        QHBoxLayout,
        QLineEdit,
        QScrollArea,
        QSplitter,
        QVBoxLayout,
        QWidget,
        QCheckBox,
        QSpinBox,
        QMessageBox,
        QListWidget,
        QListWidgetItem,
        QLabel,
        QPushButton,
    )
except ImportError as exc:
    raise ImportError("PySide6 is required.") from exc

APP_ID = "rigreader_vectorizer"
APP_TITLE = qt_t("rigreader_vectorizer.title", "RigReady Vectorizer")
APP_SUBTITLE = qt_t("rigreader_vectorizer.subtitle", "Professional SVG vectorization for character rigging.")

# Half-length of the anchor cross drawn over the preview, and the gap to its name.
_ANCHOR_ARM = 12
_ANCHOR_LABEL_OFFSET = 10

class RiggingPreviewWidget(ComparativePreviewWidget):
    """Professional inspector area with rigging anchor visualization and split-slider."""
    def __init__(self, parent=None):
        super().__init__(parent)
        self.anchor_data = None
        self.comparison_enabled = False
        self.pixmaps: list[QPixmap] = []
        self.setMouseTracking(True)

    def set_pixmap_list(self, pixmaps: list[QPixmap]) -> None:
        self.pixmaps = [pm for pm in pixmaps if pm and not pm.isNull()]
        left = self.pixmaps[0] if self.pixmaps else QPixmap()
        right = self.pixmaps[1] if len(self.pixmaps) > 1 else QPixmap()
        self.set_pixmaps(left, right)

    def set_anchor_data(self, data: dict | None):
        self.anchor_data = data
        self.update()

    def set_comparison_enabled(self, enabled: bool):
        self.comparison_enabled = enabled
        self.set_mode("split" if enabled else "single")
        self.update()

    def mouseMoveEvent(self, event):
        if self.comparison_enabled and self.mode == "split":
            super().mouseMoveEvent(event)

    def _draw_chip(self, painter: QPainter, text: str, right_aligned: bool) -> None:
        """A small label over the image corner, in panel colours and the shell's caption size."""
        p = get_shell_palette()
        m = get_shell_metrics()
        metrics = QFontMetrics(painter.font())
        inset = space("group_padding")
        width = metrics.horizontalAdvance(text) + 2 * space("inline_gap")
        height = metrics.height() + space("label_gap")
        x = self.width() - inset - width if right_aligned else inset
        box = QRect(x, inset, width, height)
        radius = getattr(m, "inner_radius", 4)
        painter.save()
        painter.setPen(Qt.NoPen)
        painter.setBrush(QColor(getattr(p, "surface_subtle", p.surface_bg)))
        painter.drawRoundedRect(box, radius, radius)
        painter.setPen(QColor(getattr(p, "text_secondary", p.text)))
        painter.drawText(box, Qt.AlignCenter, text)
        painter.restore()

    def paintEvent(self, event):
        p = get_shell_palette()
        if not self.pixmaps:
            painter = QPainter(self)
            painter.setPen(QColor(getattr(p, "text_muted", p.muted)))
            painter.drawText(self.rect(), Qt.AlignCenter, qt_t("vectorizer.no_image", "Drop artwork to begin"))
            painter.end()
            return

        painter = QPainter(self)
        painter.setRenderHint(QPainter.Antialiasing)
        rect = self.rect()

        # 1. Image Drawing
        pm_primary = self.pixmaps[0]
        if not pm_primary.isNull():
            if self.mode == "single":
                pm = pm_primary.scaled(rect.size(), Qt.KeepAspectRatio, Qt.SmoothTransformation)
                draw_rect = QRect(rect.center() - pm.rect().center(), pm.size())
                painter.drawPixmap(draw_rect, pm)
            elif self.mode == "split" and len(self.pixmaps) > 1:
                pm_sec = self.pixmaps[1]
                l_pm = pm_primary.scaled(rect.size(), Qt.KeepAspectRatio, Qt.SmoothTransformation)
                draw_rect = QRect(rect.center() - l_pm.rect().center(), l_pm.size())
                
                # Original (Left)
                painter.drawPixmap(draw_rect, l_pm)
                
                # Result (Right with Clip)
                if not pm_sec.isNull():
                    painter.save()
                    split_x = int(draw_rect.width() * self.split_ratio)
                    painter.setClipRect(QRect(draw_rect.x() + split_x, draw_rect.y(), draw_rect.width() - split_x, draw_rect.height()))
                    r_pm = pm_sec.scaled(draw_rect.size(), Qt.KeepAspectRatio, Qt.SmoothTransformation)
                    painter.drawPixmap(draw_rect, r_pm)
                    painter.restore()
                    
                    # Slider handle
                    slider_x = draw_rect.x() + split_x
                    painter.setPen(QPen(QColor(p.text), 1))
                    painter.drawLine(slider_x, draw_rect.y(), slider_x, draw_rect.y() + draw_rect.height())

        # 2. Labels (top corners), in the widget's own (shell) font at the caption size
        if self.mode == "split":
            m = get_shell_metrics()
            font = QFont(self.font())
            font.setFamily(getattr(m, "font_family", font.family()))
            font.setPixelSize(int(getattr(m, "font_size_caption", 11)))
            font.setWeight(QFont.DemiBold)
            painter.setFont(font)
            self._draw_chip(painter, "Original", right_aligned=False)
            self._draw_chip(painter, "SVG", right_aligned=True)

        # 3. Rigging Anchors
        if self.anchor_data:
            idx = 1 if len(self.pixmaps) > 1 and self.mode == "split" else 0
            pm = self.pixmaps[idx]
            if not pm.isNull():
                scaled_size = pm.size().scaled(rect.size(), Qt.KeepAspectRatio)
                dr = QRect(rect.center() - QPoint(scaled_size.width() // 2, scaled_size.height() // 2), scaled_size)

                px = dr.x() + (self.anchor_data["x"] / pm.width()) * dr.width()
                py = dr.y() + (self.anchor_data["y"] / pm.height()) * dr.height()

                anchor = QColor(getattr(p, "accent_fore", p.accent))
                painter.setPen(QPen(anchor, 2))
                painter.drawLine(int(px - _ANCHOR_ARM), int(py), int(px + _ANCHOR_ARM), int(py))
                painter.drawLine(int(px), int(py - _ANCHOR_ARM), int(px), int(py + _ANCHOR_ARM))

                painter.setPen(anchor)
                painter.drawText(int(px + _ANCHOR_LABEL_OFFSET), int(py - _ANCHOR_LABEL_OFFSET), self.anchor_data["name"])

        painter.end()

class LayerNavigatorPanel(QFrame):
    """Custom navigator for character layers and results. NO 'Add File' buttons."""
    selectionChanged = Signal()

    def __init__(self, title: str = "Navigator"):
        super().__init__()
        self.setObjectName("card")  # a flat section
        layout = QVBoxLayout(self)
        pad = space("section_padding")
        layout.setContentsMargins(pad, pad, pad, pad)
        layout.setSpacing(space("row_gap"))

        self.title_label = QLabel(title)
        self.title_label.setObjectName("sectionTitle")
        layout.addWidget(self.title_label)

        # A well with grey selection, from the shell's list style.
        self.list_widget = QListWidget()
        self.list_widget.setObjectName("navigatorList")
        layout.addWidget(self.list_widget, 1)

        # Under the list: the window puts its source action on the left; the item count sits on the right.
        self.footer_row = QHBoxLayout()
        self.footer_row.setContentsMargins(0, 0, 0, 0)
        self.footer_row.setSpacing(space("inline_gap"))
        self.footer_row.addStretch(1)
        self.status_label = QLabel("")
        self.status_label.setObjectName("summaryText")
        self.footer_row.addWidget(self.status_label)
        layout.addLayout(self.footer_row)

        self.list_widget.currentRowChanged.connect(lambda _: self.selectionChanged.emit())

    def set_items(self, items: List[tuple[str, str]]):
        self.list_widget.clear()
        for display_name, uid in items:
            item = QListWidgetItem(display_name)
            item.setData(Qt.UserRole, uid)
            self.list_widget.addItem(item)

    def current_uid(self) -> str | None:
        item = self.list_widget.currentItem()
        return item.data(Qt.UserRole) if item else None

class VectorizerWindow(BaseAppWindow):
    APP_ID = "rigreader_vectorizer"

    def __init__(self, service: RigreaderVectorizerService, app_root: str | Path, targets: list[str] | None = None) -> None:
        super().__init__(app_root)
        self.service = service
        self._field_widgets: dict[str, QWidget] = {}

        self.setWindowTitle(APP_TITLE)
        self.resize(1240, 820)
        self.setMinimumSize(960, 620)

        self.setStyleSheet(build_shell_stylesheet())
        self._build_ui()
        self._restore_window_state()
        self._bind_actions()

        if targets:
            self.service.add_inputs(targets)

        self._refresh_presets()
        self._refresh_parameter_form()
        self._refresh_ui()
        self._runtime_timer.start()

    def _build_ui(self) -> None:
        frame = build_frame(self, APP_TITLE, APP_SUBTITLE, self.app_root)
        self.frame = frame
        self.window_shell = frame.shell
        self.size_grip = frame.size_grip
        self.header_surface = frame.header
        # The title bar's web-UI button is not used; "Open artwork" lives in the Structure section.
        self.header_surface.open_webui_btn.hide()
        self.status_label = frame.status

        # Three columns: layers | preview | settings. The preview takes the extra width.
        self.main_splitter = QSplitter(Qt.Horizontal)
        self.main_splitter.setChildrenCollapsible(False)
        self.main_splitter.setHandleWidth(space("section_gap"))

        # Left: Structure (layer list), with the source action under the list.
        self.navigator = LayerNavigatorPanel("Structure")
        self.navigator.setMinimumWidth(200)
        self.open_artwork_btn = QPushButton(qt_t("rigreader_vectorizer.open_artwork", "Open artwork"))
        set_button_role(self.open_artwork_btn, "secondary")
        self.open_artwork_btn.setToolTip("Select source character artwork")
        self.navigator.footer_row.insertWidget(0, self.open_artwork_btn)
        self.main_splitter.addWidget(self.navigator)

        # Middle: the preview, in a well under its own title so the three columns line up.
        # The "card" name keeps a frame on hubs without the well role.
        self.preview_section, preview_layout = section(qt_t("rigreader_vectorizer.preview", "Preview"))
        self.preview_section.setMinimumWidth(320)
        self.preview_card = QFrame()
        self.preview_card.setObjectName("card")
        well(self.preview_card)
        pc_layout = QVBoxLayout(self.preview_card)
        pad = space("group_padding")
        pc_layout.setContentsMargins(pad, pad, pad, pad)
        self.inspector = RiggingPreviewWidget()
        pc_layout.addWidget(self.inspector)
        preview_layout.addWidget(self.preview_card, 1)
        self.main_splitter.addWidget(self.preview_section)

        # Right: flat sections in a scroll area, so nothing overlaps at small heights.
        self.config_scroll = QScrollArea()
        self.config_scroll.setWidgetResizable(True)
        self.config_scroll.setFrameShape(QFrame.NoFrame)
        self.config_scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarAlwaysOff)
        self.config_scroll.setMinimumWidth(320)
        self.right_panel = QWidget()
        rp_layout = QVBoxLayout(self.right_panel)
        rp_layout.setContentsMargins(0, 0, 0, 0)
        rp_layout.setSpacing(space("section_gap"))

        self.param_panel = FixedParameterPanel("Tracer config", "Tweak rigging and path generation.")
        rp_layout.addWidget(self.param_panel)

        # Kept for its signals, status label and open-when-done check box, but not shown: the
        # output target is the button in the bottom row, and status shows there too.
        self.export_panel = ExportFoldoutPanel("Output")
        for w in [self.export_panel.output_prefix_label, self.export_panel.output_prefix_edit,
                  self.export_panel.toggle_btn, self.export_panel.export_btn, self.export_panel.export_session_checkbox,
                  self.export_panel.run_btn, self.export_panel.cancel_btn, self.export_panel.reveal_btn,
                  self.export_panel.summary_label, self.export_panel.progress_bar, self.export_panel.progress_label,
                  self.export_panel.status_label]:
            w.hide()
        self.export_panel.hide()
        rp_layout.addWidget(self.export_panel)
        rp_layout.addStretch(1)
        self.config_scroll.setWidget(self.right_panel)
        # Keep the inputs off the scroll bar while it shows; flush with the footer otherwise.
        self.config_scroll.verticalScrollBar().rangeChanged.connect(
            lambda low, high: rp_layout.setContentsMargins(0, 0, space("inline_gap") if high > low else 0, 0)
        )
        self.main_splitter.addWidget(self.config_scroll)

        self.main_splitter.setStretchFactor(0, 0)
        self.main_splitter.setStretchFactor(1, 1)
        self.main_splitter.setStretchFactor(2, 0)
        self.main_splitter.setSizes([240, 600, 360])
        frame.add_section(self.main_splitter, 1)

        # Bottom row: status on the left, the one primary action at the right.
        # Where results go, as one button beside the primary action. "default" keeps the
        # service's own fallback (an empty output folder).
        self.output_btn = OutputButton(
            [("default", "Next to source (_vector folder)")],
            place="default",
            custom_key="custom_folder",
            open_when_done=self.export_panel.open_folder_checkbox.isChecked(),
            reveal=self.service.reveal_output_dir,
        )
        self.run_button = QPushButton(qt_t("rigreader_vectorizer.run", "Vectorize"))
        set_button_role(self.run_button, "primary")
        frame.add_footer_buttons(self.output_btn, self.run_button)

    def _bind_actions(self) -> None:
        self.open_artwork_btn.clicked.connect(self._pick_source)
        self.navigator.selectionChanged.connect(self._on_navigator_selection)
        self.param_panel.preset_combo.currentTextChanged.connect(self.service.select_workflow)
        # The footer buttons drive the export panel's signals, so its wiring stays the single path.
        self.run_button.clicked.connect(self.export_panel.run_requested.emit)
        self.export_panel.run_requested.connect(self._run_vectorization)
        self.export_panel.reveal_requested.connect(self.service.reveal_output_dir)
        self.output_btn.changed.connect(self._on_output_changed)

    def _set_status(self, text: str) -> None:
        """Status text in the bottom row (the export panel's label is kept in step for older code)."""
        self.status_label.setText(text)
        self.status_label.setToolTip(text)
        self.export_panel.status_label.setText(text)

    def _pick_source(self) -> None:
        path, _ = QFileDialog.getOpenFileName(self, "Load Artwork", "", "Artwork (*.psd *.psb *.png *.jpg *.tga)")
        if path:
            self.service.add_inputs([path])
            self._refresh_ui()

    def _on_output_changed(self) -> None:
        """The output button changed place, folder or open-when-done: copy it into the hidden panel."""
        button = self.output_btn
        custom = button.place() == "custom_folder" and button.custom_dir() is not None
        self.export_panel.output_dir_edit.setText(str(button.custom_dir()) if custom else "")
        self.export_panel.open_folder_checkbox.setChecked(button.open_when_done())

    def _on_navigator_selection(self) -> None:
        uid = self.navigator.current_uid()
        if uid:
            self.service.state.preview_uid = uid
            self._refresh_preview()

    def _refresh_ui(self) -> None:
        state = self.service.state
        assets = state.output_assets if state.current_mode == "output" else state.input_assets
        self.navigator.title_label.setText("Results (SVG)" if state.current_mode == "output" else "Structure")
        items = [(a.display_name, a.uid) for a in assets]
        self.navigator.set_items(items)
        self.navigator.status_label.setText(f"{len(assets)} item{'s' if len(assets) != 1 else ''}" if assets else "")
        if state.source_path:
            self.header_surface.set_asset_count(len(assets))
            self.header_surface.runtime_status_badge.setText(state.status_text or f"Source: {state.source_path.name}")
        if state.preview_uid:
            for i in range(self.navigator.list_widget.count()):
                if self.navigator.list_widget.item(i).data(Qt.UserRole) == state.preview_uid:
                    self.navigator.list_widget.setCurrentRow(i); break
        elif assets:
            self.navigator.list_widget.setCurrentRow(0)
        self._refresh_preview()
        self.export_panel.refresh_summary()
        self._set_status(state.status_text)

    def _refresh_preview(self) -> None:
        uid = self.service.state.preview_uid
        if not uid:
            self.inspector.set_pixmap_list([]); return
        pixmap = self.service.get_preview_pixmap(uid)
        if pixmap:
            if self.service.state.show_comparison:
                source_pm = self.service.get_source_pixmap()
                self.inspector.set_pixmap_list([source_pm if source_pm else pixmap, pixmap])
            else:
                self.inspector.set_pixmap_list([pixmap])
            self.inspector.set_anchor_data(self.service.get_anchor_preview_data(uid))
        else:
            self.inspector.set_pixmap_list([])

    def _run_vectorization(self) -> None:
        self._on_output_changed()
        self.service.update_output_options(self.export_panel.output_dir_edit.text(), "", self.export_panel.open_folder_checkbox.isChecked(), False)
        self._set_status("Vectorizing...")
        def _on_finish(success, message):
            self._set_status(message)
            if success:
                self.service.state.current_mode = "output"
                self._refresh_ui()
                self.service.reveal_output_dir()
            else:
                QMessageBox.warning(self, "Error", message)
        ok, msg, _ = self.service.run_workflow(on_complete=_on_finish)
        if not ok: QMessageBox.warning(self, "Warning", msg)

    def _refresh_presets(self) -> None:
        cb = self.param_panel.preset_combo
        cb.blockSignals(True); cb.clear(); cb.addItems(self.service.get_workflow_names()); cb.setCurrentText(self.service.state.workflow_name); cb.blockSignals(False)

    def _refresh_parameter_form(self) -> None:
        self.param_panel.clear_fields()
        for defn in self.service.get_ui_definition():
            key = defn["key"]; val = getattr(self.service.state, key)
            if defn.get("type", "string") == "bool":
                w = QCheckBox(); w.setChecked(bool(val))
                def _on_t(v, k=key):
                    self.service.update_parameter(k, v)
                    if k == "show_comparison": self.inspector.set_comparison_enabled(v); self._refresh_preview()
                w.toggled.connect(_on_t)
            elif defn.get("type", "string") == "int":
                w = QSpinBox(); w.setRange(defn.get("min",0), defn.get("max",100)); w.setValue(int(val))
                w.valueChanged.connect(lambda v, k=key: self.service.update_parameter(k, v))
            else:
                w = QLineEdit(str(val)); w.textChanged.connect(lambda t, k=key: self.service.update_parameter(k, t))
            self.param_panel.add_field(defn["label"], w)



def start_app(targets: list[str] | None = None) -> int:
    app = QApplication.instance() or QApplication(sys.argv)
    service = RigreaderVectorizerService()
    app_root = Path(__file__).resolve().parents[4] / "rigreader_vectorizer"

    try:
        from shared._engine.runtime.splash import show_splash, finish_splash
        splash = show_splash(app_root)
    except Exception:
        splash, finish_splash = None, lambda *_: None  # type: ignore[assignment]

    window = VectorizerWindow(service, app_root, targets)
    window.show()
    finish_splash(splash, window)
    return app.exec()

from __future__ import annotations

import sys
from pathlib import Path

from contexthub.ui.qt.shell import (
    apply_app_icon,
    build_shell_stylesheet,
    get_shell_accent_cycle,
    get_shell_palette,
    refresh_runtime_preferences,
    runtime_settings_signature,
    set_button_role,
)
from features.versus_up import versus_up_matrix_controller as matrix_controller
from features.versus_up import versus_up_project_controller as project_controller
from features.versus_up import versus_up_workspace_controller as workspace_controller
from features.versus_up.versus_up_service import PROJECT_EXTENSION, VersusUpService
from shared._engine.components.shell_layout import build_frame, space
from shared._engine.runtime.base_window import BaseAppWindow
from features.versus_up.versus_up_qt_panels import (
    GALLERY_ICON_SIZE,
    GalleryTile,
    HeaderUtilityPanel,
    WorkspacePanel,
)
from features.versus_up import versus_up_vision_controller as vision_controller
from features.versus_up.versus_up_qt_widgets import (
    CriterionMatrixCellWidget,
    EdgeAddButton,
    ProductMatrixCellWidget,
    VisionWorker,
    dialog_stylesheet,
    role_button,
)
from features.versus_up.versus_up_state import CriterionRecord, ProductRecord
from features.versus_up.versus_up_qt_window_support import (
    PanelDialog,
    build_window_dialogs,
    install_qt_warning_probe,
    open_panel_dialog,
    selection_summary,
)

try:
    from PySide6.QtCore import QPoint, QSettings, QSize, Qt, QThread, QTimer
    from PySide6.QtGui import QAction, QIcon, QPixmap
    from PySide6.QtWidgets import (
        QApplication,
        QFileDialog,
        QFrame,
        QListWidgetItem,
        QMenu,
        QMainWindow,
        QMessageBox,
        QPushButton,
        QTableWidgetItem,
        QVBoxLayout,
        QWidget,
    )
except ImportError as exc:  # pragma: no cover
    raise ImportError("PySide6 is required for versus_up.") from exc

APP_ID = "versus_up"
APP_TITLE = "VersusUp"
APP_SUBTITLE = "Weighted decision support with OCR and hover vision review."
# Bumped when the layout changes enough that a saved window size no longer fits (4: 1280 x 800 default).
LAYOUT_STATE_VERSION = 4


class VersusUpWindow(BaseAppWindow):
    APP_ID = "versus_up"

    def __init__(self, service: VersusUpService, app_root: str | Path, targets: list[str] | None = None) -> None:
        super().__init__(app_root)
        self.service = service
        self._vision_threads: dict[str, tuple[QThread, VisionWorker]] = {}
        self._vision_focus_product_id: str | None = None
        self._vision_focus_criterion_id: str | None = None
        self._product_header_cards: dict[str, ProductMatrixCellWidget] = {}
        self._criterion_header_cards: dict[str, CriterionMatrixCellWidget] = {}
        self._building_matrix = False
        self._detail_mode = "criterion"
        self._history_mode = "recent"
        install_qt_warning_probe()
        self.setWindowTitle(APP_TITLE)
        self.resize(1280, 800)
        self.setMinimumSize(900, 600)
        self.setStyleSheet(build_shell_stylesheet())
        self._build_dialogs()
        self._build_ui()
        self._bind_actions()
        self._build_history_menu()
        self._build_product_palette()
        self._restore_window_state()
        self.service.open_recent_or_default()
        self._refresh_all()
        self._runtime_timer.start()

    def _build_dialogs(self) -> None:
        dialogs = build_window_dialogs(self, self._settings)
        self.history_dialog = dialogs.history_dialog
        self.detail_dialog = dialogs.detail_dialog
        self.radar_dialog = dialogs.radar_dialog
        self.server_dialog = dialogs.server_dialog
        self.vision_dialog = dialogs.vision_dialog
        self.history_panel = dialogs.history_panel
        self.detail_panel = dialogs.detail_panel
        self.compare_panel = dialogs.compare_panel
        self.server_panel = dialogs.server_panel
        self.vision_panel = dialogs.vision_panel

    def _build_ui(self) -> None:
        frame = build_frame(self, APP_TITLE, APP_SUBTITLE, self.app_root)
        self.frame = frame
        self.window_shell = frame.shell
        self.size_grip = frame.size_grip
        self.header_surface = frame.header
        self.header_surface.open_webui_btn.hide()
        self.runtime_status_badge = self.header_surface.runtime_status_badge
        self.asset_count_badge = self.header_surface.asset_count_badge
        self.utility_panel = HeaderUtilityPanel()
        frame.add_section(self.utility_panel)
        self.workspace_panel = WorkspacePanel()
        frame.add_section(self.workspace_panel, 1)
        # Status text on the left of the bottom row; the window's one primary on the right.
        # The project saves itself on every edit, so the primary is the deliverable: the report.
        self.status_label = frame.status
        self.export_btn = role_button("Export report", "primary")
        self.export_btn.setToolTip("Write the ranking and matrix as a Markdown report next to the project")
        frame.add_footer_buttons(self.export_btn)

    def _bind_actions(self) -> None:
        self.history_panel.new_btn.clicked.connect(self._new_project)
        self.history_panel.open_btn.clicked.connect(self._open_project)
        self.history_panel.add_preset_btn.clicked.connect(self._save_preset)
        self.history_panel.remove_preset_btn.clicked.connect(self._remove_preset)
        self.history_panel.recent_tab_btn.clicked.connect(lambda: self._set_history_mode("recent"))
        self.history_panel.presets_tab_btn.clicked.connect(lambda: self._set_history_mode("presets"))
        self.utility_panel.history_btn.clicked.connect(self._open_history_dialog)
        self.utility_panel.detail_btn.clicked.connect(self._open_detail_dialog)
        self.utility_panel.radar_btn.clicked.connect(self._open_radar_dialog)
        self.utility_panel.server_btn.clicked.connect(self._open_server_dialog)
        self.export_btn.clicked.connect(self._export_report)
        self.detail_panel.criterion_label_edit.editingFinished.connect(self._commit_criterion_detail)
        self.detail_panel.criterion_description_edit.textChanged.connect(self._commit_criterion_detail)
        self.detail_panel.criterion_type_combo.currentTextChanged.connect(self._commit_criterion_detail)
        self.detail_panel.criterion_direction_combo.currentTextChanged.connect(self._commit_criterion_detail)
        self.detail_panel.criterion_unit_edit.editingFinished.connect(self._commit_criterion_detail)
        self.detail_panel.criterion_include_box.toggled.connect(self._commit_criterion_detail)
        self.detail_panel.criterion_weight_slider.valueChanged.connect(self._commit_criterion_detail)
        self.detail_panel.product_name_edit.editingFinished.connect(self._commit_product_detail)
        self.detail_panel.product_color_edit.editingFinished.connect(self._commit_product_detail)
        self.detail_panel.product_notes_edit.textChanged.connect(self._commit_product_detail)
        self.detail_panel.product_favorite_box.toggled.connect(self._commit_product_detail)
        self.detail_panel.cell_value_edit.editingFinished.connect(self._commit_cell_detail)
        self.detail_panel.product_image_btn.clicked.connect(self._attach_image)
        self.detail_panel.open_vision_btn.clicked.connect(self._run_selected_product_vision)
        self.detail_panel.product_delete_btn.clicked.connect(self._remove_selected_product)
        self.detail_panel.product_remove_image_btn.clicked.connect(self._remove_selected_product_image)
        self.detail_panel.product_thumbnail.mousePressEvent = lambda _event: self._attach_image()
        self.server_panel.ollama_host_edit.editingFinished.connect(self._commit_runtime_settings)
        self.server_panel.vision_model_edit.editingFinished.connect(self._commit_runtime_settings)
        self.server_panel.classifier_model_edit.editingFinished.connect(self._commit_runtime_settings)
        self.vision_panel.attach_image_btn.clicked.connect(self._attach_image_for_focus)
        self.vision_panel.run_btn.clicked.connect(self._run_vision_for_focus)
        self.vision_panel.review_btn.clicked.connect(self._review_popup_product)
        self.history_panel.recent_list.itemDoubleClicked.connect(self._open_recent_item)
        self.history_panel.preset_list.itemDoubleClicked.connect(self._open_preset_item)
        self.workspace_panel.matrix_table.currentCellChanged.connect(self._sync_selection_from_table)
        self.workspace_panel.matrix_table.itemChanged.connect(self._handle_matrix_item_changed)
        self.workspace_panel.matrix_table.cellDoubleClicked.connect(self._open_detail_from_matrix_cell)
        self.workspace_panel.matrix_table.setContextMenuPolicy(Qt.CustomContextMenu)
        self.workspace_panel.matrix_table.customContextMenuRequested.connect(self._open_detail_from_context_menu)
        save_shortcut = QAction(self)
        save_shortcut.setShortcut("Ctrl+S")
        save_shortcut.triggered.connect(self._save_project)
        self.addAction(save_shortcut)

    def _build_history_menu(self) -> None:
        menu = QMenu(self)
        rename_action = menu.addAction("Rename")
        duplicate_action = menu.addAction("Duplicate")
        export_action = menu.addAction("Export")
        rename_action.triggered.connect(self._rename_project)
        duplicate_action.triggered.connect(self._duplicate_project)
        export_action.triggered.connect(self._export_report)
        self.history_panel.project_menu_btn.setMenu(menu)

    def _build_product_palette(self) -> None:
        product_palette = get_shell_accent_cycle()
        self.detail_panel.product_color_buttons = []
        while self.detail_panel.product_palette_row.count():
            item = self.detail_panel.product_palette_row.takeAt(0)
            widget = item.widget()
            if widget is not None:
                widget.deleteLater()
        size = space("icon_button_size")
        for color in product_palette:
            button = QPushButton("")
            set_button_role(button, "icon")
            button.setFixedSize(size, size)
            button.setToolTip(color)
            button.setAccessibleName(f"Product color {color}")
            button.clicked.connect(lambda _=False, c=color: self._select_product_color(c))
            button.setProperty("swatchColor", color)
            self.detail_panel.product_palette_row.addWidget(button)
            self.detail_panel.product_color_buttons.append(button)
        self.detail_panel.product_palette_row.addStretch(1)
        self._refresh_palette_selection(None)

    def _display_products(self) -> list[ProductRecord]:
        return self.service.sorted_products()

    def _refresh_all(self) -> None:
        self._refresh_history_card()
        self._rebuild_matrix()
        self._refresh_detail_panel()
        self._refresh_header()
        self._refresh_server_status()
        self._refresh_compare_summary()
        self._refresh_vision_panel()

    def _all_dialogs(self) -> list[QWidget]:
        return [self.history_dialog, self.detail_dialog, self.radar_dialog, self.server_dialog, self.vision_dialog]

    def _refresh_history_card(self) -> None:
        self.server_panel.ollama_host_edit.blockSignals(True)
        self.server_panel.vision_model_edit.blockSignals(True)
        self.server_panel.classifier_model_edit.blockSignals(True)
        project_title = self.service.state.project_meta.name.strip()
        project_category = self.service.state.project_meta.category.strip()
        history_label = " / ".join(part for part in (project_title, project_category) if part) or "No project loaded"
        self.history_panel.current_project_label.setText(history_label)
        self.server_panel.ollama_host_edit.setText(self.service.state.ollama_host)
        self.server_panel.vision_model_edit.setText(self.service.state.vision_model)
        self.server_panel.classifier_model_edit.setText(self.service.state.classifier_model)
        self.server_panel.ollama_host_edit.blockSignals(False)
        self.server_panel.vision_model_edit.blockSignals(False)
        self.server_panel.classifier_model_edit.blockSignals(False)
        self.history_panel.recent_list.clear()
        current_path = str(self.service.state.project_path) if self.service.state.project_path else ""
        for entry in self.service.recent_project_entries():
            label = entry["name"]
            if entry["category"]:
                label = f"{entry['name']}\n{entry['category']}"
            item = QListWidgetItem(label)
            item.setData(Qt.UserRole, entry["path"])
            item.setToolTip(entry["path"])
            self.history_panel.recent_list.addItem(item)
            if entry["path"] == current_path:
                self.history_panel.recent_list.setCurrentItem(item)
        self.history_panel.preset_list.clear()
        for preset in self.service.preset_entries():
            label = preset["name"]
            if preset["category"]:
                label = f"{preset['name']}\n{preset['category']}"
            item = QListWidgetItem(label)
            item.setData(Qt.UserRole, preset["id"])
            self.history_panel.preset_list.addItem(item)
        self.history_panel.list_stack.setCurrentIndex(0 if self._history_mode == "recent" else 1)
        # setChecked emits no clicked signal, so this cannot re-enter _set_history_mode.
        self.history_panel.recent_tab_btn.setChecked(self._history_mode == "recent")
        self.history_panel.presets_tab_btn.setChecked(self._history_mode == "presets")
        self.history_panel.remove_preset_btn.setVisible(self._history_mode == "presets")

    def _current_selection_summary(self) -> str:
        return selection_summary(self)

    def _set_history_mode(self, mode: str) -> None:
        self._history_mode = mode
        self._refresh_history_card()

    def _open_panel_dialog(self, dialog: PanelDialog, refresh_callback=None) -> None:
        open_panel_dialog(self, dialog, refresh_callback)

    def _open_history_dialog(self) -> None:
        self._open_panel_dialog(self.history_dialog, self._refresh_history_card)

    def _open_detail_dialog(self) -> None:
        self._open_panel_dialog(self.detail_dialog, self._refresh_detail_panel)

    def _open_radar_dialog(self) -> None:
        self._open_panel_dialog(self.radar_dialog, self._refresh_compare_summary)

    def _open_server_dialog(self) -> None:
        self._open_panel_dialog(self.server_dialog, self._refresh_server_status)

    def _open_vision_dialog(self) -> None:
        self._open_panel_dialog(self.vision_dialog, self._refresh_vision_panel)

    def _matrix_row_count(self) -> int:
        return matrix_controller.matrix_row_count(self)

    def _matrix_col_count(self) -> int:
        return matrix_controller.matrix_col_count(self)

    def _is_data_cell(self, row: int, column: int) -> bool:
        return matrix_controller.is_data_cell(self, row, column)

    def _is_product_header(self, row: int, column: int) -> bool:
        return matrix_controller.is_product_header(self, row, column)

    def _is_criterion_header(self, row: int, column: int) -> bool:
        return matrix_controller.is_criterion_header(self, row, column)

    def _criterion_for_row(self, row: int) -> CriterionRecord | None:
        return matrix_controller.criterion_for_row(self, row)

    def _product_for_col(self, column: int) -> ProductRecord | None:
        return matrix_controller.product_for_col(self, column)

    def _display_cell_value(self, product_id: str, criterion: CriterionRecord) -> str:
        return matrix_controller.display_cell_value(self, product_id, criterion)

    def _criterion_header_text(self, criterion: CriterionRecord) -> str:
        meta = []
        if criterion.unit:
            meta.append(criterion.unit)
        meta.append("high" if criterion.direction == "high" else "low")
        meta.append(f"W{criterion.weight:.1f}")
        return f"{criterion.label}\n{' / '.join(meta)}"

    def _make_table_item(self, text: str, *, role: str, raw_value: str = "", criterion: CriterionRecord | None = None) -> QTableWidgetItem:
        return matrix_controller.make_table_item(self, text, role=role, raw_value=raw_value, criterion=criterion)

    def _apply_data_cell_style(self, item: QTableWidgetItem, criterion: CriterionRecord, raw_value: str) -> None:
        matrix_controller.apply_data_cell_style(self, item, criterion, raw_value)

    def _rebuild_matrix(self) -> None:
        matrix_controller.rebuild_matrix(self)

    def _refresh_detail_panel(self) -> None:
        matrix_controller.refresh_detail_panel(self)

    def _build_insight_segments(self, product: ProductRecord) -> list[tuple[str, float, str]]:
        return matrix_controller.build_insight_segments(self, product)

    def _refresh_compare_summary(self) -> None:
        matrix_controller.refresh_compare_summary(self)

    def _refresh_header(self) -> None:
        matrix_controller.refresh_header(self)

    def _refresh_server_status(self) -> None:
        matrix_controller.refresh_server_status(self)

    def _selected_product(self) -> ProductRecord | None:
        return self.service.product_by_id(self.service.state.selected_product_id)

    def _selected_criterion(self) -> CriterionRecord | None:
        return self.service.criterion_by_id(self.service.state.selected_criterion_id)

    def _sync_selection_from_product_list(self) -> None:
        workspace_controller.sync_selection_from_product_list(self)

    def _sync_selection_from_table(self, current_row: int, current_column: int, _previous_row: int, _previous_column: int) -> None:
        matrix_controller.sync_selection_from_table(self, current_row, current_column, _previous_row, _previous_column)

    def _handle_matrix_item_changed(self, item: QTableWidgetItem) -> None:
        matrix_controller.handle_matrix_item_changed(self, item)

    def _commit_cell_detail(self) -> None:
        matrix_controller.commit_cell_detail(self)

    def _commit_criterion_detail(self) -> None:
        matrix_controller.commit_criterion_detail(self)

    def _commit_product_detail(self) -> None:
        matrix_controller.commit_product_detail(self)

    def _select_product_color(self, color: str) -> None:
        matrix_controller.select_product_color(self, color)

    def _product_accent(self, product: ProductRecord | None, fallback_index: int | None = None) -> str:
        accent_cycle = get_shell_accent_cycle()
        if product and product.color:
            return product.color
        if product:
            products = self._display_products()
            index = next((i for i, item in enumerate(products) if item.id == product.id), 0)
            return accent_cycle[index % len(accent_cycle)]
        return accent_cycle[(fallback_index or 0) % len(accent_cycle)]

    def _refresh_palette_selection(self, selected_color: str | None) -> None:
        workspace_controller.refresh_palette_selection(self, selected_color)

    def _refresh_product_header_selection(self) -> None:
        selected = self._selected_product().id if self._selected_product() else None
        for product_id, widget in self._product_header_cards.items():
            widget.set_selected(product_id == selected)

    def _refresh_criterion_header_selection(self) -> None:
        selected = self._selected_criterion().id if self._selected_criterion() else None
        for criterion_id, widget in self._criterion_header_cards.items():
            widget.set_selected(criterion_id == selected and self._detail_mode != "product")

    def _select_product_header(self, column: int, product_id: str) -> None:
        workspace_controller.select_product_header(self, column, product_id)

    def _commit_runtime_settings(self) -> None:
        project_controller.commit_runtime_settings(self)

    def _new_project(self) -> None:
        project_controller.new_project(self)

    def _open_project(self) -> None:
        project_controller.open_project(self, APP_TITLE)

    def _save_project(self) -> None:
        project_controller.save_project(self, APP_TITLE)

    def _rename_project(self) -> None:
        project_controller.rename_project(self, APP_TITLE)

    def _duplicate_project(self) -> None:
        project_controller.duplicate_project(self, APP_TITLE)

    def _export_report(self) -> None:
        project_controller.export_report(self)

    def _export_project_snapshot(self) -> None:
        project_controller.export_project_snapshot(self)

    def _save_preset(self) -> None:
        project_controller.save_preset(self, APP_TITLE)

    def _remove_preset(self) -> None:
        project_controller.remove_preset(self)

    def _add_product(self) -> None:
        self.service.add_product()
        self._refresh_all()

    def _remove_selected_product(self) -> None:
        product = self._selected_product()
        if product is None:
            return
        self.service.remove_product(product.id)
        self._refresh_all()

    def _attach_image(self) -> None:
        vision_controller.attach_image(self)

    def _attach_image_for(self, product_id: str) -> None:
        vision_controller.attach_image_for(self, product_id)

    def _select_gallery_image(self, item) -> None:
        vision_controller.select_gallery_image(self, item)

    def _remove_selected_product_image(self) -> None:
        vision_controller.remove_selected_product_image(self)

    def _clear_product_gallery(self) -> None:
        while self.detail_panel.product_gallery_layout.count():
            item = self.detail_panel.product_gallery_layout.takeAt(0)
            widget = item.widget()
            if widget is not None:
                widget.hide()  # out of the layout but still a child until deleteLater runs
                widget.deleteLater()

    def _append_gallery_item(self, product: ProductRecord, image_path: str, is_main: bool) -> None:
        index = self.detail_panel.product_gallery_layout.count()
        # A checkable tile: the main image is the checked one. Only clicked is connected,
        # so setChecked here never selects an image (which would write the project).
        button = GalleryTile()  # square at GALLERY_TILE_SIZE
        button.setProperty("iconOnly", True)  # the shell drops the padding, so the image fits
        set_button_role(button, "segment")
        button.setCheckable(True)
        button.setChecked(is_main)
        button.setCursor(Qt.PointingHandCursor)
        button.setProperty("imagePath", image_path)
        button.setToolTip(Path(image_path).name + (" (main image)" if is_main else ""))
        pixmap = QPixmap(image_path)
        if not pixmap.isNull():
            button.setIcon(QIcon(pixmap.scaled(GALLERY_ICON_SIZE, GALLERY_ICON_SIZE, Qt.KeepAspectRatio, Qt.SmoothTransformation)))
            button.setIconSize(QSize(GALLERY_ICON_SIZE, GALLERY_ICON_SIZE))
            button.setText("")
        else:
            button.setText(Path(image_path).name[:10] or "IMG")
        button.clicked.connect(self._select_gallery_image)
        row = index // 4
        col = index % 4
        self.detail_panel.product_gallery_layout.addWidget(button, row, col)

    def _run_selected_product_vision(self) -> None:
        vision_controller.run_selected_product_vision(self)

    def _run_product_vision(self, product_id: str) -> None:
        vision_controller.run_product_vision(self, product_id)

    def _rename_product(self, product_id: str, value: str) -> None:
        workspace_controller.rename_product(self, product_id, value)

    def _rename_criterion(self, criterion_id: str, value: str) -> None:
        workspace_controller.rename_criterion(self, criterion_id, value)

    def _toggle_product_favorite(self, product_id: str, favorite: bool) -> None:
        workspace_controller.toggle_product_favorite(self, product_id, favorite)

    def _delete_product_from_header(self, product_id: str) -> None:
        workspace_controller.delete_product_from_header(self, product_id)

    def _add_criterion(self) -> None:
        workspace_controller.add_criterion(self)

    def _remove_selected_criterion(self) -> None:
        workspace_controller.remove_selected_criterion(self)

    def _open_recent_item(self, item: QListWidgetItem) -> None:
        project_controller.open_recent_item(self, item)

    def _open_preset_item(self, item: QListWidgetItem) -> None:
        project_controller.open_preset_item(self, item)

    def _start_vision_thread(self, product_id: str) -> None:
        vision_controller.start_vision_thread(self, product_id)

    def _cleanup_vision_thread(self, product_id: str) -> None:
        vision_controller.cleanup_vision_thread(self, product_id)

    def _on_vision_finished(self, product_id: str, _cache) -> None:
        vision_controller.on_vision_finished(self, product_id, _cache)

    def _on_vision_failed(self, product_id: str, message: str) -> None:
        vision_controller.on_vision_failed(self, product_id, message)

    def _review_popup_product(self) -> None:
        vision_controller.review_popup_product(self, APP_TITLE)

    def _refresh_vision_panel(self) -> None:
        vision_controller.refresh_vision_panel(self)

    def _run_vision_for_focus(self) -> None:
        vision_controller.run_vision_for_focus(self)

    def _attach_image_for_focus(self) -> None:
        vision_controller.attach_image_for_focus(self)

    def _open_detail_for_cell(self, row: int, column: int) -> None:
        workspace_controller.open_detail_for_cell(self, row, column)

    def _open_detail_from_matrix_cell(self, row: int, column: int) -> None:
        workspace_controller.open_detail_from_matrix_cell(self, row, column)

    def _open_detail_from_context_menu(self, pos: QPoint) -> None:
        workspace_controller.open_detail_from_context_menu(self, pos)

    def on_runtime_preferences_changed(self) -> None:
        for dialog in self._all_dialogs():
            dialog.setStyleSheet(dialog_stylesheet())

    def _restore_window_state(self) -> None:
        # A size saved by an older layout (minimum 1380 x 920) would hide the new default; drop it once.
        if self._settings.value("layout_state_version", 0, int) != LAYOUT_STATE_VERSION:
            return
        super()._restore_window_state()

    def closeEvent(self, event) -> None:
        self._settings.setValue("layout_state_version", LAYOUT_STATE_VERSION)
        super().closeEvent(event)  # base persists geometry + is_maximized


def start_app(targets: list[str] | None = None) -> int:
    app = QApplication.instance() or QApplication(sys.argv)
    window = VersusUpWindow(VersusUpService(), Path(__file__).resolve().parents[3] / APP_ID, targets)
    window.show()
    return app.exec()

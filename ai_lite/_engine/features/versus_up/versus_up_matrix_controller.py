from __future__ import annotations

from contexthub.ui.qt.shell import get_shell_palette
from features.versus_up.versus_up_qt_widgets import DONUT_COLORS, CriterionMatrixCellWidget, EdgeAddButton, ProductMatrixCellWidget, matrix_tones
from shared._engine.components.shell_layout import space

try:
    from PySide6.QtCore import Qt
    from PySide6.QtGui import QColor, QPixmap
    from PySide6.QtWidgets import QTableWidgetItem
except ImportError as exc:  # pragma: no cover
    raise ImportError("PySide6 is required for versus_up.") from exc


def matrix_row_count(window) -> int:
    return len(window.service.state.criteria) + 2


def matrix_col_count(window) -> int:
    return len(window.service.state.products) + 2


def is_data_cell(window, row: int, column: int) -> bool:
    return 0 < row < matrix_row_count(window) - 1 and 0 < column < matrix_col_count(window) - 1


def is_product_header(window, row: int, column: int) -> bool:
    return row == 0 and 0 < column < matrix_col_count(window) - 1


def is_criterion_header(window, row: int, column: int) -> bool:
    return column == 0 and 0 < row < matrix_row_count(window) - 1


def criterion_for_row(window, row: int):
    if not is_criterion_header(window, row, 0) and not (0 < row < matrix_row_count(window) - 1):
        return None
    return window.service.state.criteria[row - 1]


def product_for_col(window, column: int):
    if not is_product_header(window, 0, column) and not (0 < column < matrix_col_count(window) - 1):
        return None
    products = window._display_products()
    return products[column - 1] if 0 <= column - 1 < len(products) else None


def display_cell_value(window, product_id: str, criterion) -> str:
    raw = window.service.cell_value(product_id, criterion.id)
    if raw and criterion.unit and criterion.type == "number":
        return f"{raw} {criterion.unit}"
    return raw


def make_table_item(window, text: str, *, role: str, raw_value: str = "", criterion=None) -> QTableWidgetItem:
    palette = get_shell_palette()
    item = QTableWidgetItem(text)
    item.setTextAlignment(Qt.AlignCenter)
    item.setData(Qt.UserRole, role)
    if raw_value:
        item.setData(Qt.UserRole + 1, raw_value)
    if role == "corner":
        item.setForeground(QColor(palette.muted))
    elif role in {"add_product", "add_criterion", "filler"}:
        item.setForeground(QColor(palette.muted))
    else:
        item.setForeground(QColor(palette.text))
    if criterion is not None:
        item.setToolTip(f"{criterion.label}\n{criterion.description or 'No description'}\nWeight: {criterion.weight:.2f} / {criterion.direction}")
    return item


def apply_data_cell_style(window, item: QTableWidgetItem, criterion, raw_value: str) -> None:
    palette = get_shell_palette()
    item.setForeground(QColor(palette.text))
    if criterion.type == "number" and criterion.include_in_score:
        values = []
        for product in window._display_products():
            try:
                values.append(float(window.service.cell_value(product.id, criterion.id)))
            except Exception:
                continue
        try:
            current = float(raw_value)
        except Exception:
            current = None
        if values and current is not None:
            best = max(values) if criterion.direction == "high" else min(values)
            worst = min(values) if criterion.direction == "high" else max(values)
            best_fill, worst_fill, _ = matrix_tones(palette)
            if current == best:
                item.setBackground(QColor(best_fill))
                return
            if current == worst and len(values) > 1:
                item.setBackground(QColor(worst_fill))
                return
    item.setBackground(QColor(matrix_tones(palette)[2]))


def rebuild_matrix(window) -> None:
    table = window.workspace_panel.matrix_table
    window._building_matrix = True
    table.blockSignals(True)
    table.clear()
    table.setRowCount(matrix_row_count(window))
    table.setColumnCount(matrix_col_count(window))
    window._product_header_cards = {}
    window._criterion_header_cards = {}
    products = window._display_products()
    product_count = max(1, len(products))
    product_width = 178 if product_count <= 2 else 158 if product_count <= 4 else 144
    # Rows are at least a control and a gap tall; header rows grow to fit their cell widgets below.
    min_row = space("control_height") + space("inline_gap")
    for row in range(matrix_row_count(window)):
        table.setRowHeight(row, min_row)
    header_height = min_row
    for column in range(matrix_col_count(window)):
        if column == 0:
            table.setColumnWidth(column, 214)
        elif column == matrix_col_count(window) - 1:
            table.setColumnWidth(column, 110)
        else:
            table.setColumnWidth(column, product_width)
    table.setItem(0, 0, make_table_item(window, "Criteria / Products", role="corner"))
    for product_index, product in enumerate(products, start=1):
        table.setItem(0, product_index, make_table_item(window, "", role="product_header"))
        widget = ProductMatrixCellWidget(product.id, table)
        accent = product.color or DONUT_COLORS[(product_index - 1) % len(DONUT_COLORS)]
        widget.set_product(product, window.service.state.scores.get(product.id, 0.0), accent)
        widget.selected.connect(lambda product_id, column=product_index: window._select_product_header(column, product_id))
        widget.rename_requested.connect(window._rename_product)
        table.setCellWidget(0, product_index, widget)
        window._product_header_cards[product.id] = widget
        header_height = max(header_height, _widget_height(widget))
    table.setItem(0, matrix_col_count(window) - 1, make_table_item(window, "", role="add_product"))
    add_product_button = EdgeAddButton("+ Product", table)
    add_product_button.clicked.connect(window._add_product)
    table.setCellWidget(0, matrix_col_count(window) - 1, add_product_button)
    for row_index, criterion in enumerate(window.service.state.criteria, start=1):
        table.setItem(row_index, 0, make_table_item(window, "", role="criterion_header", criterion=criterion))
        criterion_widget = CriterionMatrixCellWidget(criterion.id, table)
        criterion_widget.set_criterion(criterion)
        criterion_widget.rename_requested.connect(window._rename_criterion)
        table.setCellWidget(row_index, 0, criterion_widget)
        window._criterion_header_cards[criterion.id] = criterion_widget
        table.setRowHeight(row_index, max(min_row, _widget_height(criterion_widget)))
        for col_index, product in enumerate(products, start=1):
            raw = window.service.cell_value(product.id, criterion.id)
            data_item = make_table_item(window, display_cell_value(window, product.id, criterion), role="data", raw_value=raw, criterion=criterion)
            apply_data_cell_style(window, data_item, criterion, raw)
            table.setItem(row_index, col_index, data_item)
        table.setItem(row_index, matrix_col_count(window) - 1, make_table_item(window, "", role="filler"))
    table.setItem(matrix_row_count(window) - 1, 0, make_table_item(window, "", role="add_criterion"))
    add_criterion_button = EdgeAddButton("+ Criterion", table)
    add_criterion_button.clicked.connect(window._add_criterion)
    table.setCellWidget(matrix_row_count(window) - 1, 0, add_criterion_button)
    for column in range(1, matrix_col_count(window)):
        table.setItem(matrix_row_count(window) - 1, column, make_table_item(window, "", role="filler"))
    table.setRowHeight(0, header_height)
    table.blockSignals(False)
    window._building_matrix = False
    window._refresh_product_header_selection()
    window._refresh_criterion_header_selection()


def _widget_height(widget) -> int:
    """Height a matrix cell widget needs once the shell's styles apply to it."""
    widget.ensurePolished()
    return widget.sizeHint().height()


def refresh_detail_panel(window) -> None:
    criterion = window._selected_criterion()
    product = window._selected_product()
    product_mode = window._detail_mode == "product" and product is not None
    panel = window.detail_panel
    for widget in (
        panel.criterion_label_edit,
        panel.criterion_description_edit,
        panel.criterion_type_combo,
        panel.criterion_direction_combo,
        panel.criterion_unit_edit,
        panel.criterion_include_box,
        panel.criterion_weight_slider,
        panel.product_name_edit,
        panel.product_color_edit,
        panel.product_notes_edit,
        panel.product_favorite_box,
        panel.cell_value_edit,
    ):
        widget.blockSignals(True)
    raw_value = window.service.cell_value(product.id, criterion.id) if product and criterion else ""
    panel.mode_label.setText("Editing product" if product_mode else "Editing criterion")
    panel.selected_product_label.setText(product.name if product else "No product selected")
    panel.selected_criterion_label.setText(criterion.label if criterion else "No criterion selected")
    panel.cell_value_edit.setText(raw_value)
    if product and criterion:
        panel.cell_value_hint.setText("Edit the current matrix value here. Vision opens from this cell context.")
    elif product:
        panel.cell_value_hint.setText("Select a criterion row as well to edit a cell value.")
    else:
        panel.cell_value_hint.setText("Double-click a matrix cell or right-click to open this panel.")
    panel.product_name_edit.setText(product.name if product else "")
    panel.product_color_edit.setText(product.color if product else "")
    panel.product_notes_edit.setPlainText(product.notes if product else "")
    panel.product_favorite_box.setChecked(product.favorite if product else False)
    product_color = window._product_accent(product)
    window._clear_product_gallery()
    images = (product.image_paths or ([product.image_path] if product.image_path else [])) if product else []
    for image_path in images:
        window._append_gallery_item(product, image_path, image_path == product.image_path)
    panel.product_gallery_host.setVisible(bool(images))
    # The thumbnail sits in the images well; it shows the main image, or a muted placeholder.
    pixmap = QPixmap(product.image_path) if product and product.image_path else QPixmap()
    if not pixmap.isNull():
        panel.product_thumbnail.setPixmap(pixmap.scaled(360, 188, Qt.KeepAspectRatio, Qt.SmoothTransformation))
        panel.product_thumbnail.setText("")
    else:
        panel.product_thumbnail.setPixmap(QPixmap())
        if product and product.image_path:
            panel.product_thumbnail.setText("Image unavailable")
        else:
            panel.product_thumbnail.setText("No image. Click here or use Add images.")
    panel.criterion_label_edit.setText(criterion.label if criterion else "")
    panel.criterion_description_edit.setPlainText(criterion.description if criterion else "")
    panel.criterion_type_combo.setCurrentText(criterion.type if criterion else "number")
    panel.criterion_direction_combo.setCurrentText(criterion.direction if criterion else "high")
    panel.criterion_unit_edit.setText(criterion.unit if criterion else "")
    panel.criterion_include_box.setChecked(criterion.include_in_score if criterion else False)
    weight = int(round((criterion.weight if criterion else 1.0) * 100))
    panel.criterion_weight_slider.setValue(weight)
    panel.weight_value_label.setText(f"{(weight / 100):.2f}")
    criterion_enabled = criterion is not None and not product_mode
    product_enabled = product is not None and product_mode
    for widget in (panel.product_name_edit, panel.product_color_edit, panel.product_notes_edit, panel.product_favorite_box, panel.product_image_btn, panel.product_delete_btn):
        widget.setEnabled(product_enabled)
    panel.product_thumbnail.setEnabled(product_enabled)
    panel.product_gallery_host.setEnabled(product_enabled)
    panel.product_remove_image_btn.setEnabled(product_enabled and product is not None and bool(product.image_path))
    panel.cell_value_edit.setEnabled(product is not None and criterion is not None)
    panel.open_vision_btn.setEnabled(product is not None)
    for widget in (panel.criterion_label_edit, panel.criterion_description_edit, panel.criterion_type_combo, panel.criterion_direction_combo, panel.criterion_unit_edit, panel.criterion_include_box, panel.criterion_weight_slider):
        widget.setEnabled(criterion_enabled)
    panel.show_page(0 if product_mode else 1)
    window._refresh_palette_selection(product_color if product_mode else None)
    window._refresh_product_header_selection()
    window._refresh_criterion_header_selection()
    for widget in (
        panel.criterion_label_edit,
        panel.criterion_description_edit,
        panel.criterion_type_combo,
        panel.criterion_direction_combo,
        panel.criterion_unit_edit,
        panel.criterion_include_box,
        panel.criterion_weight_slider,
        panel.product_name_edit,
        panel.product_color_edit,
        panel.product_notes_edit,
        panel.product_favorite_box,
        panel.cell_value_edit,
    ):
        widget.blockSignals(False)


def refresh_compare_summary(window) -> None:
    products = window._display_products()
    if not products:
        window.compare_panel.subtitle.setText("No products")
        window.compare_panel.radar.set_data([], [], None)
        return
    numeric = [criterion for criterion in window.service.state.criteria if criterion.type == "number" and criterion.include_in_score]
    axes = [criterion.label for criterion in numeric]
    series = []
    for index, product in enumerate(products):
        values = []
        for criterion in numeric:
            try:
                current = float(window.service.cell_value(product.id, criterion.id))
                peers = [float(window.service.cell_value(peer.id, criterion.id)) for peer in products if window.service.cell_value(peer.id, criterion.id)]
                lo = min(peers) if peers else current
                hi = max(peers) if peers else current
                span = hi - lo
                normalized = 1.0 if span == 0 else (current - lo) / span
                if criterion.direction == "low":
                    normalized = 1.0 - normalized
                values.append(max(0.05, normalized))
            except Exception:
                values.append(0.05)
        series.append((product.name, values, window._product_accent(product, index)))
    selected_name = window._selected_product().name if window._selected_product() else None
    window.compare_panel.subtitle.setText(
        f"Normalized multi-axis comparison. {selected_name} is highlighted." if selected_name else "Normalized multi-axis comparison across numeric criteria."
    )
    window.compare_panel.radar.set_data(axes, series, selected_name)


def refresh_header(window) -> None:
    product_count = len(window.service.state.products)
    criterion_count = len(window.service.state.criteria)
    window.asset_count_badge.setText(f"{product_count} products / {criterion_count} criteria")
    status, _mode = window.service.build_runtime_status()
    window.runtime_status_badge.setText(status)
    project_name = window.service.state.project_meta.name.strip() or "No project loaded"
    category = window.service.state.project_meta.category.strip() or "-"
    window.utility_panel.project_label.setText(project_name)
    window.utility_panel.meta_label.setText(f"{category} / {product_count} products / {criterion_count} criteria")
    window.utility_panel.selection_label.setText(window._current_selection_summary())


def refresh_server_status(window) -> None:
    window.server_panel.server_runtime_label.setText(window.service.state.status_text)
    # Every status change (save, export, preset, load) ends here, so the bottom row follows it.
    status_label = getattr(window, "status_label", None)
    if status_label is not None:
        status_label.setText(window.service.state.status_text)
    product = window._selected_product()
    error = product.vision_cache.error if product and product.vision_status == "error" else ""
    window.server_panel.server_last_error.setText(error or "No active issue.")


def sync_selection_from_table(window, current_row: int, current_column: int, _previous_row: int, _previous_column: int) -> None:
    if window._building_matrix or current_row < 0 or current_column < 0:
        return
    if is_data_cell(window, current_row, current_column):
        window._detail_mode = "criterion"
        window.service.select_cell(current_row - 1, current_column - 1)
    elif is_product_header(window, current_row, current_column):
        window._detail_mode = "product"
        product = product_for_col(window, current_column)
        window.service.state.selected_product_id = product.id if product else None
    elif is_criterion_header(window, current_row, current_column):
        window._detail_mode = "criterion"
        criterion = criterion_for_row(window, current_row)
        window.service.state.selected_criterion_id = criterion.id if criterion else None
    refresh_detail_panel(window)
    refresh_compare_summary(window)
    refresh_header(window)
    window._refresh_product_header_selection()


def handle_matrix_item_changed(window, item: QTableWidgetItem) -> None:
    if window._building_matrix:
        return
    row = item.row()
    column = item.column()
    if not is_data_cell(window, row, column):
        return
    criterion = criterion_for_row(window, row)
    product = product_for_col(window, column)
    if criterion is None or product is None:
        return
    text = item.text().strip()
    if criterion.unit and criterion.type == "number" and text.endswith(f" {criterion.unit}"):
        text = text[: -(len(criterion.unit) + 1)].rstrip()
    window.service.set_cell_value(product.id, criterion.id, text)
    window.service.recalculate_scores()
    window._refresh_all()


def commit_criterion_detail(window) -> None:
    criterion = window._selected_criterion()
    if criterion is None:
        return
    weight = window.detail_panel.criterion_weight_slider.value() / 100.0
    window.detail_panel.weight_value_label.setText(f"{weight:.2f}")
    window.service.update_criterion(
        criterion.id,
        label=window.detail_panel.criterion_label_edit.text().strip() or criterion.label,
        description=window.detail_panel.criterion_description_edit.toPlainText().strip(),
        data_type=window.detail_panel.criterion_type_combo.currentText(),
        weight=weight,
        direction=window.detail_panel.criterion_direction_combo.currentText(),
        unit=window.detail_panel.criterion_unit_edit.text().strip(),
        include_in_score=window.detail_panel.criterion_include_box.isChecked(),
    )
    window.service.autosave_project()
    rebuild_matrix(window)
    refresh_compare_summary(window)
    refresh_header(window)
    refresh_server_status(window)


def commit_product_detail(window) -> None:
    product = window._selected_product()
    if product is None or window._detail_mode != "product":
        return
    color = window.detail_panel.product_color_edit.text().strip()
    window.service.update_product(
        product.id,
        name=window.detail_panel.product_name_edit.text().strip() or product.name,
        color=color,
        notes=window.detail_panel.product_notes_edit.toPlainText().strip(),
        favorite=window.detail_panel.product_favorite_box.isChecked(),
    )
    rebuild_matrix(window)
    refresh_compare_summary(window)
    refresh_header(window)
    refresh_server_status(window)
    refresh_detail_panel(window)


def commit_cell_detail(window) -> None:
    product = window._selected_product()
    criterion = window._selected_criterion()
    if product is None or criterion is None:
        return
    value = window.detail_panel.cell_value_edit.text().strip()
    window.service.set_cell_value(product.id, criterion.id, value)
    window.service.recalculate_scores()
    rebuild_matrix(window)
    refresh_compare_summary(window)
    refresh_header(window)
    refresh_server_status(window)
    refresh_detail_panel(window)


def select_product_color(window, color: str) -> None:
    window.detail_panel.product_color_edit.setText(color)
    commit_product_detail(window)

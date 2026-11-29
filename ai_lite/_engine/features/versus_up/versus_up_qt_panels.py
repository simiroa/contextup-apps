from __future__ import annotations

from contexthub.ui.qt.shell import ElidedLabel, set_surface_role
from features.versus_up.versus_up_qt_widgets import RadarCompareWidget, footer_row, role_button
from shared._engine.components.shell_layout import field, row, section, space, well

try:
    from PySide6.QtCore import Qt
    from PySide6.QtWidgets import (
        QAbstractItemView,
        QButtonGroup,
        QCheckBox,
        QComboBox,
        QFrame,
        QGridLayout,
        QHBoxLayout,
        QLabel,
        QLineEdit,
        QListWidget,
        QPlainTextEdit,
        QPushButton,
        QScrollArea,
        QSizePolicy,
        QSlider,
        QStackedLayout,
        QTableWidget,
        QVBoxLayout,
        QWidget,
    )
except ImportError as exc:  # pragma: no cover
    raise ImportError("PySide6 is required for versus_up.") from exc

# Image tiles in the Cell detail gallery: a fixed square so four sit on a row.
GALLERY_TILE_SIZE = 88
GALLERY_ICON_SIZE = 72


class GalleryTile(QPushButton):
    """A square image tile. Every stylesheet polish sets a button's minimum height from the shell's
    min-height, which undoes setFixedSize, so the tile states its size in its own sheet instead
    (inner size plus the role's 1px border, as the shell's icon role does)."""

    def __init__(self) -> None:
        super().__init__()
        inner = GALLERY_TILE_SIZE - 2
        self.setSizePolicy(QSizePolicy.Fixed, QSizePolicy.Fixed)
        self.setStyleSheet(
            f"QPushButton {{ min-width: {inner}px; max-width: {inner}px; min-height: {inner}px; max-height: {inner}px; padding: 0px; }}"
        )


def _flat_layout(widget: QWidget, spacing: str = "section_gap") -> QVBoxLayout:
    """A container that draws nothing: the dialog's window padding is the only margin."""
    layout = QVBoxLayout(widget)
    layout.setContentsMargins(0, 0, 0, 0)
    layout.setSpacing(space(spacing))
    return layout


def _hint(text: str = "") -> QLabel:
    label = QLabel(text)
    label.setObjectName("summaryText")
    label.setWordWrap(True)
    return label


class MatrixTableWidget(QTableWidget):
    def keyPressEvent(self, event) -> None:  # noqa: N802
        key = event.key()
        if key in (Qt.Key_Left, Qt.Key_Right, Qt.Key_Up, Qt.Key_Down):
            row = self.currentRow()
            column = self.currentColumn()
            if self.rowCount() >= 3 and self.columnCount() >= 3:
                if row <= 0:
                    row = 1
                elif row >= self.rowCount() - 1:
                    row = self.rowCount() - 2
                if column <= 0:
                    column = 1
                elif column >= self.columnCount() - 1:
                    column = self.columnCount() - 2
                if key == Qt.Key_Left:
                    column = max(1, column - 1)
                elif key == Qt.Key_Right:
                    column = min(self.columnCount() - 2, column + 1)
                elif key == Qt.Key_Up:
                    row = max(1, row - 1)
                elif key == Qt.Key_Down:
                    row = min(self.rowCount() - 2, row + 1)
                self.setCurrentCell(row, column)
                return
        super().keyPressEvent(event)


class HistoryPanel(QFrame):
    """History dialog: recent projects and presets. Open is the dialog's one primary."""

    def __init__(self) -> None:
        super().__init__()
        layout = _flat_layout(self, "row_gap")
        self.current_project_label = ElidedLabel("No project loaded")
        self.current_project_label.setObjectName("summaryText")

        # Recent / Presets is a view switch: a checkable segment pair, one always checked.
        self.recent_tab_btn = role_button("Recent", "segment")
        self.presets_tab_btn = role_button("Presets", "segment")
        self.tab_group = QButtonGroup(self)
        self.tab_group.setExclusive(True)
        for button in (self.recent_tab_btn, self.presets_tab_btn):
            button.setCheckable(True)
            self.tab_group.addButton(button)
        self.recent_tab_btn.setChecked(True)
        self.add_preset_btn = role_button("Save preset", "secondary")
        self.add_preset_btn.setToolTip("Save the current comparison structure as a preset")
        self.project_menu_btn = role_button("More", "secondary")
        switch_row = row(self.recent_tab_btn, self.presets_tab_btn)
        switch_row.addStretch(1)
        switch_row.addWidget(self.add_preset_btn)
        switch_row.addWidget(self.project_menu_btn)

        # Lists are wells by default in the shell.
        self.recent_list = QListWidget()
        self.recent_list.setAlternatingRowColors(False)
        self.preset_list = QListWidget()
        self.preset_list.setAlternatingRowColors(False)
        list_host = QWidget()
        self.list_stack = QStackedLayout(list_host)
        self.list_stack.setContentsMargins(0, 0, 0, 0)
        self.list_stack.addWidget(self.recent_list)
        self.list_stack.addWidget(self.preset_list)

        self.remove_preset_btn = role_button("Delete preset", "danger")
        self.new_btn = role_button("New", "secondary")
        self.open_btn = role_button("Open…", "primary")
        self.open_btn.setToolTip("Open a project file")

        layout.addWidget(self.current_project_label)
        layout.addLayout(switch_row)
        layout.addWidget(list_host, 1)
        layout.addLayout(footer_row(self.new_btn, self.open_btn, leading=(self.remove_preset_btn,)))


class HeaderUtilityPanel(QFrame):
    """Top of the main window: the project summary on the left, the tool windows on the right."""

    def __init__(self) -> None:
        super().__init__()
        layout = QHBoxLayout(self)
        layout.setContentsMargins(0, 0, 0, 0)
        layout.setSpacing(space("section_gap"))

        summary_col = QVBoxLayout()
        summary_col.setContentsMargins(0, 0, 0, 0)
        summary_col.setSpacing(0)
        self.project_label = ElidedLabel("No project loaded")
        self.project_label.setObjectName("sectionTitle")
        self.meta_label = ElidedLabel("Category: -")
        self.meta_label.setObjectName("summaryText")
        self.selection_label = ElidedLabel("Selection: nothing selected")
        self.selection_label.setObjectName("summaryText")
        summary_col.addWidget(self.project_label)
        summary_col.addWidget(self.meta_label)
        summary_col.addWidget(self.selection_label)

        # Each opens a tool window; none of them is the window's primary action.
        self.history_btn = role_button("History", "secondary")
        self.detail_btn = role_button("Cell detail", "secondary")
        self.radar_btn = role_button("Radar", "secondary")
        self.server_btn = role_button("Server", "secondary")
        button_row = row(self.history_btn, self.detail_btn, self.radar_btn, self.server_btn)

        layout.addLayout(summary_col, 1)
        layout.addLayout(button_row, 0)


class WorkspacePanel(QFrame):
    """The comparison matrix, drawn in a well, with a one-line legend under it."""

    def __init__(self) -> None:
        super().__init__()
        layout = _flat_layout(self, "label_gap")
        self.matrix_table = MatrixTableWidget()
        well(self.matrix_table)
        self.matrix_table.horizontalHeader().hide()
        self.matrix_table.verticalHeader().hide()
        self.matrix_table.setMouseTracking(True)
        self.matrix_table.setShowGrid(True)
        self.matrix_table.setWordWrap(True)
        self.matrix_table.setCornerButtonEnabled(False)
        self.matrix_table.setSelectionMode(QAbstractItemView.SingleSelection)
        self.matrix_table.setSelectionBehavior(QAbstractItemView.SelectItems)
        self.matrix_table.setEditTriggers(QAbstractItemView.DoubleClicked | QAbstractItemView.EditKeyPressed | QAbstractItemView.AnyKeyPressed)
        self.matrix_context_label = ElidedLabel(
            "Green marks the best value of a scored criterion, red the worst. Double-click a cell to open Cell detail."
        )
        self.matrix_context_label.setObjectName("summaryText")
        layout.addWidget(self.matrix_table, 1)
        layout.addWidget(self.matrix_context_label)


class CompareSummaryPanel(QFrame):
    def __init__(self) -> None:
        super().__init__()
        layout = _flat_layout(self, "row_gap")
        self.subtitle = ElidedLabel("")
        self.subtitle.setObjectName("summaryText")
        # The radar is a canvas, so it sits in a well.
        canvas = QFrame()
        well(canvas)
        canvas_layout = QVBoxLayout(canvas)
        pad = space("group_padding")
        canvas_layout.setContentsMargins(pad, pad, pad, pad)
        self.radar = RadarCompareWidget()
        canvas_layout.addWidget(self.radar)
        layout.addWidget(self.subtitle)
        layout.addWidget(canvas, 1)


class CriterionDetailPanel(QFrame):
    """Cell detail dialog. One page for a product header, one for a criterion or a data cell.
    Every level is window -> well or input; Open Vision is the dialog's one primary."""

    def __init__(self) -> None:
        super().__init__()
        self.setMinimumWidth(420)
        layout = _flat_layout(self, "row_gap")

        # The selected cell.
        self.mode_label = QLabel("Select a matrix cell to inspect or edit.")
        self.mode_label.setObjectName("mutedSmall")
        self.selected_product_label = ElidedLabel("Product")
        self.selected_product_label.setObjectName("sectionTitle")
        self.selected_criterion_label = ElidedLabel("Criterion")
        self.selected_criterion_label.setObjectName("summaryText")
        self.cell_value_edit = QLineEdit()
        self.cell_value_edit.setPlaceholderText("Cell value")
        self.cell_value_hint = _hint("Double-click a cell or right-click to open this panel.")
        cell_box, cell_layout = section()
        heading = QVBoxLayout()
        heading.setContentsMargins(0, 0, 0, 0)
        heading.setSpacing(0)
        heading.addWidget(self.mode_label)
        heading.addWidget(self.selected_product_label)
        heading.addWidget(self.selected_criterion_label)
        cell_layout.addLayout(heading)
        cell_layout.addWidget(field("Value", self.cell_value_edit))
        cell_layout.addWidget(self.cell_value_hint)

        # Product page.
        self.product_section = QWidget()
        self.product_form = _flat_layout(self.product_section)
        images_box, images_layout = section("Images")
        self.product_preview_card = QFrame()
        well(self.product_preview_card)
        preview_layout = QVBoxLayout(self.product_preview_card)
        pad = space("group_padding")
        preview_layout.setContentsMargins(pad, pad, pad, pad)
        preview_layout.setSpacing(space("inline_gap"))
        self.product_thumbnail = QLabel("No image")
        self.product_thumbnail.setObjectName("summaryText")
        self.product_thumbnail.setAlignment(Qt.AlignCenter)
        self.product_thumbnail.setMinimumHeight(168)
        self.product_thumbnail.setMaximumHeight(192)
        self.product_thumbnail.setWordWrap(True)
        self.product_thumbnail.setScaledContents(False)
        self.product_thumbnail.setCursor(Qt.PointingHandCursor)
        self.product_thumbnail.setToolTip("Click to add images")
        preview_layout.addWidget(self.product_thumbnail)
        # Tiles wrap four to a row; the dialog's own scroll area scrolls when there are many.
        # (A nested scroll area cached its first, empty size and squashed the tiles.)
        self.product_gallery_host = QWidget()
        set_surface_role(self.product_gallery_host, "content")
        self.product_gallery_layout = QGridLayout(self.product_gallery_host)
        self.product_gallery_layout.setContentsMargins(0, 0, 0, 0)
        self.product_gallery_layout.setHorizontalSpacing(space("inline_gap"))
        self.product_gallery_layout.setVerticalSpacing(space("inline_gap"))
        self.product_gallery_layout.setAlignment(Qt.AlignLeft | Qt.AlignTop)
        preview_layout.addWidget(self.product_gallery_host)
        self.product_image_btn = role_button("Add images", "secondary")
        self.product_remove_image_btn = role_button("Remove image", "danger")
        self.product_media_row = row(self.product_image_btn, self.product_remove_image_btn)
        self.product_media_row.addStretch(1)
        images_layout.addWidget(self.product_preview_card)
        images_layout.addLayout(self.product_media_row)

        identity_box, identity_layout = section("Product")
        self.product_name_edit = QLineEdit()
        self.product_name_edit.setPlaceholderText("Product name")
        self.product_color_edit = QLineEdit()
        self.product_color_edit.setReadOnly(True)
        self.product_color_edit.hide()
        self.product_palette_row = QHBoxLayout()
        self.product_palette_row.setContentsMargins(0, 0, 0, 0)
        self.product_palette_row.setSpacing(space("inline_gap"))
        self.product_color_buttons: list[QPushButton] = []
        palette_host = QWidget()
        palette_host.setLayout(self.product_palette_row)
        self.product_notes_edit = QPlainTextEdit()
        self.product_notes_edit.setMaximumHeight(84)
        self.product_notes_edit.setPlaceholderText("Why this model matters, trade-offs, or purchase notes.")
        self.product_favorite_box = QCheckBox("Pin to the front of the matrix")
        identity_layout.addWidget(field("Name", self.product_name_edit))
        identity_layout.addWidget(field("Color", palette_host))
        identity_layout.addWidget(field("Notes", self.product_notes_edit))
        identity_layout.addWidget(self.product_favorite_box)

        self.product_delete_btn = role_button("Delete product", "danger")
        delete_row = row(self.product_delete_btn)
        delete_row.addStretch(1)
        self.product_form.addWidget(images_box)
        self.product_form.addWidget(identity_box)
        self.product_form.addLayout(delete_row)
        self.product_form.addStretch(1)

        # Criterion page.
        self.criterion_section = QWidget()
        criterion_layout = _flat_layout(self.criterion_section)
        self.criterion_card, form = section("Criterion")
        self.criterion_label_edit = QLineEdit()
        self.criterion_description_edit = QPlainTextEdit()
        self.criterion_description_edit.setMaximumHeight(88)
        self.criterion_type_combo = QComboBox()
        self.criterion_type_combo.addItems(["number", "text"])
        self.criterion_direction_combo = QComboBox()
        self.criterion_direction_combo.addItems(["high", "low"])
        self.criterion_unit_edit = QLineEdit()
        self.criterion_include_box = QCheckBox("Reflect in final score")
        self.weight_value_label = QLabel("1.00")
        self.criterion_weight_slider = QSlider(Qt.Horizontal)
        self.criterion_weight_slider.setRange(0, 500)
        weight_host = QWidget()
        weight_host.setLayout(row(self.criterion_weight_slider, self.weight_value_label))
        weight_host.layout().setStretch(0, 1)
        kind_row = QHBoxLayout()
        kind_row.setContentsMargins(0, 0, 0, 0)
        kind_row.setSpacing(space("inline_gap"))
        kind_row.addWidget(field("Type", self.criterion_type_combo), 1)
        kind_row.addWidget(field("Direction", self.criterion_direction_combo), 1)
        form.addWidget(field("Label", self.criterion_label_edit))
        form.addWidget(field("Description", self.criterion_description_edit))
        form.addLayout(kind_row)
        form.addWidget(field("Unit", self.criterion_unit_edit))
        form.addWidget(field("Weight", weight_host))
        form.addWidget(self.criterion_include_box)
        criterion_layout.addWidget(self.criterion_card)
        criterion_layout.addStretch(1)

        # Everything above the bottom row scrolls, so the dialog can be short.
        self.detail_scroll = QScrollArea()
        self.detail_scroll.setWidgetResizable(True)
        self.detail_scroll.setFrameShape(QFrame.NoFrame)
        self.detail_scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarAlwaysOff)
        set_surface_role(self.detail_scroll.viewport(), "content")
        detail_scroll_body = QWidget()
        set_surface_role(detail_scroll_body, "content")
        detail_scroll_layout = _flat_layout(detail_scroll_body)
        self.detail_stack = QStackedLayout()
        self.detail_stack.addWidget(self.product_section)
        self.detail_stack.addWidget(self.criterion_section)
        stack_host = QWidget()
        stack_host.setLayout(self.detail_stack)
        detail_scroll_layout.addWidget(cell_box)
        detail_scroll_layout.addWidget(stack_host)
        detail_scroll_layout.addStretch(1)
        self.detail_scroll.setWidget(detail_scroll_body)
        self._scroll_body_layout = detail_scroll_layout
        self.detail_scroll.verticalScrollBar().rangeChanged.connect(self._fit_scrollbar_gap)
        self.show_page(1)

        self.open_vision_btn = role_button("Open Vision", "primary")
        layout.addWidget(self.detail_scroll, 1)
        layout.addLayout(footer_row(self.open_vision_btn))

    def show_page(self, index: int) -> None:
        """0 = product, 1 = criterion. The hidden page stops counting towards the height,
        so the short criterion page does not scroll by the product page's height."""
        self.detail_stack.setCurrentIndex(index)
        for page_index, page in enumerate((self.product_section, self.criterion_section)):
            policy = QSizePolicy.Preferred if page_index == index else QSizePolicy.Ignored
            page.setSizePolicy(policy, policy)

    def _fit_scrollbar_gap(self, _minimum: int, maximum: int) -> None:
        # Keep fields off the scroll bar only while it shows; otherwise they line up with the bottom row.
        self._scroll_body_layout.setContentsMargins(0, 0, space("inline_gap") if maximum > 0 else 0, 0)


class ServerStatusPanel(QFrame):
    def __init__(self) -> None:
        super().__init__()
        layout = _flat_layout(self, "row_gap")
        hint = _hint("Runtime and model endpoints used by Vision processing.")
        self.server_runtime_label = QLabel("")
        self.server_runtime_label.setWordWrap(True)
        self.server_last_error = _hint("")
        self.ollama_host_edit = QLineEdit()
        self.vision_model_edit = QLineEdit()
        self.classifier_model_edit = QLineEdit()
        layout.addWidget(hint)
        layout.addWidget(field("Status", self.server_runtime_label))
        layout.addWidget(field("Ollama host", self.ollama_host_edit))
        model_row = QHBoxLayout()
        model_row.setContentsMargins(0, 0, 0, 0)
        model_row.setSpacing(space("inline_gap"))
        model_row.addWidget(field("Vision model", self.vision_model_edit), 1)
        model_row.addWidget(field("Classifier model", self.classifier_model_edit), 1)
        layout.addLayout(model_row)
        layout.addWidget(field("Last issue", self.server_last_error))
        layout.addStretch(1)


class VisionProcessingPanel(QFrame):
    """AI Vision dialog: the focus cell, one panel with the result, Run Vision as the one primary."""

    def __init__(self) -> None:
        super().__init__()
        layout = _flat_layout(self, "row_gap")
        heading = QVBoxLayout()
        heading.setContentsMargins(0, 0, 0, 0)
        heading.setSpacing(0)
        self.context_label = ElidedLabel("Select a matrix cell to start AI processing.")
        self.context_label.setObjectName("sectionTitle")
        self.meta_label = ElidedLabel("No product selected")
        self.meta_label.setObjectName("summaryText")
        heading.addWidget(self.context_label)
        heading.addWidget(self.meta_label)
        self.state_card = QFrame()
        set_surface_role(self.state_card, "panel")
        state_layout = QVBoxLayout(self.state_card)
        pad = space("group_padding")
        state_layout.setContentsMargins(pad, pad, pad, pad)
        state_layout.setSpacing(space("label_gap"))
        self.status_label = QLabel("Attach a product image, then run Vision.")
        self.status_label.setObjectName("fieldLabel")
        self.summary_label = QLabel("Vision results will summarize the selected product and help fill criteria.")
        self.summary_label.setWordWrap(True)
        self.raw_text_label = _hint("")
        state_layout.addWidget(self.status_label)
        state_layout.addWidget(self.summary_label)
        state_layout.addWidget(self.raw_text_label)
        state_layout.addStretch(1)
        self.attach_image_btn = role_button("Attach image", "secondary")
        self.review_btn = role_button("Review proposals", "secondary")
        self.review_btn.setEnabled(False)
        self.run_btn = role_button("Run Vision", "primary")
        layout.addLayout(heading)
        layout.addWidget(self.state_card, 1)
        layout.addLayout(footer_row(self.attach_image_btn, self.review_btn, self.run_btn))

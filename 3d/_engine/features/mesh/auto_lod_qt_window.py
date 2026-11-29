from __future__ import annotations

import os
import sys
import threading
from pathlib import Path

from contexthub.ui.qt.panels import FixedParameterPanel
from contexthub.ui.qt.shell import (
    apply_app_icon,
    build_shell_stylesheet,
    refresh_runtime_preferences,
    runtime_settings_signature,
    set_button_role,
)
from shared._engine.components.output_button import OutputButton
from shared._engine.components.shell_layout import build_frame, panel, row, section, space

from .auto_lod_logic import AutoLodSpec, allowed_extensions, supports_path
from .auto_lod_service import AutoLodService

try:
    from PySide6.QtCore import Qt, QTimer, Signal
    from PySide6.QtWidgets import (
        QAbstractItemView,
        QApplication,
        QDoubleSpinBox,
        QFileDialog,
        QFrame,
        QHBoxLayout,
        QLabel,
        QListWidget,
        QMainWindow,
        QMessageBox,
        QProgressBar,
        QPushButton,
        QSpinBox,
        QVBoxLayout,
        QWidget,
    )
except ImportError as exc:
    raise ImportError("PySide6 is required for Auto LOD.") from exc


class AutoLodWindow(QMainWindow):
    progress_reported = Signal(int, int, str)
    task_completed = Signal(int, int, object, object)
    task_failed = Signal(str)

    def __init__(self, service: AutoLodService, app_root: Path, targets: list[str] | None) -> None:
        super().__init__()
        self.service = service
        self.spec = AutoLodSpec()
        self.app_root = Path(app_root)
        self.generated_paths: list[Path] = []
        self.is_processing = False
        self._dependency_status: dict[str, str | bool | None] = {}
        self._runtime_signature = runtime_settings_signature()
        self._runtime_timer = QTimer(self)
        self._runtime_timer.setInterval(1500)
        self._runtime_timer.timeout.connect(self._check_runtime_preferences)

        self.setWindowTitle(self.spec.title)
        self.setWindowFlags(Qt.Window | Qt.FramelessWindowHint)
        self.setAttribute(Qt.WA_TranslucentBackground, True)
        self.setAcceptDrops(True)
        self.resize(560, 620)
        self.setMinimumSize(480, 500)
        apply_app_icon(self, self.app_root)
        self.setStyleSheet(build_shell_stylesheet())

        self._build_ui()
        self._bind_actions()
        self._add_paths(Path(path) for path in (targets or []))
        self._refresh_ui()
        self._runtime_timer.start()

    def _build_ui(self) -> None:
        frame = build_frame(self, self.spec.title, self.spec.subtitle, self.app_root)
        self.frame = frame
        self.header_surface = frame.header
        self.header_surface.open_webui_btn.hide()

        # Shown only when the mesh processor is missing: a warning panel above the sections.
        self.dependency_card, dependency_layout = panel(tone="warning")
        dependency_layout.setSpacing(space("label_gap"))
        self.dependency_title = QLabel()
        self.dependency_title.setObjectName("title")
        self.dependency_detail = QLabel()
        self.dependency_detail.setObjectName("summaryText")
        self.dependency_detail.setWordWrap(True)
        dependency_layout.addWidget(self.dependency_title)
        dependency_layout.addWidget(self.dependency_detail)
        frame.add_section(self.dependency_card)

        source_card, source_layout = section("Models")
        list_row = QHBoxLayout()
        list_row.setSpacing(space("inline_gap"))
        self.model_list = QListWidget()  # a well, from the shell's list style
        self.model_list.setSelectionMode(QAbstractItemView.ExtendedSelection)
        self.model_list.setMinimumHeight(150)
        list_row.addWidget(self.model_list, 1)
        list_actions = QVBoxLayout()
        list_actions.setSpacing(space("inline_gap"))
        self.add_button = QPushButton("+")
        self.add_button.setToolTip("Add model files")
        self.add_button.setAccessibleName("Add model files")
        self.remove_button = QPushButton("−")
        self.remove_button.setToolTip("Remove selected models")
        self.remove_button.setAccessibleName("Remove selected models")
        for button in (self.add_button, self.remove_button):
            set_button_role(button, "icon")
            list_actions.addWidget(button)
        list_actions.addStretch(1)
        list_row.addLayout(list_actions)
        source_layout.addLayout(list_row, 1)
        self.source_hint = QLabel("Add files or drop them here.")
        self.source_hint.setObjectName("summaryText")
        source_layout.addWidget(self.source_hint)
        frame.add_section(source_card, 1)

        self.param_panel = FixedParameterPanel(
            title="LOD settings",
            description="Each level is reduced from the previous level.",
            preset_label="Preset",
        )
        self.param_panel.preset_label.hide()
        self.param_panel.preset_combo.hide()
        self.scale_spin = QDoubleSpinBox()
        self.scale_spin.setRange(0.05, 0.95)
        self.scale_spin.setSingleStep(0.05)
        self.scale_spin.setDecimals(2)
        self.scale_spin.setValue(0.50)
        self.iterations_spin = QSpinBox()
        self.iterations_spin.setRange(1, 10)
        self.iterations_spin.setValue(6)
        self.param_panel.add_field("Decimation scale", self.scale_spin)
        self.param_panel.add_field("Iterations", self.iterations_spin)
        frame.add_section(self.param_panel)

        # Progress sits at the end of the body; status and actions share the bottom row.
        self.progress_bar = QProgressBar()
        self.progress_bar.setRange(0, 100)
        self.progress_bar.setTextVisible(False)
        frame.body.addWidget(self.progress_bar)
        self.status_label = frame.status
        self.status_label.setText("Ready")
        # Where the LODs go, as one button beside the primary action ("Open output folder" in its menu).
        self.output_btn = OutputButton(
            [("lod_folder", "Next to source (_lod folder)")],
            custom_key=None,
            reveal=self._reveal_output,
        )
        self.run_button = QPushButton(self.spec.primary_action)
        set_button_role(self.run_button, "primary")
        frame.add_footer_buttons(self.output_btn, self.run_button)
        self.window_shell = frame.shell
        self.size_grip = frame.size_grip

    def _bind_actions(self) -> None:
        self.progress_reported.connect(self._handle_progress)
        self.task_completed.connect(self._handle_complete)
        self.task_failed.connect(self._handle_failure)
        self.add_button.clicked.connect(self._browse_files)
        self.remove_button.clicked.connect(self._remove_selected)
        self.model_list.itemSelectionChanged.connect(self._refresh_ui)
        self.run_button.clicked.connect(self._start_run)

    def _paths(self) -> list[Path]:
        return [Path(self.model_list.item(index).data(Qt.UserRole)) for index in range(self.model_list.count())]

    def _add_paths(self, paths) -> None:
        known = {str(path).casefold() for path in self._paths()}
        for path in paths:
            path = Path(path)
            if not path.is_file() or not supports_path(path)[0] or str(path).casefold() in known:
                continue
            item_text = path.name
            self.model_list.addItem(item_text)
            item = self.model_list.item(self.model_list.count() - 1)
            item.setData(Qt.UserRole, str(path))
            item.setToolTip(str(path))
            known.add(str(path).casefold())
        self._refresh_ui()

    def _browse_files(self) -> None:
        patterns = " ".join(f"*{extension}" for extension in allowed_extensions())
        paths, _ = QFileDialog.getOpenFileNames(self, "Add Models", "", f"3D Models ({patterns})")
        self._add_paths(Path(path) for path in paths)

    def _remove_selected(self) -> None:
        for item in self.model_list.selectedItems():
            self.model_list.takeItem(self.model_list.row(item))
        self._refresh_ui()

    def _refresh_ui(self) -> None:
        self._dependency_status = self.service.get_dependency_status()
        available = bool(self._dependency_status.get("available"))
        self.dependency_title.setText(str(self._dependency_status.get("title") or ""))
        self.dependency_detail.setText(str(self._dependency_status.get("detail") or ""))
        self.dependency_card.setVisible(not available)
        count = self.model_list.count()
        self.source_hint.setText(f"{count} model{'s' if count != 1 else ''} selected" if count else "Add files or drop them here.")
        self.run_button.setText("Processing..." if self.is_processing else self.spec.primary_action)
        self.run_button.setEnabled(count > 0 and available and not self.is_processing)
        self.add_button.setEnabled(not self.is_processing)
        self.remove_button.setEnabled(not self.is_processing and bool(self.model_list.selectedItems()))

    def _start_run(self) -> None:
        paths = self._paths()
        if not paths or self.is_processing:
            return
        if not bool(self._dependency_status.get("available")):
            self._show_message("Dependency Missing", str(self._dependency_status.get("detail") or ""))
            return
        self.is_processing = True
        self.generated_paths = []
        self.progress_bar.setValue(0)
        self.status_label.setText("Processing")
        self._refresh_ui()
        threading.Thread(
            target=self._run_task,
            args=(paths, self.scale_spin.value(), self.iterations_spin.value()),
            daemon=True,
        ).start()

    def _run_task(self, paths: list[Path], ratio: float, iterations: int) -> None:
        try:
            self.service.execute_task(
                paths,
                on_progress=lambda current, total, filename: self.progress_reported.emit(current, total, filename),
                on_complete=lambda success, total, errors, outputs: self.task_completed.emit(success, total, errors, outputs),
                ratio=ratio,
                iterations=iterations,
            )
        except Exception as exc:
            self.task_failed.emit(str(exc))

    def _handle_progress(self, current: int, total: int, filename: str) -> None:
        self.progress_bar.setValue(round(current / total * 100) if total else 0)
        self.status_label.setText(f"{current}/{total} · {filename}")

    def _handle_complete(self, success: int, total: int, errors_obj: object, outputs_obj: object) -> None:
        errors = list(errors_obj) if isinstance(errors_obj, list) else []
        self.generated_paths = list(outputs_obj) if isinstance(outputs_obj, list) else []
        self.is_processing = False
        self.progress_bar.setValue(100 if total else 0)
        self.status_label.setText(f"{success}/{total} completed" if not errors else f"{success}/{total} completed with issues")
        self._refresh_ui()
        if errors:
            self._show_message("Completed with issues", "\n".join(errors[:3]))

    def _handle_failure(self, message: str) -> None:
        self.is_processing = False
        self.status_label.setText("Failed")
        self._refresh_ui()
        self._show_message("Run Failed", message)

    def _reveal_output(self) -> None:
        # The last run's folder; before any run, the folder of the first queued model.
        if self.generated_paths:
            os.startfile(str(self.generated_paths[0].parent))
        elif self._paths():
            os.startfile(str(self._paths()[0].parent))

    def _show_message(self, title: str, message: str) -> None:
        box = QMessageBox(self)
        box.setWindowTitle(title)
        box.setText(message)
        box.exec()

    def _check_runtime_preferences(self) -> None:
        current = runtime_settings_signature()
        if current != self._runtime_signature:
            self._runtime_signature = current
            refresh_runtime_preferences()
            self.setStyleSheet(build_shell_stylesheet())

    def dragEnterEvent(self, event) -> None:
        if event.mimeData().hasUrls():
            event.acceptProposedAction()
            return
        super().dragEnterEvent(event)

    def dropEvent(self, event) -> None:
        self._add_paths(Path(url.toLocalFile()) for url in event.mimeData().urls() if url.isLocalFile())
        event.acceptProposedAction()


def launch_auto_lod_window(app_root: Path, targets: list[str] | None) -> int:
    app = QApplication.instance() or QApplication(sys.argv)
    window = AutoLodWindow(AutoLodService(), app_root, targets or [])
    window.show()
    return app.exec()

"""Layout helpers that follow the shared shell's design rules.

The rules live in agent-docs/gui-runtime-contract.md ("레이아웃 권장 방향"):
sections are flat (a title plus spacing), panels group controls, wells hold lists,
canvases and previews, controls are 36 tall, and one primary button sits at the
bottom right of the window.

Needs the hub shell with build_window_frame (hub branch qt-shell-csharp-tokens, the
first release after v2.1.0). Apps call these helpers instead of writing spacing numbers.
"""
from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path

from PySide6.QtWidgets import QFrame, QHBoxLayout, QLabel, QVBoxLayout, QWidget

from contextup.ui.qt.shell import (
    HeaderSurface,
    build_window_frame,
    get_shell_metrics,
    set_surface_role,
)


def space(name: str) -> int:
    """A spacing or size slot from the shell (see ShellMetrics)."""
    return int(getattr(get_shell_metrics(), name))


def section(title: str | None = None, description: str | None = None) -> tuple[QFrame, QVBoxLayout]:
    """A flat section: optional title and description, then the caller's content."""
    frame = QFrame()
    frame.setObjectName("card")
    layout = QVBoxLayout(frame)
    pad = space("section_padding")
    layout.setContentsMargins(pad, pad, pad, pad)
    layout.setSpacing(space("row_gap"))
    if title:
        heading = QLabel(title)
        heading.setObjectName("sectionTitle")
        layout.addWidget(heading)
        frame.title_label = heading  # type: ignore[attr-defined]
    if description:
        text = QLabel(description)
        text.setObjectName("summaryText")
        text.setWordWrap(True)
        layout.addWidget(text)
        frame.description_label = text  # type: ignore[attr-defined]
    return frame, layout


def panel(tone: str | None = None) -> tuple[QFrame, QVBoxLayout]:
    """A panel (one step lighter than the window, no border) for a group of controls."""
    frame = QFrame()
    if tone:
        frame.setProperty("tone", tone)
    set_surface_role(frame, "panel")
    layout = QVBoxLayout(frame)
    pad = space("group_padding")
    layout.setContentsMargins(pad, pad, pad, pad)
    layout.setSpacing(space("row_gap"))
    return frame, layout


def well(widget: QWidget) -> QWidget:
    """Marks a canvas, preview or placeholder as a well (darker, with a border)."""
    set_surface_role(widget, "well")
    return widget


def field(label: str, control: QWidget) -> QWidget:
    """A label above its control (12 SemiBold), the way SystemC dialogs lay out fields."""
    box = QWidget()
    box.setProperty("transparentSurface", True)
    layout = QVBoxLayout(box)
    layout.setContentsMargins(0, 0, 0, 0)
    layout.setSpacing(space("label_gap"))
    caption = QLabel(label)
    caption.setObjectName("fieldLabel")
    layout.addWidget(caption)
    layout.addWidget(control)
    box.label = caption  # type: ignore[attr-defined]
    return box


def row(*widgets: QWidget, stretch_last: bool = False) -> QHBoxLayout:
    """Controls on one line with the inline gap."""
    layout = QHBoxLayout()
    layout.setContentsMargins(0, 0, 0, 0)
    layout.setSpacing(space("inline_gap"))
    for index, widget in enumerate(widgets):
        layout.addWidget(widget, 1 if stretch_last and index == len(widgets) - 1 else 0)
    return layout


@dataclass
class AppFrame:
    shell: QFrame
    header: HeaderSurface
    body: QVBoxLayout
    footer: QHBoxLayout
    status: QLabel
    size_grip: QWidget

    def add_section(self, widget: QWidget, stretch: int = 0) -> None:
        self.body.addWidget(widget, stretch)

    def add_footer_buttons(self, *buttons: QWidget) -> None:
        """Buttons on the right of the bottom row, in order; pass the primary last."""
        for button in buttons:
            self.footer.addWidget(button)

    def set_status(self, text: str) -> None:
        self.status.setText(text)


def build_frame(
    window: QWidget,
    title: str,
    subtitle: str,
    app_root: Path,
    *,
    show_webui: bool = False,
    show_footer: bool = True,
) -> AppFrame:
    """Title bar, body, bottom row and resize grip, from the hub's build_window_frame."""
    f = build_window_frame(window, title, subtitle, Path(app_root), show_webui=show_webui, show_footer=show_footer)
    return AppFrame(shell=f.shell, header=f.header, body=f.body, footer=f.footer, status=f.status, size_grip=f.size_grip)


__all__ = ["AppFrame", "build_frame", "field", "panel", "row", "section", "space", "well"]

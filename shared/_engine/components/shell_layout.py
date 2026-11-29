"""Layout helpers that follow the shared shell's design rules on any hub version.

The rules live in agent-docs/gui-runtime-contract.md ("레이아웃 권장 방향"):
sections are flat (a title plus spacing), panels group controls, wells hold lists,
canvases and previews, controls are 36 tall, and one primary button sits at the
bottom right of the window.

App ZIPs run against whatever hub is installed, so every newer shell name is read
with a fallback here. Apps call these helpers instead of writing spacing numbers.
"""
from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path

from PySide6.QtCore import Qt
from PySide6.QtWidgets import QFrame, QHBoxLayout, QLabel, QMainWindow, QVBoxLayout, QWidget

from contexthub.ui.qt.shell import (
    ElidedLabel,
    HeaderSurface,
    attach_size_grip,
    get_shell_metrics,
    get_shell_palette,
    set_surface_role,
)

# Values used when the installed hub predates the named spacing slots.
_SPACING_DEFAULTS = {
    "window_padding": 20,
    "header_body_gap": 12,
    "section_gap": 16,
    "group_padding": 12,
    "label_gap": 6,
    "row_gap": 12,
    "inline_gap": 8,
    "footer_gap": 16,
    "control_height": 36,
    "icon_button_size": 36,
}


def space(name: str) -> int:
    """A spacing or size slot from the shell (see ShellMetrics)."""
    m = get_shell_metrics()
    if name == "section_padding" and not hasattr(m, "section_padding"):
        # Older hubs still draw cards with a fill and border, so keep content off the edge,
        # but tighter than their 14 so stacked sections still fit a 1080p laptop screen.
        return 10
    return int(getattr(m, name, _SPACING_DEFAULTS.get(name, 0)))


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
    # Older hubs have no "well" role; their "subtle" surface (fill + border) is the closest.
    has_well = hasattr(get_shell_palette(), "inset_bg")
    set_surface_role(widget, "well" if has_well else "subtle")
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
    """Title bar, body, bottom row and resize grip. Uses the hub's build_window_frame when
    the installed hub has it, and builds the same structure from older parts otherwise."""
    try:
        from contexthub.ui.qt.shell import build_window_frame
    except ImportError:
        build_window_frame = None
    if build_window_frame is not None:
        f = build_window_frame(window, title, subtitle, Path(app_root), show_webui=show_webui, show_footer=show_footer)
        return AppFrame(shell=f.shell, header=f.header, body=f.body, footer=f.footer, status=f.status, size_grip=f.size_grip)

    host = QWidget()
    root = QVBoxLayout(host)
    root.setContentsMargins(0, 0, 0, 0)
    shell = QFrame()
    shell.setObjectName("windowShell")
    shell.setAttribute(Qt.WA_StyledBackground, True)
    shell_layout = QVBoxLayout(shell)
    pad = space("window_padding")
    shell_layout.setContentsMargins(pad, pad, pad, pad)
    shell_layout.setSpacing(0)
    header = HeaderSurface(window, title, subtitle, Path(app_root), show_webui=show_webui)
    shell_layout.addWidget(header)
    shell_layout.addSpacing(space("header_body_gap"))
    body = QVBoxLayout()
    body.setContentsMargins(0, 0, 0, 0)
    body.setSpacing(space("section_gap"))
    shell_layout.addLayout(body, 1)
    footer_host = QWidget()
    footer = QHBoxLayout(footer_host)
    footer.setContentsMargins(0, space("footer_gap"), 0, 0)
    footer.setSpacing(space("inline_gap"))
    status = ElidedLabel("")
    status.setObjectName("summaryText")
    footer.addWidget(status, 1)
    footer_host.setVisible(show_footer)
    shell_layout.addWidget(footer_host)
    grip = attach_size_grip(shell_layout, shell)
    root.addWidget(shell)
    if isinstance(window, QMainWindow):
        window.setCentralWidget(host)
    else:
        outer = QVBoxLayout(window)
        outer.setContentsMargins(0, 0, 0, 0)
        outer.addWidget(host)
    return AppFrame(shell=shell, header=header, body=body, footer=footer, status=status, size_grip=grip)


__all__ = ["AppFrame", "build_frame", "field", "panel", "row", "section", "space", "well"]

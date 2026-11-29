from __future__ import annotations

from PySide6.QtCore import QSize
from PySide6.QtWidgets import QPushButton

from contexthub.ui.qt.shell import get_shell_metrics, get_shell_palette, set_button_role
from shared._engine.components.icon_utils import get_icon

_FILLED_ROLES = ("primary",)


def _icon_color(role: str) -> str:
    """Icon tint that matches the button's text colour for its role."""
    p = get_shell_palette()
    if role in _FILLED_ROLES:
        return p.accent_text
    if role == "danger":
        return getattr(p, "error_fore", p.error)
    if role == "success":
        return getattr(p, "success_fore", p.success)
    return getattr(p, "text_secondary", p.text_muted)


def build_icon_button(
    text: str,
    icon_name: str | None = None,
    role: str = "primary",
    is_icon_only: bool = False,
) -> QPushButton:
    """A QPushButton with an optional Lucide icon, styled by the shell's button role.

    Args:
        text: Button text, or the tooltip when the button is icon-only.
        icon_name: Lucide SVG name (e.g. "play", "trash-2").
        role: "primary", "secondary", "ghost", "danger", "icon" or "segment".
        is_icon_only: Show only the icon (text becomes the tooltip). A button with no text
            is icon-only too. Icon-only buttons are square at the control height (36).
    """
    icon_only = is_icon_only or not text
    if icon_only:
        button = QPushButton()
        if text:
            button.setToolTip(text)
    else:
        button = QPushButton(f" {text}" if icon_name else text)

    if icon_name:
        button.setIcon(get_icon(icon_name, color=_icon_color(role)))
        button.setIconSize(QSize(18, 18) if icon_only else QSize(16, 16))

    # The role goes on a property only. An objectName equal to the role made ID selectors
    # outrank the shell's state rules (a disabled primary stayed blue).
    set_button_role(button, role)
    if icon_only:
        size = getattr(get_shell_metrics(), "icon_button_size", 36)
        button.setProperty("iconOnly", True)
        button.setFixedSize(size, size)
        button.style().unpolish(button)
        button.style().polish(button)
    return button

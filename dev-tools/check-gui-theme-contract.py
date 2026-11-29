from __future__ import annotations

import argparse
import json
import re
import sys
from dataclasses import dataclass
from pathlib import Path


REPO_ROOT = Path(__file__).resolve().parents[1]
HEX_COLOR_RE = re.compile(r"#(?:[0-9A-Fa-f]{6}|[0-9A-Fa-f]{8})\b")
RGB_COLOR_RE = re.compile(r"\brgba?\s*\(")

BANNED_PANELS = [
    "ExportRunPanel",
    "PresetParameterPanel",
    "ParameterControlsPanel",
    "QueueManagerPanel",
    "ResultInspectorPanel",
    "VideoPreviewCard",
]
BANNED_PANELS_RE = re.compile(r"\b(?:" + "|".join(BANNED_PANELS) + r")\b")


EXEMPT_COLOR_OWNERS = {
}

SKIP_PARTS = {
    ".git",
    ".venv",
    "__pycache__",
    "Diagnostics",
    "dev-tools",
    # Native app sources: npm packages can carry their own manifest.json.
    "rust",
    "node_modules",
    "target",
}


@dataclass(frozen=True)
class CheckMessage:
    level: str
    path: Path
    line: int
    message: str


def _iter_manifest_paths() -> list[Path]:
    return sorted(
        path
        for path in REPO_ROOT.rglob("manifest.json")
        if not any(part in SKIP_PARTS for part in path.relative_to(REPO_ROOT).parts)
    )


def _iter_python_paths() -> list[Path]:
    paths: list[Path] = []
    for path in REPO_ROOT.rglob("*.py"):
        rel = path.relative_to(REPO_ROOT)
        if any(part in SKIP_PARTS for part in rel.parts):
            continue
        paths.append(path)
    return sorted(paths)


def check_manifest_shared_theme() -> list[CheckMessage]:
    messages: list[CheckMessage] = []
    for path in _iter_manifest_paths():
        rel = path.relative_to(REPO_ROOT)
        try:
            data = json.loads(path.read_text(encoding="utf-8-sig"))
        except Exception as exc:
            messages.append(CheckMessage("ERROR", rel, 1, f"manifest parse failed: {exc}"))
            continue

        ui = data.get("ui") or {}
        shared_theme = ui.get("shared_theme")
        if shared_theme and shared_theme != "contexthub":
            messages.append(
                CheckMessage(
                    "ERROR",
                    rel,
                    1,
                    f"Qt shared theme must be 'contexthub', found '{shared_theme}'",
                )
            )
    return messages


def check_raw_color_drift() -> list[CheckMessage]:
    messages: list[CheckMessage] = []
    for path in _iter_python_paths():
        rel = path.relative_to(REPO_ROOT)
        text = path.read_text(encoding="utf-8", errors="ignore")
        if "setStyleSheet(" not in text:
            continue

        exempt_reason = EXEMPT_COLOR_OWNERS.get(rel)
        if exempt_reason:
            matches = 0
            for line in text.splitlines():
                if "setStyleSheet(" not in line and not HEX_COLOR_RE.search(line) and not RGB_COLOR_RE.search(line):
                    continue
                if HEX_COLOR_RE.search(line) or RGB_COLOR_RE.search(line):
                    matches += 1
            if matches:
                messages.append(
                    CheckMessage(
                        "EXEMPT",
                        rel,
                        1,
                        f"{matches} raw color hits skipped: {exempt_reason}",
                    )
                )
            continue

        for line_no, line in enumerate(text.splitlines(), start=1):
            if "setStyleSheet(" not in line and not HEX_COLOR_RE.search(line) and not RGB_COLOR_RE.search(line):
                continue
            if HEX_COLOR_RE.search(line):
                color = HEX_COLOR_RE.search(line).group(0)
                messages.append(
                    CheckMessage(
                        "WARN",
                        rel,
                        line_no,
                        f"raw hex color inside stylesheet-heavy file: {color}",
                    )
                )
            if RGB_COLOR_RE.search(line):
                token = RGB_COLOR_RE.search(line).group(0).strip()
                messages.append(
                    CheckMessage(
                        "WARN",
                        rel,
                        line_no,
                        f"raw rgb/rgba color inside stylesheet-heavy file: {token}",
                    )
                )
    return messages

ALLOWED_RADII = {0, 4, 6, 8, 16}
RADIUS_RE = re.compile(r"border-radius:\s*(\d+)px")
FONT_PX_RE = re.compile(r"font-size:\s*\d+(?:px|pt)")
FONT_CALL_RE = re.compile(r"\.(?:setPointSize|setPixelSize|setPointSizeF)\(\s*\d|QFont\(\s*[\"']")
LITERAL_MARGIN_RE = re.compile(r"setContentsMargins\(\s*([1-9]\d*)\s*,")
LITERAL_SPACING_RE = re.compile(r"setSpacing\(\s*([1-9]\d*)\s*\)")
UPPER_LABEL_RE = re.compile(r"QLabel\([^)]*\.upper\(\)")
BUTTON_RE = re.compile(r"\bQ(?:Push|Tool)Button\(")
ROLE_RE = re.compile(r"set_button_role\(|setProperty\(\s*[\"']buttonRole[\"']|build_icon_button\(|objectName\([\"']windowChrome")


def _is_qt_ui_file(rel: Path) -> bool:
    name = rel.name
    return "_qt_" in name or name.endswith("_qt.py") or rel.parts[-2:] == ("localsrv", "window.py")


def check_design_rules() -> list[CheckMessage]:
    """Report-only notes for the layout rules in agent-docs/gui-runtime-contract.md.

    These never change the exit code: the rules are defaults, and an app may keep its own way
    with a one-line reason.
    """
    notes: list[CheckMessage] = []
    for path in _iter_python_paths():
        rel = path.relative_to(REPO_ROOT)
        if not _is_qt_ui_file(rel):
            continue
        text = path.read_text(encoding="utf-8", errors="ignore")
        for line_no, line in enumerate(text.splitlines(), start=1):
            for match in RADIUS_RE.finditer(line):
                if int(match.group(1)) not in ALLOWED_RADII:
                    notes.append(CheckMessage("NOTE", rel, line_no, f"radius {match.group(1)}px is off the scale (16/8/6/4)"))
            if FONT_PX_RE.search(line) or FONT_CALL_RE.search(line):
                notes.append(CheckMessage("NOTE", rel, line_no, "literal font size or family; use the shell's type objectNames"))
            margin = LITERAL_MARGIN_RE.search(line)
            if margin:
                notes.append(CheckMessage("NOTE", rel, line_no, f"literal margin {margin.group(1)}; use a spacing slot (shell_layout.space)"))
            spacing = LITERAL_SPACING_RE.search(line)
            if spacing:
                notes.append(CheckMessage("NOTE", rel, line_no, f"literal spacing {spacing.group(1)}; use a spacing slot"))
            if UPPER_LABEL_RE.search(line):
                notes.append(CheckMessage("NOTE", rel, line_no, "upper-cased label; labels are sentence case"))
        buttons = len(BUTTON_RE.findall(text))
        roles = len(ROLE_RE.findall(text))
        if buttons > roles:
            notes.append(CheckMessage("NOTE", rel, 1, f"{buttons} buttons, {roles} role assignments; give each button a role"))
    return notes


def check_deleted_panels() -> list[CheckMessage]:
    messages: list[CheckMessage] = []
    for path in _iter_python_paths():
        rel = path.relative_to(REPO_ROOT)
        text = path.read_text(encoding="utf-8", errors="ignore")
        for line_no, line in enumerate(text.splitlines(), start=1):
            match = BANNED_PANELS_RE.search(line)
            if match:
                messages.append(CheckMessage("ERROR", rel, line_no, f"usage of deleted panel: {match.group(0)}"))
    return messages


def main() -> int:
    parser = argparse.ArgumentParser(description="Validate the Qt GUI shared theme contract.")
    parser.add_argument(
        "--fail-on-warning",
        action="store_true",
        help="Return a non-zero exit code when raw color drift warnings are found.",
    )
    parser.add_argument(
        "--show-exemptions",
        action="store_true",
        help="Print approved legacy exceptions in addition to drift warnings.",
    )
    parser.add_argument(
        "--design",
        action="store_true",
        help="Also list report-only notes for the layout rules (radii, font sizes, literal spacing, button roles).",
    )
    args = parser.parse_args()

    errors = check_manifest_shared_theme()
    errors.extend(check_deleted_panels())
    warnings = check_raw_color_drift()
    notes = check_design_rules() if args.design else []

    for msg in errors + warnings + notes:
        if msg.level == "EXEMPT" and not args.show_exemptions:
            continue
        print(f"{msg.level} {msg.path}:{msg.line} {msg.message}")

    exempt_count = sum(1 for msg in warnings if msg.level == "EXEMPT")
    warning_count = sum(1 for msg in warnings if msg.level == "WARN")
    print(
        f"Summary: errors={len(errors)} warnings={warning_count} exemptions={exempt_count} "
        f"design_notes={len(notes) if args.design else 'not checked (--design)'} "
        f"fail_on_warning={'yes' if args.fail_on_warning else 'no'}"
    )

    if errors:
        return 1
    if warning_count and args.fail_on_warning:
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path


@dataclass(frozen=True)
class AutoLodSpec:
    title: str = "Auto LOD"
    subtitle: str = "Generate textured LOD meshes with two controls."
    primary_action: str = "Generate LODs"


ALLOWED_EXTENSIONS: tuple[str, ...] = (".obj", ".ply", ".stl", ".off", ".gltf", ".glb", ".fbx")


def allowed_extensions() -> tuple[str, ...]:
    return ALLOWED_EXTENSIONS


def supports_path(path: Path) -> tuple[bool, str]:
    if path.suffix.lower() not in ALLOWED_EXTENSIONS:
        return False, "Blocked"
    return True, "Ready"

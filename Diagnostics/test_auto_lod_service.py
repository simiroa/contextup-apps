from __future__ import annotations

import os
import sys
import tempfile
import types
import unittest
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[1]
# Shared runtime: parent of CTX_SHARED_ROOT when set, else the hub checkout next to this repo.
_env_shared = os.environ.get("CTX_SHARED_ROOT")
_hub_shared = [REPO_ROOT.parent / name / "Runtimes" / "Shared" for name in ("contextup", "Contexthub")]
SHARED = Path(_env_shared).parent if _env_shared else next((p for p in _hub_shared if p.exists()), _hub_shared[0])
for entry in (SHARED, REPO_ROOT / "3d" / "_engine" / "features" / "mesh"):
    sys.path.insert(0, str(entry))

from auto_lod_service import AutoLodService


class _Mesh:
    def has_vertex_tex_coord(self) -> bool:
        return False

    def has_wedge_tex_coord(self) -> bool:
        return True


class _MeshSet:
    last: "_MeshSet | None" = None

    def __init__(self) -> None:
        self.ratios: list[float] = []
        _MeshSet.last = self

    def load_new_mesh(self, _path: str) -> None:
        pass

    def current_mesh(self) -> _Mesh:
        return _Mesh()

    def save_current_mesh(self, path: str, **_options) -> None:
        Path(path).touch()

    def meshing_decimation_quadric_edge_collapse_with_texture(self, targetperc: float, **_options) -> None:
        self.ratios.append(targetperc)


class AutoLodServiceTest(unittest.TestCase):
    def test_generates_lod0_and_repeated_textured_levels(self) -> None:
        original = sys.modules.get("pymeshlab")
        sys.modules["pymeshlab"] = types.SimpleNamespace(MeshSet=_MeshSet)
        try:
            with tempfile.TemporaryDirectory() as temp:
                source = Path(temp) / "model.obj"
                source.touch()
                outputs = AutoLodService()._run_lod(source, ratio=0.5, iterations=3)
                self.assertEqual([path.name for path in outputs], ["model_LOD0.obj", "model_LOD1.obj", "model_LOD2.obj"])
                self.assertEqual(_MeshSet.last.ratios, [0.5, 0.5])
                self.assertTrue(all(path.exists() for path in outputs))
        finally:
            if original is None:
                sys.modules.pop("pymeshlab", None)
            else:
                sys.modules["pymeshlab"] = original


if __name__ == "__main__":
    unittest.main()

from __future__ import annotations

from pathlib import Path
from typing import Callable

from contexthub.utils.files import get_safe_path


class AutoLodService:
    def __init__(self) -> None:
        self.cancel_flag = False

    def _pymeshlab_available(self) -> bool:
        try:
            import pymeshlab  # noqa: F401
        except Exception:
            return False
        return True

    def get_dependency_status(self) -> dict[str, str | bool | None]:
        if not self._pymeshlab_available():
            return {
                "available": False,
                "title": "Dependency Missing",
                "detail": "Auto LOD requires pymeshlab in the 3D runtime.",
                "path": "pymeshlab",
            }
        return {"available": True, "title": "Ready", "detail": "pymeshlab is available.", "path": "pymeshlab"}

    def execute_task(
        self,
        input_paths: list[Path],
        on_progress: Callable[[int, int, str], None] | None = None,
        on_complete: Callable[[int, int, list[str], list[Path]], None] | None = None,
        **options: object,
    ) -> None:
        if not self._pymeshlab_available():
            raise RuntimeError("pymeshlab is not installed in the 3D runtime.")
        self.cancel_flag = False
        success = 0
        errors: list[str] = []
        result_paths: list[Path] = []
        total = len(input_paths)

        for index, path in enumerate(input_paths, start=1):
            if self.cancel_flag:
                break
            if on_progress:
                on_progress(index, total, path.name)
            try:
                result_paths.extend(
                    self._run_lod(
                        path,
                        ratio=float(options.get("ratio", 0.5)),
                        iterations=int(options.get("iterations", 6)),
                    )
                )
                success += 1
            except Exception as exc:
                errors.append(f"{path.name}: {exc}")

        if on_complete:
            on_complete(success, total, errors, result_paths)

    def _run_lod(self, path: Path, ratio: float, iterations: int) -> list[Path]:
        import pymeshlab

        ratio = max(0.05, min(ratio, 0.95))
        iterations = max(1, iterations)
        out_dir = get_safe_path(path.parent / f"{path.stem}_lod")
        out_dir.mkdir(exist_ok=True)

        meshes = pymeshlab.MeshSet()
        meshes.load_new_mesh(str(path))
        mesh = meshes.current_mesh()
        if mesh.has_vertex_tex_coord() and not mesh.has_wedge_tex_coord():
            meshes.compute_texcoord_transfer_vertex_to_wedge()

        outputs: list[Path] = []
        for level in range(iterations):
            output = get_safe_path(out_dir / f"{path.stem}_LOD{level}.obj")
            meshes.save_current_mesh(str(output), save_textures=True, save_vertex_normal=True, save_wedge_texcoord=True)
            outputs.append(output)
            if level == iterations - 1:
                break
            if meshes.current_mesh().has_wedge_tex_coord():
                meshes.meshing_decimation_quadric_edge_collapse_with_texture(
                    targetperc=ratio,
                    preserveboundary=True,
                )
            else:
                meshes.meshing_decimation_quadric_edge_collapse(
                    targetperc=ratio,
                    preserveboundary=True,
                    preservenormal=True,
                )
        return outputs

    def cancel(self) -> None:
        self.cancel_flag = True

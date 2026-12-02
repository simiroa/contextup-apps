from __future__ import annotations

import os
import shutil
import sys
import tempfile
from pathlib import Path
from typing import Any

from features.ai.marigold_pbr_state import MarigoldPBRState, InputAsset
from features.ai.standalone import marigold_models
from core.paths import TOOLS_DIR
from core.settings import load_settings


MAP_KEYS = ("gen_depth", "gen_normal", "gen_albedo", "gen_roughness", "gen_metallicity", "gen_orm", "gen_lighting")
# Options that need a model of their own.
MODEL_OPTION_KEYS = ("gen_lighting", "depth_hr", "fp16")
_STAGING_PREFIX = ".marigold_tmp_"


class MarigoldPBRService:
    def __init__(self) -> None:
        self.state = MarigoldPBRState()
        self._workflow_names = ["Speed", "Balanced", "Quality"]
        
        # Categorized UI Definition
        self._ui_definition = [
            {
                "section": "Texture maps",
                "items": [
                    {"key": "gen_depth", "label": "Depth map", "type": "bool", "default": False},
                    {"key": "gen_normal", "label": "Normal map", "type": "bool", "default": True},
                    {"key": "gen_albedo", "label": "Albedo map", "type": "bool", "default": False},
                    {"key": "gen_roughness", "label": "Roughness map", "type": "bool", "default": False},
                    {"key": "gen_metallicity", "label": "Metallicity map", "type": "bool", "default": False},
                    {"key": "gen_orm", "label": "ORM packed map", "type": "bool", "default": False},
                    {"key": "gen_lighting", "label": "Lighting split maps", "type": "bool", "default": False},
                ]
            },
            {
                "section": "Generation quality",
                "items": [
                    {"key": "steps", "label": "Steps", "type": "int", "default": 4, "min": 1, "max": 100},
                    {"key": "ensemble", "label": "Ensemble passes", "type": "int", "default": 1, "min": 1, "max": 20},
                    {"key": "processing_res", "label": "Internal resolution", "type": "choice", "options": ["512", "768", "1024"], "default": "768"},
                    {"key": "seed", "label": "Seed", "type": "int", "default": 2024, "min": 0, "max": 2147483647},
                ]
            },
            {
                "section": "Optimization & flip",
                "items": [
                    {"key": "fp16", "label": "Use FP16 (VRAM save)", "type": "bool", "default": True},
                    {"key": "depth_hr", "label": "High-res depth (slower)", "type": "bool", "default": False},
                    {"key": "invert_depth", "label": "Depth: near = white", "type": "bool", "default": False},
                    {"key": "flip_y", "label": "Flip normal Y (DirectX)", "type": "bool", "default": False},
                    {"key": "invert_rough", "label": "Invert roughness (gloss)", "type": "bool", "default": False},
                ]
            }
        ]
        
        for section in self._ui_definition:
            for item in section["items"]:
                if "default" in item:
                    self.state.parameter_values[item["key"]] = item["default"]

    def get_workflow_names(self) -> list[str]:
        return list(self._workflow_names)

    def select_workflow(self, name: str) -> None:
        self.state.workflow_name = name
        if name == "Speed":
            self.state.workflow_description = "Fast generation (1 step, 1 ensemble pass)."
            steps, ensemble = 1, 1
        elif name == "Balanced":
            self.state.workflow_description = "Balanced speed and quality (4 steps, 1 ensemble pass)."
            steps, ensemble = 4, 1
        elif name == "Quality":
            self.state.workflow_description = "High quality (10 steps, 5 ensemble passes)."
            steps, ensemble = 10, 5
        else:
            return
        self.update_parameter("steps", steps)
        self.update_parameter("ensemble", ensemble)
        # The models' effective resolution is about 768; larger inputs do not predict better.
        self.update_parameter("processing_res", "768")

    def get_ui_definition(self) -> list[dict[str, Any]]:
        return list(self._ui_definition)

    def add_inputs(self, paths: list[str]) -> None:
        for raw_path in paths:
            path = Path(raw_path)
            if not path.exists():
                continue
            if path.suffix.lower() not in {".png", ".jpg", ".jpeg", ".webp", ".bmp"}:
                continue
            
            # Keep only the latest single image
            self.state.input_assets = [InputAsset(path=path, kind="image")]
            self.state.preview_path = path
            break

    def remove_input_at(self, index: int) -> None:
        if 0 <= index < len(self.state.input_assets):
            self.state.input_assets.pop(index)
            self.state.preview_path = self.state.input_assets[0].path if self.state.input_assets else None

    def clear_inputs(self) -> None:
        self.state.input_assets.clear()
        self.state.preview_path = None

    def update_parameter(self, key: str, value: Any) -> None:
        self.state.parameter_values[key] = value

    def resolve_output_dir(self) -> Path | None:
        if self.state.output_options.output_dir is not None:
            return self.state.output_options.output_dir
        if not self.state.input_assets:
            return None
        return self.state.input_assets[0].path.parent

    def _fp16(self) -> bool:
        return bool(self.state.parameter_values.get("fp16"))

    def _optional_models(self) -> dict[str, bool]:
        params = self.state.parameter_values
        return {
            "lighting": bool(params.get("gen_lighting")),
            "depth_hr": bool(params.get("depth_hr") and params.get("gen_depth")),
        }

    def probe_runtime(self) -> tuple[str, str]:
        if marigold_models.all_cached(self._fp16(), marigold_models.required(**self._optional_models())):
            return ("Marigold models ready.", "ready")
        return ("Models download on first run (several GB).", "warning")

    def reveal_output_dir(self) -> None:
        path = self.resolve_output_dir()
        if path is None:
            return
        path.mkdir(parents=True, exist_ok=True)
        if os.name == "nt":
            os.startfile(path)

    def _int_param(self, key: str) -> int:
        """A whole number inside the field's range; the default when the text is not one."""
        item = next(i for section in self._ui_definition for i in section["items"] if i["key"] == key)
        try:
            value = int(str(self.state.parameter_values.get(key, item["default"])).strip())
        except ValueError:
            value = item["default"]
        return min(max(value, item["min"]), item["max"])

    def check_run(self) -> str | None:
        """Why a run cannot start, or None."""
        if not self.state.input_assets:
            return "Add an image first."
        if not self.state.input_assets[0].path.is_file():
            return "The image no longer exists."
        if not any(self.state.parameter_values.get(key) for key in MAP_KEYS):
            return "Select at least one map to generate."
        return None

    def download_command(self) -> list[str]:
        script = Path(__file__).resolve().parents[2] / "setup" / "download_models.py"
        args = [self._resolve_python(), str(script), "--marigold"]
        if self._fp16():
            args.append("--fp16")
        args.extend(f"--{name}" for name, wanted in self._optional_models().items() if wanted)
        return args

    def inference_command(self, out_dir: Path) -> list[str]:
        params = self.state.parameter_values
        script = Path(__file__).resolve().parent / "standalone" / "marigold_inference.py"
        args = [self._resolve_python(), str(script), str(self.state.input_assets[0].path), "--out_dir", str(out_dir)]
        if params.get("gen_depth"): args.append("--depth")
        if params.get("gen_normal"): args.append("--normal")
        if params.get("gen_albedo"): args.append("--albedo")
        if params.get("gen_roughness"): args.append("--roughness")
        if params.get("gen_metallicity"): args.append("--metallicity")
        if params.get("gen_orm"): args.append("--orm")
        if params.get("flip_y"): args.append("--flip_y")
        if params.get("invert_rough"): args.append("--invert_roughness")

        if params.get("invert_depth"): args.append("--invert_depth")
        args.extend(f"--{name}" for name, wanted in self._optional_models().items() if wanted)

        args.extend(["--res", str(params.get("processing_res", "768"))])
        args.extend(["--seed", str(self._int_param("seed"))])
        args.extend(["--ensemble", str(self._int_param("ensemble"))])
        args.extend(["--steps", str(self._int_param("steps"))])
        if self._fp16(): args.append("--fp16")
        return args

    def create_staging_dir(self) -> Path:
        """A run writes here, beside the source image, so a cancelled or failed run leaves
        no half set of maps and never overwrites earlier ones."""
        return Path(tempfile.mkdtemp(prefix=_STAGING_PREFIX, dir=self.state.input_assets[0].path.parent))

    @staticmethod
    def publish_outputs(staging: Path) -> int:
        maps = sorted(staging.glob("*.png"))
        for path in maps:
            os.replace(path, staging.parent / path.name)
        return len(maps)

    @staticmethod
    def discard_staging(staging: Path) -> None:
        shutil.rmtree(staging, ignore_errors=True)

    def _resolve_python(self) -> str:
        settings = load_settings()
        env_path = settings.get("AI_CONDA_ENV_PATH")
        if env_path:
            candidate = Path(env_path) / "python.exe"
            if candidate.exists():
                return str(candidate)
        embedded = TOOLS_DIR / "python" / "python.exe"
        if embedded.exists():
            return str(embedded)
        return sys.executable

import json
import torch
import numpy as np
import argparse
from PIL import Image
import sys
import os
from pathlib import Path
import warnings

# Suppress HF warnings
warnings.filtervectors = []
warnings.filterwarnings("ignore")

# Allow large images (disable decompression bomb check)
Image.MAX_IMAGE_PIXELS = None

# Add engine to path to import utils
ENGINE_DIR = Path(__file__).resolve().parents[3]
sys.path.append(str(ENGINE_DIR))
try:
    from utils import paths
except ImportError:
    # Minimal fallback for safety
    class paths:
        RESOURCES_DIR = Path(__file__).resolve().parents[2] / "resources"
        AI_MODELS_DIR = RESOURCES_DIR / "ai_models"
        MARIGOLD_DIR = AI_MODELS_DIR / "marigold"

import marigold_models  # same folder as this script


def log_json(status, message, **kwargs):
    """One JSON object per line: the GUI reads these."""
    print(json.dumps({"status": status, "message": message, **kwargs}), flush=True)


def main():
    parser = argparse.ArgumentParser(description="Marigold PBR Inference (Expanded)")
    parser.add_argument("input_image", help="Path to input image")
    parser.add_argument("--depth", action="store_true", help="Generate Depth Map")
    parser.add_argument("--normal", action="store_true", help="Generate Normal Map")
    parser.add_argument("--albedo", action="store_true", help="Generate Albedo Map")
    parser.add_argument("--roughness", action="store_true", help="Generate Roughness Map")
    parser.add_argument("--metallicity", action="store_true", help="Generate Metallicity Map")
    parser.add_argument("--orm", action="store_true", help="Generate Packed ORM Map")
    parser.add_argument("--res", type=int, default=768, help="Processing resolution")
    parser.add_argument("--seed", type=int, default=2024, help="Same seed and settings give the same maps")
    parser.add_argument("--invert_depth", action="store_true", help="Write near = white (height map)")
    parser.add_argument("--out_dir", help="Where to write the maps (default: next to the input)")
    parser.add_argument("--ensemble", type=int, default=1, help="Ensemble size")
    parser.add_argument("--flip_y", action="store_true", help="Flip Normal Y Channel (DirectX style)")
    parser.add_argument("--invert_roughness", action="store_true", help="Write 1 - roughness (glossiness)")
    parser.add_argument("--steps", type=int, default=4, help="Inference steps")
    parser.add_argument("--fp16", action="store_true", help="Use Half Precision")
    
    args = parser.parse_args()
    
    input_path = Path(args.input_image)
    if not input_path.exists():
        log_json("error", f"Input file not found: {input_path}")
        sys.exit(1)

    out_dir = Path(args.out_dir) if args.out_dir else input_path.parent
        
    device = "cuda" if torch.cuda.is_available() else "cpu"
    dtype = torch.float16 if args.fp16 and device == "cuda" else torch.float32
    
    log_json("initializing", f"Starting on {device} ({dtype})...")

    try:
        from diffusers import MarigoldDepthPipeline, MarigoldNormalsPipeline, MarigoldIntrinsicsPipeline
    except ImportError as e:
        log_json("error", f"Missing 'diffusers' for Marigold. ({e})")
        sys.exit(1)

    # VRAM Awareness
    if device == "cuda":
        total_vram = torch.cuda.get_device_properties(0).total_memory / (1024**3)
        if total_vram < 6.0 and args.res > 768:
            log_json("warning", f"Device has {total_vram:.1f}GB VRAM. Reducing resolution to 768 for stability.")
            args.res = 768

    # Load Input
    img = Image.open(input_path)

    # Resolution Guard: Prevent OOM on consumer GPUs
    MAX_AI_RES = 2048
    if max(img.size) > MAX_AI_RES:
        log_json("warning", f"Image {img.size} exceeds {MAX_AI_RES}px. Downscaling for stability.")
        img.thumbnail((MAX_AI_RES, MAX_AI_RES), Image.LANCZOS)

    if img.mode != 'RGB': img = img.convert('RGB')

    import gc
    def clear_vram():
        if device == "cuda":
            torch.cuda.empty_cache()
        gc.collect()

    tasks = []
    if args.depth:
        tasks.append(("depth", "Depth", MarigoldDepthPipeline))
    if args.normal:
        tasks.append(("normals", "Normals", MarigoldNormalsPipeline))
    if args.albedo or args.roughness or args.metallicity or args.orm:
        tasks.append(("intrinsics", "Materials", MarigoldIntrinsicsPipeline))

    def run_task(index, key, name, pipe_class):
        """Load one pipeline, run it, and report overall percent per denoising step."""
        label = f"{name} ({index + 1}/{len(tasks)})"

        def overall(fraction):
            return int((index + fraction) * 100 / len(tasks))

        variant, snapshot = marigold_models.ensure_model(
            marigold_models.REPOS[key],
            args.fp16,
            lambda message, percent: log_json("download", message, percent=percent),
            label,
        )
        log_json("loading", f"{label}: loading model", percent=overall(0))
        pipe = pipe_class.from_pretrained(str(snapshot), variant=variant, torch_dtype=dtype).to(device)
        pipe.set_progress_bar_config(disable=True)

        total_steps = args.steps * args.ensemble
        done = 0
        scheduler_step = pipe.scheduler.step

        def counted_step(*step_args, **step_kwargs):
            nonlocal done
            result = scheduler_step(*step_args, **step_kwargs)
            done += 1
            log_json("progress", f"{label}: step {done}/{total_steps}", percent=overall(min(done / total_steps, 1.0)))
            return result

        pipe.scheduler.step = counted_step
        log_json("progress", f"{label}: preparing", percent=overall(0))
        output = pipe(
            img,
            num_inference_steps=args.steps,
            ensemble_size=args.ensemble,
            processing_resolution=args.res,
            # Seeded per task, so a map does not change with which other maps are selected.
            generator=torch.Generator(device=device).manual_seed(args.seed),
        )
        del pipe
        clear_vram()
        return output.prediction

    def save(data, suffix, **kwargs):
        path = out_dir / f"{input_path.stem}_{suffix}.png"
        save_one_file(data, path, **kwargs)
        log_json("completed", f"Saved {suffix} map", file=path.name, task=suffix)

    try:
        for index, (key, name, pipe_class) in enumerate(tasks):
            prediction = run_task(index, key, name, pipe_class)

            if key == "depth":
                # Relative depth, 16-bit. The model puts 0 at the near plane (near = black).
                save(prediction, "depth", mode="depth", invert=args.invert_depth)
            elif key == "normals":
                # Normal map: Absolute [-1, 1] normalization
                save(prediction, "normal", mode="normal", flip_y=args.flip_y)
            else:
                # Shape (2, H, W, 3). Index 0: Albedo (RGB); index 1: R=Roughness, G=Metallicity
                full_pred = prediction
                if hasattr(full_pred, 'cpu'): full_pred = full_pred.cpu().numpy()
                albedo_data = full_pred[0]
                material_data = full_pred[1]
                roughness = material_data[..., 0]
                if args.invert_roughness:
                    roughness = 1.0 - roughness

                if args.albedo:
                    save(albedo_data, "albedo")
                if args.roughness:
                    save(roughness, "roughness")
                if args.metallicity:
                    save(material_data[..., 1], "metallicity")
                if args.orm:
                    r = np.asarray(roughness, dtype=np.float32)
                    m = np.asarray(material_data[..., 1], dtype=np.float32)
                    # Marigold predicts no occlusion: AO stays white (no darkening).
                    # R and M keep their absolute [0, 1] values; per-image min-max
                    # stretching would turn a uniformly rough surface into noise.
                    o = np.ones_like(r)
                    orm = np.clip(np.stack([o, r, m], axis=-1), 0.0, 1.0)
                    save((orm * 255).round().astype(np.uint8), "orm")

    except Exception as e:
        import traceback
        traceback.print_exc()
        message = f"{type(e).__name__}: {e}"
        if "out of memory" in str(e).lower():
            message = "Out of GPU memory. Lower the internal resolution or turn on FP16. " + message
        log_json("error", message)
        return 1

    return 0

def save_one_file(data, path, mode="pbr", flip_y=False, invert=False):
    """Save map with context-aware normalization. Raises if it cannot be written."""
    if isinstance(data, (list, tuple)): data = data[0]
    if hasattr(data, 'cpu'): data = data.cpu().numpy()
    data = np.squeeze(data)
    
    # Ensure (H, W, C) layout
    if data.ndim > 2 and data.shape[0] <= 4:
        data = np.transpose(data, (1, 2, 0))
        
    if data.dtype == np.float32 or data.dtype == np.float16:
        if mode == "normal":
            # Standard Normal mapping: [-1, 1] -> [0, 1]
            # Marigold normals are (X, Y, Z) in cam space
            if flip_y:
                data[..., 1] = -data[..., 1]
            
            # Map to [0, 1]
            data = (data + 1.0) / 2.0
            data = np.clip(data * 255, 0, 255).astype(np.uint8)
        elif mode == "depth":
            # Relative normalization to the full 16-bit range: 8 bits band as a height map.
            d_min, d_max = data.min(), data.max()
            data = (data.astype(np.float32) - d_min) / (d_max - d_min + 1e-8)
            if invert:
                data = 1.0 - data
            data = np.clip(data * 65535, 0, 65535).round().astype(np.uint16)
        else:
            # Albedo/Roughness/Metal: assume [0, 1] range
            # Use absolute clipping to protect colors
            data = np.clip(data * 255, 0, 255).astype(np.uint8)
        
    Image.fromarray(data).save(path)

if __name__ == "__main__":
    try:
        sys.exit(main())
    except Exception as e:
        import traceback
        traceback.print_exc()
        sys.exit(1)

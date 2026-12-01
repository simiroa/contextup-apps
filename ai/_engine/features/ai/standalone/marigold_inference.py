import json
import math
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
    parser.add_argument("--lighting", action="store_true", help="Split into lighting albedo, shading, residual")
    parser.add_argument("--depth_hr", action="store_true", help="Refine depth at twice the internal resolution")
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

    # High-res depth works at twice the internal resolution. Its pipeline calls the result
    # suboptimal when that is over 1.1 times the image, so smaller images keep the base depth.
    use_hr = args.depth and args.depth_hr
    hr_min_side = math.ceil(2 * args.res / 1.1)
    if use_hr and max(img.size) < hr_min_side:
        log_json("notice", f"High-res depth skipped: the long side is under {hr_min_side}px.")
        use_hr = False
    # Its tiles keep the image's shape; very long images give thin tiles and broken depth.
    elif use_hr and max(img.size) > 3 * min(img.size):
        log_json("notice", "High-res depth skipped: the image is longer than 3:1.")
        use_hr = False

    tasks = []
    if args.depth:
        tasks.append(("depth", "Depth", MarigoldDepthPipeline))
    if use_hr:
        tasks.append(("depth_hr", "High-res depth", None))
    if args.normal:
        tasks.append(("normals", "Normals", MarigoldNormalsPipeline))
    if args.albedo or args.roughness or args.metallicity or args.orm:
        tasks.append(("intrinsics", "Materials", MarigoldIntrinsicsPipeline))
    if args.lighting:
        tasks.append(("lighting", "Lighting", MarigoldIntrinsicsPipeline))

    def fetch(key, label):
        return marigold_models.ensure_model(
            marigold_models.REPOS[key],
            args.fp16,
            lambda message, percent: log_json("download", message, percent=percent),
            label,
        )

    def count_steps(pipe, label, total_steps, overall):
        """Report overall percent per denoising step."""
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

    def task_progress(index, name):
        label = f"{name} ({index + 1}/{len(tasks)})"
        return label, lambda fraction: int((index + fraction) * 100 / len(tasks))

    def run_task(index, key, name, pipe_class, **call_kwargs):
        """Load one pipeline and run it. Returns (prediction, the pipeline's target properties)."""
        label, overall = task_progress(index, name)
        variant, snapshot = fetch(key, label)
        log_json("loading", f"{label}: loading model", percent=overall(0))
        pipe = pipe_class.from_pretrained(str(snapshot), variant=variant, torch_dtype=dtype).to(device)
        pipe.set_progress_bar_config(disable=True)
        count_steps(pipe, label, args.steps * args.ensemble, overall)
        output = pipe(
            img,
            num_inference_steps=args.steps,
            ensemble_size=args.ensemble,
            processing_resolution=args.res,
            # Seeded per task, so a map does not change with which other maps are selected.
            generator=torch.Generator(device=device).manual_seed(args.seed),
            **call_kwargs,
        )
        properties = getattr(pipe, "target_properties", None)
        del pipe
        clear_vram()
        return output.prediction, properties

    def run_depth_hr(index, name, base_depth):
        """Redraw the base depth in overlapping tiles at twice the internal resolution."""
        from diffusers import AutoencoderKL, DDIMScheduler, UNet2DConditionModel
        from transformers import CLIPTextModel, CLIPTokenizer
        from marigold_hr_pipeline import MarigoldDepthHRPipeline

        label, overall = task_progress(index, name)
        variant, snapshot = fetch("depth_hr", label)
        depth_variant, depth_snapshot = fetch("depth", label)
        log_json("loading", f"{label}: loading model", percent=overall(0))

        def load(model_class, folder, which):
            return model_class.from_pretrained(str(folder), variant=which, torch_dtype=dtype)

        # The model card asks for 10 to 50 steps, more than the other maps need.
        steps = max(args.steps, 10)
        pipe = MarigoldDepthHRPipeline(
            unet=None,
            vae=load(AutoencoderKL, depth_snapshot / "vae", depth_variant),
            scheduler=DDIMScheduler.from_pretrained(str(snapshot / "scheduler")),
            text_encoder=load(CLIPTextModel, snapshot / "text_encoder", variant),
            tokenizer=CLIPTokenizer.from_pretrained(str(snapshot / "tokenizer")),
            boosting_unet=load(UNet2DConditionModel, snapshot / "boosting_unet", variant),
            default_denoising_steps=steps,
            default_processing_resolution=args.res,
        ).to(device)
        count_steps(pipe, label, steps, overall)
        output = pipe(
            img,
            base_depth=base_depth,
            denoising_steps=steps,
            boosted_denoising_steps=steps,
            boosted_ensemble_size=args.ensemble,
            processing_res=args.res,
            upscale_factor=2,
            seed=args.seed,
            show_progress_bar=False,
        )
        del pipe
        clear_vram()
        return output.depth_np

    def save(data, suffix, **kwargs):
        path = out_dir / f"{input_path.stem}_{suffix}.png"
        save_one_file(data, path, **kwargs)
        log_json("completed", f"Saved {suffix} map", file=path.name, task=suffix)

    def save_depth(depth):
        # Relative depth, 16-bit. The model puts 0 at the near plane (near = black).
        save(depth, "depth", mode="depth", invert=args.invert_depth)

    try:
        base_depth = None
        for index, (key, name, pipe_class) in enumerate(tasks):
            if key == "depth_hr":
                save_depth(run_depth_hr(index, name, base_depth))
                continue
            # The high-res pass wants the base depth at the internal resolution.
            extra = {"match_input_resolution": False} if key == "depth" and use_hr else {}
            prediction, properties = run_task(index, key, name, pipe_class, **extra)

            if key == "depth":
                if use_hr:
                    base_depth = prediction[0, ..., 0]
                else:
                    save_depth(prediction)
            elif key == "lighting":
                # Linear outputs, written as sRGB the way diffusers shows them: shading and
                # residual have no fixed scale, so each is divided by its own maximum.
                from diffusers.pipelines.marigold.marigold_image_processing import MarigoldImageProcessor

                images = MarigoldImageProcessor.visualize_intrinsics(prediction, properties)[0]
                for target, suffix in (("albedo", "lighting_albedo"), ("shading", "shading"), ("residual", "residual")):
                    save(np.asarray(images[target]), suffix)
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

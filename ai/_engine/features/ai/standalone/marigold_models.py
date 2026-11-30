"""Which Marigold files are needed, whether they are cached, and how to fetch them.

Standard library only at import time: the GUI uses it to probe the cache, and the child
scripts use it to download with progress.
"""
from __future__ import annotations

import os
import threading
from pathlib import Path

REPOS = {
    "depth": "prs-eth/marigold-depth-v1-1",
    "normals": "prs-eth/marigold-normals-v1-1",
    "intrinsics": "prs-eth/marigold-iid-appearance-v1-1",
}

_CONFIG_FILES = (
    "model_index.json",
    "scheduler/scheduler_config.json",
    "text_encoder/config.json",
    "tokenizer/merges.txt",
    "tokenizer/special_tokens_map.json",
    "tokenizer/tokenizer_config.json",
    "tokenizer/vocab.json",
    "unet/config.json",
    "vae/config.json",
)
_WEIGHT_STEMS = ("text_encoder/model", "unet/diffusion_pytorch_model", "vae/diffusion_pytorch_model")


def hub_cache() -> Path:
    """The Hugging Face cache the child scripts use (utils/paths.configure_caches; env wins)."""
    override = os.environ.get("HF_HUB_CACHE") or os.environ.get("HUGGINGFACE_HUB_CACHE")
    if override:
        return Path(override)
    return Path(__file__).resolve().parents[3] / "resources" / "cache" / "hf" / "hub"


def model_files(variant: str | None) -> list[str]:
    suffix = f".{variant}" if variant else ""
    return [*_CONFIG_FILES, *(f"{stem}{suffix}.safetensors" for stem in _WEIGHT_STEMS)]


def _repo_dir(repo: str) -> Path:
    return hub_cache() / ("models--" + repo.replace("/", "--"))


def cached_snapshot(repo: str, variant: str | None) -> Path | None:
    """A snapshot folder that holds every file of this variant. A file appears in a snapshot
    only once it is complete, so a cancelled download does not count."""
    snapshots = _repo_dir(repo) / "snapshots"
    if not snapshots.is_dir():
        return None
    ref = _repo_dir(repo) / "refs" / "main"
    candidates = sorted(snapshots.iterdir())
    if ref.is_file():
        main = snapshots / ref.read_text(encoding="utf-8").strip()
        candidates = [main, *(c for c in candidates if c != main)]
    for snapshot in candidates:
        if all((snapshot / name).is_file() for name in model_files(variant)):
            return snapshot
    return None


def pick_variant(repo: str, fp16: bool) -> tuple[str | None, Path | None]:
    """(variant to load, cached snapshot or None).

    FP16 uses the fp16 weights when they are cached, else cached full weights (loaded as
    half precision), so nothing is downloaded twice. With nothing cached it asks for the
    smaller fp16 files."""
    if fp16:
        snapshot = cached_snapshot(repo, "fp16")
        if snapshot:
            return "fp16", snapshot
        snapshot = cached_snapshot(repo, None)
        if snapshot:
            return None, snapshot
        return "fp16", None
    return None, cached_snapshot(repo, None)


def all_cached(fp16: bool) -> bool:
    return all(pick_variant(repo, fp16)[1] for repo in REPOS.values())


def _blob_bytes(repo: str) -> int:
    total = 0
    try:
        for blob in (_repo_dir(repo) / "blobs").iterdir():
            total += blob.stat().st_size
    except OSError:
        pass
    return total


def ensure_model(repo: str, fp16: bool, report, label: str) -> tuple[str | None, Path]:
    """Return (variant, snapshot folder), downloading first if needed.

    report(message, percent) is called while downloading."""
    variant, snapshot = pick_variant(repo, fp16)
    if snapshot:
        return variant, snapshot

    from huggingface_hub import HfApi, snapshot_download, try_to_load_from_cache

    report(f"{label}: checking download size...", None)
    wanted = model_files(variant)
    # token=False: the repos are public, and a stale token saved on the PC would get 401.
    info = HfApi(token=False).model_info(repo, files_metadata=True)
    sizes = {s.rfilename: s.size or 0 for s in info.siblings if s.rfilename in wanted}
    total = sum(sizes.values()) or 1
    present = sum(
        size
        for name, size in sizes.items()
        if isinstance(try_to_load_from_cache(repo, name, cache_dir=str(hub_cache())), str)
    )
    # Blobs grow as files arrive (including *.incomplete), so their growth is the progress.
    start = _blob_bytes(repo)
    finished = threading.Event()

    def watch() -> None:
        while not finished.wait(0.5):
            done = min(present + max(_blob_bytes(repo) - start, 0), total)
            report(f"{label}: downloading {done / 1e9:.1f} / {total / 1e9:.1f} GB", int(done * 100 / total))

    watcher = threading.Thread(target=watch, daemon=True)
    watcher.start()
    try:
        snapshot_download(repo, allow_patterns=wanted, cache_dir=str(hub_cache()), token=False)
    finally:
        finished.set()
        watcher.join()

    snapshot = cached_snapshot(repo, variant)
    if not snapshot:
        raise RuntimeError(f"Download of {repo} finished but files are missing.")
    return variant, snapshot

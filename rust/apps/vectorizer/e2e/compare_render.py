"""Compare the app's layer renders (VECTORIZER_DUMP) with psd-tools composite().

usage: compare_render.py <list.txt> <dump_dir>
Layers the two do not render the same way by design are counted, not compared: clipped layers
and layers with clipped layers on them, effects, masked groups, hidden layers.
"""
import sys
from collections import Counter
from pathlib import Path

import numpy as np
from psd_tools import PSDImage
from psd_tools.constants import Tag

paths = [l.strip() for l in Path(sys.argv[1]).read_text(encoding="utf-8").splitlines() if l.strip()]
dump = Path(sys.argv[2])
rows = [l.split("\t") for l in (dump / "index.tsv").read_text(encoding="utf-8").splitlines()]


def walk(layers):
    for layer in layers:
        yield layer
        if layer.is_group():
            yield from walk(layer)


def ancestors(layer):
    parent = layer.parent
    while parent is not None and not isinstance(parent, PSDImage):
        yield parent
        parent = parent.parent


stats = Counter()
bad = []
cache = {}
for number, lid, left, top, width, height, name in rows:
    n, lid, left, top, width, height = int(number), int(lid), int(left), int(top), int(width), int(height)
    if n not in cache:
        psd = PSDImage.open(paths[n])
        cache = {n: (psd, list(walk(psd)))}
    psd, layers = cache[n]
    layer = layers[lid]
    assert (layer.left, layer.top, layer.width, layer.height) == (left, top, width, height), (paths[n], lid, layer.name)
    try:
        effects = any(e.enabled for e in layer.effects)
    except Exception:
        effects = False
    if layer.clipping or layer.has_clip_layers():
        stats["skipped: clipping"] += 1
        continue
    if effects:
        stats["skipped: effects"] += 1
        continue
    if any(a.mask is not None for a in ancestors(layer)):
        stats["skipped: masked group"] += 1
        continue
    if not layer.is_visible():
        stats["skipped: hidden"] += 1
        continue
    ref = layer.composite()
    if ref is None:
        stats["skipped: no composite"] += 1
        continue
    ref = np.asarray(ref.convert("RGBA"), np.float32)
    ours = np.frombuffer((dump / name).read_bytes(), np.uint8).reshape(height, width, 4).astype(np.float32)
    fill = layer.tagged_blocks.get_data(Tag.BLEND_FILL_OPACITY, 255) / 255
    alpha = ours[..., 3] * (layer.opacity / 255) * fill
    da = np.abs(ref[..., 3] - alpha)
    seen = (ref[..., 3] > 8) & (alpha > 8)
    dc = np.abs(ref[..., :3] - ours[..., :3]).max(axis=2)
    alpha_off = float((da > 3).mean())
    colour_off = float((dc[seen] > 3).mean()) if seen.any() else 0.0
    colour_max = float(dc[seen].max()) if seen.any() else 0.0
    if alpha_off < 0.001 and colour_off < 0.001:
        stats["same"] += 1
        stats["max colour diff among same"] = max(stats["max colour diff among same"], int(colour_max))
    else:
        stats["differs"] += 1
        bad.append((round(alpha_off, 3), round(colour_off, 3), colour_max, layer.kind, layer.mask is not None, layer.name[:24], Path(paths[n]).name))
print(dict(stats))
for row in sorted(bad, reverse=True)[:20]:
    print(row)

"""Pixel values 1.0.3 produces for a signature at its own size (no resampling)."""
import os, sys
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "pyref"))
import numpy as np
from features.document.doc_scan_service import DocScanService
from features.document.doc_scan_state import DocScanState

page_bgr = (200, 180, 90)   # RGB (90,180,200)
pixels = [(10, 20, 30, 255), (250, 100, 5, 128), (255, 255, 255, 64), (0, 0, 0, 0)]  # RGBA
sig = np.zeros((10, 20, 4), np.uint8)
for i, (r, g, b, a) in enumerate(pixels):
    sig[0, i] = (b, g, r, a)
for mode in ("multiply", "darken", "normal"):
    for opacity in (100, 55):
        state = DocScanState()
        service = DocScanService(state)
        state.signature_image = sig
        state.signature_x, state.signature_y, state.signature_scale = 0.5, 0.5, 0.2
        state.signature_opacity, state.signature_blend_mode = opacity, mode
        page = np.zeros((100, 100, 3), np.uint8); page[:] = page_bgr
        out = service._overlay_signature(page)
        x, y = int(100 * 0.5 - 20 / 2), int(100 * 0.5 - 10 / 2)
        print(mode, opacity, [tuple(int(v) for v in out[y, x + i][::-1]) for i in range(len(pixels))])

"""Run the 1.0.3 corner detection (and warp) on every test photo. Writes py_corners.json."""
import json
import os
import sys

SCRATCH = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(SCRATCH, "pyref"))

import cv2
import numpy as np

from features.document.doc_scan_service import DocScanService
from features.document.doc_scan_state import DocScanState

photos = sys.argv[1]
truth = json.load(open(os.path.join(photos, "truth.json"), encoding="utf-8"))
out = {}
for name, info in truth.items():
    state = DocScanState()
    service = DocScanService(state)
    assert service.load_image(os.path.join(photos, name)), name
    h, w = state.image.shape[:2]
    assert [w, h] == info["size"], (name, (w, h), info["size"])
    out[name] = [[c[0] * w, c[1] * h] for c in state.corners]
json.dump(out, open(os.path.join(photos, "py_corners.json"), "w"), indent=1)
print("python detection done for", len(out), "images")

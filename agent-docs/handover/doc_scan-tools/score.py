"""Compare corner sets with the truth: the largest corner distance per image, in % of the diagonal."""
import json
import os
import sys

import numpy as np

photos = sys.argv[1]
truth = json.load(open(os.path.join(photos, "truth.json"), encoding="utf-8"))
sets = {os.path.basename(p).split("_corners")[0]: json.load(open(p, encoding="utf-8")) for p in sys.argv[2:]}

print(f"{'image':28s}" + "".join(f"{k:>22s}" for k in sets))
worst = {k: [] for k in sets}
for name, info in truth.items():
    w, h = info["size"]
    diag = (w * w + h * h) ** 0.5
    t = np.array(info["corners"])
    row = f"{name:28s}"
    for key, data in sets.items():
        c = data.get(name)
        if c is None:
            row += f"{'-':>22s}"
            continue
        d = np.linalg.norm(np.array(c) - t, axis=1)
        fallback = abs(c[0][0] - 0.05 * w) < 1 and abs(c[0][1] - 0.05 * h) < 1 and abs(c[2][0] - 0.95 * w) < 1
        worst[key].append(d.max() / diag * 100)
        row += f"{d.max():8.1f}px {d.max() / diag * 100:5.2f}%{' FB' if fallback else '   '}"
    print(row)
print()
for key, values in worst.items():
    good = sum(v < 1.0 for v in values)
    print(f"{key}: {good}/{len(values)} images within 1% of the diagonal on every corner; median max error {np.median(values):.2f}%")

"""Facts about an exported PNG, as JSON: size, mode, how grey it is, where the red signature is."""
import json
import sys

import numpy as np
from PIL import Image

im = Image.open(sys.argv[1])
mode = im.mode
a = np.asarray(im.convert("RGB")).astype(int)
r, g, b = a[..., 0], a[..., 1], a[..., 2]
red = (r - g > 60) & (r - b > 60)
out = {"size": list(im.size), "mode": mode, "format": im.format, "colourful": int(((np.abs(r - g) > 8) | (np.abs(g - b) > 8)).sum())}
ys, xs = np.nonzero(red)
out["red"] = int(red.sum())
if red.any():
    out["redBox"] = [int(xs.min()), int(ys.min()), int(xs.max()) + 1, int(ys.max()) + 1]
    out["redPixel"] = [int(v) for v in a[red].mean(axis=0)]
out["corners"] = [[int(v) for v in a[y, x]] for x, y in ((2, 2), (im.width - 3, 2), (im.width - 3, im.height - 3), (2, im.height - 3))]
out["digest"] = __import__("hashlib").sha1(a.tobytes()).hexdigest()
print(json.dumps(out))

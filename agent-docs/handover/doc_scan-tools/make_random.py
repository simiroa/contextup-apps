"""Held-out scenes with random geometry and conditions, never used to tune the detector.

Usage: make_random.py <out> <count> <seed>
"""
import json
import os
import sys

import cv2
import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
OUT, COUNT, SEED = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
src = open(os.path.join(HERE, "make_photos.py"), encoding="utf-8").read()
helpers = src[: src.index("# 1 dark wooden desk")]
argv = sys.argv
sys.argv = ["x", OUT]
exec(compile(helpers, "make_photos_helpers", "exec"))
sys.argv = argv


def background(rng, w, h):
    kind = rng.choice(["wood", "dark", "mid", "light", "stripes", "checker", "carpet", "two_tone"])
    s = int(rng.integers(1, 1_000_000))
    if kind == "wood":
        base = (int(rng.integers(35, 90)), int(rng.integers(55, 130)), int(rng.integers(80, 170)))
        return wood(w, h, base, s), kind
    if kind in ("dark", "mid", "light"):
        low, high = {"dark": (25, 75), "mid": (90, 150), "light": (175, 205)}[kind]
        v = int(rng.integers(low, high))
        tint = rng.integers(-8, 9, 3)
        return noise_tex(w, h, tuple(int(v + t) for t in tint), float(rng.uniform(3, 12)), int(rng.integers(2, 7)), s), kind
    if kind == "carpet":
        v = int(rng.integers(80, 130))
        return noise_tex(w, h, (v, v - 3, v - 6), float(rng.uniform(25, 40)), int(rng.integers(4, 7)), s), kind
    a = np.array(rng.integers(50, 170, 3), np.uint8)
    b = np.clip(a.astype(int) + int(rng.integers(20, 50)), 0, 255).astype(np.uint8)
    img = np.zeros((h, w, 3), np.uint8)
    img[:] = a
    step = int(rng.integers(70, 160))
    if kind == "stripes":
        for x in range(0, w, step):
            img[:, x : x + step // 3] = b
    elif kind == "checker":
        for y in range(0, h, step):
            for x in range((y // step) % 2 * step, w, 2 * step):
                img[y : y + step, x : x + step] = b
    else:
        cut = int(rng.integers(h // 3, 2 * h // 3))
        img[cut:] = b
    return img, kind


def scene(index):
    rng = np.random.default_rng(SEED * 1000 + index)
    big = rng.random() < 0.25
    w, h = (3000, 4000) if big else (1500, 1900)
    if rng.random() < 0.3:
        w, h = h, w
    kind_page = rng.choice(["a4", "letter", "landscape", "receipt", "header"], p=[0.45, 0.2, 0.15, 0.1, 0.1])
    pw, ph = {"a4": (900, 1273), "letter": (900, 1165), "landscape": (1273, 900), "receipt": (430, 1300), "header": (900, 1273)}[kind_page]
    if big:
        pw, ph = pw * 2, ph * 2
    doc = page(pw, ph, paper=int(rng.integers(225, 248)), receipt=kind_page == "receipt", dark_header=kind_page == "header", seed=index)
    for _ in range(200):
        share = rng.uniform(0.55, 0.85)
        scale = share * min(w / pw, h / ph)
        t = np.radians(rng.uniform(-30, 30))
        R = np.array([[np.cos(t), -np.sin(t)], [np.sin(t), np.cos(t)]])
        base = np.array([[-pw, -ph], [pw, -ph], [pw, ph], [-pw, ph]], np.float64) / 2 * scale
        quad = base @ R.T + [w / 2 + rng.uniform(-0.08, 0.08) * w, h / 2 + rng.uniform(-0.08, 0.08) * h]
        quad += rng.uniform(-0.06, 0.06, (4, 2)) * min(w, h) * share
        if (quad[:, 0] > w * 0.02).all() and (quad[:, 0] < w * 0.98).all() and (quad[:, 1] > h * 0.02).all() and (quad[:, 1] < h * 0.98).all():
            break
    bg, kind_bg = background(rng, w, h)
    img = place(bg, doc, [tuple(p) for p in quad], shadow=rng.random() < 0.7)
    tags = [kind_page, kind_bg]
    if rng.random() < 0.25:
        shade = np.ones((h, w), np.float32)
        x0, x1 = rng.uniform(0.2, 0.8, 2) * w
        cv2.fillPoly(shade, [np.int32([(x0, 0), (w, 0), (w, h), (x1, h)])], float(rng.uniform(0.45, 0.7)))
        shade = cv2.GaussianBlur(shade, (0, 0), float(rng.uniform(2, 25)))
        img = np.clip(img * shade[:, :, None], 0, 255).astype(np.uint8)
        tags.append("shadow")
    if rng.random() < 0.25:
        for _ in range(int(rng.integers(1, 3))):
            a = (int(rng.uniform(0, w)), int(rng.uniform(0, h)))
            b = (int(rng.uniform(0, w)), int(rng.uniform(0, h)))
            cv2.line(img, a, b, tuple(int(v) for v in rng.integers(0, 90, 3)), int(w * rng.uniform(0.008, 0.02)))
        tags.append("clutter")
    if rng.random() < 0.15:
        side = int(rng.integers(0, 4))
        mid = (quad[side] + quad[(side + 1) % 4]) / 2
        cv2.ellipse(img, (int(mid[0]), int(mid[1])), (int(w * 0.07), int(w * 0.032)), float(rng.uniform(0, 180)), 0, 360, (120, 160, 210), -1)
        tags.append("finger")
    img = light(img, float(rng.uniform(0, 6.28)), float(rng.uniform(0.0, 0.35)))
    img = sensor(img, float(rng.uniform(1.5, 7)), float(rng.choice([0.0, 0.0, 0.8, 1.4])), seed=index)
    pts = [tuple(map(float, p)) for p in quad]
    cx, cy = quad.mean(axis=0)
    pts.sort(key=lambda p: np.arctan2(p[1] - cy, p[0] - cx))
    start = int(np.argmin([x + y for x, y in pts]))
    name = f"r{index:02d}_{'_'.join(tags)}.jpg"
    save(name, img, pts[start:] + pts[:start], quality=int(rng.integers(65, 95)))


for i in range(COUNT):
    scene(i)
with open(os.path.join(OUT, "truth.json"), "w", encoding="utf-8") as f:
    json.dump(truth, f, indent=1)
print("wrote", len(truth), "held-out scenes")

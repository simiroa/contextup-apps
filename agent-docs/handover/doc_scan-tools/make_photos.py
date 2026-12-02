"""Synthetic "photos" of documents with known corner positions, for comparing corner detection.

Nothing here is a real photo. Writes <out>/<name>.jpg|png and <out>/truth.json
(corners in pixels of the upright image, order TL, TR, BR, BL as seen on screen).
"""
import json
import os
import sys

import cv2
import numpy as np
from PIL import Image, ImageDraw, ImageFont

OUT = sys.argv[1]
os.makedirs(OUT, exist_ok=True)


def font(size, name="arial.ttf"):
    try:
        return ImageFont.truetype(os.path.join(r"C:\Windows\Fonts", name), size)
    except OSError:
        return ImageFont.load_default()


def page(w, h, paper=244, receipt=False, dark_header=False, seed=1):
    rng = np.random.default_rng(seed)
    im = Image.new("RGB", (w, h), (paper, paper, paper - 2))
    d = ImageDraw.Draw(im)
    m = int(w * 0.09)
    y = int(h * 0.06)
    if dark_header:
        d.rectangle([0, 0, w, int(h * 0.12)], fill=(40, 55, 90))
        d.text((m, int(h * 0.04)), "ANNUAL SUMMARY", font=font(w // 16, "arialbd.ttf"), fill=(240, 240, 240))
        y = int(h * 0.16)
    else:
        d.text((m, y), "TOTAL 12,400" if receipt else "Quarterly Report", font=font(w // 14, "arialbd.ttf"), fill=(25, 25, 25))
        y += int(w * 0.12)
    f = font(max(10, w // 42))
    k = font(max(10, w // 40), "malgun.ttf")
    words = "scan page corner perspective total amount signature date invoice table value report".split()
    line = 0
    while y < h * 0.86:
        if line % 9 == 4:
            d.text((m, y), "문서 스캐너 시험용 문장 1234567890", font=k, fill=(30, 30, 30))
        else:
            n = int(rng.integers(5, 11))
            text = " ".join(words[int(i)] for i in rng.integers(0, len(words), n))
            while d.textlength(text, font=f) > w - 2 * m:
                text = text.rsplit(" ", 1)[0]
            d.text((m, y), text, font=f, fill=(35, 35, 35))
        y += int(max(10, w // 42) * 1.7)
        line += 1
        if line == 8 and not receipt:
            top = y
            for r in range(5):
                d.line([m, y, w - m, y], fill=(90, 90, 90), width=2)
                y += int(w * 0.045)
            for c in range(4):
                x = m + c * (w - 2 * m) // 3
                d.line([x, top, x, y - int(w * 0.045)], fill=(90, 90, 90), width=2)
    d.line([m, h * 0.92, w * 0.55, h * 0.92], fill=(20, 20, 20), width=3)
    return cv2.cvtColor(np.array(im), cv2.COLOR_RGB2BGR)


def noise_tex(w, h, base, amp, scale, seed):
    rng = np.random.default_rng(seed)
    small = rng.normal(0, 1, (max(2, h // scale), max(2, w // scale))).astype(np.float32)
    tex = cv2.resize(small, (w, h), interpolation=cv2.INTER_CUBIC)
    out = np.zeros((h, w, 3), np.float32)
    for i in range(3):
        out[:, :, i] = base[i] + tex * amp
    return np.clip(out, 0, 255).astype(np.uint8)


def wood(w, h, base, seed):
    rng = np.random.default_rng(seed)
    yy = np.arange(h, dtype=np.float32)[:, None]
    xx = np.arange(w, dtype=np.float32)[None, :]
    wob = cv2.resize(rng.normal(0, 1, (12, 12)).astype(np.float32), (w, h), interpolation=cv2.INTER_CUBIC)
    grain = np.sin((yy + 25 * wob) / 6.5) * 9 + np.sin((yy + 60 * wob + xx * 0.03) / 23.0) * 12
    out = np.zeros((h, w, 3), np.float32)
    for i in range(3):
        out[:, :, i] = base[i] + grain
    out += rng.normal(0, 4, (h, w, 1))
    for x in range(0, w, max(1, w // 4)):
        out[:, x:x + 3] -= 25
    return np.clip(out, 0, 255).astype(np.uint8)


def place(bg, doc, quad, shadow=True):
    h, w = doc.shape[:2]
    src = np.float32([[0, 0], [w, 0], [w, h], [0, h]])
    dst = np.float32(quad)
    H = cv2.getPerspectiveTransform(src, dst)
    bh, bw = bg.shape[:2]
    warped = cv2.warpPerspective(doc, H, (bw, bh), flags=cv2.INTER_LINEAR)
    mask = cv2.warpPerspective(np.full((h, w), 255, np.uint8), H, (bw, bh), flags=cv2.INTER_LINEAR)
    out = bg.astype(np.float32)
    if shadow:
        sh = np.roll(np.roll(mask, bh // 120, axis=0), bw // 150, axis=1)
        sh = cv2.GaussianBlur(sh, (0, 0), bw / 120).astype(np.float32) / 255.0
        out *= (1 - 0.35 * sh)[:, :, None]
    a = (mask.astype(np.float32) / 255.0)[:, :, None]
    out = out * (1 - a) + warped.astype(np.float32) * a
    return np.clip(out, 0, 255).astype(np.uint8)


def light(img, angle=0.6, strength=0.25):
    h, w = img.shape[:2]
    yy, xx = np.mgrid[0:h, 0:w].astype(np.float32)
    g = (np.cos(angle) * xx / w + np.sin(angle) * yy / h)
    g = (g - g.min()) / (g.max() - g.min())
    return np.clip(img * (1.0 + strength / 2 - strength * g)[:, :, None], 0, 255).astype(np.uint8)


def sensor(img, sigma=3.0, blur=0.0, seed=7):
    rng = np.random.default_rng(seed)
    out = img.astype(np.float32)
    if blur:
        out = cv2.GaussianBlur(out, (0, 0), blur)
    out += rng.normal(0, sigma, out.shape)
    return np.clip(out, 0, 255).astype(np.uint8)


truth = {}


def save(name, img, quad, quality=90, exif_orientation=None):
    path = os.path.join(OUT, name)
    rgb = Image.fromarray(cv2.cvtColor(img, cv2.COLOR_BGR2RGB))
    kw = {}
    if exif_orientation == 6:
        # Stored rotated 90 degrees counter-clockwise; viewers rotate it back.
        rgb = rgb.transpose(Image.Transpose.ROTATE_90)
        ex = Image.Exif()
        ex[0x0112] = 6
        kw["exif"] = ex
    if name.endswith(".jpg") or name.endswith(".webp"):
        kw["quality"] = quality
    rgb.save(path, **kw)
    truth[name] = {"size": [img.shape[1], img.shape[0]], "corners": [[float(x), float(y)] for x, y in quad]}


A4 = (900, 1273)

# 1 dark wooden desk, mild perspective
q = [(330, 150), (1130, 190), (1185, 1420), (280, 1385)]
img = place(wood(1500, 1600, (45, 65, 95), 3), page(*A4), q)
save("01_wood_desk.jpg", sensor(light(img), 3), q)

# 2 strong perspective
q = [(520, 330), (1120, 340), (1420, 1280), (210, 1255)]
img = place(noise_tex(1600, 1500, (60, 55, 50), 9, 3, 4), page(*A4, seed=2), q)
save("02_strong_perspective.jpg", sensor(light(img, 2.2), 3), q)

# 3 rotated about 40 degrees
c = np.array([800, 800], np.float32)
t = np.radians(40)
R = np.array([[np.cos(t), -np.sin(t)], [np.sin(t), np.cos(t)]])
base = np.array([[-330, -467], [330, -467], [330, 467], [-330, 467]], np.float32)
qr = [tuple(p) for p in (base @ R.T + c)]
img = place(noise_tex(1600, 1600, (70, 70, 74), 10, 4, 5), page(*A4, seed=3), qr)
# Order as seen on screen, clockwise starting at the corner nearest the top left.
start = int(np.argmin([x + y for x, y in qr]))
save("03_rotated_40deg.jpg", sensor(img, 3), qr[start:] + qr[:start])

# 4 white paper on a light table
q = [(300, 230), (1210, 270), (1180, 1500), (260, 1450)]
img = place(noise_tex(1500, 1700, (188, 193, 197), 3, 6, 6), page(*A4, paper=238, seed=4), q)
save("04_light_table.jpg", sensor(light(img, 0.9, 0.12), 2.5), q)

# 5 shadow across the page
q = [(260, 200), (1180, 240), (1230, 1480), (230, 1460)]
img = place(noise_tex(1500, 1700, (55, 70, 80), 8, 3, 8), page(*A4, seed=5), q)
shade = np.ones(img.shape[:2], np.float32)
cv2.fillPoly(shade, [np.int32([(0, 700), (1500, 300), (1500, 900), (0, 1350)])], 0.55)
shade = cv2.GaussianBlur(shade, (0, 0), 6)
img = np.clip(img * shade[:, :, None], 0, 255).astype(np.uint8)
save("05_shadow_band.jpg", sensor(img, 3), q)

# 6 clutter: a pen, a mug and another sheet around the page
q = [(420, 260), (1240, 300), (1270, 1430), (390, 1410)]
img = wood(1700, 1700, (90, 120, 150), 9)
cv2.fillPoly(img, [np.int32([(0, 0), (260, 0), (330, 520), (0, 600)])], (214, 220, 222))
img = place(img, page(*A4, seed=6), q)
cv2.circle(img, (1490, 520), 150, (60, 40, 160), -1)
cv2.circle(img, (1490, 520), 118, (30, 25, 45), -1)
cv2.line(img, (150, 1620), (800, 1500), (30, 30, 30), 34)
cv2.line(img, (1330, 1000), (1620, 1640), (140, 60, 20), 28)
save("06_clutter.jpg", sensor(light(img), 3), q)

# 7 a sticky note on the page near one corner
q = [(300, 180), (1160, 200), (1200, 1440), (270, 1420)]
img = place(noise_tex(1500, 1600, (40, 40, 44), 7, 3, 11), page(*A4, seed=7), q)
cv2.fillPoly(img, [np.int32([(980, 150), (1260, 190), (1230, 450), (950, 410)])], (90, 225, 250))
save("07_sticky_note.jpg", sensor(img, 3), q)

# 8 narrow receipt
q = [(520, 120), (900, 135), (935, 1500), (480, 1480)]
img = place(wood(1400, 1600, (50, 55, 65), 12), page(420, 1400, paper=236, receipt=True, seed=8), q)
save("08_receipt.jpg", sensor(light(img, 1.3), 3), q)

# 9 blurred, noisy, strongly compressed
q = [(250, 190), (1010, 160), (1060, 1240), (230, 1270)]
img = place(noise_tex(1300, 1400, (80, 85, 90), 12, 3, 13), page(*A4, seed=9), q)
save("09_blur_noise.jpg", sensor(light(img, 0.3, 0.35), 9, 1.6), q, quality=55)

# 10 a 12 MP phone photo stored sideways (EXIF orientation 6)
q = [(560, 520), (2450, 610), (2600, 3430), (430, 3330)]
img = place(wood(3000, 4000, (70, 95, 130), 14), page(1800, 2546, seed=10), q)
save("10_phone_12mp_exif6.jpg", sensor(light(img), 3), q, quality=88, exif_orientation=6)

# 11 patterned tablecloth
bg = np.full((1600, 1500, 3), (120, 90, 70), np.uint8)
for x in range(0, 1500, 90):
    bg[:, x:x + 30] = (150, 130, 110)
for y in range(0, 1600, 90):
    bg[y:y + 30, :] = (95, 70, 55)
q = [(280, 220), (1200, 250), (1230, 1410), (250, 1380)]
img = place(bg, page(*A4, seed=11), q)
save("11_tablecloth.jpg", sensor(img, 3), q)

# 12 page nearly filling the frame
q = [(38, 30), (1068, 46), (1080, 1500), (24, 1488)]
img = place(noise_tex(1100, 1530, (35, 35, 38), 6, 3, 15), page(1100, 1530, seed=12), q, shadow=False)
save("12_fills_frame.jpg", sensor(img, 2.5), q)

# 13 dark header bar on the page, dark desk
q = [(310, 200), (1170, 230), (1210, 1450), (275, 1420)]
img = place(noise_tex(1500, 1650, (38, 40, 48), 8, 3, 16), page(*A4, dark_header=True, seed=13), q)
save("13_dark_header.png", sensor(img, 3), q)

# 14 landscape page, webp
q = [(240, 260), (1560, 220), (1640, 1080), (180, 1110)]
img = place(wood(1850, 1350, (60, 80, 115), 17), page(1273, 900, seed=14), q)
save("14_landscape.webp", sensor(light(img, 1.0), 3), q, quality=88)

# 15 low light: grey desk, dim page
q = [(330, 200), (1130, 230), (1170, 1380), (300, 1360)]
img = place(noise_tex(1450, 1600, (120, 120, 122), 7, 4, 18), page(*A4, seed=15), q)
img = np.clip(img.astype(np.float32) * 0.55, 0, 255).astype(np.uint8)
save("15_low_light.jpg", sensor(img, 4), q)

# --- harder cases: broken, faint or distracting edges ---

# 16 fingers over the left edge
q = [(300, 200), (1180, 230), (1200, 1440), (280, 1420)]
img = place(noise_tex(1500, 1600, (60, 66, 70), 8, 3, 21), page(*A4, seed=16), q)
for cy in (760, 900, 1040):
    cv2.ellipse(img, (300, cy), (105, 52), 8, 0, 360, (120, 160, 210), -1)
save("16_fingers.jpg", sensor(light(img), 3), q)

# 17 one side of the table is as bright as the paper
bg = noise_tex(1600, 1600, (60, 70, 80), 8, 3, 22)
ramp = np.clip((np.arange(1600, dtype=np.float32) - 700) / 500.0, 0, 1)[None, :, None]
bg = np.clip(bg * (1 - ramp) + 236.0 * ramp, 0, 255).astype(np.uint8)
q = [(300, 220), (1230, 250), (1250, 1420), (280, 1400)]
img = place(bg, page(*A4, paper=240, seed=17), q, shadow=False)
save("17_one_faint_side.jpg", sensor(img, 2.5), q)

# 18 coarse carpet: very strong fine texture, 12 MP
q = [(700, 560), (2420, 640), (2520, 3350), (600, 3300)]
img = place(noise_tex(3000, 4000, (105, 100, 98), 42, 5, 23), page(1800, 2546, seed=18), q)
save("18_carpet_12mp.jpg", sensor(light(img), 4), q, quality=88)

# 19 a stack: the page lies on a slightly larger, darker folder
q = [(380, 300), (1120, 320), (1140, 1360), (360, 1350)]
img = noise_tex(1500, 1650, (45, 45, 50), 7, 3, 24)
cv2.fillPoly(img, [np.int32([(250, 170), (1270, 200), (1300, 1500), (220, 1480)])], (100, 150, 190))
img = place(img, page(*A4, seed=19), q)
save("19_page_on_folder.jpg", sensor(light(img), 3), q)

# 20 a cable crossing the page and the desk
q = [(310, 210), (1170, 240), (1190, 1430), (290, 1410)]
img = place(wood(1500, 1600, (55, 70, 95), 25), page(*A4, seed=20), q)
pts = np.int32([(0, 1180), (350, 1130), (720, 1260), (1100, 1170), (1500, 1220)])
cv2.polylines(img, [pts], False, (25, 25, 25), 16)
save("20_cable_across.jpg", sensor(img, 3), q)

# 21 hard light: half of everything in deep shadow
q = [(280, 220), (1190, 200), (1230, 1450), (260, 1470)]
img = place(noise_tex(1500, 1650, (95, 105, 118), 10, 3, 26), page(*A4, seed=21), q)
shade = np.ones(img.shape[:2], np.float32)
cv2.fillPoly(shade, [np.int32([(760, 0), (1500, 0), (1500, 1650), (620, 1650)])], 0.42)
shade = cv2.GaussianBlur(shade, (0, 0), 3)
img = np.clip(img * shade[:, :, None], 0, 255).astype(np.uint8)
save("21_half_shadow.jpg", sensor(img, 3), q)

# 22 no page at all: a plain textured desk (both should fall back)
img = wood(1500, 1500, (70, 90, 120), 27)
save("22_no_page.jpg", sensor(img, 3), [(75, 75), (1425, 75), (1425, 1425), (75, 1425)])

# 23 a flatbed-like scan: the paper fills the whole frame
img = page(1100, 1556, paper=246, seed=22)
save("23_full_page_scan.png", sensor(img, 1.5), [(0, 0), (1100, 0), (1100, 1556), (0, 1556)])

with open(os.path.join(OUT, "truth.json"), "w", encoding="utf-8") as f:
    json.dump(truth, f, indent=1)
print("wrote", len(truth), "images to", OUT)

"""Inputs for e2e.mjs: pictures, a character PSD with named layers, and noise.png.

usage: python make_inputs.py <inputs dir> [<layered RGB PSD> <CMYK PSD>]

The two real files are copied as "real render.psd" and "real cmyk.psd" (the originals are only
read); e2e.mjs needs both. noise.png (slow to trace, for the cancel step) goes next to the
inputs folder. Needs Pillow and psd-tools.
"""
import random
import shutil
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter
from psd_tools import PSDImage

out = Path(sys.argv[1])
out.mkdir(parents=True, exist_ok=True)

logo = Image.new("RGB", (900, 600), (255, 255, 255))
d = ImageDraw.Draw(logo)
d.ellipse((120, 80, 560, 520), fill=(30, 110, 220))
d.ellipse((240, 200, 440, 400), fill=(255, 255, 255))
d.polygon([(500, 120), (820, 300), (500, 480)], fill=(240, 150, 30))
d.rectangle((600, 40, 860, 120), fill=(40, 40, 48))
logo.save(out / "logo 로고.png")

line = Image.new("RGB", (700, 700), (255, 255, 255))
d = ImageDraw.Draw(line)
for i in range(12):
    d.arc((60 + i * 20, 60 + i * 20, 640 - i * 20, 640 - i * 20), i * 30, i * 30 + 270, fill=(20, 20, 20), width=5)
line.save(out / "line.jpg", quality=95)

random.seed(7)
photo = Image.new("RGB", (2400, 1600))
d = ImageDraw.Draw(photo)
for y in range(1600):
    d.line((0, y, 2400, y), fill=(40 + y // 12, 90 + y // 20, 200 - y // 16))
for _ in range(220):
    x, y, r = random.randrange(2400), random.randrange(700, 1600), random.randrange(20, 120)
    d.ellipse((x - r, y - r, x + r, y + r), fill=(random.randrange(40, 160), random.randrange(80, 200), random.randrange(20, 90)))
photo.filter(ImageFilter.GaussianBlur(3)).save(out / "photo.webp", quality=92)


def part(size, color, shape="ellipse"):
    img = Image.new("RGBA", size, (0, 0, 0, 0))
    dr = ImageDraw.Draw(img)
    box = (2, 2, size[0] - 3, size[1] - 3)
    (dr.ellipse if shape == "ellipse" else dr.rounded_rectangle)(box, fill=color + (255,), outline=(50, 30, 20, 255), width=4)
    return img


psd = PSDImage.new("RGBA", (600, 900))
skin, shirt, pants = (240, 190, 150), (60, 100, 200), (60, 60, 80)
legs = psd.create_group(name="Legs")
for name, left in (("upper_leg_L", 210), ("upper_leg_R", 320)):
    legs.append(psd.create_pixel_layer(part((80, 200), pants, "r"), name=name, top=520, left=left))
for name, left in (("foot_L", 190), ("foot_R", 320)):
    legs.append(psd.create_pixel_layer(part((100, 60), (90, 50, 30), "r"), name=name, top=800, left=left))
body = psd.create_pixel_layer(part((220, 300), shirt, "r"), name="body", top=280, left=190)
psd.append(body)
arms = psd.create_group(name="Arms")
for name, left in (("upper_arm_L", 130), ("upper_arm_R", 400)):
    arms.append(psd.create_pixel_layer(part((70, 170), shirt, "r"), name=name, top=290, left=left))
for name, left in (("forearm_L", 120), ("forearm_R", 420)):
    arms.append(psd.create_pixel_layer(part((60, 160), skin, "r"), name=name, top=440, left=left))
head = psd.create_pixel_layer(part((220, 220), skin), name="head", top=60, left=190)
psd.append(head)
eyes = psd.create_pixel_layer(Image.new("RGBA", (120, 24), (0, 0, 0, 0)), name="eye", top=150, left=240)
psd.append(eyes)
eyes_img = Image.new("RGBA", (120, 24), (0, 0, 0, 0))
dr = ImageDraw.Draw(eyes_img)
dr.ellipse((8, 2, 32, 22), fill=(30, 30, 40, 255))
dr.ellipse((88, 2, 112, 22), fill=(30, 30, 40, 255))
psd.remove(eyes)
eyes = psd.create_pixel_layer(eyes_img, name="eye", top=150, left=240)
psd.append(eyes)
guide = psd.create_pixel_layer(Image.new("RGBA", (600, 900), (255, 0, 0, 40)), name="guide (hidden)", top=0, left=0)
guide.visible = False
psd.append(guide)
psd.save(out / "character 캐릭터.psd")
print("character layers:", [l.name for l in PSDImage.open(out / "character 캐릭터.psd").descendants()])

noise = Image.frombytes("RGB", (700, 700), random.randbytes(700 * 700 * 3)).resize((1400, 1400), Image.Resampling.BILINEAR)
noise.save(out.parent / "noise.png")

if len(sys.argv) > 3:
    shutil.copyfile(sys.argv[2], out / "real render.psd")
    shutil.copyfile(sys.argv[3], out / "real cmyk.psd")
else:
    print("no real PSDs given: e2e.mjs will fail the steps that need them")
for f in sorted(out.iterdir()):
    print(f.name, f.stat().st_size)

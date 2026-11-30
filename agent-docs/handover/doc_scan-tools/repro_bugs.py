"""Run 1.0.3's own code on the cases the report calls bugs."""
import os, sys, tempfile, traceback
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "pyref"))
import numpy as np, cv2
from PIL import Image
from features.document.doc_scan_service import DocScanService
from features.document.doc_scan_state import DocScanState

def fresh(page):
    s = DocScanState(); v = DocScanService(s); s.image = page.copy(); return s, v

def attempt(label, fn):
    try:
        print(f"{label}: {fn()}")
    except Exception as e:
        print(f"{label}: RAISED {type(e).__name__}: {str(e).splitlines()[0][:150]}")

white = np.full((600, 800, 3), 255, np.uint8)
sig = np.zeros((100, 200, 4), np.uint8); sig[..., 3] = 255

for scale in (1.0, 1.2, 1.5):
    s, v = fresh(white); s.signature_image = sig; s.signature_scale = scale
    attempt(f"signature scale {scale} on 800x600", lambda: "ok " + str(v._overlay_signature(white).shape))
s, v = fresh(np.full((100, 800, 3), 255, np.uint8)); s.signature_image = sig; s.signature_scale = 0.5
attempt("signature taller than the page (scale 0.5, page 800x100)", lambda: "ok " + str(v._overlay_signature(s.image).shape))

s, v = fresh(white); s.corners = [(0, 0), (1, 0), (1, 1), (0, 1)]
def edges():
    out = v.get_warped()
    return f"size {out.shape[1]}x{out.shape[0]}, last column {int(out[300, -1, 0])}, last row {int(out[-1, 400, 0])}, corner {int(out[-1, -1, 0])} (input all 255)"
attempt("full-frame crop", edges)

d = tempfile.mkdtemp()
la = os.path.join(d, "la.png"); Image.new("LA", (200, 100), (0, 255)).save(la)
def gray_alpha():
    s, v = fresh(white); assert v.load_signature(la)
    shape = s.signature_image.shape
    return f"loaded shape {shape}, overlay ok {v._overlay_signature(white).shape}"
attempt("grey+alpha signature PNG", gray_alpha)

i16 = os.path.join(d, "i16.png"); cv2.imwrite(i16, np.full((100, 200, 4), [0, 0, 0, 65535], np.uint16))
def sixteen():
    s, v = fresh(white); assert v.load_signature(i16); s.signature_blend_mode = "normal"
    out = v._overlay_signature(white); y, x = int(600 * 0.85), int(800 * 0.7)
    return f"loaded dtype {s.signature_image.dtype}, black signature becomes value {int(out[y, x, 0])}"
attempt("16-bit signature PNG", sixteen)

rgba = os.path.join(d, "clear.png"); Image.new("RGBA", (64, 64), (0, 0, 0, 0)).save(rgba)
def transparent():
    s = DocScanState(); v = DocScanService(s); assert v.load_image(rgba)
    return f"fully transparent input loads as value {int(s.image[32, 32, 0])}"
attempt("transparent input", transparent)

s, v = fresh(white); s.corners = [(0.9, 0.1), (0.1, 0.1), (0.9, 0.9), (0.1, 0.9)]
attempt("crossed corners", lambda: f"no error, returns {v.get_warped().shape[1]}x{v.get_warped().shape[0]}")
s, v = fresh(white); s.corners = [(0.5, 0.5), (0.5, 0.5), (0.5, 0.5), (0.5, 0.5)]
attempt("degenerate corners", lambda: f"returns the whole image {v.get_warped().shape[1]}x{v.get_warped().shape[0]}")

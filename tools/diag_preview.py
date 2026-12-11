"""Draw the diagnostic screen with the app's own numbers, so its layout can be
looked at without a phone. The typeface is a stand-in; the sizes, margins,
wrapping and line spacing are the ones app.rs uses.
"""
import re, sys
from PIL import Image, ImageDraw, ImageFont

ROOT = '.'
src = open('src/ui_font.rs').read()
adv = {m.group(2): float(m.group(1)) for m in re.finditer(r"advance: ([\d.]+) \}, // '(.)'", src)}
CAP = float(re.search(r"const CAP: f32 = ([\d.]+)", src).group(1))
EM = float(re.search(r"const EM: f32 = ([\d.]+)", src).group(1))
VERSION = re.search(r'^version = "(.*?)"', open('Cargo.toml').read(), re.M).group(1)
FONT = '/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf'

def width(t, px):
    k = (px * 5.5) / (CAP * EM)
    return sum(adv.get(c, adv['?']) * k for c in t.upper())

def wrap(text, px, room):
    out, cur = [], ''
    for word in text.split(' '):
        trial = word if not cur else cur + ' ' + word
        if width(trial, px) > room and cur:
            out.append(cur); cur = word
        else:
            cur = trial
    if cur:
        out.append(cur)
    return out

def frame(W, H, lines, out):
    im = Image.new('RGB', (W, H), (14, 17, 22))          # APP_BG
    d = ImageDraw.Draw(im)
    header = "SCENE STUDIO %s GLES3" % VERSION
    hpx = min(max(max(H * 0.075, 72.0) * 0.055, 3.0), 7.0)
    while hpx > 3.0 and width(header, hpx) > W * 0.88:
        hpx -= 0.25
    px = min(max(H / 170.0, 2.2), 4.2)
    room = W - px * 8.0
    wrapped = []
    for l in lines:
        wrapped.extend(wrap(l, px, room))
    f_head = ImageFont.truetype(FONT, max(6, int(round(hpx * 7.7))))
    f_body = ImageFont.truetype(FONT, max(6, int(round(px * 7.7))))
    d.text((W * 0.06, hpx * 2.2 + 5.5 * hpx), header, font=f_head, anchor='ls',
           fill=(242, 245, 255))
    y = hpx * 11.0
    for l in wrapped:
        d.text((px * 4.0, y + 5.5 * px), l, font=f_body, anchor='ls', fill=(224, 235, 255))
        y += px * 9.0
    im.save(out)
    print(out, W, H, 'px %.2f hpx %.2f lines %d last y %.0f of %d' % (px, hpx, len(wrapped), y, H))

LINES = [
    "DEVICE Samsung SM-A725F ANDROID 12 SDK 31",
    "GL_RENDERER Adreno (TM) 618",
    "GL_VERSION OpenGL ES 3.2 V@0530.0 (GIT@ff5f4b6, I2d4f2b6f4b)",
    "GLSL OpenGL ES GLSL ES 3.20",
    "EGL r8 g8 b8 a8 depth 24 stencil 0 samples 0 type 0x40",
    "SURFACE 1080x2400",
    "FRAME 1234  GL ERROR 0",
    "PATH GLES3",
]
if __name__ == '__main__':
    frame(1080, 1920, LINES, '/downloads/diag-app-1080x1920.png')
    frame(720, 1280, LINES, '/downloads/diag-app-720x1280.png')

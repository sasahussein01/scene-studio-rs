"""Draw the credits card the app draws, over a frame, so its layout can be
looked at. The glyphs come from a stand-in font: this checks the card's size,
position and line breaks, not the app's own typeface.
"""
import re, sys
from PIL import Image, ImageDraw, ImageFont

s = open('src/ui_font.rs').read()
adv = {m.group(2): float(m.group(1)) for m in re.finditer(r"advance: ([\d.]+) \}, // '(.)'", s)}
CAP = float(re.search(r"const CAP: f32 = ([\d.]+)", s).group(1))
EM = float(re.search(r"const EM: f32 = ([\d.]+)", s).group(1))
def width(t, px):
    k = (px * 5.5) / (CAP * EM)
    return sum(adv.get(c, adv['?']) * k for c in t)

LINES = ["MODELS FROM THE KHRONOS", "GLTF SAMPLE ASSETS.",
         "DUCK: SCEA, CC BY 4.0.", "MILK TRUCK: CESIUM, CC BY 4.0."]

base = sys.argv[1] if len(sys.argv) > 1 and sys.argv[1] != '-' else None
W = int(sys.argv[2]); H = int(sys.argv[3]); out = sys.argv[4]
im = Image.open(base).convert('RGB').resize((W, H)) if base else Image.new('RGB', (W, H), (41, 43, 48))

n = len(LINES)
px = min(max(H / 130.0, 2.4), 5.5)
while px > 5.0 and any(width(l, px) > W * 0.92 for l in LINES):
    px -= 0.25
line_h = 6.6 * px
band = max(line_h * n + px * 2.0, H * 0.11)
print('px %.2f line_h %.1f band %.1f of %d' % (px, line_h, band, H))

ov = Image.new('RGBA', (W, H), (0, 0, 0, 0))
d = ImageDraw.Draw(ov)
d.rectangle([int(-W * 0.05), int(H - band), int(W * 1.05), int(H - band + band * 1.2)],
            fill=(2, 3, 5, 209))
size = max(6, int(round(px * 7.7)))
f = ImageFont.truetype('/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf', size)
y = H - band + (band - line_h * n) * 0.5
for l in LINES:
    wpx = width(l, px)
    # the app places the top of the glyph box at y, so anchor on the baseline
    d.text(((W - wpx) * 0.5, y + 5.5 * px), l, font=f, anchor='ls',
           fill=(230, 237, 252, 245))
    y += line_h
Image.alpha_composite(im.convert('RGBA'), ov).convert('RGB').save(out)
print('wrote', out)

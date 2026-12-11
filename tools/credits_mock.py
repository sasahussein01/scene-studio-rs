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

LINES = ["MODELS FROM THE KHRONOS GLTF SAMPLE ASSETS.",
         "DUCK: SCEA, CC BY 4.0. MILK TRUCK: CESIUM, CC BY 4.0."]

base = sys.argv[1] if len(sys.argv) > 1 and sys.argv[1] != '-' else None
W = int(sys.argv[2]); H = int(sys.argv[3]); out = sys.argv[4]
im = Image.open(base).convert('RGB').resize((W, H)) if base else Image.new('RGB', (W, H), (41, 43, 48))

n = len(LINES)
px = min(max(H / 200.0, 1.9), 3.4)
line_h = 6.2 * px
pad = px * 2.6
widest = max(width(l, px) for l in LINES)
x0 = px * 3.2
y0 = H - pad * 2.0 - line_h * n
print('px %.2f widest %.0f of %d wide, block %.0f tall' % (px, widest, W, line_h * n + pad * 2))
ov = Image.new('RGBA', (W, H), (0, 0, 0, 0))
d = ImageDraw.Draw(ov)
d.rounded_rectangle([x0 - pad, y0 - pad, x0 - pad + widest + pad * 2,
                     y0 - pad + line_h * n + pad * 2], radius=int(pad),
                    fill=(5, 8, 13, 107))
size = max(5, int(round(px * 7.7)))
f = ImageFont.truetype('/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf', size)
y = y0
for l in LINES:
    d.text((x0, y + 5.5 * px), l, font=f, anchor='ls', fill=(199, 209, 230, 153))
    y += line_h
Image.alpha_composite(im.convert('RGBA'), ov).convert('RGB').save(out)
print('wrote', out)

#!/usr/bin/env python3
"""Helpers for the emulator job: find the button to tap, and read a screenshot.

Two commands:
    tap ui.xml      prints "X Y" for the centre of the New Project button
    pixel shot.png  prints the centre pixel and the colours along the middle row

No third-party libraries: the PNG is decoded here, so the CI runner needs
nothing installed.
"""
import re
import sys
import zlib


def read_png(path):
    data = open(path, 'rb').read()
    if data[:8] != b'\x89PNG\r\n\x1a\n':
        raise SystemExit('not a PNG: ' + path)
    pos, idat = 8, b''
    w = h = ct = None
    while pos < len(data):
        ln = int.from_bytes(data[pos:pos + 4], 'big')
        typ = data[pos + 4:pos + 8]
        chunk = data[pos + 8:pos + 8 + ln]
        pos += 12 + ln
        if typ == b'IHDR':
            w = int.from_bytes(chunk[0:4], 'big')
            h = int.from_bytes(chunk[4:8], 'big')
            depth = chunk[8]
            ct = chunk[9]
            interlace = chunk[12]
            if depth != 8 or interlace != 0:
                raise SystemExit(f'unsupported PNG: depth {depth}, interlace {interlace}')
        elif typ == b'IDAT':
            idat += chunk
        elif typ == b'IEND':
            break
    raw = zlib.decompress(idat)
    bpp = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}[ct]
    stride = w * bpp
    out = bytearray(h * stride)
    prev = bytearray(stride)
    p = 0
    for y in range(h):
        f = raw[p]
        p += 1
        line = bytearray(raw[p:p + stride])
        p += stride
        if f == 1:
            for i in range(bpp, stride):
                line[i] = (line[i] + line[i - bpp]) & 255
        elif f == 2:
            for i in range(stride):
                line[i] = (line[i] + prev[i]) & 255
        elif f == 3:
            for i in range(stride):
                a = line[i - bpp] if i >= bpp else 0
                line[i] = (line[i] + ((a + prev[i]) >> 1)) & 255
        elif f == 4:
            for i in range(stride):
                a = line[i - bpp] if i >= bpp else 0
                b = prev[i]
                c = prev[i - bpp] if i >= bpp else 0
                pp = a + b - c
                pa, pb, pc = abs(pp - a), abs(pp - b), abs(pp - c)
                pr = a if (pa <= pb and pa <= pc) else (b if pb <= pc else c)
                line[i] = (line[i] + pr) & 255
        out[y * stride:(y + 1) * stride] = line
        prev = line
    return w, h, bpp, bytes(out)


def pixel(img, x, y):
    w, h, bpp, data = img
    x = max(0, min(w - 1, x))
    y = max(0, min(h - 1, y))
    i = (y * w + x) * bpp
    return tuple(data[i:i + bpp])


def tap(xml_path):
    text = open(xml_path, encoding='utf-8', errors='replace').read()
    best = None
    for m in re.finditer(r'<node[^>]*>', text):
        node = m.group(0)
        if 'New Project' not in node and 'NEW PROJECT' not in node.upper():
            continue
        b = re.search(r'bounds="\[(\d+),(\d+)\]\[(\d+),(\d+)\]"', node)
        if not b:
            continue
        x1, y1, x2, y2 = (int(v) for v in b.groups())
        if x2 - x1 < 40 or y2 - y1 < 40:
            continue
        best = ((x1 + x2) // 2, (y1 + y2) // 2, x2 - x1, y2 - y1)
        break
    if best is None:
        # The button fills the lower part of the home screen; this is its
        # centre when the dump has no text to find.
        print('540 1600')
        return
    print(f'{best[0]} {best[1]}')


def main():
    if len(sys.argv) < 3:
        raise SystemExit(__doc__)
    what, path = sys.argv[1], sys.argv[2]
    if what == 'tap':
        tap(path)
        return
    img = read_png(path)
    w, h, bpp, _ = img
    cx, cy = w // 2, h // 2
    centre = pixel(img, cx, cy)
    print(f'screenshot {w}x{h}, {bpp} bytes a pixel')
    print(f'centre pixel at {cx},{cy} = {centre}')
    row = {}
    for x in range(0, w, max(1, w // 40)):
        row[x] = pixel(img, x, cy)
    print('middle row:', row)
    green = centre[0] < 40 and centre[1] > 200 and centre[2] < 40
    print('VERDICT: ' + ('GREEN, the raw triangle reached the screen' if green else 'NOT GREEN'))


if __name__ == '__main__':
    main()

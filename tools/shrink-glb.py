"""Rebuild a .glb with its images scaled down, so a shipped model fits the
budget without touching its geometry. The licence permits it (CC0), and the
output records what was done.

Usage: shrink-glb.py IN.glb OUT.glb MAX_PIXELS
"""
import io, json, struct, sys
from PIL import Image

src, dst, max_px = sys.argv[1], sys.argv[2], int(sys.argv[3])
data = open(src, 'rb').read()
assert data[:4] == b'glTF'
jlen = struct.unpack('<I', data[12:16])[0]
gltf = json.loads(data[20:20 + jlen])
at = 20 + jlen
blen = struct.unpack('<I', data[at:at + 4])[0]
bin_chunk = data[at + 8:at + 8 + blen]

images = gltf.get('images', [])
views = gltf['bufferViews']
img_view = {}
for im in images:
    if 'bufferView' in im:
        img_view[im['bufferView']] = im

out_parts, out_views = [], []
cursor = 0
def push(b, target=None):
    global cursor
    while len(b) % 4:
        b += b'\0'
    v = {'buffer': 0, 'byteOffset': cursor, 'byteLength': len(b)}
    if target:
        v['target'] = target
    out_parts.append(b)
    out_views.append(v)
    cursor += len(b)
    return len(out_views) - 1

saved = 0
for i, v in enumerate(views):
    off = v.get('byteOffset', 0)
    chunk = bin_chunk[off:off + v['byteLength']]
    im_meta = img_view.get(i)
    if im_meta is not None:
        im = Image.open(io.BytesIO(chunk))
        w, h = im.size
        scale = min(1.0, max_px / max(w, h))
        if scale < 1.0:
            im = im.resize((max(1, int(w * scale)), max(1, int(h * scale))), Image.LANCZOS)
        buf = io.BytesIO()
        im.save(buf, format='PNG', optimize=True)
        newb = buf.getvalue()
        saved += len(chunk) - len(newb)
        chunk = newb
        im_meta['mimeType'] = 'image/png'
    new_i = push(chunk, v.get('target'))
    for acc in gltf.get('accessors', []):
        if acc.get('bufferView') == i:
            acc['bufferView'] = new_i
    if im_meta is not None:
        im_meta['bufferView'] = new_i

gltf['bufferViews'] = out_views
gltf['buffers'] = [{'byteLength': sum(len(p) for p in out_parts)}]
gltf.setdefault('asset', {})['extras'] = {
    'shippedBy': 'scene studio demo scene',
    'imagesScaledTo': max_px,
}
blob = b''.join(out_parts)
js = json.dumps(gltf, separators=(',', ':')).encode()
while len(js) % 4:
    js += b' '
out = b'glTF' + struct.pack('<II', 2, 12 + 8 + len(js) + 8 + len(blob))
out += struct.pack('<I', len(js)) + b'JSON' + js
out += struct.pack('<I', len(blob)) + b'BIN\0' + blob
open(dst, 'wb').write(out)
print('%s -> %s: %d -> %d bytes (images saved %d), capped at %d px'
      % (src, dst, len(data), len(out), saved, max_px))

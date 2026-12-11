"""A small CC0 test model for alpha: a two-sided plane with a perforated base
colour image, alphaMode MASK and a cutoff of 0.5, so a cutout can be framed.
"""
import io, json, struct, sys
import numpy as np
from PIL import Image

pos = [-1, -1, 0, 1, -1, 0, 1, 1, 0, -1, 1, 0]
nrm = [0, 0, 1] * 4
uv = [0, 0, 1, 0, 1, 1, 0, 1]
idx = [0, 1, 2, 0, 2, 3]

W = 512
img = np.zeros((W, W, 4), np.uint8)
yy, xx = np.mgrid[0:W, 0:W]
r = np.sqrt((xx - W / 2) ** 2 + (yy - W / 2) ** 2)
holes = ((xx % 64 - 32) ** 2 + (yy % 64 - 32) ** 2) < 18 ** 2
img[..., 0] = 210
img[..., 1] = 120
img[..., 2] = 90
img[..., 3] = 255
img[holes] = (0, 0, 0, 0)
img[r > W * 0.46] = (0, 0, 0, 0)

b = io.BytesIO()
Image.fromarray(img, 'RGBA').save(b, format='PNG')
png = b.getvalue()

parts, views, accessors = [], [], []
def add_view(data, target=None):
    off = sum(len(p) for p in parts)
    parts.append(data)
    v = {'buffer': 0, 'byteOffset': off, 'byteLength': len(data)}
    if target:
        v['target'] = target
    views.append(v)
    return len(views) - 1

def add_acc(arr, ct, kind, minmax=None):
    a = {'bufferView': add_view(arr.tobytes(), 34962), 'componentType': ct,
         'count': len(arr), 'type': kind}
    if minmax:
        a.update(minmax)
    accessors.append(a)
    return len(accessors) - 1

P = np.array(pos, np.float32).reshape(-1, 3)
a_pos = add_acc(P, 5126, 'VEC3', {'min': P.min(0).tolist(), 'max': P.max(0).tolist()})
a_nrm = add_acc(np.array(nrm, np.float32).reshape(-1, 3), 5126, 'VEC3')
a_uv = add_acc(np.array(uv, np.float32).reshape(-1, 2), 5126, 'VEC2')
a_idx = add_acc(np.array(idx, np.uint16), 5123, 'SCALAR')
i_base = add_view(png)

gltf = {
    'asset': {'version': '2.0', 'generator': 'scene-studio alpha test'},
    'scene': 0, 'scenes': [{'nodes': [0]}],
    'nodes': [{'mesh': 0}],
    'meshes': [{'primitives': [{
        'attributes': {'POSITION': a_pos, 'NORMAL': a_nrm, 'TEXCOORD_0': a_uv},
        'indices': a_idx, 'material': 0}]}],
    'materials': [{
        'name': 'Perforated plate',
        'pbrMetallicRoughness': {
            'baseColorTexture': {'index': 0},
            'metallicFactor': 0.0,
            'roughnessFactor': 0.45,
        },
        'alphaMode': 'MASK',
        'alphaCutoff': 0.5,
        'doubleSided': True,
    }],
    'textures': [{'source': 0, 'sampler': 0}],
    'samplers': [{'magFilter': 9729, 'minFilter': 9987, 'wrapS': 33071, 'wrapT': 33071}],
    'images': [{'bufferView': i_base, 'mimeType': 'image/png'}],
    'buffers': [{'byteLength': 0}],
    'accessors': accessors,
    'bufferViews': views,
}
blob = b''.join(parts)
blob += b'\0' * ((4 - len(blob) % 4) % 4)
gltf['buffers'][0]['byteLength'] = len(blob)
js = json.dumps(gltf, separators=(',', ':')).encode()
js += b' ' * ((4 - len(js) % 4) % 4)
out = b'glTF' + struct.pack('<II', 2, 12 + 8 + len(js) + 8 + len(blob))
out += struct.pack('<I', len(js)) + b'JSON' + js
out += struct.pack('<I', len(blob)) + b'BIN\0' + blob
open(sys.argv[1], 'wb').write(out)
print('wrote %s: %d bytes, base image %d bytes, alphaMode MASK, cutoff 0.5'
      % (sys.argv[1], len(out), len(png)))

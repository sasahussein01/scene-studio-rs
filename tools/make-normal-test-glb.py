"""Write a small CC0 test model: a sphere with a base-colour image and a
normal map, so the reader and the shader can be proved against a file that
actually carries one. Everything here is generated, so it is ours to license.

Usage: make-normal-test-glb.py OUT.glb
"""
import io, json, math, struct, sys
import numpy as np
from PIL import Image

N_LAT, N_LON = 64, 128
pos, nrm, uv, idx = [], [], [], []
for i in range(N_LAT + 1):
    th = math.pi * i / N_LAT
    for j in range(N_LON + 1):
        ph = 2.0 * math.pi * j / N_LON
        x, y, z = math.sin(th) * math.cos(ph), math.cos(th), math.sin(th) * math.sin(ph)
        pos += [x, y, z]
        nrm += [x, y, z]
        uv += [j / N_LON, 1.0 - i / N_LAT]
for i in range(N_LAT):
    for j in range(N_LON):
        a = i * (N_LON + 1) + j
        b = a + N_LON + 1
        idx += [a, b, a + 1, a + 1, b, b + 1]

# base colour: warm stone with a grid of darker tiles
W = 512
base = np.zeros((W, W, 3), np.uint8)
base[:, :] = (198, 186, 170)
for k in range(0, W, 64):
    base[k:k + 3, :] = (150, 140, 126)
    base[:, k:k + 3] = (150, 140, 126)
# normal map: rounded studs, tangent space, +Y up
yy, xx = np.mgrid[0:W, 0:W]
cell = 64
fx = (xx % cell) / cell * 2 - 1
fy = (yy % cell) / cell * 2 - 1
r2 = fx * fx + fy * fy
h = np.sqrt(np.clip(1.0 - r2, 0.0, 1.0))
nz = np.where(r2 < 1.0, h, 0.0)
nx = np.where(r2 < 1.0, -fx * 0.9, 0.0)
ny = np.where(r2 < 1.0, fy * 0.9, 0.0)
ln = np.sqrt(nx * nx + ny * ny + nz * nz)
ln[ln == 0] = 1
normal = np.stack([nx / ln, ny / ln, nz / ln], -1)
normal = ((normal * 0.5 + 0.5) * 255).astype(np.uint8)

# metallic-roughness map: the studs are polished metal, the stone between them
# is rough and dielectric. Green is roughness, blue is metalness, red unused.
mr = np.zeros((W, W, 3), np.uint8)
mr[:, :] = (0, 235, 0)
_stud = (r2 < 1.0)
mr[_stud] = (0, 30, 255)
mr[::64, :] = (0, 200, 0)
mr[:, ::64] = (0, 200, 0)

# Ambient occlusion: open stone reads white, the crevice around each stud is
# dark. Only the red channel is read.
ao = np.full((W, W, 3), 255, np.uint8)
_edge = np.clip((np.sqrt(r2) - 0.72) / 0.28, 0.0, 1.0)
_v = (255 * (0.25 + 0.75 * _edge)).astype(np.uint8)
ao[..., 0] = _v
ao[..., 1] = _v
ao[..., 2] = _v
_grid = ((xx % 64) < 4) | ((yy % 64) < 4)
ao[_grid] = (60, 60, 60)

# Emissive: a thin ring around every stud, so a glowing detail has to be added
# on top of the lighting rather than lit by it.
emis = np.zeros((W, W, 3), np.uint8)
_ring = (np.abs(np.sqrt(r2) - 1.0) < 0.06)
emis[_ring] = (255, 140, 40)

def png_bytes(arr):
    b = io.BytesIO()
    Image.fromarray(arr).save(b, format='PNG')
    return b.getvalue()

base_png, norm_png = png_bytes(base), png_bytes(normal)
mr_png = png_bytes(mr)
ao_png = png_bytes(ao)
emis_png = png_bytes(emis)

bin_parts, views, accessors = [], [], []
def add_view(data, target=None):
    while len(bin_parts) and sum(len(p) for p in bin_parts) % 4:
        bin_parts.append(b'\0')
    off = sum(len(p) for p in bin_parts)
    bin_parts.append(data)
    v = {'buffer': 0, 'byteOffset': off, 'byteLength': len(data)}
    if target:
        v['target'] = target
    views.append(v)
    return len(views) - 1

def add_accessor(arr, comp_type, kind, minmax=None):
    data = arr.tobytes()
    vi = add_view(data, 34962 if kind != 'ELEMENT_ARRAY_BUFFER' else 34963)
    a = {'bufferView': vi, 'componentType': comp_type, 'count': len(arr), 'type': kind}
    if minmax:
        a.update(minmax)
    accessors.append(a)
    return len(accessors) - 1

P = np.array(pos, np.float32).reshape(-1, 3)
a_pos = add_accessor(P, 5126, 'VEC3', {'min': P.min(0).tolist(), 'max': P.max(0).tolist()})
a_nrm = add_accessor(np.array(nrm, np.float32).reshape(-1, 3), 5126, 'VEC3')
a_uv = add_accessor(np.array(uv, np.float32).reshape(-1, 2), 5126, 'VEC2')
a_idx = add_accessor(np.array(idx, np.uint16), 5123, 'SCALAR')
i_base = add_view(base_png)
i_norm = add_view(norm_png)
i_mr = add_view(mr_png)
i_ao = add_view(ao_png)
i_emis = add_view(emis_png)

gltf = {
    'asset': {'version': '2.0', 'generator': 'scene-studio normal-map test'},
    'scene': 0, 'scenes': [{'nodes': [0]}],
    'nodes': [{'mesh': 0}],
    'meshes': [{'primitives': [{
        'attributes': {'POSITION': a_pos, 'NORMAL': a_nrm, 'TEXCOORD_0': a_uv},
        'indices': a_idx, 'material': 0}]}],
    'materials': [{
        'name': 'Studded stone',
        'pbrMetallicRoughness': {
            'baseColorTexture': {'index': 0},
            'metallicFactor': 1.0,
            'roughnessFactor': 1.0,
            # Per the specification this lives inside pbrMetallicRoughness.
            'metallicRoughnessTexture': {'index': 2},
        },
        'normalTexture': {'index': 1, 'scale': 1.0},
        'occlusionTexture': {'index': 3},
        'emissiveTexture': {'index': 4},
        'emissiveFactor': [1.0, 0.55, 0.16],
    }],
    'textures': [{'source': 0, 'sampler': 0}, {'source': 1, 'sampler': 0},
                 {'source': 2, 'sampler': 0}, {'source': 3, 'sampler': 0},
                 {'source': 4, 'sampler': 0}],
    'samplers': [{'magFilter': 9729, 'minFilter': 9987, 'wrapS': 10497, 'wrapT': 10497}],
    'images': [{'bufferView': i_base, 'mimeType': 'image/png'},
               {'bufferView': i_norm, 'mimeType': 'image/png'},
               {'bufferView': i_mr, 'mimeType': 'image/png'},
               {'bufferView': i_ao, 'mimeType': 'image/png'},
               {'bufferView': i_emis, 'mimeType': 'image/png'}],
    'buffers': [{'byteLength': 0}],
    'accessors': accessors,
    'bufferViews': views,
}
blob = b''.join(bin_parts)
blob += b'\0' * ((4 - len(blob) % 4) % 4)
gltf['buffers'][0]['byteLength'] = len(blob)
js = json.dumps(gltf, separators=(',', ':')).encode()
js += b' ' * ((4 - len(js) % 4) % 4)

out = b'glTF' + struct.pack('<II', 2, 12 + 8 + len(js) + 8 + len(blob))
out += struct.pack('<I', len(js)) + b'JSON' + js
out += struct.pack('<I', len(blob)) + b'BIN\0' + blob
open(sys.argv[1], 'wb').write(out)
print('wrote %s: %d bytes, %d verts, %d tris, base %d, normal %d, mr %d bytes'
      % (sys.argv[1], len(out), len(P), len(idx) // 3,
         len(base_png), len(norm_png), len(mr_png)))

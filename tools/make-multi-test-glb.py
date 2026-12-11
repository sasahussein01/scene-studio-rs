"""A CC0 test file with more than one mesh and more than one material: a metal
box, a red dielectric sphere, and a translucent pane, so a reader that only
took the first primitive is visibly wrong.
"""
import json, math, struct, sys
import numpy as np

def box():
    f = [([0, 0, 1], [1, 0, 0], [0, 1, 0]), ([0, 0, -1], [-1, 0, 0], [0, 1, 0]),
         ([1, 0, 0], [0, 0, -1], [0, 1, 0]), ([-1, 0, 0], [0, 0, 1], [0, 1, 0]),
         ([0, 1, 0], [1, 0, 0], [0, 0, -1]), ([0, -1, 0], [1, 0, 0], [0, 0, 1])]
    pos, nrm, uv, idx = [], [], [], []
    for n, u, v in f:
        b = len(pos) // 3
        for su, sv in [(-1, -1), (1, -1), (1, 1), (-1, 1)]:
            for k in range(3):
                pos.append(n[k] * 0.5 + u[k] * 0.5 * su + v[k] * 0.5 * sv)
            nrm += n
            uv += [(su + 1) / 2, (sv + 1) / 2]
        idx += [b, b + 1, b + 2, b, b + 2, b + 3]
    return pos, nrm, uv, idx

def sphere(lat=24, lon=48):
    pos, nrm, uv, idx = [], [], [], []
    for i in range(lat + 1):
        th = math.pi * i / lat
        for j in range(lon + 1):
            ph = 2 * math.pi * j / lon
            x, y, z = math.sin(th) * math.cos(ph), math.cos(th), math.sin(th) * math.sin(ph)
            pos += [x * 0.5, y * 0.5, z * 0.5]
            nrm += [x, y, z]
            uv += [j / lon, 1 - i / lat]
    for i in range(lat):
        for j in range(lon):
            a = i * (lon + 1) + j
            b = a + lon + 1
            idx += [a, b, a + 1, a + 1, b, b + 1]
    return pos, nrm, uv, idx

def quad():
    return ([-0.6, -0.6, 0, 0.6, -0.6, 0, 0.6, 0.6, 0, -0.6, 0.6, 0],
            [0, 0, 1] * 4, [0, 0, 1, 0, 1, 1, 0, 1], [0, 1, 2, 0, 2, 3])

# Every mesh is authored at the origin; the placement lives in the node tree,
# the way a real file does it. The fourth node is a child of the third, so it
# inherits that node's transform as well as its own.
parts = [box(), sphere(), quad()]

blob_parts, views, accessors = [], [], []
def add_view(data, target=None):
    off = sum(len(x) for x in blob_parts)
    blob_parts.append(data)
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

meshes, nodes = [], []
for k, (p, n, u, i) in enumerate(parts):
    P = np.array(p, np.float32).reshape(-1, 3)
    a = [add_acc(P, 5126, 'VEC3', {'min': P.min(0).tolist(), 'max': P.max(0).tolist()}),
         add_acc(np.array(n, np.float32).reshape(-1, 3), 5126, 'VEC3'),
         add_acc(np.array(u, np.float32).reshape(-1, 2), 5126, 'VEC2'),
         add_acc(np.array(i, np.uint16), 5123, 'SCALAR')]
    meshes.append({'primitives': [{'attributes': {'POSITION': a[0], 'NORMAL': a[1],
                                                  'TEXCOORD_0': a[2]},
                                   'indices': a[3], 'material': k}]})

def quat_y(deg):
    a = math.radians(deg) / 2
    return [0.0, math.sin(a), 0.0, math.cos(a)]

nodes = [
    {'mesh': 0, 'translation': [-1.15, 0.0, 0.0], 'rotation': quat_y(22), 'scale': [0.9, 0.9, 0.9]},
    {'mesh': 1, 'translation': [0.0, 0.0, 0.0]},
    {'mesh': 2, 'translation': [1.25, 0.0, 0.35], 'rotation': quat_y(-28), 'children': [3]},
    {'mesh': 0, 'translation': [0.0, 1.25, 0.0], 'scale': [0.4, 0.4, 0.4]},
]

gltf = {
    'asset': {'version': '2.0', 'generator': 'scene-studio multi-material test'},
    'scene': 0, 'scenes': [{'nodes': [0, 1, 2]}],
    'nodes': nodes, 'meshes': meshes,
    'materials': [
        {'name': 'Brushed metal', 'pbrMetallicRoughness': {
            'baseColorFactor': [0.86, 0.87, 0.90, 1.0],
            'metallicFactor': 1.0, 'roughnessFactor': 0.18}},
        {'name': 'Red plastic', 'pbrMetallicRoughness': {
            'baseColorFactor': [0.62, 0.09, 0.09, 1.0],
            'metallicFactor': 0.0, 'roughnessFactor': 0.35}},
        {'name': 'Translucent pane', 'pbrMetallicRoughness': {
            'baseColorFactor': [0.30, 0.55, 0.75, 0.35],
            'metallicFactor': 0.0, 'roughnessFactor': 0.15},
         'alphaMode': 'BLEND', 'doubleSided': True},
    ],
    'buffers': [{'byteLength': 0}], 'accessors': accessors, 'bufferViews': views,
}
blob = b''.join(blob_parts)
blob += b'\0' * ((4 - len(blob) % 4) % 4)
gltf['buffers'][0]['byteLength'] = len(blob)
js = json.dumps(gltf, separators=(',', ':')).encode()
js += b' ' * ((4 - len(js) % 4) % 4)
out = b'glTF' + struct.pack('<II', 2, 12 + 8 + len(js) + 8 + len(blob))
out += struct.pack('<I', len(js)) + b'JSON' + js
out += struct.pack('<I', len(blob)) + b'BIN\0' + blob
open(sys.argv[1], 'wb').write(out)
print('wrote %s: %d bytes, 3 meshes, 3 materials (metal, dielectric, BLEND)'
      % (sys.argv[1], len(out)))

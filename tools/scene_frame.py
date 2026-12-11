"""Render the demo scene: every bundled model, placed where the app puts it,
through one camera, composited the way the app draws it.

Usage: scene_frame.py OUT.png [W H]
"""
import os, shutil, subprocess, sys
from pathlib import Path

import numpy as np
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
out = sys.argv[1]
W = int(sys.argv[2]) if len(sys.argv) > 2 else 1920
H = int(sys.argv[3]) if len(sys.argv) > 3 else 1080

# the placement the app uses, read out of src/demo.rs so the two agree
import re
demo = (ROOT / 'src/demo.rs').read_text()
models = []
for m in re.finditer(
    r'name: "([^"]+)",\s*bytes: include_bytes!\("([^"]+)"\),\s*'
    r'at: \[([-\d., ]+)\],\s*yaw: ([-\d.]+),\s*scale: ([-\d.]+),', demo, re.S):
    models.append({
        'name': m.group(1),
        'file': m.group(2).replace('../', ''),
        'at': [float(x) for x in m.group(3).split(',')],
        'yaw': float(m.group(4)),
        'scale': float(m.group(5)),
    })
print('scene:', [(m['name'], m['at'], m['yaw'], m['scale']) for m in models])

lo = np.array([np.inf] * 3)
hi = np.array([-np.inf] * 3)
for m in models:
    d = Path('/tmp/scene') / m['name']
    if d.exists():
        shutil.rmtree(d)
    d.mkdir(parents=True)
    info = subprocess.run([sys.executable, str(ROOT / 'tools/glb-desktop.py'),
                           str(ROOT / m['file'])], capture_output=True, text=True)
    if info.returncode != 0:
        raise SystemExit(info.stdout + info.stderr)
    m['parts'] = int([l for l in info.stdout.splitlines() if l.startswith('parts ')][0].split()[1])
    for f in Path('/tmp').glob('glb_p*'):
        shutil.copy(f, d / f.name)
    c, s = np.cos(m['yaw']), np.sin(m['yaw'])
    rot = np.array([[c, 0, s], [0, 1, 0], [-s, 0, c]])
    for k in range(m['parts']):
        v = np.fromfile(d / ('glb_p%d_verts.bin' % k), np.float32).reshape(-1, 11)
        p = (v[:, :3] @ rot.T) * m['scale'] + np.array(m['at'])
        lo = np.minimum(lo, p.min(0))
        hi = np.maximum(hi, p.max(0))
    print('  %s: %d parts' % (m['name'], m['parts']))

centre = (lo + hi) * 0.5
radius = float(np.linalg.norm(hi - lo) * 0.5)
print('scene bounds', np.round(lo, 2), np.round(hi, 2), 'radius', round(radius, 2))

final = np.tile(np.array([41, 43, 48], np.float64), (H, W, 1))
depth = np.full((H, W), np.inf)
layers = []
for m in models:
    d = Path('/tmp/scene') / m['name']
    for k in range(m['parts']):
        env = dict(os.environ, PART=str(k), DUMP_DIR=str(d),
                   CAM_CENTRE='%f,%f,%f' % tuple(centre), CAM_RADIUS='%f' % radius,
                   PLACE_AT='%f,%f,%f' % tuple(m['at']),
                   PLACE_YAW='%f' % m['yaw'], PLACE_SCALE='%f' % m['scale'])
        r = subprocess.run([sys.executable, str(ROOT / 'tools/shader_raster.py'),
                            '--part', str(d / ('render_%d.png' % k)), str(W), str(H)],
                           env=env, capture_output=True, text=True)
        if r.returncode != 0:
            raise SystemExit(r.stdout[-800:] + r.stderr[-800:])
        rgba = np.load(d / ('part_%d_rgba.npy' % k)).astype(np.float64)
        dep = np.load(d / ('part_%d_depth.npy' % k))
        alp = np.load(d / ('part_%d_alpha.npy' % k))
        mat = [float(x) for x in (d / ('glb_p%d_mat.txt' % k)).read_text().split()]
        layers.append((mat[7], dep, rgba, alp))

for blend in (False, True):
    for (mode, dep, rgba, alp) in layers:
        if (mode != 0) != blend:
            continue
        if not blend:
            m2 = dep < depth
            final[m2] = rgba[m2]
            depth[m2] = dep[m2]
        else:
            a = np.where(dep < depth + 1e-6, alp, 0.0)[..., None]
            final = final * (1 - a) + rgba * a

Image.fromarray(final.astype(np.uint8)).save(out)
print('wrote', out, W, H, 'layers', len(layers))

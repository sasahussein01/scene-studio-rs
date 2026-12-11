"""Composite every primitive of a file into one frame, each with its own
material: opaque pieces first, blended pieces over them back to front.
"""
import os, subprocess, sys
from pathlib import Path

import numpy as np
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
model, out = sys.argv[1], sys.argv[2]
W = int(sys.argv[3]) if len(sys.argv) > 3 else 1920
H = int(sys.argv[4]) if len(sys.argv) > 4 else 1080

info = subprocess.run([sys.executable, str(ROOT / 'tools/glb-desktop.py'), model],
                      capture_output=True, text=True)
print(info.stdout.strip())
if info.returncode != 0:
    raise SystemExit(info.stdout + info.stderr)
n = int([l for l in info.stdout.splitlines() if l.startswith('parts ')][0].split()[1])

# One camera for the whole file, from the union of every part's bounds.
lo = np.array([np.inf] * 3)
hi = np.array([-np.inf] * 3)
for k in range(n):
    v = np.fromfile('/tmp/glb_p%d_verts.bin' % k, np.float32).reshape(-1, 11)
    lo = np.minimum(lo, v[:, :3].min(0))
    hi = np.maximum(hi, v[:, :3].max(0))
centre = (lo + hi) * 0.5
radius = float(np.linalg.norm(hi - lo) * 0.5)

mats = []
for k in range(n):
    env = dict(os.environ, PART=str(k),
               CAM_CENTRE='%f,%f,%f' % (centre[0], centre[1], centre[2]),
               CAM_RADIUS='%f' % radius)
    r = subprocess.run([sys.executable, str(ROOT / 'tools/shader_raster.py'),
                        '--part', '/tmp/part_%d.png' % k, str(W), str(H)],
                       env=env, capture_output=True, text=True)
    print((r.stdout.strip().splitlines() or [''])[-1] or r.stderr[-300:])
    mats.append([float(x) for x in open('/tmp/glb_p%d_mat.txt' % k).read().split()])

bg = np.array([41, 43, 48], np.float64)
final = np.tile(bg, (H, W, 1))
depth = np.full((H, W), np.inf)
rgba = [np.load('/tmp/part_%d_rgba.npy' % k).astype(np.float64) for k in range(n)]
dep = [np.load('/tmp/part_%d_depth.npy' % k) for k in range(n)]
alp = [np.load('/tmp/part_%d_alpha.npy' % k) for k in range(n)]

opaque = [k for k in range(n) if mats[k][7] == 0]
blend = sorted([k for k in range(n) if mats[k][7] != 0],
               key=lambda k: -np.min(np.where(np.isfinite(dep[k]), dep[k], np.inf)))

for k in sorted(opaque, key=lambda k: np.min(np.where(np.isfinite(dep[k]), dep[k], np.inf))):
    m = dep[k] < depth
    final[m] = rgba[k][m]
    depth[m] = dep[k][m]
for k in blend:
    a = np.where(dep[k] < depth + 1e-6, alp[k], 0.0)[..., None]
    final = final * (1 - a) + rgba[k] * a

Image.fromarray(final.astype(np.uint8)).save(out)
print('wrote %s: %d parts, %d opaque, %d blended' % (out, n, len(opaque), len(blend)))

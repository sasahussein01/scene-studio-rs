"""Render the demo scene the way the app draws it: the app's own camera pose,
the floor and its grid, then every bundled model placed where src/demo.rs puts
it, through one camera.

Usage: scene_frame.py OUT.png W H
"""
import os, re, shutil, subprocess, sys
from pathlib import Path

import numpy as np
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
out = sys.argv[1]
W = int(sys.argv[2]) if len(sys.argv) > 2 else 1920
H = int(sys.argv[3]) if len(sys.argv) > 3 else 1080

# --- the app's camera, from src/gfx.rs Camera::new plus the demo pose ------
src = (ROOT / 'src/gfx.rs').read_text()
cam = re.search(r'pub fn new\(\) -> Camera \{\s*Camera \{\s*yaw: ([\d.]+),\s*pitch: ([\d.]+),'
                r'\s*distance: ([\d.]+),\s*target: Vec3::new\(([\d.\-]+), ([\d.\-]+), ([\d.\-]+)\)',
                src)
yaw, pitch, dist = float(cam.group(1)), float(cam.group(2)), float(cam.group(3))
target = np.array([float(cam.group(4)), float(cam.group(5)), float(cam.group(6))])
# a demo scene sets its own pose when it opens
d = (ROOT / 'src/demo.rs').read_text()
m = re.search(r'pub const CAMERA: \[f32; 4\] = \[([\d.\-]+), ([\d.\-]+), ([\d.\-]+), ([\d.\-]+)\];', d)
if m:
    pitch, dist = float(m.group(1)), float(m.group(2))
    target = np.array([0.0, float(m.group(3)), 0.0])
    print('demo camera: pitch %.2f distance %.2f target y %.2f' % (pitch, dist, target[1]))
if os.environ.get('CAM_OVERRIDE'):
    _y, _p, _d, _ty = [float(x) for x in os.environ['CAM_OVERRIDE'].split(',')]
    yaw, pitch, dist = _y, _p, _d
    target = np.array([0.0, _ty, 0.0])
    print('camera override: yaw %.2f pitch %.2f distance %.2f target y %.2f' % (yaw, pitch, dist, _ty))
FOV = 50.0 * np.pi / 180.0

# --- where the models stand, read from src/demo.rs ------------------------
models = []
for mm in re.finditer(r'name: "([^"]+)",\s*bytes: include_bytes!\("([^"]+)"\),\s*'
                      r'at: \[([-\d., ]+)\],\s*yaw: ([-\d.]+),\s*scale: ([-\d.]+),', d, re.S):
    models.append({'name': mm.group(1), 'file': mm.group(2).replace('../', ''),
                   'at': [float(x) for x in mm.group(3).split(',')],
                   'yaw': float(mm.group(4)), 'scale': float(mm.group(5))})
print('scene:', [(x['name'], x['at'], x['yaw'], x['scale']) for x in models])

# --- dump each model's parts ---------------------------------------------
for mm in models:
    dirp = Path('/tmp/scene') / mm['name']
    if dirp.exists():
        shutil.rmtree(dirp)
    dirp.mkdir(parents=True)
    info = subprocess.run([sys.executable, str(ROOT / 'tools/glb-desktop.py'), str(ROOT / mm['file'])],
                          capture_output=True, text=True)
    if info.returncode != 0:
        raise SystemExit(info.stdout[-600:] + info.stderr[-600:])
    mm['parts'] = int([l for l in info.stdout.splitlines() if l.startswith('parts ')][0].split()[1])
    for f in Path('/tmp').glob('glb_p*'):
        shutil.copy(f, dirp / f.name)
    print('  %s: %d parts' % (mm['name'], mm['parts']))

# --- camera rays ----------------------------------------------------------
eye = target + np.array([dist * np.cos(pitch) * np.sin(yaw),
                         dist * np.sin(pitch),
                         dist * np.cos(pitch) * np.cos(yaw)])
fwd = (target - eye) / np.linalg.norm(target - eye)
right = np.cross(fwd, [0.0, 1.0, 0.0]); right /= np.linalg.norm(right)
up = np.cross(right, fwd)
aspect = W / H
t = np.tan(FOV / 2)
xs = (np.arange(W) + 0.5) / W * 2 - 1
ys = 1 - (np.arange(H) + 0.5) / H * 2
X, Y = np.meshgrid(xs * t * aspect, ys * t)
dirs = fwd + X[..., None] * right + Y[..., None] * up
dirs /= np.linalg.norm(dirs, axis=2, keepdims=True)

BG = np.array([0.055, 0.065, 0.085])

def srgb(x):
    x = np.clip(x, 0.0, 1.0)
    return np.where(x <= 0.0031308, x * 12.92, 1.055 * np.power(x, 1 / 2.4) - 0.055)

# --- the floor: a grid plane at y = 0, drawn the way the scene shader does -
floor_y = 0.0
dy = dirs[..., 1]
with np.errstate(divide='ignore', invalid='ignore'):
    tt = (floor_y - eye[1]) / dy
tt = np.where((dy < -1e-6) & (tt > 0), tt, np.inf)
hit = eye[None, None, :] + dirs * np.where(np.isfinite(tt), tt, 0)[..., None]
p = hit.reshape(-1, 3)
d_flat = np.where(np.isfinite(tt), tt, 0.0).reshape(-1)
c_grid = np.abs((p[:, [0, 2]] * 0.5) % 1.0 - 0.5)
dist_xz = np.hypot(p[:, 0] - eye[0], p[:, 2] - eye[2])
gfade = 1.0 - np.clip((dist_xz - 12.0) / (62.0 - 12.0), 0, 1) ** 2 * (3 - 2 * np.clip((dist_xz - 12.0) / (62.0 - 12.0), 0, 1))
gx = np.abs((p[:, 0] % 1.0) - 0.5)
gz = np.abs((p[:, 2] % 1.0) - 0.5)
minor = np.clip(1.0 - np.minimum(gx, gz) / 0.035, 0, 1)
g5x = np.abs(((p[:, 0] / 5.0) % 1.0) - 0.5)
g5z = np.abs(((p[:, 2] / 5.0) % 1.0) - 0.5)
major = np.clip(1.0 - np.minimum(g5x, g5z) / 0.020, 0, 1)
base_floor = np.array([0.024, 0.027, 0.034])
floor_col = np.tile(base_floor, (len(p), 1))
floor_col = floor_col * (1 - (minor * 0.22 * gfade)[:, None]) + \
    np.array([0.068, 0.075, 0.090])[None, :] * (minor * 0.22 * gfade)[:, None]
floor_col = floor_col * (1 - (major * 0.46 * gfade)[:, None]) + \
    np.array([0.125, 0.138, 0.166])[None, :] * (major * 0.46 * gfade)[:, None]
# contact shadow under each object, as the app does from the prims' radii
contact = np.zeros(len(p))
for mm in models:
    c = np.array(mm['at'])
    rr = 0.9 * mm['scale'] * 3.0
    dd = np.hypot(p[:, 0] - c[0], p[:, 2] - c[2])
    contact = np.maximum(contact, 1.0 - np.clip((dd - rr * 0.26) / (rr * 1.02 - rr * 0.26), 0, 1))
floor_col *= (1.0 - 0.86 * (contact ** 2))[:, None]
gfog = np.clip((dist_xz - 22.0) / (95.0 - 22.0), 0, 1)
fog = 1.0 - gfog
floor_col = BG[None, :] * (1 - fog)[:, None] + floor_col * fog[:, None]
d_floor = np.where(np.isfinite(tt), tt, np.inf).reshape(-1)
fog = np.clip(1.0 - d_floor / 70.0, 0.0, 1.0)[:, None]
floor_col = BG[None, :] * (1 - fog) + floor_col * fog
floor_rgb = srgb(floor_col).reshape(H, W, 3)
floor_dep = d_floor.reshape(H, W)

final = (floor_rgb * 255).round()
depth = floor_dep.copy()
# where the floor is not hit, the background shows
miss = ~np.isfinite(depth)
final[miss] = (srgb(BG) * 255).round()
depth[miss] = np.inf

layers = []
for mm in models:
    dirp = Path('/tmp/scene') / mm['name']
    for k in range(mm['parts']):
        env = dict(os.environ, PART=str(k), DUMP_DIR=str(dirp),
                   CAM_CENTRE='%f,%f,%f' % tuple(target), CAM_RADIUS='%f' % dist,
                   CAM_EYE='%f,%f,%f' % tuple(eye), CAM_TARGET='%f,%f,%f' % tuple(target),
                   CAM_FOV='50',
                   PLACE_AT='%f,%f,%f' % tuple(mm['at']),
                   PLACE_YAW='%f' % mm['yaw'], PLACE_SCALE='%f' % mm['scale'])
        r = subprocess.run([sys.executable, str(ROOT / 'tools/shader_raster.py'),
                            '--part', str(dirp / ('render_%d.png' % k)), str(W), str(H)],
                           env=env, capture_output=True, text=True)
        if r.returncode != 0:
            raise SystemExit(r.stdout[-600:] + r.stderr[-600:])
        rgba = np.load(dirp / ('part_%d_rgba.npy' % k)).astype(np.float64)
        dep = np.load(dirp / ('part_%d_depth.npy' % k))
        alp = np.load(dirp / ('part_%d_alpha.npy' % k))
        mat = [float(x) for x in (dirp / ('glb_p%d_mat.txt' % k)).read_text().split()]
        layers.append((mm['name'], k, mat[7], dep, rgba, alp))

for blend in (False, True):
    for (name, k, mode, dep, rgba, alp) in layers:
        if (mode != 0) != blend:
            continue
        if not blend:
            msk = dep < depth
            final[msk] = rgba[msk]
            depth[msk] = dep[msk]
        else:
            a = np.where(dep < depth + 1e-6, alp, 0.0)[..., None]
            final = final * (1 - a) + rgba * a

Image.fromarray(final.astype(np.uint8)).save(out)
print('wrote', out, W, H, 'layers', len(layers), 'eye', np.round(eye, 2))

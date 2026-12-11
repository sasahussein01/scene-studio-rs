"""Render a textured model by evaluating the app's own scene shader maths.

The GLSL in src/gfx.rs is the source of truth. This reads the constants out of
it (and refuses to run if a pattern it needs is gone, so the two cannot drift),
then evaluates the same expressions on the CPU. It is not a GLSL compiler: the
expression order below mirrors main() in SCENE_FS line for line.

Usage: shader_raster.py MODEL.glb OUT.png [WIDTH HEIGHT]
"""
import math, re, subprocess, sys
from pathlib import Path

import numpy as np
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
import os as _os
PART = _os.environ.get('PART')   # set to render one primitive of a file
SRC = (ROOT / 'src/gfx.rs').read_text()
FS = re.search(r'const SCENE_FS: &str = r#"(.*?)"#;', SRC, re.S).group(1)


def need(pattern, what, cast=float, group=1):
    m = re.search(pattern, FS)
    if not m:
        raise SystemExit('shader changed: could not find %s' % what)
    return cast(m.group(group))


def vec(pattern, what):
    m = re.search(pattern, FS)
    if not m:
        raise SystemExit('shader changed: could not find %s' % what)
    return np.array([float(x) for x in m.group(1).split(',')], dtype=np.float64)


def mix(a, b, t):
    return a + (b - a) * t


def smoothstep(e0, e1, x):
    t = np.clip((x - e0) / (e1 - e0), 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def env_at(d):
    """The studio the surface stands in, as a function of direction: sky above,
    floor bounce below, and the key light's disc where the reflection points at
    it. This is what a metal has to reflect and what a rough surface has to
    blur; a flat fill cannot do either."""
    up = np.clip(d[:, 1] * 0.5 + 0.5, 0.0, 1.0)
    sky_h = mix(SKY_H_LO, SKY_H_HI, U_WARM)
    sky_z = mix(SKY_Z_LO, SKY_Z_HI, U_WARM)
    e = mix(sky_h, sky_z, smoothstep(0.46, 1.0, up)[:, None])
    e = mix(e, np.array([0.045, 0.045, 0.050]), smoothstep(0.46, 0.05, up)[:, None])
    disc = np.maximum(d @ SUN, 0.0) ** SUN_DISC_POW * SUN_DISC_SCALE
    e = e + mix(np.array([0.80, 0.88, 1.00]), np.array([1.00, 0.90, 0.72]), U_WARM) * disc[:, None]
    return e


def norm(v):
    n = np.linalg.norm(v, axis=-1, keepdims=True)
    return v / np.maximum(n, 1e-12)


# ---- constants, read out of the shader ------------------------------------
SUN = norm(vec(r'return normalize\(vec3\(([-\d\., ]+)\)\);', 'l_dir'))
FILL_DIR = norm(vec(r'vec3 fl = normalize\(vec3\(([-\d\., ]+)\)\);', 'fill direction'))
FILL_COL = vec(r'vec3 fill_col = vec3\(([-\d\., ]+)\) \*', 'fill colour') * need(
    r'vec3 fill_col = vec3\([-\d\., ]+\) \* ([\d\.]+);', 'fill scale')
KEY_LO = vec(r'vec3 key_col = mix\(vec3\(([-\d\., ]+)\),', 'key colour cool end')
KEY_HI = vec(r'vec3 key_col = mix\(vec3\([-\d\., ]+\), vec3\(([-\d\., ]+)\), u_warm\)', 'key colour warm end')
KEY_SCALE = need(r'u_warm\) \* ([\d\.]+);', 'key scale')
SKY_H_LO = vec(r'vec3 sky_h = mix\(vec3\(([-\d\., ]+)\),', 'sky horizon cool')
SKY_H_HI = vec(r'vec3 sky_h = mix\(vec3\([-\d\., ]+\), vec3\(([-\d\., ]+)\), u_warm\)', 'sky horizon warm')
SKY_Z_LO = vec(r'vec3 sky_z = mix\(vec3\(([-\d\., ]+)\),', 'sky zenith cool')
SKY_Z_HI = vec(r'vec3 sky_z = mix\(vec3\([-\d\., ]+\), vec3\(([-\d\., ]+)\), u_warm\)', 'sky zenith warm')
AMB_LO = vec(r'mix\(vec3\(([-\d\., ]+)\), vec3\([-\d\., ]+\), up\)', 'ambient low')
AMB_HI = vec(r'mix\(vec3\([-\d\., ]+\), vec3\(([-\d\., ]+)\), up\)', 'ambient high')
KICK_POS = vec(r'vec3 kp = vec3\(([-\d\., ]+)\);', 'kicker position')
KICK_COL = vec(r'col \+= albedo \* vec3\(([-\d\., ]+)\) \* kndl \* ([\d\.]+) / \(1\.0 \+ kd2 \* ([\d\.]+)\);',
               'kicker colour')
KICK_SCALE = need(r'col \+= albedo \* vec3\([-\d\., ]+\) \* kndl \* ([\d\.]+) / \(1\.0 \+ kd2 \* [\d\.]+\);', 'kicker scale')
KICK_FALL = need(r'col \+= albedo \* vec3\([-\d\., ]+\) \* kndl \* [\d\.]+ / \(1\.0 \+ kd2 \* ([\d\.]+)\);', 'kicker falloff')
RIM_COL = vec(r'col \+= vec3\(([-\d\., ]+)\) \* rim \* ([\d\.]+) \* \(0\.18 \+ 0\.82 \* rim_tint\);', 'rim colour')
RIM_SCALE = need(r'col \+= vec3\([-\d\., ]+\) \* rim \* ([\d\.]+) \* \(0\.18', 'rim scale')
SPEC_SCALE = need(r'\(4\.0 \* ndl \* ndv \+ 1\.0e-4\)\) \* ([\d\.]+) \* vis \* ndl;', 'spec scale')
SUN_DISC_POW = need(r'pow\(sdisc, ([\d\.]+)\)', 'sun disc power')
SUN_DISC_SCALE = need(r'\* pow\(sdisc, [\d\.]+\) \* ([\d\.]+);', 'sun disc scale')
FLAT_FILL_POW = need(r'pow\(max\(dot\(n, hf\), 0\.0\), ([\d\.]+)\)', 'fill highlight power')
FLAT_FILL_SCALE = need(r'pow\(max\(dot\(n, hf\), 0\.0\), [\d\.]+\) \* ([\d\.]+) \* ndf;', 'fill highlight scale')

# ---- uniforms this frame uses (the app's defaults) ------------------------
_mat = [float(x) for x in open('/tmp/glb_p%s_mat.txt' % PART if PART else '/tmp/glb_mat.txt').read().split()]
U_BASE = np.array(_mat[0:3])      # baseColorFactor rgb, straight from the file
U_ROUGH = _mat[5]                 # roughnessFactor
U_METAL = _mat[4]                 # metallicFactor
U_NORMAL_SCALE = _mat[6] if len(_mat) > 6 else 1.0   # normalTexture.scale
U_ALPHA_MODE = int(_mat[7]) if len(_mat) > 7 else 0   # 0 opaque, 1 mask, 2 blend
U_ALPHA_CUTOFF = _mat[8] if len(_mat) > 8 else 0.5
U_EMISSIVE = np.array([_mat[10], _mat[11], _mat[12]]) if len(_mat) > 12 else np.zeros(3)
U_KIND = 0.0
U_WARM = 0.5
U_SHADOW_ON = 0.0   # one object, nothing to cast onto it; the ground is not drawn
U_CAM = np.array([1.9, 1.5, 2.6])
FOV = math.radians(40.0)

W = int(sys.argv[3]) if len(sys.argv) > 3 else 1920
H = int(sys.argv[4]) if len(sys.argv) > 4 else 1080
model, out_path = sys.argv[1], sys.argv[2]

# ---- geometry and texture, from the app's own reader ----------------------
ROW = model == '--row'
if PART is not None:
    DUMP = _os.environ.get('DUMP_DIR', '/tmp')
    _mat = [float(x) for x in open('%s/glb_p%s_mat.txt' % (DUMP, PART)).read().split()]
    verts = np.fromfile('%s/glb_p%s_verts.bin' % (DUMP, PART), np.float32).reshape(-1, 11).astype(np.float64)
    idx = np.fromfile('%s/glb_p%s_idx.bin' % (DUMP, PART), np.uint16).reshape(-1, 3)
    if _os.environ.get('PLACE_AT'):
        _at = np.array([float(x) for x in _os.environ['PLACE_AT'].split(',')])
        _yaw = float(_os.environ.get('PLACE_YAW', '0'))
        _sc = float(_os.environ.get('PLACE_SCALE', '1'))
        _c, _s = np.cos(_yaw), np.sin(_yaw)
        _rot = np.array([[_c, 0, _s], [0, 1, 0], [-_s, 0, _c]])
        verts[:, 0:3] = (verts[:, 0:3] @ _rot.T) * _sc + _at
        verts[:, 3:6] = verts[:, 3:6] @ _rot.T
    _ip = Path('%s/glb_p%s_image.png' % (DUMP, PART))
    _rp = Path('%s/glb_p%s_normal.png' % (DUMP, PART))
    _mp = Path('%s/glb_p%s_mr.png' % (DUMP, PART))
    if _ip.exists():
        _rgba0 = np.asarray(Image.open(_ip).convert('RGBA'), dtype=np.float64) / 255.0
        _rgba0[..., :3] = np.where(_rgba0[..., :3] <= 0.04045, _rgba0[..., :3] / 12.92,
                                   ((_rgba0[..., :3] + 0.055) / 1.055) ** 2.4)
        tex = _rgba0[..., :3]
        tex_a = _rgba0[..., 3]
    else:
        tex = np.ones((2, 2, 3))
        tex_a = np.ones((2, 2))
    if _rp.exists():
        nmap = np.asarray(Image.open(_rp).convert('RGB'), dtype=np.float64) / 255.0
        NMH, NMW = nmap.shape[:2]
    else:
        nmap, NMH, NMW = None, 1, 1
    if _mp.exists():
        mrmap = np.asarray(Image.open(_mp).convert('RGB'), dtype=np.float64) / 255.0
        MRH, MRW = mrmap.shape[:2]
    else:
        mrmap, MRH, MRW = None, 1, 1
    _op = Path('%s/glb_p%s_occl.png' % (DUMP, PART))
    _ep = Path('%s/glb_p%s_emis.png' % (DUMP, PART))
    if _op.exists():
        aomap = np.asarray(Image.open(_op).convert('RGB'), dtype=np.float64)[..., 0] / 255.0
        AOH, AOW = aomap.shape
    else:
        aomap, AOH, AOW = None, 1, 1
    if _ep.exists():
        emmap = np.asarray(Image.open(_ep).convert('RGB'), dtype=np.float64) / 255.0
        emmap = np.where(emmap <= 0.04045, emmap / 12.92, ((emmap + 0.055) / 1.055) ** 2.4)
        EMH, EMW = emmap.shape[:2]
    else:
        emmap, EMH, EMW = None, 1, 1
    TH, TW = tex.shape[:2]
    ROW = False


def sphere(cx, cy, cz, r, mat, lat=48, lon=96):
    verts, idx = [], []
    for i in range(lat + 1):
        th = math.pi * i / lat
        for j in range(lon + 1):
            ph = 2.0 * math.pi * j / lon
            nx, ny, nz = math.sin(th) * math.cos(ph), math.cos(th), math.sin(th) * math.sin(ph)
            verts += [cx + nx * r, cy + ny * r, cz + nz * r, nx, ny, nz,
                      float(mat), 1.0, 1.0, j / lon, 1.0 - i / lat]
    for i in range(lat):
        for j in range(lon):
            a = i * (lon + 1) + j
            b = a + lon + 1
            idx += [a, b, a + 1, a + 1, b, b + 1]
    return verts, idx


if ROW and PART is None:
    # Three spheres, one material each, so the environment has to show itself:
    # a mirror, a brushed metal, and a matte dielectric.
    ROW_MATERIALS = [
        (np.array([1.0, 1.0, 1.0]), 1.0, 0.05),
        (np.array([1.0, 0.78, 0.42]), 1.0, 0.40),
        (np.array([0.62, 0.10, 0.10]), 0.0, 0.30),
    ]
    all_v, all_i = [], []
    for k, (_, _, _) in enumerate(ROW_MATERIALS):
        v, i = sphere(-1.25 + 1.25 * k, 0.0, 0.0, 0.55, k)
        base = len(all_v) // 11
        all_v += v
        all_i += [x + base for x in i]
    verts = np.array(all_v, np.float64).reshape(-1, 11)
    idx = np.array(all_i, np.uint16).reshape(-1, 3)
    tex = np.ones((2, 2, 3))
elif PART is None:
    run = subprocess.run([sys.executable, str(ROOT / 'tools/glb-desktop.py'), model],
                     capture_output=True, text=True)
    print(run.stdout.strip())
    if run.returncode != 0:
        raise SystemExit(run.stdout + run.stderr)
    verts = np.fromfile('/tmp/glb_verts.bin', np.float32).reshape(-1, 11).astype(np.float64)
    idx = np.fromfile('/tmp/glb_idx.bin', np.uint16).reshape(-1, 3)
    _rgba = np.asarray(Image.open('/tmp/glb_image.bin').convert('RGBA'), dtype=np.float64) / 255.0
    tex = _rgba[..., :3]
    tex_a = _rgba[..., 3]
# The app decodes the image from sRGB to linear in glb::decode_png, so the
# rasteriser does the same here and the two cannot disagree about midtones.
tex = np.where(tex <= 0.04045, tex / 12.92, ((tex + 0.055) / 1.055) ** 2.4)
TH, TW = tex.shape[:2]
NORMAL_MAP = Path('/tmp/glb_normal.png')
if NORMAL_MAP.exists():
    nmap = np.asarray(Image.open(NORMAL_MAP).convert('RGB'), dtype=np.float64) / 255.0
    NMH, NMW = nmap.shape[:2]
else:
    nmap = None
    NMH, NMW = 1, 1
MR_MAP = Path('/tmp/glb_mr.png')
if MR_MAP.exists():
    mrmap = np.asarray(Image.open(MR_MAP).convert('RGB'), dtype=np.float64) / 255.0
    MRH, MRW = mrmap.shape[:2]
else:
    mrmap = None
    MRH, MRW = 1, 1

pos, nrm, col, uv = verts[:, 0:3], verts[:, 3:6], verts[:, 6:9], verts[:, 9:11]

# ---- tangents, from the coordinates themselves ----------------------------
TAN = np.zeros_like(pos)
BIT = np.zeros_like(pos)
for tri in idx:
    p0, p1, p2 = pos[tri[0]], pos[tri[1]], pos[tri[2]]
    w0, w1, w2 = uv[tri[0]], uv[tri[1]], uv[tri[2]]
    e1, e2 = p1 - p0, p2 - p0
    d1, d2 = w1 - w0, w2 - w0
    det = d1[0] * d2[1] - d2[0] * d1[1]
    if abs(det) < 1e-12:
        continue
    r = 1.0 / det
    tv = (e1 * d2[1] - e2 * d1[1]) * r
    bv = (e2 * d1[0] - e1 * d2[0]) * r
    for k in tri:
        TAN[k] += tv
        BIT[k] += bv
TAN = norm(TAN)
BIT = norm(BIT)

# ---- camera ---------------------------------------------------------------
def look(eye, ctr, up=(0, 1, 0)):
    f = norm(np.array(ctr, float) - eye)
    s = norm(np.cross(f, np.array(up, float)))
    u = np.cross(s, f)
    m = np.eye(4)
    m[0, :3], m[1, :3], m[2, :3] = s, u, -f
    m[0, 3], m[1, 3], m[2, 3] = -s @ eye, -u @ eye, f @ eye
    return m

f = 1.0 / math.tan(FOV / 2)
proj = np.array([[f / (W / H), 0, 0, 0], [0, f, 0, 0],
                 [0, 0, (60.0 + 0.1) / (0.1 - 60.0), (2 * 60.0 * 0.1) / (0.1 - 60.0)],
                 [0, 0, -1, 0]])
# Frame the model: a duck is a hundred units across and a test sphere is one,
# so the camera is placed from the model's own bounds rather than a constant.
# The camera must be the same for every part of one file, so the scene pass
# passes it in. Framing each part on its own bounds made the glass of a truck
# appear zoomed and floating in front of the cab.
if _os.environ.get('CAM_CENTRE'):
    CENTRE = np.array([float(x) for x in _os.environ['CAM_CENTRE'].split(',')])
    _RAD = float(_os.environ['CAM_RADIUS'])
else:
    _lo = pos.min(0)
    _hi = pos.max(0)
    CENTRE = (_lo + _hi) * 0.5
    _RAD = float(np.linalg.norm(_hi - _lo) * 0.5)
if _os.environ.get('CAM_EYE'):
    # The scene pass gives the eye and the target the app's own camera uses,
    # so every part lands in the same perspective as the floor.
    U_CAM = np.array([float(x) for x in _os.environ['CAM_EYE'].split(',')])
    CENTRE = np.array([float(x) for x in _os.environ['CAM_TARGET'].split(',')])
    FOV = math.radians(float(_os.environ.get('CAM_FOV', '50')))
    f = 1.0 / math.tan(FOV / 2)
    proj = np.array([[f / (W / H), 0, 0, 0], [0, f, 0, 0],
                     [0, 0, (60.0 + 0.1) / (0.1 - 60.0), (2 * 60.0 * 0.1) / (0.1 - 60.0)],
                     [0, 0, -1, 0]])
else:
    _dir = np.array([0.55, 0.42, 0.72])
    _dir = _dir / np.linalg.norm(_dir)
    U_CAM = CENTRE + _dir * (_RAD * 3.1)
MVP = proj @ look(U_CAM, CENTRE)
clip = (MVP @ np.hstack([pos, np.ones((len(pos), 1))]).T).T
ndc = clip[:, :3] / clip[:, 3:4]
sx = (ndc[:, 0] * 0.5 + 0.5) * W
sy = (1.0 - (ndc[:, 1] * 0.5 + 0.5)) * H
sz = ndc[:, 2]
w = clip[:, 3]

# ---- rasterise ------------------------------------------------------------
depth = np.full((H, W), np.inf)
world = np.zeros((H, W, 3))
normal = np.zeros((H, W, 3))
tcol = np.ones((H, W, 3))
tuv = np.zeros((H, W, 2))
tmat = np.zeros((H, W))
tan_map = np.zeros((H, W, 3))
bit_map = np.zeros((H, W, 3))
tmat = np.zeros((H, W))
for tri in idx:
    x0, y0, z0 = sx[tri], sy[tri], sz[tri]
    area = (x0[1] - x0[0]) * (y0[2] - y0[0]) - (x0[2] - x0[0]) * (y0[1] - y0[0])
    if abs(area) < 1e-12:
        continue
    xmin, xmax = int(max(0, math.floor(x0.min()))), int(min(W - 1, math.ceil(x0.max())))
    ymin, ymax = int(max(0, math.floor(y0.min()))), int(min(H - 1, math.ceil(y0.max())))
    if xmin > xmax or ymin > ymax:
        continue
    gx, gy = np.meshgrid(np.arange(xmin, xmax + 1) + 0.5, np.arange(ymin, ymax + 1) + 0.5)
    w0 = ((x0[1] - gx) * (y0[2] - gy) - (x0[2] - gx) * (y0[1] - gy)) / area
    w1 = ((x0[2] - gx) * (y0[0] - gy) - (x0[0] - gx) * (y0[2] - gy)) / area
    w2 = 1.0 - w0 - w1
    inside = (w0 >= -1e-9) & (w1 >= -1e-9) & (w2 >= -1e-9)
    if not inside.any():
        continue
    z = w0 * z0[0] + w1 * z0[1] + w2 * z0[2]
    sub = depth[ymin:ymax + 1, xmin:xmax + 1]
    hit = inside & (z < sub)
    if not hit.any():
        continue
    # perspective-correct weights
    iw = w0 / w[tri[0]] + w1 / w[tri[1]] + w2 / w[tri[2]]
    p0, p1, p2 = (w0 / w[tri[0]]) / iw, (w1 / w[tri[1]]) / iw, (w2 / w[tri[2]]) / iw
    sel = np.where(hit)
    tmat[ymin:ymax + 1, xmin:xmax + 1][sel] = (
        p0[sel] * col[tri[0]][0] + p1[sel] * col[tri[1]][0] + p2[sel] * col[tri[2]][0])
    for src, dest in ((pos, world), (nrm, normal), (col, tcol), (uv, tuv),
                      (TAN, tan_map), (BIT, bit_map)):
        dest[ymin:ymax + 1, xmin:xmax + 1][sel] = (
            p0[sel][:, None] * src[tri[0]] + p1[sel][:, None] * src[tri[1]] + p2[sel][:, None] * src[tri[2]])
    sub[sel] = z[sel]

covered = np.isfinite(depth)
if not ROW and U_ALPHA_MODE == 1:
    # alphaMode MASK: a texel below the cutoff is not drawn at all, which is a
    # discard in the shader and a hole here.
    ii = np.where(covered)
    cu = tuv[covered][:, 0] % 1.0
    cv = tuv[covered][:, 1] % 1.0
    ai = np.clip((cu * TW).astype(int), 0, TW - 1)
    aj = np.clip(((1.0 - cv) * TH).astype(int), 0, TH - 1)
    alpha_here = tex_a[aj, ai]
    kill = alpha_here < U_ALPHA_CUTOFF
    depth[ii[0][kill], ii[1][kill]] = np.inf
    covered = np.isfinite(depth)

# ---- the shader's maths, on every covered pixel ---------------------------
n = norm(normal[covered])
if nmap is not None:
    nu = tuv[covered][:, 0] % 1.0
    nv = tuv[covered][:, 1] % 1.0
    nx_i = np.clip((nu * NMW).astype(int), 0, NMW - 1)
    ny_i = np.clip(((1.0 - nv) * NMH).astype(int), 0, NMH - 1)
    samp = nmap[ny_i, nx_i] * 2.0 - 1.0
    T = norm(tan_map[covered] - n * (tan_map[covered] * n).sum(1)[:, None])
    B = np.cross(n, T)
    sc = U_NORMAL_SCALE
    n = norm(T * (samp[:, 0] * sc)[:, None] + B * (samp[:, 1] * sc)[:, None] + n * samp[:, 2:3])
wp = world[covered]
v = norm(U_CAM - wp)

u = tuv[covered][:, 0] % 1.0
t = tuv[covered][:, 1] % 1.0
px = np.clip((u * TW).astype(int), 0, TW - 1)
py = np.clip(((1.0 - t) * TH).astype(int), 0, TH - 1)
albedo_tex = tex[py, px]
# u_has_tex is 1 for a textured slot, so the sampled image is the colour,
# exactly as the shader's branch does. HAS_TEX=0 renders the other branch,
# the one every mesh that predates textures takes.
import os as _os
if _os.environ.get('HAS_TEX', '1') == '0':
    tex_rgb = tcol[covered]
else:
    tex_rgb = albedo_tex
if ROW:
    mid = np.clip(tmat[covered].round().astype(int), 0, len(ROW_MATERIALS) - 1)
    base = np.stack([ROW_MATERIALS[k][0] for k in mid]) * tex_rgb
    metal = np.array([ROW_MATERIALS[k][1] for k in mid], np.float64)
    rough = np.array([ROW_MATERIALS[k][2] for k in mid], np.float64)
else:
    base = U_BASE * tex_rgb
    rough, metal = np.full(len(base), U_ROUGH), np.full(len(base), U_METAL)
    if mrmap is not None:
        # Green is roughness, blue is metalness, each multiplied by the
        # factor the material states.
        mu = tuv[covered][:, 0] % 1.0
        mv = tuv[covered][:, 1] % 1.0
        mi = np.clip((mu * MRW).astype(int), 0, MRW - 1)
        mj = np.clip(((1.0 - mv) * MRH).astype(int), 0, MRH - 1)
        msamp = mrmap[mj, mi]
        rough = np.clip(msamp[:, 1] * U_ROUGH, 0.03, 1.0)
        metal = np.clip(msamp[:, 2] * U_METAL, 0.0, 1.0)

l = SUN
key_col = mix(KEY_LO, KEY_HI, U_WARM) * KEY_SCALE
fl = FILL_DIR
fill_col = FILL_COL
ndl = np.maximum(n @ l, 0.0)
ndf = np.maximum(n @ fl, 0.0)
vis = 1.0 if U_SHADOW_ON < 0.5 else 1.0
metal = np.asarray(metal, np.float64).reshape(-1)
rough = np.asarray(rough, np.float64).reshape(-1)
albedo = base * (1.0 - metal)[:, None]
c = albedo * (key_col * ndl[:, None] * vis + fill_col * ndf[:, None])
# Diffuse irradiance comes from the same environment, not from a flat fill:
# a white surface facing the sky picks up more than one facing the floor.
ao = np.ones(len(n))
if aomap is not None:
    au = tuv[covered][:, 0] % 1.0
    av = tuv[covered][:, 1] % 1.0
    ai2 = np.clip((au * AOW).astype(int), 0, AOW - 1)
    aj2 = np.clip(((1.0 - av) * AOH).astype(int), 0, AOH - 1)
    ao = aomap[aj2, ai2]
# Occlusion darkens only the indirect light: the sky it sees and the sky it
# reflects, never the key light that is already shadow-mapped.
c = c + albedo * env_at(n) * 0.42 * ao[:, None]
f0 = mix(np.full(3, 0.05), base, metal[:, None])
h = norm(l + v)
ndh = np.maximum((n * h).sum(1), 0.0)
ndv = np.maximum((n * v).sum(1), 1e-4)
a = np.maximum(rough * rough, 0.002)
a2 = a * a
dd = ndh * ndh * (a2 - 1.0) + 1.0
D = a2 / (np.pi * dd * dd)
k = (rough + 1.0) ** 2 * 0.125
G = (ndl / (ndl * (1 - k) + k)) * (ndv / (ndv * (1 - k) + k))
F = f0 + (1.0 - f0) * (1.0 - np.maximum((h * v).sum(1), 0.0))[:, None] ** 5
c = c + F * (D * G / (4.0 * ndl * ndv + 1e-4))[:, None] * SPEC_SCALE * vis * ndl[:, None]
hf = norm(fl + v)
c = c + f0 * (np.maximum((n * hf).sum(1), 0.0) ** FLAT_FILL_POW)[:, None] * FLAT_FILL_SCALE * ndf[:, None]
kd = KICK_POS - wp
kd2 = (kd * kd).sum(1)
kl = kd / np.sqrt(np.maximum(kd2, 1e-4))[:, None]
kndl = np.maximum((n * kl).sum(1), 0.0)
c = c + albedo * KICK_COL * (kndl * KICK_SCALE / (1.0 + kd2 * KICK_FALL))[:, None]
R = -v + 2.0 * (n * v).sum(1)[:, None] * n
Rr = norm(mix(R, n, (rough * 0.85)[:, None]))
upr = np.clip(Rr[:, 1] * 0.5 + 0.5, 0, 1)
sky_h = mix(SKY_H_LO, SKY_H_HI, U_WARM)
sky_z = mix(SKY_Z_LO, SKY_Z_HI, U_WARM)
env = mix(sky_h, sky_z, np.clip((upr - 0.46) / (1.0 - 0.46), 0, 1)[:, None])
env = mix(env, np.array([0.045, 0.045, 0.050]), np.clip((0.46 - upr) / (0.46 - 0.05), 0, 1)[:, None])
sdisc = np.maximum(Rr @ l, 0.0)
env = env + mix(np.array([0.80, 0.88, 1.00]), np.array([1.00, 0.90, 0.72]), U_WARM) * \
    (sdisc ** SUN_DISC_POW * SUN_DISC_SCALE)[:, None]
fres = (1.0 - np.maximum((n * v).sum(1), 0.0)) ** 4
refl_edge = mix(1.0, 0.12, np.clip((rough - 0.15) / (0.85 - 0.15), 0, 1))
f_refl = mix(0.05 + 0.95 * fres * refl_edge, 0.52 + 0.48 * fres, metal)
# The reflection is the environment along the reflection vector, pulled
# toward the normal as the surface gets rougher, which is what makes a rough
# metal read as brushed and a smooth one as a mirror.
c = c + env_at(Rr) * mix(np.ones(3), base * 1.85, metal[:, None]) * f_refl[:, None] * mix(1.0, 0.34, rough)[:, None] * ao[:, None]
rim = (1.0 - np.maximum((n * v).sum(1), 0.0)) ** 4
rim_tint = np.clip(base @ np.array([0.2126, 0.7152, 0.0722]), 0, 1)
c = c + RIM_COL * (rim * RIM_SCALE * (0.18 + 0.82 * rim_tint))[:, None]

if emmap is not None:
    eu = tuv[covered][:, 0] % 1.0
    ev = tuv[covered][:, 1] % 1.0
    ei = np.clip((eu * EMW).astype(int), 0, EMW - 1)
    ej = np.clip(((1.0 - ev) * EMH).astype(int), 0, EMH - 1)
    c = c + U_EMISSIVE * emmap[ej, ei]
else:
    c = c + U_EMISSIVE

if _os.environ.get('DEBUG') == 'albedo':
    c = base
elif _os.environ.get('DEBUG') == 'normal':
    c = 0.5 + 0.5 * n

# ---- to display: linear to sRGB, the same curve the post pass ends with ---
def srgb(x):
    x = np.clip(x, 0.0, 1.0)
    return np.where(x <= 0.0031308, x * 12.92, 1.055 * np.power(x, 1 / 2.4) - 0.055)

img = np.empty((H, W, 3), np.uint8)
img[:, :] = (srgb(np.array([0.055, 0.060, 0.070])) * 255).round()
img[covered] = (srgb(c) * 255).round().astype(np.uint8)
Image.fromarray(img).save(out_path)
if PART is not None:
    np.save('%s/part_%s_rgba.npy' % (DUMP, PART), img)
    np.save('%s/part_%s_depth.npy' % (DUMP, PART), depth)
    a = np.zeros((H, W))
    _has_img = Path('%s/glb_p%s_image.png' % (DUMP, PART)).exists()
    if covered.any() and _has_img:
        ii = np.where(covered)
        cu = tuv[covered][:, 0] % 1.0
        cv = tuv[covered][:, 1] % 1.0
        ai = np.clip((cu * TW).astype(int), 0, TW - 1)
        aj = np.clip(((1.0 - cv) * TH).astype(int), 0, TH - 1)
        a[ii[0], ii[1]] = tex_a[aj, ai]
    elif covered.any():
        # No image: the opacity is the material's base colour alpha.
        a[covered] = _mat[3]
    np.save('%s/part_%s_alpha.npy' % (DUMP, PART), a)
print('wrote %s %dx%d covered %.2f%% mean rgb %s' % (
    out_path, W, H, 100.0 * covered.mean(),
    np.round(img[covered].mean(0), 1) if covered.any() else 'none'))

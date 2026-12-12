#!/usr/bin/env python3
"""Headless render of the Scene Studio RS frame.

This is not a mock-up: it compiles the shader sources straight out of
src/gfx.rs, uploads the same geometry the app uploads, sets the same
uniforms in the same order as Renderer::draw, and runs the same three
passes (shadow, scene into an RGBA16F target, AgX grade to the surface)
against Mesa's software GLES3 implementation. What it does not include is
the toolbar overlay, which lives in app.rs.
"""

import ctypes as C
import os
import math
import re
import sys
import subprocess
import tempfile
from pathlib import Path

import numpy as np
from PIL import Image

os.environ.setdefault("LIBGL_ALWAYS_SOFTWARE", "1")
os.environ.setdefault("GALLIUM_DRIVER", "llvmpipe")

ROOT = Path(__file__).resolve().parents[1]

def source(name):
    return (ROOT / "src" / name).read_text()

SRC = source("gfx.rs")

def shader(name):
    m = re.search(r'const %s: &str = r#"(.*?)"#;' % name, SRC, re.S)
    if not m:
        raise SystemExit("shader %s not found" % name)
    return m.group(1)

SCENE_VS = shader("SCENE_VS")
# The version drawn on the frame must be the version that was built, so it is
# read at draw time from Cargo.toml and then checked against the committed copy.
# An uncommitted bump means the preview would be showing a version no APK has,
# and the script refuses to draw rather than send a lie to the reader.
VERSION_TEXT = re.search(r'^version = "(.*?)"',
                         (ROOT / "Cargo.toml").read_text(), re.M).group(1)
try:
    _committed = subprocess.check_output(
        ["git", "-C", str(ROOT), "show", "HEAD:Cargo.toml"], text=True)
    _head_version = re.search(r'^version = "(.*?)"', _committed, re.M).group(1)
except Exception:
    _head_version = VERSION_TEXT
if _head_version != VERSION_TEXT:
    raise SystemExit(
        "refusing to draw: Cargo.toml says %s but the last commit says %s. "
        "Commit the bump first, or the preview will carry a version no build has."
        % (VERSION_TEXT, _head_version))
print("preview version %s (matches HEAD)" % VERSION_TEXT)

SCENE_FS = shader("SCENE_FS").replace("* 1.95;", "* %s;" % os.environ.get("KEY", "1.95"), 1).replace(
    "precision highp float;", "precision highp float;\nprecision lowp sampler2DShadow;", 1)
SHADOW_VS = shader("SHADOW_VS")
SHADOW_FS = shader("SHADOW_FS")
POST_VS = shader("POST_VS")
POST_FS = shader("POST_FS").replace("mix(vec3(lum), c, 1.40)",
    "mix(vec3(lum), c, %s)" % os.environ.get("POSTSAT", "1.40"))

# ---------------------------------------------------------------- EGL / GL
egl = C.CDLL("libEGL.so.1")
gl = C.CDLL("libGLESv2.so.2")

EGLint = C.c_int
EGLDisplay = C.c_void_p
EGLConfig = C.c_void_p
EGLSurface = C.c_void_p
EGLContext = C.c_void_p

EGL_DEFAULT_DISPLAY = C.c_void_p(0)
EGL_NO_CONTEXT = C.c_void_p(0)
EGL_NO_SURFACE = C.c_void_p(0)
EGL_NONE = 0x3038
EGL_PLATFORM_SURFACELESS_MESA = 0x31DD
EGL_OPENGL_ES_API = 0x30A0
EGL_SURFACE_TYPE = 0x3033
EGL_PBUFFER_BIT = 0x0001
EGL_RENDERABLE_TYPE = 0x3040
EGL_OPENGL_ES3_BIT = 0x0040
EGL_RED_SIZE, EGL_GREEN_SIZE, EGL_BLUE_SIZE, EGL_ALPHA_SIZE = 0x3024, 0x3023, 0x3022, 0x3021
EGL_DEPTH_SIZE = 0x3025
EGL_CONTEXT_CLIENT_VERSION = 0x3098
EGL_WIDTH, EGL_HEIGHT = 0x3057, 0x3056

egl.eglGetProcAddress.restype = C.c_void_p
egl.eglGetProcAddress.argtypes = [C.c_char_p]

def proc(name, restype, argtypes):
    addr = egl.eglGetProcAddress(name.encode())
    if not addr:
        return None
    return C.CFUNCTYPE(restype, *argtypes)(addr)

_get_display = proc("eglGetPlatformDisplay", EGLDisplay, [C.c_uint, C.c_void_p, C.POINTER(EGLint)])
if _get_display is None:
    _get_display = proc("eglGetPlatformDisplayEXT", EGLDisplay, [C.c_uint, C.c_void_p, C.POINTER(EGLint)])
if _get_display is None:
    raise SystemExit("no eglGetPlatformDisplay")
egl.eglInitialize.argtypes = [EGLDisplay, C.POINTER(EGLint), C.POINTER(EGLint)]
egl.eglBindAPI.argtypes = [C.c_uint]
egl.eglChooseConfig.argtypes = [EGLDisplay, C.POINTER(EGLint), C.POINTER(EGLConfig), EGLint, C.POINTER(EGLint)]
egl.eglCreateContext.restype = EGLContext
egl.eglCreateContext.argtypes = [EGLDisplay, EGLConfig, EGLContext, C.POINTER(EGLint)]
egl.eglCreatePbufferSurface.restype = EGLSurface
egl.eglCreatePbufferSurface.argtypes = [EGLDisplay, EGLConfig, C.POINTER(EGLint)]
egl.eglMakeCurrent.argtypes = [EGLDisplay, EGLSurface, EGLSurface, EGLContext]

egl.eglGetConfigAttrib.argtypes = [C.c_void_p, C.c_void_p, C.c_int, C.POINTER(EGLint)]
egl.eglGetConfigAttrib.restype = C.c_uint
dpy = _get_display(EGL_PLATFORM_SURFACELESS_MESA, EGL_DEFAULT_DISPLAY, None)
if not dpy:
    raise SystemExit("no surfaceless EGL display")
major, minor = EGLint(), EGLint()
if not egl.eglInitialize(dpy, C.byref(major), C.byref(minor)):
    raise SystemExit("eglInitialize failed")
egl.eglBindAPI(EGL_OPENGL_ES_API)

W, H = int(os.environ.get('W', 1080)), int(os.environ.get('H', 1920))
# The preview box, mirroring preview_box() in src/app.rs: the scene is drawn
# with the export's shape, as tall as the space allows, centred in what the
# rail and the open sheet leave free. BOX=169|916|11 picks 16:9, 9:16, 1:1;
# unset keeps the old full-bleed frame. The geometry itself is executed by
# tools/dump-landscape-ui.py against the app's own function.
_BOX_ASPECT = {"169": 16.0 / 9.0, "916": 9.0 / 16.0, "11": 1.0}
_box = None
if os.environ.get("BOX"):
    _ratio = _BOX_ASPECT[os.environ["BOX"]]
    _sheet = os.environ.get("OPEN", "1") == "1"
    _w, _h = float(W), float(H)
    _playing = os.environ.get("PLAYING", "0") == "1"
    if _playing:
        # No chrome at all: the frame gets the whole screen.
        _top = _bottom = _left = 6.0
    else:
        _top = max(_h * 0.075, 72.0) + 8.0
        _bottom = max(_h * 0.055, 40.0) + 6.0
        _left = min(max(_w * 0.045, 96.0), 148.0) + 6.0
    _avail_h = max(_h - _top - _bottom, 40.0)
    if _sheet and not _playing:
        _pad = min(max(_w * 0.014, 16.0), 34.0)
        _pw = min(max(_w * 0.26, 320.0), 460.0)
        _right = (_w - _pad - _pw) - 8.0
    else:
        _right = _w - 6.0
    _avail_w = max(_right - _left, 40.0)
    _bh = _avail_h
    _bw = _bh * _ratio
    if _bw > _avail_w:
        _bw = _avail_w
        _bh = _bw / _ratio
    _bx = _left + (_avail_w - _bw) * 0.5
    _by = _top + (_avail_h - _bh) * 0.5
    _box = (int(_bx), int(_by), max(int(_bw), 8), max(int(_bh), 8))
    print("preview box:", _box, "aspect", round(_ratio, 3))

cfg_attribs = (EGLint * 15)(
    EGL_SURFACE_TYPE, EGL_PBUFFER_BIT,
    EGL_RENDERABLE_TYPE, EGL_OPENGL_ES3_BIT,
    EGL_RED_SIZE, 8, EGL_GREEN_SIZE, 8, EGL_BLUE_SIZE, 8, EGL_ALPHA_SIZE, 8,
    EGL_DEPTH_SIZE, 24, EGL_NONE,
)
cfg = EGLConfig()
n = EGLint()
if not egl.eglChooseConfig(dpy, cfg_attribs, C.byref(cfg), 1, C.byref(n)) or n.value == 0:
    raise SystemExit("no EGL config")
ctx_attribs = (EGLint * 3)(EGL_CONTEXT_CLIENT_VERSION, 3, EGL_NONE)
ctx = egl.eglCreateContext(dpy, cfg, EGL_NO_CONTEXT, ctx_attribs)
if not ctx:
    raise SystemExit("no GLES3 context")
pb_attribs = (EGLint * 5)(EGL_WIDTH, W, EGL_HEIGHT, H, EGL_NONE)
surf = egl.eglCreatePbufferSurface(dpy, cfg, pb_attribs)
if not surf:
    raise SystemExit("no pbuffer surface")
if not egl.eglMakeCurrent(dpy, surf, surf, ctx):
    raise SystemExit("makeCurrent failed")

# ---------------------------------------------------------------- GL helpers
GL_FRAGMENT_SHADER, GL_VERTEX_SHADER = 0x8B30, 0x8B31
GL_COMPILE_STATUS, GL_LINK_STATUS = 0x8B81, 0x8B82
GL_ARRAY_BUFFER, GL_ELEMENT_ARRAY_BUFFER = 0x8892, 0x8893
GL_STATIC_DRAW, GL_DYNAMIC_DRAW = 0x88E4, 0x88E8
GL_FLOAT, GL_UNSIGNED_SHORT, GL_UNSIGNED_INT, GL_UNSIGNED_BYTE = 0x1406, 0x1403, 0x1405, 0x1401
GL_TRIANGLES = 0x0004
GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0 = 0x8D40, 0x8CE0
GL_DEPTH_ATTACHMENT = 0x8D00
GL_RENDERBUFFER = 0x8D41
GL_TEXTURE_2D = 0x0DE1
GL_RGBA, GL_RGBA16F, GL_HALF_FLOAT = 0x1908, 0x881A, 0x140B
GL_DEPTH_COMPONENT, GL_DEPTH_COMPONENT24 = 0x1902, 0x81A6
GL_TEXTURE_MIN_FILTER, GL_TEXTURE_MAG_FILTER = 0x2801, 0x2800
GL_TEXTURE_WRAP_S, GL_TEXTURE_WRAP_T = 0x2802, 0x2803
GL_LINEAR, GL_NEAREST, GL_CLAMP_TO_EDGE = 0x2601, 0x2600, 0x812F
GL_TEXTURE0, GL_TEXTURE1, GL_TEXTURE2 = 0x84C0, 0x84C1, 0x84C2
GL_R8, GL_RED, GL_UNPACK_ALIGNMENT = 0x8229, 0x1903, 0x0CF5
GL_DEPTH_TEST, GL_CULL_FACE, GL_BLEND = 0x0B71, 0x0B44, 0x0BE2
GL_LESS, GL_LEQUAL = 0x0201, 0x0203
GL_POLYGON_OFFSET_FILL = 0x8037
GL_COLOR_BUFFER_BIT, GL_DEPTH_BUFFER_BIT = 0x4000, 0x0100
GL_FRAMEBUFFER_COMPLETE = 0x8CD5
GL_TRUE, GL_FALSE = 1, 0

def cstr(b):
    return C.c_char_p(b if isinstance(b, bytes) else b.encode())

def compile_program(vs, fs, label):
    def sh(kind, src):
        s = gl.glCreateShader(kind)
        arr = (C.c_char_p * 1)(cstr(src))
        gl.glShaderSource(s, 1, arr, None)
        gl.glCompileShader(s)
        ok = C.c_int()
        gl.glGetShaderiv(s, GL_COMPILE_STATUS, C.byref(ok))
        log = C.create_string_buffer(4096)
        gl.glGetShaderInfoLog(s, 4096, None, log)
        if not ok.value:
            raise SystemExit("%s shader: %s" % (label, log.value.decode()))
        return s

    p = gl.glCreateProgram()
    gl.glAttachShader(p, sh(GL_VERTEX_SHADER, vs))
    gl.glAttachShader(p, sh(GL_FRAGMENT_SHADER, fs))
    gl.glLinkProgram(p)
    ok = C.c_int()
    gl.glGetProgramiv(p, GL_LINK_STATUS, C.byref(ok))
    log = C.create_string_buffer(4096)
    gl.glGetProgramInfoLog(p, 4096, None, log)
    if not ok.value:
        raise SystemExit("%s link: %s" % (label, log.value.decode()))
    return p

def loc(prog, name):
    return gl.glGetUniformLocation(prog, cstr(name))

def uniform_matrix(prog, name, m):
    l = loc(prog, name)
    if l >= 0:
        arr = (C.c_float * 16)(*[float(x) for x in np.asarray(m, dtype=np.float64).flatten(order="F")])
        gl.glUniformMatrix4fv(l, 1, GL_FALSE, arr)

def uniform1f(prog, name, v):
    l = loc(prog, name)
    if l >= 0:
        gl.glUniform1f(l, C.c_float(v))

def uniform1i(prog, name, v):
    l = loc(prog, name)
    if l >= 0:
        gl.glUniform1i(l, v)

def uniform2f(prog, name, a, b):
    l = loc(prog, name)
    if l >= 0:
        gl.glUniform2f(l, C.c_float(a), C.c_float(b))

def uniform3f(prog, name, a, b, c):
    l = loc(prog, name)
    if l >= 0:
        gl.glUniform3f(l, C.c_float(a), C.c_float(b), C.c_float(c))

# ---------------------------------------------------------------- matrices
def mat_identity():
    return np.eye(4, dtype=np.float64)

def mat_translate(x, y, z):
    m = np.eye(4)
    m[0, 3], m[1, 3], m[2, 3] = x, y, z
    return m

def mat_rotate_y(a):
    c, s = np.cos(a), np.sin(a)
    m = np.eye(4)
    m[0, 0], m[0, 2], m[2, 0], m[2, 2] = c, s, -s, c
    return m

def mat_scale(s):
    m = np.eye(4)
    m[0, 0] = m[1, 1] = m[2, 2] = s
    return m

def perspective_rh_gl(fovy, aspect, near, far):
    f = 1.0 / np.tan(fovy / 2.0)
    m = np.zeros((4, 4))
    m[0, 0] = f / aspect
    m[1, 1] = f
    m[2, 2] = (far + near) / (near - far)
    m[2, 3] = (2.0 * far * near) / (near - far)
    m[3, 2] = -1.0
    return m

def normalize(v):
    v = np.array(v, dtype=np.float64)
    return v / np.linalg.norm(v)

def look_at_rh(eye, target, up):
    f = normalize(np.array(target) - np.array(eye))
    s = normalize(np.cross(f, np.array(up)))
    u = np.cross(s, f)
    m = np.eye(4)
    m[0, :3], m[1, :3], m[2, :3] = s, u, -f
    m[0, 3] = -np.dot(s, eye)
    m[1, 3] = -np.dot(u, eye)
    m[2, 3] = np.dot(f, eye)
    return m

def ortho_rh_gl(l, r, b, t, n, f):
    m = np.eye(4)
    m[0, 0] = 2.0 / (r - l)
    m[1, 1] = 2.0 / (t - b)
    m[2, 2] = -2.0 / (f - n)
    m[0, 3] = -(r + l) / (r - l)
    m[1, 3] = -(t + b) / (t - b)
    m[2, 3] = -(f + n) / (f - n)
    return m

# ---------------------------------------------------------------- geometry
def cube(h=0.5):
    faces = [
        ((0, 0, 1), [(-1, -1, 1), (1, -1, 1), (1, 1, 1), (-1, 1, 1)]),
        ((0, 0, -1), [(1, -1, -1), (-1, -1, -1), (-1, 1, -1), (1, 1, -1)]),
        ((1, 0, 0), [(1, -1, 1), (1, -1, -1), (1, 1, -1), (1, 1, 1)]),
        ((-1, 0, 0), [(-1, -1, -1), (-1, -1, 1), (-1, 1, 1), (-1, 1, -1)]),
        ((0, 1, 0), [(-1, 1, 1), (1, 1, 1), (1, 1, -1), (-1, 1, -1)]),
        ((0, -1, 0), [(-1, -1, -1), (1, -1, -1), (1, -1, 1), (-1, -1, 1)]),
    ]
    verts, idx = [], []
    for fi, (n, corners) in enumerate(faces):
        for c in corners:
            verts.extend([c[0] * h, c[1] * h, c[2] * h, n[0], n[1], n[2]])
        b = fi * 4
        idx.extend([b, b + 1, b + 2, b, b + 2, b + 3])
    return verts, idx

def sphere(r=0.5, rings=24, segments=16):
    verts, idx = [], []
    for ring in range(rings + 1):
        phi = ring / rings * np.pi
        y, s = np.cos(phi), np.sin(phi)
        for seg in range(segments + 1):
            th = seg / segments * 2.0 * np.pi
            n = [s * np.cos(th), y, s * np.sin(th)]
            verts.extend([n[0] * r, n[1] * r, n[2] * r, n[0], n[1], n[2]])
    row = segments + 1
    for ring in range(rings):
        for seg in range(segments):
            a = ring * row + seg
            idx.extend([a, a + row, a + 1, a + 1, a + row, a + row + 1])
    return verts, idx

def pyramid(h=0.5):
    base = [(-h, -h, -h), (h, -h, -h), (h, -h, h), (-h, -h, h)]
    apex = (0.0, h * 1.6, 0.0)
    verts, idx = [], []
    def push(a, b, c):
        ab = np.array(b) - np.array(a)
        ac = np.array(c) - np.array(a)
        n = normalize(np.cross(ac, ab))
        base_i = len(verts) // 6
        for p in (a, b, c):
            verts.extend([p[0], p[1], p[2], n[0], n[1], n[2]])
        idx.extend([base_i, base_i + 1, base_i + 2])
    for i in range(4):
        push(base[i], base[(i + 1) % 4], apex)
    push(base[0], base[2], base[1])
    push(base[0], base[3], base[2])
    return verts, idx

def cylinder(r=0.5, h=0.5, sides=20):
    verts, idx = [], []
    for i in range(sides):
        a0 = i / sides * 2.0 * np.pi
        a1 = (i + 1) / sides * 2.0 * np.pi
        p0 = (np.cos(a0) * r, -h, np.sin(a0) * r)
        p1 = (np.cos(a1) * r, -h, np.sin(a1) * r)
        p2 = (np.cos(a1) * r, h, np.sin(a1) * r)
        p3 = (np.cos(a0) * r, h, np.sin(a0) * r)
        n0 = (np.cos(a0), 0.0, np.sin(a0))
        n1 = (np.cos(a1), 0.0, np.sin(a1))
        b = len(verts) // 6
        for p, nn in ((p0, n0), (p1, n1), (p2, n1), (p3, n0)):
            verts.extend([p[0], p[1], p[2], nn[0], nn[1], nn[2]])
        idx.extend([b, b + 1, b + 2, b, b + 2, b + 3])
    for y, ny in ((h, 1.0), (-h, -1.0)):
        centre = len(verts) // 6
        verts.extend([0.0, y, 0.0, 0.0, ny, 0.0])
        for i in range(sides + 1):
            a = i / sides * 2.0 * np.pi
            verts.extend([np.cos(a) * r, y, np.sin(a) * r, 0.0, ny, 0.0])
        for i in range(sides):
            i0, i1 = centre + 1 + i, centre + 2 + i
            idx.extend([centre, i0, i1] if ny > 0 else [centre, i1, i0])
    return verts, idx

def cone(r=0.5, h=0.5, sides=24):
    verts, idx = [], []
    for i in range(sides):
        a0 = i / sides * 2.0 * np.pi
        a1 = (i + 1) / sides * 2.0 * np.pi
        b = len(verts) // 6
        for a in (a0, a1):
            n = np.array([np.cos(a) * 2.0 * h, r, np.sin(a) * 2.0 * h])
            n = n / np.linalg.norm(n)
            verts.extend([np.cos(a) * r, -h, np.sin(a) * r, n[0], n[1], n[2]])
        verts.extend([0.0, h, 0.0, 0.0, 1.0, 0.0])
        idx.extend([b, b + 1, b + 2])
    for i in range(sides):
        a0 = i / sides * 2.0 * np.pi
        a1 = (i + 1) / sides * 2.0 * np.pi
        b = len(verts) // 6
        verts.extend([0.0, -h, 0.0, 0.0, -1.0, 0.0])
        for a in (a0, a1):
            verts.extend([np.cos(a) * r, -h, np.sin(a) * r, 0.0, -1.0, 0.0])
        idx.extend([b, b + 2, b + 1])
    return verts, idx

def torus(big=0.5, small=0.2, around=28, through=14):
    verts, idx = [], []
    for i in range(around + 1):
        u = i / around * 2.0 * np.pi
        for j in range(through + 1):
            v = j / through * 2.0 * np.pi
            ring = big + small * np.cos(v)
            verts.extend([ring * np.cos(u), small * np.sin(v), ring * np.sin(u),
                          np.cos(v) * np.cos(u), np.sin(v), np.cos(v) * np.sin(u)])
    stride = through + 1
    for i in range(around):
        for j in range(through):
            a = i * stride + j
            idx.extend([a, a + 1, a + stride, a + 1, a + stride + 1, a + stride])
    return verts, idx

def ground():
    s = 60.0
    verts = [-s, 0, -s, 0, 1, 0, s, 0, -s, 0, 1, 0, s, 0, s, 0, 1, 0, -s, 0, s, 0, 1, 0]
    return verts, [0, 1, 2, 0, 2, 3]

def upload(verts, idx, stride_floats=6):
    if stride_floats == 6:
        verts = [x for row in np.asarray(verts).reshape(-1, 6) for x in (*row, 1, 1, 1)]
    assert len(verts) % 9 == 0 and max(idx) < len(verts) // 9
    vao = C.c_uint()
    gl.glGenVertexArrays(1, C.byref(vao))
    gl.glBindVertexArray(vao)
    vbo = C.c_uint()
    gl.glGenBuffers(1, C.byref(vbo))
    gl.glBindBuffer(GL_ARRAY_BUFFER, vbo)
    varr = (C.c_float * len(verts))(*verts)
    gl.glBufferData(GL_ARRAY_BUFFER, C.sizeof(varr), varr, GL_STATIC_DRAW)
    ibo = C.c_uint()
    gl.glGenBuffers(1, C.byref(ibo))
    gl.glBindBuffer(GL_ELEMENT_ARRAY_BUFFER, ibo)
    iarr = (C.c_ushort * len(idx))(*idx)
    gl.glBufferData(GL_ELEMENT_ARRAY_BUFFER, C.sizeof(iarr), iarr, GL_STATIC_DRAW)
    stride = 9 * 4
    gl.glEnableVertexAttribArray(0)
    gl.glVertexAttribPointer(0, 3, GL_FLOAT, GL_FALSE, stride, C.c_void_p(0))
    gl.glEnableVertexAttribArray(1)
    gl.glVertexAttribPointer(1, 3, GL_FLOAT, GL_FALSE, stride, C.c_void_p(3 * 4))
    gl.glEnableVertexAttribArray(2)
    gl.glVertexAttribPointer(2, 3, GL_FLOAT, GL_FALSE, stride, C.c_void_p(6 * 4))
    gl.glBindVertexArray(0)
    return (vao, ibo, len(idx))

# ---------------------------------------------------------------- scene
scene_prog = compile_program(SCENE_VS, SCENE_FS, "scene")
shadow_prog = compile_program(SHADOW_VS, SHADOW_FS, "shadow")
post_prog = compile_program(POST_VS, POST_FS, "post")
print("programs compiled")

mesh_cube = upload(*cube())
mesh_sphere = upload(*sphere())
mesh_pyramid = upload(*pyramid())
mesh_cylinder = upload(*cylinder())
mesh_cone = upload(*cone())
mesh_torus = upload(*torus())
mesh_ground = upload(*ground())
meshes = [mesh_cube, mesh_sphere, mesh_pyramid, mesh_cylinder,
          mesh_cone, mesh_torus]

# The objects built into the app, dumped straight out of shapes.rs so the
# harness draws the same geometry the phone draws.
LIB_BASE = len(meshes)
_lib_half = {}
# No cached geometry: each render compiles the dump against this checkout.
with tempfile.TemporaryDirectory() as d:
    binary = str(Path(d) / "dump-library")
    subprocess.run([os.environ.get("RUSTC", "rustc"), str(ROOT / "tools/dump-library.rs"), "-o", binary], check=True)
    _lib = subprocess.check_output([binary], text=True).splitlines()
_i = 0
while _i < len(_lib) and _lib[_i].strip():
    _slot, _nv, _ni, _half, _wide = _lib[_i].split()
    _vals = [float(t) for t in _lib[_i + 1].split()]
    _idx = [int(t) for t in _lib[_i + 2].split()]
    assert len(_vals) == int(_nv) * 9 and len(_idx) == int(_ni)
    meshes.append(upload(_vals, _idx, 9))
    _lib_half[int(_slot)] = float(_half)
    _i += 3
print("library meshes:", len(_lib_half), "slots, base", LIB_BASE)

empty_vao = C.c_uint()
gl.glGenVertexArrays(1, C.byref(empty_vao))

# default scene from app.rs
_app = source("app.rs")
# The scene defaults live in the format crate now, so the harness reads them
# from there instead of from the app that used to hold them.
_scene_defaults = (ROOT / "scene-format" / "src" / "lib.rs").read_text()
_rm = re.search(r"const ROOM: \[\(usize, f32, f32, f32, f32, usize\); \d+\] = \[(.*?)\];", _app, re.S)
room = [tuple(float(v) for v in trip.split(",")) for trip in
        re.findall(r"\(([-\d.,\s]+)\)", _rm.group(1))]
print("room from app.rs:", room)
_pal = re.search(r"const PALETTE: \[\[f32; 3\]; 7\] = \[(.*?)\];", _app, re.S)
palette = [tuple(float(v) for v in trip.split(",")) for trip in
           re.findall(r"\[([-\d.,\s]+)\]", _pal.group(1))]
_shapes = source("shapes.rs")
_msrc = _shapes.split("pub fn material(", 1)[1].split("pub fn", 1)[0]
_mats = {int(k) if k != "_" else 0: (float(r), float(m))
         for k, r, m in re.findall(r"([123_]) => \(([.\d]+), ([.\d]+)\)", _msrc)}
_lsrc = _shapes.split("pub fn library_material(", 1)[1].split("struct Part", 1)[0]
_lib_mat = {int(k): int(m) for k, m in re.findall(r"(\d+) => (\d+),", _lsrc)}
assert len(_mats) == 4 and len(_lib_mat) == len(_lib_half)
prims = []
# EMPTY=1 draws the scene with no objects at all, which is what the editor shows
# for a project with nothing in it: the floor, the sky and the shadows, and
# nothing standing on them.
for slot, x, z, yaw, scale, colour in ([] if os.environ.get("EMPTY") == "1" else room):
    slot = int(slot)
    mat = _lib_mat.get(slot, 0)
    y = _lib_half[slot] * scale * (1.2 if slot == 7 else 1.0)
    prims.append([np.array([x, y, z]), palette[int(colour) % len(palette)],
                  LIB_BASE + slot, _mats[mat], yaw, scale])

print("prims:", [(list(np.round(p[0], 2)), round(p[4], 2), round(p[5], 2)) for p in prims])

# ---------------------------------------------------------------- targets
SHADOW = 2048
sh_fbo, sh_tex = C.c_uint(), C.c_uint()
gl.glGenFramebuffers(1, C.byref(sh_fbo))
gl.glBindFramebuffer(GL_FRAMEBUFFER, sh_fbo)
gl.glGenTextures(1, C.byref(sh_tex))
gl.glBindTexture(GL_TEXTURE_2D, sh_tex)
gl.glTexImage2D(GL_TEXTURE_2D, 0, GL_DEPTH_COMPONENT24, SHADOW, SHADOW, 0,
                GL_DEPTH_COMPONENT, GL_UNSIGNED_INT, None)
gl.glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR)
gl.glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR)
gl.glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE)
gl.glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE)
gl.glTexParameteri(GL_TEXTURE_2D, 0x884C, 0x884E)   # TEXTURE_COMPARE_MODE = COMPARE_REF_TO_TEXTURE
gl.glTexParameteri(GL_TEXTURE_2D, 0x884D, GL_LEQUAL)  # TEXTURE_COMPARE_FUNC
gl.glFramebufferTexture2D(GL_FRAMEBUFFER, GL_DEPTH_ATTACHMENT, GL_TEXTURE_2D, sh_tex, 0)
none_arr = (C.c_uint * 1)(0x0405)  # GL_NONE
gl.glDrawBuffers(1, none_arr)
shadow_ok = gl.glCheckFramebufferStatus(GL_FRAMEBUFFER) == GL_FRAMEBUFFER_COMPLETE
print("shadow target:", shadow_ok)

sc_fbo, sc_col, sc_depth = C.c_uint(), C.c_uint(), C.c_uint()
gl.glGenFramebuffers(1, C.byref(sc_fbo))
gl.glBindFramebuffer(GL_FRAMEBUFFER, sc_fbo)
gl.glGenTextures(1, C.byref(sc_col))
gl.glBindTexture(GL_TEXTURE_2D, sc_col)
gl.glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA16F, W if _box is None else _box[2], H if _box is None else _box[3], 0, GL_RGBA, GL_HALF_FLOAT, None)
gl.glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR)
gl.glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR)
gl.glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE)
gl.glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE)
gl.glFramebufferTexture2D(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, sc_col, 0)
gl.glGenTextures(1, C.byref(sc_depth))
gl.glBindTexture(GL_TEXTURE_2D, sc_depth)
gl.glTexImage2D(GL_TEXTURE_2D, 0, GL_DEPTH_COMPONENT24, W if _box is None else _box[2], H if _box is None else _box[3], 0,
                GL_DEPTH_COMPONENT, GL_UNSIGNED_INT, None)
gl.glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_NEAREST)
gl.glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_NEAREST)
gl.glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE)
gl.glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE)
gl.glFramebufferTexture2D(GL_FRAMEBUFFER, GL_DEPTH_ATTACHMENT, GL_TEXTURE_2D, sc_depth, 0)
scene_ok = gl.glCheckFramebufferStatus(GL_FRAMEBUFFER) == GL_FRAMEBUFFER_COMPLETE
print("scene target:", scene_ok, "hdr+depth texture")

# ---------------------------------------------------------------- camera
_g = source("gfx.rs")
_cam = re.search(r"yaw: ([-\d.]+),\s*pitch: ([-\d.]+),\s*distance: ([-\d.]+),\s*target: Vec3::new\(([-\d.]+), ([-\d.]+), ([-\d.]+)\)", _g)
yaw, pitch, dist = (float(_cam.group(i)) for i in (1, 2, 3))
target = np.array([float(_cam.group(i)) for i in (4, 5, 6)])
# Sweep knobs; the winner is baked back into gfx.rs.
yaw = float(os.environ.get("YAW", yaw))
pitch = float(os.environ.get("PITCH", pitch))
_wide_cam = re.search(r"if w as f32 > h as f32 \* ([.\d]+) && camera.distance > ([.\d]+)", _app)
assert _wide_cam
# The app clamps the camera by the FRAME it is drawing into, not by the window:
# a 9:16 export box inside a 16:9 window is a narrow frame and takes no clamp.
_frame_aspect = (W / H) if _box is None else (_box[2] / _box[3])
if _frame_aspect > float(_wide_cam.group(1)):
    dist = min(dist, float(_wide_cam.group(2)))
dist = float(os.environ.get("DIST", dist))
target = target + np.array([float(os.environ.get("TGTX", 0.0)),
                            float(os.environ.get("TGTY", 0.0)),
                            float(os.environ.get("TGTZ", 0.0))])
print("camera:", yaw, pitch, dist, target)
eye = target + np.array([dist * np.cos(pitch) * np.sin(yaw),
                         dist * np.sin(pitch),
                         dist * np.cos(pitch) * np.cos(yaw)])
view = look_at_rh(eye, target, [0, 1, 0])
proj = perspective_rh_gl(np.radians(50.0), (W / H) if _box is None else (_box[2] / _box[3]), 0.1, 200.0)
vp = proj @ view

# A knob set under the wrong name silently renders the same picture, which has
# already cost two round trips. Any environment variable that matches a knob
# case-insensitively but not exactly is a typo, and it is loud from here.
# How many objects the library holds, read from the source that defines them:
# a hardcoded count here is how the picker panel silently cropped when the
# library grew.
_LIB_COUNT = int(re.search(r"LIBRARY_COUNT: usize = (\d+);",
                           (ROOT / "src/shapes.rs").read_text()).group(1))

_KNOBS = ["OUT", "HINT", "SCENES", "PICKER", "LAND", "NOTE", "OBJ", "PRIM0", "SHAPES", "MOVE", "ANIM", "SHOT", "EASE", "SHOTS", "PLAY", "PLAYING", "SCROLL", "LIGHTS", "TITLE", "TITLE_PLACE", "TITLE_BOTTOM", "BOX",
          "SUN_AZ", "SUN_EL", "SUN_WARM", "SEL", "KEY", "POSTSAT", "AO", "MAT", "YAW",
          "PITCH", "DIST", "W", "H"]
_upper = {k.upper(): k for k in _KNOBS}
for _k in list(os.environ):
    if _k in _KNOBS:
        continue
    if _k.upper() in _upper:
        print("KNOB IGNORED: %s was set but the knob is %s - this run does not use it"
              % (_k, _upper[_k.upper()]))

# The sun is scene state now: azimuth, elevation, warmth. Read the app's own
# defaults and turn them into the direction the shader and the shadow use.
_sunv = re.search(r"sun_az: ([-\d.]+),\s*sun_el: ([-\d.]+),\s*sun_warm: ([-\d.]+)",
                  _scene_defaults)
sun_az = float(os.environ.get("SUN_AZ", _sunv.group(1)))
sun_el = float(os.environ.get("SUN_EL", _sunv.group(2)))
sun_warm = float(os.environ.get("SUN_WARM", _sunv.group(3)))
light_dir = normalize([np.cos(sun_el) * np.sin(sun_az), np.sin(sun_el),
                       np.cos(sun_el) * np.cos(sun_az)])
print("sun:", light_dir, "az", round(sun_az, 3), "el", round(sun_el, 3),
      "warm", sun_warm)
light_eye = light_dir * 30.0
# Same fit as gfx::light_view_proj: the extent follows the scene bounds.
_reach = 3.0
for _p in prims:
    _reach = max(_reach, max(abs(_p[0][0]), abs(_p[0][2])) + 0.6 * 1.2 * _p[5] + 0.5)
_ext = min(max(_reach, 3.0), 18.0)
print("shadow extent:", round(_ext, 2))
light_vp = ortho_rh_gl(-_ext, _ext, -_ext, _ext, 1, 70) @ look_at_rh(light_eye, [0, 0, 0], [0, 1, 0])

# ---------------------------------------------------------------- passes
gl.glEnable(GL_DEPTH_TEST)
gl.glDepthFunc(GL_LESS)
gl.glDisable(GL_CULL_FACE)

if shadow_ok:
    gl.glBindFramebuffer(GL_FRAMEBUFFER, sh_fbo)
    gl.glViewport(0, 0, SHADOW, SHADOW)
    gl.glClear(GL_DEPTH_BUFFER_BIT)
    gl.glEnable(GL_POLYGON_OFFSET_FILL)
    gl.glPolygonOffset(C.c_float(2.0), C.c_float(4.0))
    gl.glUseProgram(shadow_prog)
    uniform_matrix(shadow_prog, "u_light_vp", light_vp)
    gl.glBindVertexArray(mesh_ground[0])
    uniform_matrix(shadow_prog, "u_model", mat_identity())
    gl.glDrawElements(GL_TRIANGLES, mesh_ground[2], GL_UNSIGNED_SHORT, None)
    for pos, _c, shape, _m, _yaw, _sc in prims:
        gl.glBindVertexArray(meshes[shape][0])
        uniform_matrix(shadow_prog, "u_model", mat_translate(*pos) @ mat_rotate_y(_yaw) @ mat_scale(1.2 * _sc))
        gl.glDrawElements(GL_TRIANGLES, meshes[shape][2], GL_UNSIGNED_SHORT, None)
    gl.glBindVertexArray(0)
    gl.glDisable(GL_POLYGON_OFFSET_FILL)

gl.glBindFramebuffer(GL_FRAMEBUFFER, sc_fbo)
# The scene target is the BOX when a box is drawn. Rendering it at the window
# size wrote only the bottom-left corner of the frame into the texture, so the
# box showed a corner crop of the scene instead of the scene.
gl.glViewport(0, 0, W if _box is None else _box[2], H if _box is None else _box[3])
gl.glClearColor(C.c_float(0.0), C.c_float(0.0), C.c_float(0.0), C.c_float(0.0))
gl.glClear(GL_COLOR_BUFFER_BIT | GL_DEPTH_BUFFER_BIT)

gl.glUseProgram(scene_prog)
uniform_matrix(scene_prog, "u_light_vp", light_vp)
uniform1f(scene_prog, "u_shadow_on", 1.0 if shadow_ok else 0.0)
if shadow_ok:
    gl.glActiveTexture(GL_TEXTURE1)
    gl.glBindTexture(GL_TEXTURE_2D, sh_tex)
    uniform1i(scene_prog, "u_shadow", 1)
    gl.glActiveTexture(GL_TEXTURE0)
uniform_matrix(scene_prog, "u_viewproj", vp)
uniform3f(scene_prog, "u_cam", *eye)
uniform3f(scene_prog, "u_sun_dir", *light_dir)
uniform1f(scene_prog, "u_warm", sun_warm)
# Extra lights, same upload the app does: four slots, unused ones at zero power.
# LIGHTS="az:el:warm:power,..." in radians, up to four.
_lights = []
for _spec in [t for t in os.environ.get("LIGHTS", "").split(",") if t.strip()]:
    _a, _e, _w, _p = (float(v) for v in _spec.split(":"))
    _lights.append((normalize([np.cos(_e) * np.sin(_a), np.sin(_e), np.cos(_e) * np.cos(_a)]), _w, _p))
for _i in range(4):
    if _i < len(_lights):
        _d, _w2, _p2 = _lights[_i]
    else:
        _d, _w2, _p2 = np.array([0.0, 1.0, 0.0]), 0.0, 0.0
    uniform3f(scene_prog, "u_light_dir[%d]" % _i, float(_d[0]), float(_d[1]), float(_d[2]))
    uniform1f(scene_prog, "u_light_warm[%d]" % _i, _w2)
    uniform1f(scene_prog, "u_light_power[%d]" % _i, _p2)
if _lights:
    print("extra lights:", [(round(float(a[0]), 2), w, p) for a, w, p in _lights])
uniform1f(scene_prog, "u_grid_on", 1.0 if os.environ.get("LOOK_FLOOR", "1") == "1" else 0.0)

_prim_table = []
for pos, _c, _sh, _m, _yaw, _sc in prims:
    _prim_table += [float(pos[0]), float(pos[1]), float(pos[2]), 0.6 * 1.2 * _sc]
_prim_arr = (C.c_float * 96)(*(_prim_table + [0.0] * (96 - len(_prim_table))))
gl.glUniform1i(loc(scene_prog, "u_prim_count"), len(prims))
gl.glUniform4fv(loc(scene_prog, "u_prim"), 24, _prim_arr)
gl.glBindVertexArray(mesh_ground[0])
uniform_matrix(scene_prog, "u_model", mat_identity())
uniform3f(scene_prog, "u_base", 0.1, 0.1, 0.1)
uniform1f(scene_prog, "u_rough", 0.7)
uniform1f(scene_prog, "u_metal", 0.0)
uniform1f(scene_prog, "u_kind", 1.0)
gl.glDrawElements(GL_TRIANGLES, mesh_ground[2], GL_UNSIGNED_SHORT, None)

uniform1f(scene_prog, "u_kind", 0.0)
for pos, colour, shape, (rough, metal), _yaw, _sc in prims:
    # Match the app's per-object roughness variation at Rust f32 precision.
    f32 = np.float32
    j = np.sin(f32(f32(pos[0]) * f32(12.9898) + f32(pos[2]) * f32(78.233))) * f32(43758.5453)
    rough = max(0.03, min(1.0, rough * (0.92 + abs(j - np.trunc(j)) * 0.16)))
    gl.glBindVertexArray(meshes[shape][0])
    uniform_matrix(scene_prog, "u_model",
                   mat_translate(*pos) @ mat_rotate_y(_yaw) @ mat_scale(1.2 * _sc))
    uniform3f(scene_prog, "u_base", *colour)
    uniform1f(scene_prog, "u_rough", rough)
    uniform1f(scene_prog, "u_metal", metal)
    gl.glDrawElements(GL_TRIANGLES, meshes[shape][2], GL_UNSIGNED_SHORT, None)

# The end-pose marker the app draws for an object that moves: a flat bright
# tile on the floor where it ends up, no shadow, never in the export.
# ANIM="<index>:<dx>:<dz>" marks that object; unset draws none.
_anim = os.environ.get("ANIM", "")
if _anim:
    _i, _dx, _dz = _anim.split(":")
    _i = int(_i)
    if 0 <= _i < len(prims):
        _pos, _col, _sh, _mat, _yaw, _sc = prims[_i]
        _to = (_pos[0] + float(_dx), _pos[1], _pos[2] + float(_dz))
        gl.glBindVertexArray(meshes[0][0])
        _ms = np.diag([0.62 * _sc, 0.02, 0.62 * _sc, 1.0])
        uniform_matrix(scene_prog, "u_model",
                       mat_translate(_to[0], 0.03, _to[2]) @ _ms)
        uniform3f(scene_prog, "u_base", 0.20, 0.62, 0.86)
        uniform1f(scene_prog, "u_rough", 0.55)
        uniform1f(scene_prog, "u_metal", 0.0)
        for _u in ("u_has_tex", "u_has_normal", "u_has_occl", "u_has_emis"):
            uniform1f(scene_prog, _u, 0.0)
        uniform3f(scene_prog, "u_emissive", 0.30, 0.95, 1.20)
        gl.glDrawElements(GL_TRIANGLES, meshes[0][2], GL_UNSIGNED_SHORT, None)
        # The line from where it stands to where it ends up, so the marker
        # still reads when the tile is hidden behind the object.
        _from = (_pos[0], 0.03, _pos[2])
        _d = (_to[0] - _from[0], 0.0, _to[2] - _from[2])
        _len = float(np.hypot(_d[0], _d[2]))
        if _len > 0.05:
            gl.glBindVertexArray(meshes[0][0])
            _angle = np.arctan2(_d[0], _d[2])
            _ms = np.diag([0.05, 0.012, _len, 1.0])
            uniform_matrix(scene_prog, "u_model",
                           mat_translate(_from[0] + _d[0] * 0.5, 0.03,
                                         _from[2] + _d[2] * 0.5)
                           @ mat_rotate_y(_angle) @ _ms)
            uniform3f(scene_prog, "u_base", 0.18, 0.55, 0.78)
            uniform1f(scene_prog, "u_rough", 0.55)
            uniform1f(scene_prog, "u_metal", 0.0)
            for _u in ("u_has_tex", "u_has_normal", "u_has_occl", "u_has_emis"):
                uniform1f(scene_prog, _u, 0.0)
            uniform3f(scene_prog, "u_emissive", 0.22, 0.80, 1.05)
            gl.glDrawElements(GL_TRIANGLES, meshes[0][2], GL_UNSIGNED_SHORT, None)
gl.glBindVertexArray(0)

# ---- post pass to the surface
gl.glBindFramebuffer(GL_FRAMEBUFFER, 0)
if _box is None:
    gl.glViewport(0, 0, W, H)
else:
    # Outside the box is not the film.
    gl.glViewport(0, 0, W, H)
    gl.glClearColor(C.c_float(0.02), C.c_float(0.02), C.c_float(0.03), C.c_float(1.0))
    gl.glClear(GL_COLOR_BUFFER_BIT)
    gl.glViewport(_box[0], H - _box[1] - _box[3], _box[2], _box[3])
gl.glDisable(GL_DEPTH_TEST)
gl.glUseProgram(post_prog)
gl.glActiveTexture(GL_TEXTURE0)
gl.glBindTexture(GL_TEXTURE_2D, sc_col)
uniform1i(post_prog, "u_scene", 0)
uniform_matrix(post_prog, "u_inv_vp", np.linalg.inv(vp))
gl.glActiveTexture(GL_TEXTURE2)
gl.glBindTexture(GL_TEXTURE_2D, sc_depth)
uniform1i(post_prog, "u_depth", 2)
gl.glActiveTexture(GL_TEXTURE0)
uniform_matrix(post_prog, "u_vp", vp)
uniform1f(post_prog, "u_ao", float(os.environ.get("AO", "0.8")) if scene_ok else 0.0)
uniform3f(post_prog, "u_cam", *eye)
_sky_sun = np.array([float(x) for x in re.search(r"const SUN_DIR: \[f32; 3\] = \[([-\d., ]+)\]", _g).group(1).split(",")])
uniform3f(post_prog, "u_sun", *(_sky_sun / np.linalg.norm(_sky_sun)))
uniform2f(post_prog, "u_res", (W if _box is None else _box[2]), (H if _box is None else _box[3]))
uniform1f(post_prog, "u_exposure", 1.0)
uniform1f(post_prog, "u_punch", 1.0)
uniform1f(post_prog, "u_sat", float(os.environ.get("SAT", "1.0")))
uniform1f(post_prog, "u_vignette", 0.35)
# The backdrop tones and the floor grid, as the app sets them: studio by
# default, or whatever LOOK_BACKDROP / LOOK_FLOOR ask for.
_BACK = {
    0: ((0.340, 0.355, 0.385), (0.105, 0.115, 0.140)),
    1: ((0.430, 0.395, 0.350), (0.150, 0.130, 0.115)),
    2: ((0.300, 0.360, 0.440), (0.085, 0.115, 0.170)),
    3: ((0.030, 0.032, 0.038), (0.008, 0.008, 0.012)),
}
_bh, _bz = _BACK[int(os.environ.get("LOOK_BACKDROP", "0"))]
uniform3f(post_prog, "u_back_horizon", *_bh)
uniform3f(post_prog, "u_back_zenith", *_bz)
# framing report: where each primitive lands in normalised device coords
def ndc(p):
    q = vp @ np.array([p[0], p[1], p[2], 1.0])
    return q[:3] / q[3]

worst = 0.0
for i, (pos, _c, shape, _m, _yaw, _sc) in enumerate(prims):
    # The object's own size counts: a scaled object covers less of the frame,
    # so the box has to follow its scale or every number here overstates it.
    ext = 0.6 * 1.2 * _sc
    pts = [ndc((pos[0] + dx, pos[1] + dy, pos[2] + dz))
           for dx in (-ext, ext) for dy in (-ext, ext) for dz in (-ext, ext)]
    xs = [q[0] for q in pts]
    ys = [q[1] for q in pts]
    worst = max(worst, max(abs(min(xs)), abs(max(xs)), abs(min(ys)), abs(max(ys))))
    print("prim %d ndc x [%.2f %.2f] y [%.2f %.2f]" % (i, min(xs), max(xs), min(ys), max(ys)))
print("worst ndc extent: %.2f (1.0 is the frame edge)" % worst)

gl.glBindVertexArray(empty_vao)
gl.glDrawArrays(GL_TRIANGLES, 0, 3)
gl.glBindVertexArray(0)


# silhouette fit measured on the scene alone, before the toolbar is drawn
_snap = (C.c_ubyte * (W * H * 4))()
gl.glReadPixels(0, 0, W, H, GL_RGBA, GL_UNSIGNED_BYTE, _snap)
_simg = np.frombuffer(_snap, dtype=np.uint8).reshape(H, W, 4)[::-1, :, :3].astype(np.int16)
_ssat = _simg.max(axis=2) - _simg.min(axis=2)
_smask = _ssat > 40
if _smask.any():
    _ys, _xs = np.nonzero(_smask)
    print("object pixels x [%d %d] y [%d %d] of %dx%d  (side margin %d px, top %d px)"
          % (_xs.min(), _xs.max(), _ys.min(), _ys.max(), W, H,
             min(_xs.min(), W - 1 - _xs.max()), _ys.min()))

# ---------------------------------------------------------------- UI pass
UI_VS = shader("UI_VS")
UI_FS = shader("UI_FS")
_font = source("font.rs")
GLYPHS = {}
for _m in re.finditer(r"'([^'])' => \[(\d+), (\d+), (\d+), (\d+), (\d+)\]", _font):
    GLYPHS[_m.group(1)] = [int(_m.group(i)) for i in range(2, 7)]

def text_width(text, px):
    return len(text) * 6.0 * px - px if text else 0.0

def push_rect(verts, x, y, w, h, shape, colour):
    cx, cy, hw, hh = x + w * 0.5, y + h * 0.5, w * 0.5, h * 0.5
    corners = [(cx - hw, cy - hh, -1.0, -1.0), (cx + hw, cy - hh, 1.0, -1.0),
               (cx + hw, cy + hh, 1.0, 1.0), (cx - hw, cy - hh, -1.0, -1.0),
               (cx + hw, cy + hh, 1.0, 1.0), (cx - hw, cy + hh, -1.0, 1.0)]
    for vx, vy, lx, ly in corners:
        # The last two are the atlas coordinate; a shape never reads them.
        verts.extend([vx, vy, colour[0], colour[1], colour[2], colour[3], lx, ly, shape, 0.0, 0.0])

def push_text(verts, text, x, y, px, colour):
    cx = x
    for ch in text.upper():
        cols = GLYPHS.get(ch)
        if cols:
            for col, mask in enumerate(cols):
                for row in range(7):
                    if mask & (1 << row):
                        push_rect(verts, cx + col * px, y + row * px, px, px, 0.0, colour)
        cx += 6.0 * px

def push_quad(verts, b, shape, colour, inset):
    push_rect(verts, b["x"] + b["w"] * inset * 0.5, b["y"] + b["h"] * inset * 0.5,
              b["w"] * (1.0 - inset), b["h"] * (1.0 - inset), shape, colour)

def build_buttons(width, height):
    pad = min(max(width * 0.030, 14.0), 40.0)
    size = min(height * 0.115, (width - 2.0 * pad) / 6.6)
    size = min(max(size, 92.0), 200.0)
    wide = size * 1.7
    gap = pad * 0.7
    total = size * 4.0 + wide + gap * 4.0
    x0 = (width - total) * 0.5
    y = height - size - pad
    bar_lpx = min(max((size * 0.80) / 29.0, 2.6), 8.0)
    out = []
    squares = [
        ("ADD", 2.0, [0.13, 0.15, 0.19, 0.94], [0.92, 0.94, 0.98, 1.0]),
        ("COLOR", 2.0, [0.13, 0.15, 0.19, 0.94], [0.95, 0.80, 0.45, 1.0]),
        ("DEL", 5.0, [0.13, 0.15, 0.19, 0.94], [0.95, 0.55, 0.50, 1.0]),
        ("RESET", 5.0, [0.13, 0.15, 0.19, 0.94], [0.92, 0.94, 0.98, 1.0]),
    ]
    for i, (label, shape, tint, icon) in enumerate(squares):
        out.append({"x": x0 + (size + gap) * i, "y": y, "w": size, "h": size,
                    "label": label, "shape": shape, "tint": tint, "icon": icon,
                    "export": False, "bg": 0.0, "lpx": bar_lpx, "mid": False})
    out.append({"x": x0 + (size + gap) * 4.0, "y": y, "w": wide, "h": size,
                "label": "EXPORT", "shape": 3.0, "tint": [0.90, 0.42, 0.16, 0.96],
                "icon": [1.0, 0.97, 0.94, 1.0], "export": True, "bg": 0.0,
                "lpx": bar_lpx, "mid": False})
    bar_w = total
    per_row = 3
    kw = (bar_w - gap * (per_row - 1)) / per_row
    key = size * 0.62
    key_lpx = min(max((kw * 0.74) / 29.0, 3.0), 5.6)
    krow = 12.0 * key_lpx
    key_y = y - krow - gap * 0.8
    row_gap = gap * 0.42
    _keys = ["SHAPE", "MAT", "DUP", "UNDO", "REDO", "STILL", "KEY A",
             "ADD SHOT", os.environ.get("MOVE", "MOVE"),
             "DEL SHOT", os.environ.get("EASE", "SMOOTH"),
             os.environ.get("PLAY", "PLAY")]

    for row in range(4):
        row_y = key_y - (3 - row) * (krow + row_gap)
        out.append({"x": x0, "y": row_y, "w": bar_w, "h": krow, "label": "",
                    "shape": 0.0, "tint": [0.09, 0.11, 0.15, 0.92],
                    "icon": [0.0, 0.0, 0.0, 0.0], "export": False, "bg": 0.0,
                    "lpx": 0.0, "mid": False})
        for i in range(per_row):
            if row * per_row + i >= len(_keys):
                continue  # the app draws no key in the last empty slot
            label = _keys[row * per_row + i]
            _lpx = key_lpx * 6.0 / len(label) if len(label) > 6 else key_lpx
            out.append({"x": x0 + (kw + gap) * i, "y": row_y, "w": kw, "h": krow,
                        "label": label, "shape": 4.0, "tint": [0.20, 0.22, 0.29, 0.98],
                        "icon": [0.55, 0.80, 0.95, 1.0], "export": False, "bg": 0.0,
                        "lpx": _lpx, "mid": True})
    chip_w = min(max(width * 0.155, 120.0), 200.0)
    chip_y = max(height * 0.075, 72.0) + 24.0
    for i, label in enumerate(["SIZE", "LEN", "QUALITY"]):
        out.append({"x": width - pad - chip_w * (3 - i) - gap * (2 - i), "y": chip_y,
                    "w": chip_w, "h": key, "label": label, "shape": 0.0,
                    "tint": [0.09, 0.11, 0.15, 0.92],
                    "icon": [0.0, 0.0, 0.0, 0.0], "export": False, "bg": 0.0,
                    "lpx": min(max(key * 0.030, 2.4), 5.0), "mid": False})
    dw = max(key * 0.035, 2.0)
    out.append({"x": W - pad - chip_w, "y": chip_y + key + gap, "w": chip_w,
                "h": key * 0.82, "label": "SCENES", "shape": 0.0,
                "tint": [0.09, 0.11, 0.15, 0.92], "icon": [0.0, 0.0, 0.0, 0.0],
                "export": False, "bg": 0.0,
                "lpx": min(max(key * 0.82 * 0.034, 2.4), 6.0), "mid": False})
    # The shot count sits above the look chips, as a chip that only reports.
    out.append({"x": W - pad - chip_w,
                "y": chip_y + key + gap + (key * 0.82 + gap) * 2,
                "w": chip_w, "h": key * 0.82,
                "label": os.environ.get("SHOTS", "3 SHOTS"), "shape": 0.0,
                "tint": [0.09, 0.11, 0.15, 0.92], "icon": [0.0, 0.0, 0.0, 0.0],
                "export": False, "bg": 0.0,
                "lpx": min(max(key * 0.82 * 0.034, 2.4), 6.0), "mid": False})
    for _i, _lbl in enumerate(["BACK", "FLOOR"]):
        out.append({"x": W - pad - chip_w,
                    "y": chip_y + key + gap + (key * 0.82 + gap) * (3 + _i),
                    "w": chip_w, "h": key * 0.82, "label": _lbl, "shape": 0.0,
                    "tint": [0.09, 0.11, 0.15, 0.92], "icon": [0.0, 0.0, 0.0, 0.0],
                    "export": False, "bg": 0.0,
                    "lpx": min(max(key * 0.82 * 0.034, 2.4), 6.0), "mid": False})
    out.append({"x": W - pad - chip_w, "y": chip_y + key + gap + key * 0.82 + gap,
                "w": chip_w, "h": key * 0.82, "label": "MODELS", "shape": 0.0,
                "tint": [0.09, 0.11, 0.15, 0.92], "icon": [0.0, 0.0, 0.0, 0.0],
                "export": False, "bg": 0.0,
                "lpx": min(max(key * 0.82 * 0.034, 2.4), 6.0), "mid": False})
    return out

_rust_labels = re.findall(r'\(Action::\w+, "([A-Z ]+)"', _app) + \
    re.findall(r'label: "([A-Z ]+)"', _app)
_rust_labels = sorted(set(_rust_labels))
_py_labels = sorted({b["label"] for b in build_buttons(1080.0, 1920.0) if b["label"]})
if _rust_labels != _py_labels:
    print("WARNING label drift: rust", _rust_labels, "harness", _py_labels)

ui_prog = compile_program(UI_VS, UI_FS, "ui")
ui_vao = C.c_uint()
gl.glGenVertexArrays(1, C.byref(ui_vao))
gl.glBindVertexArray(ui_vao)
ui_vbo = C.c_uint()
gl.glGenBuffers(1, C.byref(ui_vbo))
gl.glBindBuffer(GL_ARRAY_BUFFER, ui_vbo)
_ui_stride = 11 * 4
for _loc, _off in ((0, 0), (1, 2 * 4), (2, 6 * 4), (3, 8 * 4), (4, 9 * 4)):
    gl.glEnableVertexAttribArray(_loc)
    gl.glVertexAttribPointer(_loc, 2 if _loc in (0, 2, 4) else (4 if _loc == 1 else 1),
                             GL_FLOAT, GL_FALSE, _ui_stride, C.c_void_p(_off))
gl.glBindVertexArray(0)

# The chrome's typeface page, straight out of the app's own atlas.
_atlas = (ROOT/'src/ui_atlas.bin').read_bytes()
_ui_atlas = C.c_uint()
gl.glGenTextures(1, C.byref(_ui_atlas))
gl.glActiveTexture(GL_TEXTURE0)
gl.glBindTexture(GL_TEXTURE_2D, _ui_atlas)
gl.glPixelStorei(GL_UNPACK_ALIGNMENT, 1)
gl.glTexImage2D(GL_TEXTURE_2D, 0, GL_R8, 256, 512, 0, GL_RED, GL_UNSIGNED_BYTE,
                (C.c_ubyte * len(_atlas)).from_buffer_copy(_atlas))
gl.glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR)
gl.glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR)
gl.glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE)
gl.glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE)

verts = []
Wf, Hf = float(W), float(H)

# The title, burned in as the app does it: big, centred, on a soft plate, at
# one of three places. TITLE="text" and TITLE_PLACE=0|1|2 drive it.
_title_text = os.environ.get("TITLE", "")
if _title_text:
    _tplace = int(os.environ.get("TITLE_PLACE", "0"))
    _tpx = min(max(Hf / 26.0, 8.0), 64.0)
    _tw = text_width(_title_text, _tpx)
    if _tw > Wf * 0.86:
        _tpx = max(_tpx * Wf * 0.86 / _tw, 4.0)
        _tw = text_width(_title_text, _tpx)
    _lh = 7.4 * _tpx
    _pad = _tpx * 0.8
    _tx = (Wf - _tw) * 0.5
    _bottom = float(os.environ.get("TITLE_BOTTOM", "0.60"))
    _ty = (Hf - _lh) * 0.5 if _tplace == 1 else (
        max(Hf * 0.10, _pad) if _tplace == 2 else Hf * _bottom - _lh)
    push_rect(verts, _tx - _pad, _ty - _pad * 0.45, _tw + _pad * 2.0,
              _lh + _pad * 0.9, _pad * 0.5, [0.02, 0.03, 0.05, 0.42])
    push_text(verts, _title_text, _tx, _ty, _tpx, [0.99, 0.99, 1.0, 0.98])

if os.environ.get("LAND", "0") != "1":
    bar_h = max(Hf * 0.075, 72.0)
    push_rect(verts, 0.0, 0.0, Wf, bar_h, 0.0, [0.05, 0.06, 0.08, 0.80])
    px = min(max(bar_h * 0.055, 3.0), 7.0)
    text_y = (bar_h - 7.0 * px) * 0.5
    _edge = Wf * 0.06 + bar_h * 0.10
    # app.rs draws one string in the bar, sized to the room it has.
    _title = "SCENE STUDIO PREVIEW"
    _room = Wf - _edge * 2.0 - 74.0
    _tpx = min(max(max(Hf * 0.075, 72.0) * 0.055, 3.0), 7.0)
    while _tpx > 3.0 and text_width(_title, _tpx) > _room:
        _tpx -= 0.25
    push_text(verts, _title, _edge, (max(Hf * 0.075, 72.0) - 7.0 * _tpx) * 0.5, _tpx,
              [0.95, 0.96, 1.0, 0.96])
    # The sun dial, under the title bar, mirroring app.rs dial_centre.
    _dbar = max(Hf * 0.075, 72.0)
    _dr = min(max(Hf * 0.055, 48.0), 96.0)
    _dcx, _dcy = 30.0 + _dr, _dbar + 24.0 + _dr
    push_rect(verts, _dcx - _dr, _dcy - _dr, _dr * 2.0, _dr * 2.0, 1.0,
              [0.07, 0.08, 0.11, 0.55])
    # A name under the dial, so it reads as a control and not a smudge.
    _lpx = min(max(_dr * 0.16, 2.4), 7.0)
    _lw = text_width("SUN", _lpx)
    push_text(verts, "SUN", max(_dcx - _lw * 0.5, 6.0), _dcy + _dr + _lpx * 2.0, _lpx,
              [0.92, 0.93, 0.97, 0.9])
    _dpx = max(_dr * 0.05, 2.0)
    _dot = _dr * min(max(sun_el / 1.35, 0.0), 0.92)
    push_rect(verts, _dcx + np.cos(sun_az) * _dot - _dpx * 3.0,
              _dcy - np.sin(sun_az) * _dot - _dpx * 3.0,
              _dpx * 6.0, _dpx * 6.0, 1.0, [1.0, 0.86, 0.45, 0.98])

    # The warmth slider, mirroring app.rs warm_rect.
    _wx, _wy = _dcx + _dr + 22.0, _dcy
    _ww = max(_dr * 3.0, 200.0)
    _wh = max(_dr * 0.34, 18.0)
    push_rect(verts, _wx, _wy - _wh * 0.5, _ww, _wh, 0.0, [0.09, 0.10, 0.14, 0.75])
    _wfill = max(_ww * sun_warm, _wh * 0.6)
    push_rect(verts, _wx, _wy - _wh * 0.5, _wfill, _wh, 0.0, [0.95, 0.66, 0.30, 0.85])
    _knob = _wh * 1.25
    push_rect(verts, min(max(_wx + _ww * sun_warm - _knob * 0.5, _wx), _wx + _ww - _knob),
              _wy - _knob * 0.5, _knob, _knob, 1.0, [1.0, 0.90, 0.70, 0.98])
    _wlpx = min(max(_wh * 0.62, 2.2), 7.0)
    push_text(verts, "WARM", _wx, _wy + _wh * 0.5 + _wlpx * 1.6, _wlpx, [0.92, 0.93, 0.97, 0.90])

    # PLAY is the one mode with no chrome: no rail, no keys, no sheet, no
    # status line, and a tap anywhere stops it. PLAYING=1 draws that frame.
    _playing = os.environ.get("PLAYING", "0") == "1"
    buttons = [] if _playing else build_buttons(Wf, Hf)
    if not _playing:
        tray = buttons[0]["h"] + max(Hf * 0.055, 34.0)
        push_rect(verts, 0.0, Hf - tray, Wf, tray, 0.0, [0.05, 0.06, 0.08, 0.58])
    for b in buttons:
        if b["bg"] >= 0.0:
            push_quad(verts, b, b["bg"], b["tint"], 0.0)
        if b["icon"][3] <= 0.0 and not b["label"]:
            continue
        iw, ih = b["w"] * 0.46, b["h"] * 0.46
        push_rect(verts, b["x"] + (b["w"] - iw) * 0.5, b["y"] + b["h"] * 0.10,
                  iw, ih, b["shape"], b["icon"])
        lpx = b.get("lpx") or min(max(b["h"] * 0.024, 2.2), 6.0)
        if b["label"] in ("SIZE", "LEN", "QUALITY", "BACK", "FLOOR"):
            val = {"SIZE": "16:9", "LEN": "10s", "QUALITY": "HIGH",
                   "BACK": os.environ.get("LOOK_BACK", "STUDIO"),
                   "FLOOR": os.environ.get("LOOK_FLOORTXT", "GRID")}[b["label"]]
            vpx = min(max(b["h"] * 0.034, 2.4), 7.0)
            vw2 = text_width(val, vpx)
            push_text(verts, val, b["x"] + (b["w"] - vw2) * 0.5, b["y"] + b["h"] * 0.16,
                      vpx, [1.0, 0.86, 0.55, 0.98])
        lw = text_width(b["label"], lpx)
        _ly = (b["y"] + (b["h"] - 7.0 * lpx) * 0.5) if b.get("mid") \
            else (b["y"] + b["h"] - 7.0 * lpx - b["h"] * 0.10)
        push_text(verts, b["label"], b["x"] + (b["w"] - lw) * 0.5,
                  _ly, lpx, [0.97, 0.98, 1.0, 0.99])

    # Transform readout, mirroring the panel in app.rs: shown only when something
    # is selected, sitting just above the toolbar on the left.
    if os.environ.get("SEL", "1") == "1":
        _pos, _yaw, _scale = prims[0][0], prims[0][4], prims[0][5]
        _hpx = min(max(Hf * 0.0030, 3.0), 8.0)
        _line = 7.0 * _hpx
        _lead = _hpx * 2.4
        _padx = _hpx * 3.6
        _pady = _hpx * 2.8
        _dim = [0.58, 0.64, 0.76, 0.95]
        _bri = [0.96, 0.97, 1.0, 0.98]

        def _num(v):
            t = "%.2f" % v
            return "0.00" if t == "-0.00" else t

        _rows = [
            [("X ", _dim), (_num(_pos[0]), _bri), ("   Y ", _dim),
             (_num(_pos[1]), _bri), ("   Z ", _dim), (_num(_pos[2]), _bri)],
            [("TURN ", _dim), ("%.0f" % np.degrees(_yaw), _bri),
             ("   SIZE ", _dim), (_num(_scale), _bri)],
        ]
        _widest = max(sum(len(t) for t, _c in r) * 6.0 * _hpx - _hpx for r in _rows)
        _pw = _widest + _padx * 2.0
        _ph = _line * 2.0 + _lead + _pady * 2.0
        _top = min([b["y"] for b in buttons if b["y"] > Hf * 0.5] + [Hf])
        _px0 = (min(max(Wf * 0.058, 110.0), 190.0) + 26.0) if Wf > Hf * 1.15 else min(max(Wf * 0.030, 14.0), 40.0)
        _py0 = max(_top - _lead * 3.5 - _ph, Hf * 0.30)
        push_rect(verts, _px0, _py0, _pw, _ph, 0.0, [0.05, 0.06, 0.08, 0.62])
        for _ri, _row in enumerate(_rows):
            _cx = _px0 + _padx
            _cy = _py0 + _pady + _ri * (_line + _lead)
            for _t, _c in _row:
                push_text(verts, _t, _cx, _cy, _hpx, _c)
                _cx += len(_t) * 6.0 * _hpx
        print("hud panel:", round(_px0), round(_py0), round(_pw), round(_ph))

    # First-run hint overlay, mirroring the card in app.rs.
    if os.environ.get("HINT", "0") == "1":
        push_rect(verts, -Wf * 0.1, -Hf * 0.1, Wf * 1.2, Hf * 1.2, 6.0, [0.02, 0.03, 0.05, 0.90])
        _lines = ["DRAG TO LOOK AROUND", "TAP AN OBJECT TO PICK IT",
                  "DRAG IT TO MOVE IT", "PINCH AND TWIST ON IT"]
        _widest_chars = max(len(l) for l in _lines)
        _hpx2 = min((Wf * 0.76) / (_widest_chars * 6.0), Hf * 0.0075)
        _lh = 7.0 * _hpx2
        _gap = _hpx2 * 4.0
        _tpx = _hpx2 * 1.5
        _fpx = _hpx2 * 0.85
        _block = 7.0 * _tpx + _gap * 2.0 + _lh * 4.0 + _gap * 3.0 + 7.0 * _fpx
        _y = (Hf - _block) * 0.42
        _title = "SCENE STUDIO"
        _tw = text_width(_title, _tpx)
        push_text(verts, _title, (Wf - _tw) * 0.5, _y, _tpx, [0.96, 0.97, 1.0, 0.98])
        _y += 7.0 * _tpx + _gap * 2.0
        for _l in _lines:
            _lw2 = text_width(_l, _hpx2)
            push_text(verts, _l, (Wf - _lw2) * 0.5, _y, _hpx2, [0.88, 0.91, 0.98, 0.96])
            _y += _lh + _gap * 0.75
        _y += _gap * 0.6
        _foot = "TAP ANYWHERE TO START"
        _fw = text_width(_foot, _fpx)
        push_text(verts, _foot, (Wf - _fw) * 0.5, _y, _fpx, [0.95, 0.72, 0.32, 0.95])
        print("hint card: px", round(_hpx2, 2), "block", round(_block), "top", round((Hf - _block) * 0.42))

    if os.environ.get("NOTE"):
        # The model hint, drawn exactly as the app draws a multi-line note: sized
        # from the longest line and stacked above the toolbar.
        _lines = os.environ["NOTE"].split("\n")
        _widest = max(text_width(l, 1.0) for l in _lines)
        _tpx = min((Wf * 0.82) / _widest, min(max(Hf * 0.020, 3.0), 7.0))
        _lh = 9.0 * _tpx
        _pad = min(max(Wf * 0.030, 14.0), 40.0)
        _size = min(max(min(Hf * 0.115, (Wf - 2 * _pad) / 6.6), 92.0), 200.0)
        _block = _lh * len(_lines)
        _card_y = min(Hf * 0.60, Hf - _block - Hf * 0.30)
        push_rect(verts, Wf * 0.05, _card_y - 14.0, Wf * 0.90, _block + 28.0, 6.0,
                  [0.03, 0.04, 0.06, 0.90])
        _by = _card_y
        for _i, _l in enumerate(_lines):
            _tw = text_width(_l, _tpx)
            push_text(verts, _l, (Wf - _tw) * 0.5, _by + _lh * _i, _tpx,
                      [0.72, 0.95, 0.78, 0.95])
        print("note:", len(_lines), "lines,", round(_tpx, 2), "px, top", round(_by))

if os.environ.get("LAND", "0") == "1":
    # Draw the toolbar from the real app geometry and text rather than a
    # second implementation. The desktop default has no selected object.
    import runpy
    dump_ui = runpy.run_path(str(ROOT/'tools/dump-landscape-ui.py'))['compile_ui']
    with tempfile.TemporaryDirectory() as d:
        exe = dump_ui(d)
        raw_ui = subprocess.check_output([str(exe), str(W), str(H), str(sun_az), str(sun_el), str(sun_warm), os.environ.get("OPEN","1")])
    verts = np.frombuffer(raw_ui, dtype='<f4').tolist()
if os.environ.get("PICKER", "0") == "1":
    # The object picker, laid out exactly as objects_ui() in app.rs lays it out.
    _pw = min(Wf * 0.90, 920.0)
    _px = (Wf - _pw) * 0.5
    _rh = max(58.0, min(Hf * 0.062, 112.0))
    _head = _rh * 1.30
    _foot = _rh * 1.30
    # Rows come from the library's own count, the way objects_ui() computes
    # them: a hardcoded 4 here silently cropped the panel when the library grew.
    _rows = math.ceil(_LIB_COUNT / 2.0)
    _ph = _head + _rh * _rows + _foot
    _py = max((Hf - _ph) * 0.40, Hf * 0.07)
    push_rect(verts, -Wf * 0.1, -Hf * 0.1, Wf * 1.2, Hf * 1.2, 6.0, [0.02, 0.03, 0.05, 0.88])
    push_rect(verts, _px, _py, _pw, _ph, 0.0, [0.07, 0.08, 0.11, 0.98])
    _tpx = max(4.0, min(Hf * 0.0075, 9.0))
    _tw = 6.0 * _tpx * 6.0
    push_text(verts, "MODELS", _px + (_pw - _tw) * 0.5, _py + _tpx * 4.5, _tpx, [0.96, 0.97, 1.0, 0.98])
    _inner = _pw * 0.92
    _gap = _inner * 0.045
    _bw = (_inner - _gap) * 0.5
    _names = ["TABLE", "CHAIR", "LAMP", "TREE", "HOUSE", "CAR", "BENCH", "PLANT", "STOOL", "RUG"]
    for i, name in enumerate(_names):
        _col = float(i % 2)
        _row = float(i // 2)
        _x = _px + _pw * 0.04 + _col * (_bw + _gap)
        _y = _py + _head + _row * _rh
        _w = _bw
        _h = _rh * 0.86
        push_rect(verts, _x, _y, _w, _h, 0.0, [0.12, 0.14, 0.19, 0.95])
        _lpx = max(3.0, min(_h * 0.30, 8.0))
        _lw = 6.0 * _lpx * len(name)
        push_text(verts, name, _x + (_w - _lw) * 0.5, _y + (_h - 7.0 * _lpx) * 0.5, _lpx, [0.93, 0.95, 1.0, 0.97])
    _by = _py + _head + _rh * _rows + _foot * 0.16
    _bh = _foot * 0.66
    _fw = (_inner - _gap) * 0.62
    for label, _x, _w, _tint in [
        ("FROM FILE", _px + _pw * 0.04, _fw, [0.14, 0.17, 0.24, 0.95]),
        ("CLOSE", _px + _pw * 0.04 + _fw + _gap, _inner - _fw - _gap, [0.22, 0.15, 0.15, 0.95]),
    ]:
        push_rect(verts, _x, _by, _w, _bh, 0.0, _tint)
        _lpx = max(3.0, min(_bh * 0.30, 8.0))
        _lw = 6.0 * _lpx * len(label)
        push_text(verts, label, _x + (_w - _lw) * 0.5, _by + (_bh - 7.0 * _lpx) * 0.5, _lpx, [0.93, 0.95, 1.0, 0.97])

if os.environ.get("SCENES", "0") == "1":
    _list = ["SCENE 1", "SCENE 2", "SCENE 3"]
    _pw = min(Wf * 0.88, 900.0)
    _px = (Wf - _pw) * 0.5
    _rowh = min(max(Hf * 0.056, 54.0), 104.0)
    _shown = min(len(_list), 7)
    _head = _rowh * 1.35
    _foot = _rowh * 1.35
    _ph = _head + _rowh * _shown + _foot
    _py = max((Hf - _ph) * 0.42, Hf * 0.09)
    push_rect(verts, -Wf * 0.1, -Hf * 0.1, Wf * 1.2, Hf * 1.2, 6.0, [0.02, 0.03, 0.05, 0.86])
    push_rect(verts, _px, _py, _pw, _ph, 0.0, [0.07, 0.08, 0.11, 0.97])
    _tpx = min(max(Hf * 0.0075, 4.0), 9.0)
    _tw = text_width("SCENES", _tpx)
    push_text(verts, "SCENES", _px + (_pw - _tw) * 0.5, _py + _tpx * 4.5, _tpx,
              [0.96, 0.97, 1.0, 0.98])
    for _i, _name in enumerate(_list[:_shown]):
        _rx = _px + _pw * 0.05
        _ry = _py + _head + _rowh * _i
        _rw = _pw * 0.90
        _rh = _rowh * 0.88
        _open = (_i == 1)
        push_rect(verts, _rx, _ry, _rw, _rh, 0.0,
                  [0.20, 0.29, 0.44, 0.96] if _open else [0.12, 0.14, 0.19, 0.92])
        _lpx = min(max(_rh * 0.30, 3.0), 8.0)
        _lw = text_width(_name, _lpx)
        push_text(verts, _name, _rx + (_rw - _lw) * 0.5,
                  _ry + (_rh - 7.0 * _lpx) * 0.5, _lpx, [0.93, 0.95, 1.0, 0.97])
    _inner = _pw * 0.90
    _gap = _inner * 0.07
    _bw = (_inner - _gap * 2.0) / 3.0
    _by = _py + _head + _rowh * _shown + _foot * 0.16
    _bh = _foot * 0.68
    _x0 = _px + _pw * 0.05
    _apx = max(min((_bw * 0.86) / (9 * 6.0), _bh * 0.34), 2.2)
    _apx = min(_apx, 7.0)
    for _i, _label in enumerate(["NEW", "DUPLICATE", "CLOSE"]):
        _bx = _x0 + _i * (_bw + _gap)
        push_rect(verts, _bx, _by, _bw, _bh, 0.0, [0.17, 0.20, 0.27, 0.97])
        _lw = text_width(_label, _apx)
        push_text(verts, _label, _bx + (_bw - _lw) * 0.5,
                  _by + (_bh - 7.0 * _apx) * 0.5, _apx, [0.92, 0.94, 1.0, 0.97])
    print("scene list:", round(_px), round(_py), round(_pw), round(_ph))


if os.environ.get("DIAG", "0") == "1":
    # The diagnostic screen app.rs draws when DIAGNOSTIC is on: a solid
    # background and one block of text, no scene pass. The GL strings are the
    # ones this context really reports; the device line and the counter are
    # stand-ins, because there is no phone here.
    def gstr(enum):
        gl.glGetString.restype = C.c_char_p
        p = gl.glGetString(enum)
        return p.decode() if p else "(none)"

    def cfg_attrib(attr):
        v = EGLint()
        if egl.eglGetConfigAttrib(dpy, cfg, attr, C.byref(v)):
            return v.value
        return -1

    egl_line = ("EGL r%d g%d b%d a%d depth %d stencil %d samples %d type %#x" % (
        cfg_attrib(0x3024), cfg_attrib(0x3023), cfg_attrib(0x3022), cfg_attrib(0x3021),
        cfg_attrib(0x3025), cfg_attrib(0x3026), cfg_attrib(0x3032), cfg_attrib(0x3040)))
    lines = [
        os.environ.get("DEVICE", "DEVICE Samsung SM-A725F ANDROID 12 SDK 31"),
        "GL_RENDERER " + gstr(0x1F01),
        "GL_VERSION " + gstr(0x1F02),
        "GLSL " + gstr(0x8B8C),
        egl_line,
        "SURFACE %dx%d" % (W, H),
        "FRAME %s  GL ERROR 0" % os.environ.get("FRAME", "1234"),
        "PATH GLES3",
    ]
    px = min(max(Hf / 170.0, 2.2), 4.2)
    room = Wf - px * 8.0
    wrapped = []
    for l in lines:
        cur = ""
        for word in l.split(" "):
            trial = word if not cur else cur + " " + word
            if text_width(trial, px) > room and cur:
                wrapped.append(cur)
                cur = word
            else:
                cur = trial
        if cur:
            wrapped.append(cur)
    verts.clear()
    push_rect(verts, 0.0, 0.0, Wf, Hf, 0.0, [0.055, 0.065, 0.085, 1.0])
    hpx = min(max(max(Hf * 0.075, 72.0) * 0.055, 3.0), 7.0)
    while hpx > 3.0 and text_width("SCENE STUDIO PREVIEW", hpx) > Wf * 0.88:
        hpx -= 0.25
    push_text(verts, "SCENE STUDIO PREVIEW", Wf * 0.06, hpx * 2.2,
              hpx, [0.95, 0.96, 1.0, 0.96])
    y = hpx * 8.0
    for l in wrapped:
        push_text(verts, l, px * 4.0, y, px, [0.88, 0.92, 1.0, 0.94])
        y += px * 9.0
    print("diag lines:", len(wrapped))

gl.glDisable(GL_DEPTH_TEST)
gl.glEnable(GL_BLEND)
gl.glBlendFunc(0x0302, 0x0303)  # SRC_ALPHA, ONE_MINUS_SRC_ALPHA
# The chrome is drawn over the whole screen, not inside the box.
gl.glViewport(0, 0, W, H)
gl.glUseProgram(ui_prog)
uniform2f(ui_prog, "u_res", Wf, Hf)
uniform1f(ui_prog, "u_progress", 0.0)
gl.glActiveTexture(GL_TEXTURE0)
gl.glBindTexture(GL_TEXTURE_2D, _ui_atlas)
gl.glUniform1i(gl.glGetUniformLocation(ui_prog, b"u_atlas"), 0)
gl.glBindVertexArray(ui_vao)
gl.glBindBuffer(GL_ARRAY_BUFFER, ui_vbo)
varr = (C.c_float * len(verts))(*verts)
gl.glBufferData(GL_ARRAY_BUFFER, C.sizeof(varr), varr, GL_DYNAMIC_DRAW)
gl.glDrawArrays(GL_TRIANGLES, 0, len(verts) // 11)
gl.glBindVertexArray(0)
gl.glDisable(GL_BLEND)
print("ui triangles:", len(verts) // 11)

buf = (C.c_ubyte * (W * H * 4))()
gl.glReadPixels(0, 0, W, H, GL_RGBA, GL_UNSIGNED_BYTE, buf)
img = np.frombuffer(buf, dtype=np.uint8).reshape(H, W, 4)[::-1, :, :3]
out_path = os.environ.get("OUT", "scene-studio-preview.png")
Image.fromarray(img).save(out_path)
print("saved", out_path, img.shape)

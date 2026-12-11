"""Render one textured model through the app's own scene shaders, headless.

Compiles SCENE_VS/SCENE_FS lifted from src/gfx.rs against a surfaceless EGL
context on mesa, so the pixels come from the same GLSL the phone runs.
"""
import ctypes as C, os, re, struct, sys
from pathlib import Path
import numpy as np
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
W, H = 900, 900

egl = C.CDLL('libEGL.so.1'); gles = C.CDLL('libGLESv2.so.2')
egl.eglGetProcAddress.restype = C.c_void_p
def sym(name):
    p = egl.eglGetProcAddress(name.encode())
    return C.CFUNCTYPE(C.c_void_p)(p) if False else p

# EGL setup
EGL_PLATFORM_SURFACELESS_MESA = 0x31DD
egl.eglGetPlatformDisplayEXT = C.CFUNCTYPE(C.c_void_p, C.c_uint, C.c_void_p, C.c_void_p)(
    egl.eglGetProcAddress(b'eglGetPlatformDisplayEXT'))
egl.eglGetPlatformDisplayEXT.restype = C.c_void_p
egl.eglGetPlatformDisplayEXT.argtypes = [C.c_uint, C.c_void_p, C.c_void_p]
egl.eglInitialize.restype = C.c_uint
egl.eglInitialize.argtypes = [C.c_void_p, C.POINTER(C.c_int), C.POINTER(C.c_int)]
egl.eglBindAPI.argtypes = [C.c_uint]
egl.eglChooseConfig.restype = C.c_uint
egl.eglChooseConfig.argtypes = [C.c_void_p, C.POINTER(C.c_int), C.POINTER(C.c_void_p), C.c_int, C.POINTER(C.c_int)]
egl.eglCreateContext.restype = C.c_void_p
egl.eglCreateContext.argtypes = [C.c_void_p, C.c_void_p, C.c_void_p, C.POINTER(C.c_int)]
egl.eglMakeCurrent.restype = C.c_uint
egl.eglMakeCurrent.argtypes = [C.c_void_p, C.c_void_p, C.c_void_p, C.c_void_p]
dpy = egl.eglGetPlatformDisplayEXT(EGL_PLATFORM_SURFACELESS_MESA, None, None)
print('display', hex(dpy) if dpy else None)
major, minor = C.c_int(), C.c_int()
assert egl.eglInitialize, 'eglInitialize failed'
assert egl.eglBindAPI(0x30A0)
cfg_attr = (C.c_int * 5)(0x3040, 0x40, 0x3033, 0x0, 0x3038)  # RENDERABLE_TYPE=ES3, SURFACE_TYPE=0
cfg = C.c_void_p(); n = C.c_int()
egl.eglChooseConfig(dpy, cfg_attr, C.byref(cfg), 1, C.byref(n))
print('configs', n.value, cfg.value)
ctx_attr = (C.c_int * 3)(0x3098, 3, 0x3038)
ctx = egl.eglCreateContext(dpy, cfg, None, ctx_attr)
assert ctx, 'no context'
assert egl.eglMakeCurrent(dpy, None, None, ctx), 'makeCurrent failed'

gl = gles
def fn(name, restype, *args):
    f = getattr(gl, name); f.restype = restype; f.argtypes = list(args); return f
glCreateShader = fn('glCreateShader', C.c_uint, C.c_uint)
glShaderSource = fn('glShaderSource', None, C.c_uint, C.c_int, C.POINTER(C.c_char_p), C.c_void_p)
glCompileShader = fn('glCompileShader', None, C.c_uint)
glGetShaderiv = fn('glGetShaderiv', None, C.c_uint, C.c_uint, C.POINTER(C.c_int))
glGetShaderInfoLog = fn('glGetShaderInfoLog', None, C.c_uint, C.c_int, C.POINTER(C.c_int), C.c_char_p)
glCreateProgram = fn('glCreateProgram', C.c_uint)
glAttachShader = fn('glAttachShader', None, C.c_uint, C.c_uint)
glLinkProgram = fn('glLinkProgram', None, C.c_uint)
glUseProgram = fn('glUseProgram', None, C.c_uint)
glGetUniformLocation = fn('glGetUniformLocation', C.c_int, C.c_uint, C.c_char_p)
glGenFramebuffers = fn('glGenFramebuffers', None, C.c_int, C.POINTER(C.c_uint))
glBindFramebuffer = fn('glBindFramebuffer', None, C.c_uint, C.c_uint)
glGenRenderbuffers = fn('glGenRenderbuffers', None, C.c_int, C.POINTER(C.c_uint))
glBindRenderbuffer = fn('glBindRenderbuffer', None, C.c_uint, C.c_uint)
glRenderbufferStorage = fn('glRenderbufferStorage', None, C.c_uint, C.c_uint, C.c_int, C.c_int)
glFramebufferRenderbuffer = fn('glFramebufferRenderbuffer', None, C.c_uint, C.c_uint, C.c_uint, C.c_uint)
glCheckFramebufferStatus = fn('glCheckFramebufferStatus', C.c_uint, C.c_uint)
glViewport = fn('glViewport', None, C.c_int, C.c_int, C.c_int, C.c_int)
glClearColor = fn('glClearColor', None, C.c_float, C.c_float, C.c_float, C.c_float)
glClear = fn('glClear', None, C.c_uint)
glReadPixels = fn('glReadPixels', None, C.c_int, C.c_int, C.c_int, C.c_int, C.c_uint, C.c_uint, C.c_void_p)
glUniform1f = fn('glUniform1f', None, C.c_int, C.c_float)
glUniform1i = fn('glUniform1i', None, C.c_int, C.c_int)
glUniform3f = fn('glUniform3f', None, C.c_int, C.c_float, C.c_float, C.c_float)
glUniformMatrix4fv = fn('glUniformMatrix4fv', None, C.c_int, C.c_int, C.c_ubyte, C.POINTER(C.c_float))
glGenBuffers = fn('glGenBuffers', None, C.c_int, C.POINTER(C.c_uint))
glBindBuffer = fn('glBindBuffer', None, C.c_uint, C.c_uint)
glBufferData = fn('glBufferData', None, C.c_uint, C.c_ssize_t, C.c_void_p, C.c_uint)
glGenVertexArrays = fn('glGenVertexArrays', None, C.c_int, C.POINTER(C.c_uint))
glBindVertexArray = fn('glBindVertexArray', None, C.c_uint)
glEnableVertexAttribArray = fn('glEnableVertexAttribArray', None, C.c_uint)
glVertexAttribPointer = fn('glVertexAttribPointer', None, C.c_uint, C.c_int, C.c_uint, C.c_int, C.c_int, C.c_void_p)
glDrawElements = fn('glDrawElements', None, C.c_uint, C.c_int, C.c_uint, C.c_void_p)
glGenTextures = fn('glGenTextures', None, C.c_int, C.POINTER(C.c_uint))
glBindTexture = fn('glBindTexture', None, C.c_uint, C.c_uint)
glActiveTexture = fn('glActiveTexture', None, C.c_uint)
glTexImage2D = fn('glTexImage2D', None, C.c_uint, C.c_int, C.c_int, C.c_int, C.c_int, C.c_uint, C.c_uint, C.c_void_p)
glTexParameteri = fn('glTexParameteri', None, C.c_uint, C.c_uint, C.c_int)
glEnable = fn('glEnable', None, C.c_uint)
glDisable = fn('glDisable', None, C.c_uint)

def compile_shader(src, kind):
    sh = glCreateShader(kind)
    buf = C.c_char_p(src.encode())
    glShaderSource(sh, 1, C.byref(buf), None)
    glCompileShader(sh)
    ok = C.c_int()
    glGetShaderiv(sh, 0x8B81, C.byref(ok))
    if not ok.value:
        log = C.create_string_buffer(8192)
        glGetShaderInfoLog(sh, 8192, None, log)
        raise SystemExit('shader failed:\n' + log.value.decode())
    return sh

src = (ROOT / 'src/gfx.rs').read_text()
vs = re.search(r'const SCENE_VS: &str = r#"(.*?)"#;', src, re.S).group(1)
fs = re.search(r'const SCENE_FS: &str = r#"(.*?)"#;', src, re.S).group(1)
prog = glCreateProgram()
glAttachShader(prog, compile_shader(vs, 0x8B31))
glAttachShader(prog, compile_shader(fs, 0x8B30))
glLinkProgram(prog)
glUseProgram(prog)

# geometry + texture from the model, via the app's own reader
import subprocess
out = subprocess.run([sys.executable, str(ROOT / 'tools/glb-desktop.py'), sys.argv[1]],
                     capture_output=True, text=True)
if out.returncode != 0:
    raise SystemExit(out.stdout + out.stderr)
print(out.stdout.strip())

verts = np.fromfile('/tmp/glb_verts.bin', np.float32)
idx = np.fromfile('/tmp/glb_idx.bin', np.uint16)
rgba = np.array(Image.open('/tmp/glb_image.bin').convert('RGBA'))

glGenTextures(1, C.byref((t := C.c_uint())))
glBindTexture(0x0DE1, t.value)
glTexImage2D(0x0DE1, 0, 0x8058, rgba.shape[1], rgba.shape[0], 0, 0x1908, 0x1401, rgba.ctypes.data)
glTexParameteri(0x0DE1, 0x2801, 0x2601)  # LINEAR
glTexParameteri(0x0DE1, 0x2800, 0x2601)
glTexParameteri(0x0DE1, 0x2802, 0x812F)  # CLAMP_TO_EDGE
glTexParameteri(0x0DE1, 0x2803, 0x812F)

vao = C.c_uint(); glGenVertexArrays(1, C.byref(vao)); glBindVertexArray(vao.value)
vbo = C.c_uint(); glGenBuffers(1, C.byref(vbo)); glBindBuffer(0x8892, vbo.value)
glBufferData(0x8892, verts.nbytes, verts.ctypes.data, 0x88E4)
stride = 11 * 4
for loc, size, off in ((0, 3, 0), (1, 3, 12), (2, 3, 24), (3, 2, 36)):
    glEnableVertexAttribArray(loc)
    glVertexAttribPointer(loc, size, 0x1406, 0, stride, C.c_int(off))
ibo = C.c_uint(); glGenBuffers(1, C.byref(ibo)); glBindBuffer(0x8893, ibo.value)
glBufferData(0x8893, idx.nbytes, idx.ctypes.data, 0x88E4)

fb = C.c_uint(); glGenFramebuffers(1, C.byref(fb)); glBindFramebuffer(0x8D40, fb.value)
rb = C.c_uint(); glGenRenderbuffers(1, C.byref(rb)); glBindRenderbuffer(0x8D41, rb.value)
glRenderbufferStorage(0x8D41, 0x8058, W, H)
glFramebufferRenderbuffer(0x8D40, 0x8CE0, 0x8D41, rb.value)
assert glCheckFramebufferStatus(0x8D40) == 0x8CD5, 'framebuffer incomplete'

def U(n): return glGetUniformLocation(prog, n.encode())
# Look from the front, slightly above; model rotated a little so two faces show.
import math
def perspective(fovy, aspect, near, far):
    f = 1 / math.tan(fovy / 2)
    return np.array([[f/aspect,0,0,0],[0,f,0,0],[0,0,(far+near)/(near-far),(2*far*near)/(near-far)],[0,0,-1,0]], np.float32)
def look(eye, ctr, up):
    f = np.array(ctr) - np.array(eye); f = f/np.linalg.norm(f)
    u = np.array(up, float); s = np.cross(f, u); s /= np.linalg.norm(s); u = np.cross(s, f)
    m = np.eye(4, dtype=np.float32)
    m[0,:3]=s; m[1,:3]=u; m[2,:3]=-f
    m[0,3]=-s@eye; m[1,3]=-u@eye; m[2,3]=f@eye
    return m
vp = perspective(math.radians(40), W/H, 0.1, 100) @ look((1.9,1.5,2.6), (0,0,0), (0,1,0))
model = np.eye(4, dtype=np.float32)
glUniformMatrix4fv(U('u_viewproj'), 1, 0, vp.astype(np.float32).ctypes.data_as(C.POINTER(C.c_float)))
glUniformMatrix4fv(U('u_model'), 1, 0, model.ctypes.data_as(C.POINTER(C.c_float)))
glUniformMatrix4fv(U('u_light_vp'), 1, 0, vp.astype(np.float32).ctypes.data_as(C.POINTER(C.c_float)))
glUniform3f(U('u_cam'), 1.9, 1.5, 2.6)
glUniform3f(U('u_base'), 1.0, 1.0, 1.0)
glUniform1f(U('u_rough'), 0.55)
glUniform1f(U('u_metal'), 0.0)
glUniform1f(U('u_kind'), 0.0)
glUniform1f(U('u_shadow_on'), 0.0)
glUniform1f(U('u_warm'), 0.5)
glUniform3f(U('u_sun_dir'), 0.4, 0.8, 0.45)
glUniform1i(U('u_prim_count'), 0)
glUniform1i(U('u_has_tex'), 1)
glUniform1i(U('u_albedo'), 0)
glActiveTexture(0x84C0)
glEnable(0x0B71)  # depth test
glViewport(0, 0, W, H)
glClearColor(0.16, 0.17, 0.19, 1.0)
glClear(0x4000 | 0x100)
glDrawElements(0x0004, idx.size, 0x1403, None)

buf = np.empty((H, W, 4), np.uint8)
glReadPixels(0, 0, W, H, 0x1908, 0x1401, buf.ctypes.data)
img = Image.fromarray(np.flipud(buf[:, :, :3]))
out_path = sys.argv[2] if len(sys.argv) > 2 else '/tmp/shader-frame.png'
img.save(out_path)
print('wrote', out_path, img.size, 'non-background pixels:',
      int((np.abs(img.astype(int) - np.array([41,43,48])).sum(axis=2) > 12).sum()))

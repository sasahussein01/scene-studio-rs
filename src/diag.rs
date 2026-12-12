//! The diagnostics screen, done where drawing provably works.
//!
//! The editor is a NativeActivity: its window surface is what our EGL context
//! swaps into, and the framework's views draw into that same window. Our own
//! output overwrites them every frame, so nothing the editor paints as a view
//! can be read while the editor is failing. The home screen is plain Java views
//! with no GL at all, which is why it has been on screen all along.
//!
//! This module produces the text that screen shows: what the build is, what the
//! device says about GL, whether the editor's own shaders compile and link on
//! this GPU, and the last lines of the native log. The probe is the important
//! one: it answers "do the shaders work here" without opening the editor.

use std::ffi::c_void;

use crate::trace;

type EGLint = i32;
type EGLDisplay = *mut c_void;
type EGLConfig = *mut c_void;
type EGLSurface = *mut c_void;
type EGLContext = *mut c_void;

const EGL_NONE: EGLint = 0x3038;
const EGL_SURFACE_TYPE: EGLint = 0x3033;
const EGL_PBUFFER_BIT: EGLint = 0x0001;
const EGL_RENDERABLE_TYPE: EGLint = 0x3040;
const EGL_OPENGL_ES3_BIT: EGLint = 0x0040;
const EGL_OPENGL_ES2_BIT: EGLint = 0x0004;
const EGL_CONTEXT_CLIENT_VERSION: EGLint = 0x3098;
const EGL_WIDTH: EGLint = 0x3057;
const EGL_HEIGHT: EGLint = 0x3056;
const EGL_RED_SIZE: EGLint = 0x3024;
const EGL_GREEN_SIZE: EGLint = 0x3023;
const EGL_BLUE_SIZE: EGLint = 0x3022;
const EGL_ALPHA_SIZE: EGLint = 0x3021;
const EGL_DEPTH_SIZE: EGLint = 0x3025;

#[link(name = "EGL")]
extern "C" {
    fn eglGetDisplay(display_id: *mut c_void) -> EGLDisplay;
    fn eglInitialize(dpy: EGLDisplay, major: *mut EGLint, minor: *mut EGLint) -> u32;
    fn eglChooseConfig(
        dpy: EGLDisplay,
        attribs: *const EGLint,
        configs: *mut EGLConfig,
        size: EGLint,
        count: *mut EGLint,
    ) -> u32;
    fn eglCreatePbufferSurface(
        dpy: EGLDisplay,
        config: EGLConfig,
        attribs: *const EGLint,
    ) -> EGLSurface;
    fn eglCreateContext(
        dpy: EGLDisplay,
        config: EGLConfig,
        share: EGLContext,
        attribs: *const EGLint,
    ) -> EGLContext;
    fn eglMakeCurrent(dpy: EGLDisplay, draw: EGLSurface, read: EGLSurface, ctx: EGLContext) -> u32;
    fn eglDestroySurface(dpy: EGLDisplay, surface: EGLSurface) -> u32;
    fn eglDestroyContext(dpy: EGLDisplay, ctx: EGLContext) -> u32;
    fn eglGetError() -> EGLint;
    fn eglGetProcAddress(name: *const std::ffi::c_char) -> *const c_void;
}

fn egl_hex(code: EGLint) -> String {
    format!("0x{:04X} ({})", code, crate::egl::error_name(code))
}

/// Compiles one pair of shaders the way the renderer does, and reports the
/// driver's own log when it fails. Nothing is drawn: a pbuffer needs no window
/// and no activity, so this cannot be broken by the thing it is diagnosing.
fn compile_pair(gl: &glow::Context, label: &str, vs: &str, fs: &str, out: &mut String) {
    use glow::HasContext;
    unsafe {
        let mut ok = true;
        let mut make = |kind: u32, src: &str, which: &str| -> Option<glow::Shader> {
            let sh = match gl.create_shader(kind) {
                Ok(s) => s,
                Err(e) => {
                    out.push_str(&format!("{} {}: create failed: {}\n", label, which, e));
                    ok = false;
                    return None;
                }
            };
            gl.shader_source(sh, src);
            gl.compile_shader(sh);
            if !gl.get_shader_compile_status(sh) {
                out.push_str(&format!(
                    "{} {} FAILED\n{}\n",
                    label,
                    which,
                    gl.get_shader_info_log(sh)
                ));
                gl.delete_shader(sh);
                ok = false;
                return None;
            }
            Some(sh)
        };
        let v = make(glow::VERTEX_SHADER, vs, "vertex");
        let f = make(glow::FRAGMENT_SHADER, fs, "fragment");
        if let (Some(v), Some(f)) = (v, f) {
            match gl.create_program() {
                Ok(p) => {
                    gl.attach_shader(p, v);
                    gl.attach_shader(p, f);
                    gl.link_program(p);
                    if gl.get_program_link_status(p) {
                        out.push_str(&format!("{} ok\n", label));
                    } else {
                        out.push_str(&format!(
                            "{} LINK FAILED\n{}\n",
                            label,
                            gl.get_program_info_log(p)
                        ));
                        ok = false;
                    }
                    gl.delete_program(p);
                }
                Err(e) => {
                    out.push_str(&format!("{} program failed: {}\n", label, e));
                    ok = false;
                }
            }
        }
        if let Some(v) = v {
            gl.delete_shader(v);
        }
        if let Some(f) = f {
            gl.delete_shader(f);
        }
        let _ = ok;
    }
}

/// Everything the diagnostic screen shows, as plain lines.
pub fn report() -> String {
    let mut out = String::new();
    out.push_str(&format!("Scene Studio {}\n", env!("CARGO_PKG_VERSION")));
    out.push_str(&format!("ABI {}\n", std::env::consts::ARCH));
    out.push_str(&format!("library loaded: yes (this text is from it)\n"));
    out.push_str(&format!(
        "build profile: {}\n",
        if cfg!(debug_assertions) { "debug" } else { "release" }
    ));
    out.push_str(&format!("log (internal): {}\n", trace::log_path_text()));
    out.push_str(&format!("log (external): {}\n", trace::mirror_path_text()));
    out.push_str(&format!("stage reached: {}\n", crate::stage::get()));
    match crate::stage::last_panic() {
        Some(p) => out.push_str(&format!("last panic at: {}\n", p)),
        None => out.push_str("last panic at: none\n"),
    }
    out.push_str("\n-- GL, from a headless context --\n");
    out.push_str(&probe());
    out.push_str("\n-- native log, last lines --\n");
    out.push_str(&trace::tail(24));
    out
}

/// A pbuffer context, the GL strings, and the editor's own shaders compiled on
/// this device. Returns the whole thing as text; every failure is a sentence
/// rather than a missing line.
pub fn probe() -> String {
    let mut out = String::new();
    unsafe {
        let dpy = eglGetDisplay(std::ptr::null_mut());
        if dpy.is_null() {
            return "EGL: no display\n".to_string();
        }
        let (mut major, mut minor) = (0 as EGLint, 0 as EGLint);
        if eglInitialize(dpy, &mut major, &mut minor) == 0 {
            return format!("EGL: initialize failed, {}\n", egl_hex(eglGetError()));
        }
        out.push_str(&format!("EGL {}.{}\n", major, minor));

        let mut cfg: EGLConfig = std::ptr::null_mut();
        let mut count: EGLint = 0;
        for (label, client) in [("ES3", EGL_OPENGL_ES3_BIT), ("ES2", EGL_OPENGL_ES2_BIT)] {
            let attribs: [EGLint; 15] = [
                EGL_SURFACE_TYPE,
                EGL_PBUFFER_BIT,
                EGL_RENDERABLE_TYPE,
                client,
                EGL_RED_SIZE,
                8,
                EGL_GREEN_SIZE,
                8,
                EGL_BLUE_SIZE,
                8,
                EGL_ALPHA_SIZE,
                8,
                EGL_DEPTH_SIZE,
                24,
                EGL_NONE,
            ];
            cfg = std::ptr::null_mut();
            count = 0;
            let ok = eglChooseConfig(dpy, attribs.as_ptr(), &mut cfg, 1, &mut count);
            if ok != 0 && count > 0 && !cfg.is_null() {
                out.push_str(&format!("config: {} with a pbuffer\n", label));
                break;
            }
            out.push_str(&format!("config: {} refused\n", label));
            cfg = std::ptr::null_mut();
        }
        if cfg.is_null() {
            out.push_str("EGL: no config for a pbuffer\n");
            return out;
        }
        let surf_attribs: [EGLint; 5] = [EGL_WIDTH, 64, EGL_HEIGHT, 64, EGL_NONE];
        let surface = eglCreatePbufferSurface(dpy, cfg, surf_attribs.as_ptr());
        if surface.is_null() {
            out.push_str(&format!(
                "EGL: pbuffer surface failed, {}\n",
                egl_hex(eglGetError())
            ));
            return out;
        }
        let ctx_attribs: [EGLint; 3] = [EGL_CONTEXT_CLIENT_VERSION, 3, EGL_NONE];
        let context = eglCreateContext(dpy, cfg, std::ptr::null_mut(), ctx_attribs.as_ptr());
        let (context, version) = if context.is_null() {
            out.push_str(&format!(
                "EGL: ES3 context failed, {}\n",
                egl_hex(eglGetError())
            ));
            let a2: [EGLint; 3] = [EGL_CONTEXT_CLIENT_VERSION, 2, EGL_NONE];
            (
                eglCreateContext(dpy, cfg, std::ptr::null_mut(), a2.as_ptr()),
                2,
            )
        } else {
            (context, 3)
        };
        if context.is_null() {
            out.push_str(&format!(
                "EGL: no context at all, {}\n",
                egl_hex(eglGetError())
            ));
            eglDestroySurface(dpy, surface);
            return out;
        }
        if eglMakeCurrent(dpy, surface, surface, context) == 0 {
            out.push_str(&format!(
                "EGL: make current failed, {}\n",
                egl_hex(eglGetError())
            ));
            eglDestroyContext(dpy, context);
            eglDestroySurface(dpy, surface);
            return out;
        }
        out.push_str(&format!("context: ES{}\n", version));

        // The same loader the editor uses, so the same function table.
        let gl = crate::egl::load_gl();
        {
            use glow::HasContext;
            out.push_str(&format!("GL_VERSION {}\n", gl.get_parameter_string(glow::VERSION)));
            out.push_str(&format!("GL_RENDERER {}\n", gl.get_parameter_string(glow::RENDERER)));
            out.push_str(&format!("GL_VENDOR {}\n", gl.get_parameter_string(glow::VENDOR)));
            out.push_str(&format!(
                "GLSL {}\n",
                gl.get_parameter_string(glow::SHADING_LANGUAGE_VERSION)
            ));
        }
        out.push_str("\n-- the editor's shaders, compiled here --\n");
        compile_pair(
            &gl,
            "scene",
            crate::gfx::SCENE_VS,
            crate::gfx::SCENE_FS,
            &mut out,
        );
        compile_pair(
            &gl,
            "shadow",
            crate::gfx::SHADOW_VS,
            crate::gfx::SHADOW_FS,
            &mut out,
        );
        compile_pair(&gl, "post", crate::gfx::POST_VS, crate::gfx::POST_FS, &mut out);
        compile_pair(&gl, "ui", crate::gfx::UI_VS, crate::gfx::UI_FS, &mut out);

        // The display is the process-wide default one, shared with the editor.
        // eglTerminate on it would take the editor's context down with this
        // screen, so it is never called here: the context and surface this
        // probe made are destroyed, and nothing else.
        eglMakeCurrent(dpy, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
        eglDestroyContext(dpy, context);
        eglDestroySurface(dpy, surface);
    }
    out
}

/// The JNI entry the home screen calls. Returns the whole report as a String.
#[no_mangle]
pub extern "system" fn Java_com_mostafa_scenestudiorust_HomeActivity_nativeDiagnostics(
    env: *mut c_void,
    _class: *mut c_void,
) -> jni::sys::jstring {
    let text = report();
    trace::line("diagnostics requested from the home screen");
    let mut env = match unsafe { jni::JNIEnv::from_raw(env as *mut jni::sys::JNIEnv) } {
        Ok(e) => e,
        Err(_) => return std::ptr::null_mut(),
    };
    match env.new_string(text) {
        Ok(s) => s.into_raw() as jni::sys::jstring,
        Err(_) => std::ptr::null_mut(),
    }
}

/// Keeps the EGL symbol referenced on builds where the probe is not called, so
/// a missing symbol is a link error rather than a surprise on a phone.
#[allow(dead_code)]
fn keep_symbols() {
    unsafe {
        let _ = eglGetProcAddress(std::ptr::null());
    }
}

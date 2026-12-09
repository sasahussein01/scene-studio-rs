//! Minimal EGL + GLES bindings. Android only, so the libraries are linked
//! directly instead of being loaded at runtime.

use std::ffi::{c_char, c_void, CString};

use crate::trace;

pub type EGLint = i32;
pub type EGLDisplay = *mut c_void;
pub type EGLConfig = *mut c_void;
pub type EGLSurface = *mut c_void;
pub type EGLContext = *mut c_void;

pub const EGL_NONE: EGLint = 0x3038;
const EGL_RENDERABLE_TYPE: EGLint = 0x3040;
const EGL_OPENGL_ES3_BIT: EGLint = 0x0040;
const EGL_OPENGL_ES2_BIT: EGLint = 0x0004;
const EGL_SURFACE_TYPE: EGLint = 0x3033;
const EGL_WINDOW_BIT: EGLint = 0x0004;
const EGL_RED_SIZE: EGLint = 0x3024;
const EGL_GREEN_SIZE: EGLint = 0x3023;
const EGL_BLUE_SIZE: EGLint = 0x3022;
const EGL_ALPHA_SIZE: EGLint = 0x3021;
const EGL_DEPTH_SIZE: EGLint = 0x3025;
const EGL_CONTEXT_CLIENT_VERSION: EGLint = 0x3098;
const EGL_WIDTH: EGLint = 0x3057;
const EGL_HEIGHT: EGLint = 0x3056;

#[link(name = "EGL")]
extern "C" {
    fn eglGetDisplay(display_id: *mut c_void) -> EGLDisplay;
    fn eglInitialize(dpy: EGLDisplay, major: *mut EGLint, minor: *mut EGLint) -> u32;
    fn eglChooseConfig(
        dpy: EGLDisplay,
        attrib_list: *const EGLint,
        configs: *mut EGLConfig,
        config_size: EGLint,
        num_config: *mut EGLint,
    ) -> u32;
    fn eglCreateContext(
        dpy: EGLDisplay,
        config: EGLConfig,
        share: EGLContext,
        attribs: *const EGLint,
    ) -> EGLContext;
    fn eglCreateWindowSurface(
        dpy: EGLDisplay,
        config: EGLConfig,
        win: *mut c_void,
        attribs: *const EGLint,
    ) -> EGLSurface;
    fn eglMakeCurrent(dpy: EGLDisplay, draw: EGLSurface, read: EGLSurface, ctx: EGLContext) -> u32;
    fn eglSwapBuffers(dpy: EGLDisplay, surface: EGLSurface) -> u32;
    fn eglGetProcAddress(name: *const c_char) -> *const c_void;
    fn eglDestroySurface(dpy: EGLDisplay, surface: EGLSurface) -> u32;
    fn eglDestroyContext(dpy: EGLDisplay, ctx: EGLContext) -> u32;
    fn eglTerminate(dpy: EGLDisplay) -> u32;
    fn eglQuerySurface(dpy: EGLDisplay, surface: EGLSurface, attr: EGLint, value: *mut EGLint) -> u32;
    fn eglPresentationTimeANDROID(dpy: EGLDisplay, surface: EGLSurface, time: i64) -> u32;
}

pub struct Egl {
    pub display: EGLDisplay,
    pub config: EGLConfig,
    pub context: EGLContext,
    /// 3 when the context is GLES3, 2 when we had to fall back.
    pub mode: u32,
}

impl Egl {
    pub fn new() -> Option<Egl> {
        unsafe {
            let display = eglGetDisplay(std::ptr::null_mut());
            if display.is_null() {
                trace::line("eglGetDisplay failed");
                return None;
            }
            let (mut major, mut minor) = (0, 0);
            if eglInitialize(display, &mut major, &mut minor) == 0 {
                trace::line("eglInitialize failed");
                return None;
            }
            trace::line(&format!("EGL {}.{} initialised", major, minor));

            // Ask for GLES3 first. If the driver will not give a config or a
            // context, drop to GLES2 and let the renderer decide what it can
            // do, rather than closing the app.
            for (label, renderable, version) in [
                ("GLES3", EGL_OPENGL_ES3_BIT, 3),
                ("GLES2", EGL_OPENGL_ES2_BIT, 2),
            ] {
                let attribs = [
                    EGL_RENDERABLE_TYPE,
                    renderable,
                    EGL_SURFACE_TYPE,
                    EGL_WINDOW_BIT,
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
                let mut config: EGLConfig = std::ptr::null_mut();
                let mut count: EGLint = 0;
                let ok = eglChooseConfig(display, attribs.as_ptr(), &mut config, 1, &mut count);
                if ok == 0 || count == 0 {
                    trace::line(&format!("no EGL config for {}", label));
                    continue;
                }
                let ctx_attribs = [EGL_CONTEXT_CLIENT_VERSION, version, EGL_NONE];
                let context =
                    eglCreateContext(display, config, std::ptr::null_mut(), ctx_attribs.as_ptr());
                if context.is_null() {
                    trace::line(&format!("eglCreateContext failed for {}", label));
                    continue;
                }
                trace::line(&format!("EGL context created on the {} path", label));
                return Some(Egl {
                    display,
                    config,
                    context,
                    mode: version as u32,
                });
            }
            trace::line("no usable EGL context");
            None
        }
    }

    pub fn create_window_surface(&self, window: *mut c_void) -> EGLSurface {
        unsafe {
            eglCreateWindowSurface(self.display, self.config, window, [EGL_NONE].as_ptr())
        }
    }

    pub fn make_current(&self, surface: EGLSurface) -> bool {
        unsafe { eglMakeCurrent(self.display, surface, surface, self.context) != 0 }
    }

    pub fn release_current(&self) {
        unsafe {
            eglMakeCurrent(
                self.display,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
        }
    }

    pub fn swap(&self, surface: EGLSurface) {
        unsafe {
            eglSwapBuffers(self.display, surface);
        }
    }

    pub fn presentation_time(&self, surface: EGLSurface, nanos: i64) {
        unsafe {
            eglPresentationTimeANDROID(self.display, surface, nanos);
        }
    }

    pub fn surface_size(&self, surface: EGLSurface) -> (i32, i32) {
        let mut w: EGLint = 0;
        let mut h: EGLint = 0;
        unsafe {
            eglQuerySurface(self.display, surface, EGL_WIDTH, &mut w);
            eglQuerySurface(self.display, surface, EGL_HEIGHT, &mut h);
        }
        (w.max(1), h.max(1))
    }

    pub fn destroy_surface(&self, surface: EGLSurface) {
        unsafe {
            eglDestroySurface(self.display, surface);
        }
    }

    pub fn teardown(&self) {
        unsafe {
            eglMakeCurrent(
                self.display,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            eglDestroyContext(self.display, self.context);
            eglTerminate(self.display);
        }
    }
}

/// Builds the GL function table. `eglGetProcAddress` is only required to
/// answer for extensions, and a few drivers answer nothing else, so fall back
/// to the symbol in the linked GLES library.
pub fn load_gl() -> glow::Context {
    unsafe {
        glow::Context::from_loader_function(|name| {
            let c = match CString::new(name) {
                Ok(c) => c,
                Err(_) => return std::ptr::null(),
            };
            let direct = eglGetProcAddress(c.as_ptr());
            if !direct.is_null() {
                return direct;
            }
            libc::dlsym(libc::RTLD_DEFAULT, c.as_ptr()) as *const c_void
        })
    }
}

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
/// The pixel format a config can present to, as the driver names it. The value
/// is the platform's own pixel format constant, which is the same number
/// `ANativeWindow_setBuffersGeometry` takes.
const EGL_NATIVE_VISUAL_ID: EGLint = 0x302E;
const EGL_STENCIL_SIZE: EGLint = 0x3026;
const EGL_SAMPLES: EGLint = 0x3032;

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
    fn eglSwapInterval(dpy: EGLDisplay, interval: EGLint) -> u32;
    fn eglGetProcAddress(name: *const c_char) -> *const c_void;
    fn eglGetConfigAttrib(
        dpy: EGLDisplay,
        config: EGLConfig,
        attribute: EGLint,
        value: *mut EGLint,
    ) -> u32;
    fn eglDestroySurface(dpy: EGLDisplay, surface: EGLSurface) -> u32;
    fn eglDestroyContext(dpy: EGLDisplay, ctx: EGLContext) -> u32;
    fn eglTerminate(dpy: EGLDisplay) -> u32;
    fn eglQuerySurface(dpy: EGLDisplay, surface: EGLSurface, attr: EGLint, value: *mut EGLint) -> u32;
    fn eglPresentationTimeANDROID(dpy: EGLDisplay, surface: EGLSurface, time: i64) -> u32;
    fn eglGetError() -> EGLint;
}

/// Reads and clears every pending EGL error. `eglGetError` reports the oldest
/// error not yet read, so an error left behind by earlier setup work would be
/// blamed on whatever call is read next. Call this immediately before the call
/// whose error matters.
pub fn drain_errors() {
    unsafe {
        for _ in 0..8 {
            if eglGetError() == 0x3000 {
                break;
            }
        }
    }
}

/// The EGL error the last call left, as a number. Read it immediately after
/// that call: a null surface on its own says nothing about which of the
/// several ways the call failed.
pub fn last_error() -> EGLint {
    unsafe { eglGetError() }
}

/// The name of an EGL error, spaced so the app's own font can draw it.
pub fn error_name(code: EGLint) -> &'static str {
    match code {
        0x3000 => "NO ERROR",
        0x3001 => "NOT INITIALISED",
        0x3002 => "BAD ACCESS",
        0x3003 => "BAD ALLOC",
        0x3004 => "BAD ATTRIBUTE",
        0x3005 => "BAD CONFIG",
        0x3006 => "BAD CONTEXT",
        0x3007 => "BAD CURRENT SURFACE",
        0x3008 => "BAD DISPLAY",
        0x3009 => "BAD MATCH",
        0x300A => "BAD NATIVE PIXMAP",
        0x300B => "BAD NATIVE WINDOW",
        0x300C => "BAD PARAMETER",
        0x300D => "BAD SURFACE",
        0x300E => "CONTEXT LOST",
        _ => "UNKNOWN ERROR",
    }
}

pub struct Egl {
    pub display: EGLDisplay,
    pub config: EGLConfig,
    pub context: EGLContext,
    /// 3 when the context is GLES3, 2 when we had to fall back.
    pub mode: u32,
    /// The pixel format this config presents to, as the driver reports it.
    /// Zero when the driver would not say.
    pub visual_id: EGLint,
}

impl Egl {
    /// A context on a config that presents to the 32-bit format: the normal
    /// case.
    pub fn new() -> Option<Egl> {
        Egl::matching(8, 8, 8, 8, 24)
    }

    /// A context on a config that presents to the 16-bit format, for a window
    /// that is in it. Some phones hand the activity a 565 window, and a config
    /// that only presents to 8888 cannot attach a surface to it; the surface
    /// creation then fails with a bare null.
    pub fn new_565() -> Option<Egl> {
        Egl::matching(5, 6, 5, 0, 16)
    }

    fn matching(rb: EGLint, gb: EGLint, bb: EGLint, ab: EGLint, db: EGLint) -> Option<Egl> {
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
                    rb,
                    EGL_GREEN_SIZE,
                    gb,
                    EGL_BLUE_SIZE,
                    bb,
                    EGL_ALPHA_SIZE,
                    ab,
                    EGL_DEPTH_SIZE,
                    db,
                    EGL_NONE,
                ];
                let mut config: EGLConfig = std::ptr::null_mut();
                let mut count: EGLint = 0;
                let ok = eglChooseConfig(display, attribs.as_ptr(), &mut config, 1, &mut count);
                if ok == 0 || count == 0 {
                    trace::line(&format!("no EGL config for {}", label));
                    continue;
                }
                // The format this config can present to. A surface only
                // attaches to a window in this format, so it is read from the
                // config rather than guessed from the bit sizes asked for.
                let mut visual_id: EGLint = 0;
                if eglGetConfigAttrib(display, config, EGL_NATIVE_VISUAL_ID, &mut visual_id) == 0 {
                    visual_id = 0;
                    trace::line("EGL config would not report a native visual id");
                }
                trace::line(&format!(
                    "EGL config for {} presents to native visual id {}",
                    label, visual_id
                ));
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
                    visual_id,
                });
            }
            trace::line("no usable EGL context");
            None
        }
    }

    /// The pixel format this context's config presents to.
    /// The chosen config's own numbers, as the driver reports them. This is
    /// what the diagnostic screen shows, so a phone that misbehaves can be
    /// read rather than guessed at.
    pub fn config_report(&self) -> String {
        unsafe {
            let get = |attr: EGLint| -> EGLint {
                let mut v: EGLint = 0;
                if eglGetConfigAttrib(self.display, self.config, attr, &mut v) == 0 {
                    -1
                } else {
                    v
                }
            };
            format!(
                "EGL r{} g{} b{} a{} depth {} stencil {} samples {} type {:#x}",
                get(EGL_RED_SIZE),
                get(EGL_GREEN_SIZE),
                get(EGL_BLUE_SIZE),
                get(EGL_ALPHA_SIZE),
                get(EGL_DEPTH_SIZE),
                get(EGL_STENCIL_SIZE),
                get(EGL_SAMPLES),
                get(EGL_RENDERABLE_TYPE),
            )
        }
    }

    /// The config's EGL_SURFACE_TYPE bits: EGL_WINDOW_BIT set means this config
    /// can present to a window at all.
    pub fn surface_type(&self) -> EGLint {
        unsafe {
            let mut v: EGLint = 0;
            if eglGetConfigAttrib(self.display, self.config, EGL_SURFACE_TYPE, &mut v) == 0 {
                -1
            } else {
                v
            }
        }
    }

    pub fn visual_id(&self) -> EGLint {
        self.visual_id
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

    /// Presents the frame, and says whether it was actually presented. A
    /// swap that fails means the surface is dead; the caller has to tear it
    /// down rather than keep drawing into it.
    pub fn swap(&self, surface: EGLSurface) -> Result<(), EGLint> {
        unsafe {
            if eglSwapBuffers(self.display, surface) != 0 {
                Ok(())
            } else {
                Err(last_error())
            }
        }
    }

    /// One frame per vsync, asked for explicitly rather than assumed.
    pub fn set_swap_interval(&self, interval: EGLint) -> EGLint {
        unsafe {
            if eglSwapInterval(self.display, interval) != 0 {
                0
            } else {
                last_error()
            }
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

//! The SurfaceView's surface, handed over from the Java side.
//!
//! A NativeActivity's window is the activity's own window surface, and nothing
//! drawn into it has ever reached this phone's display: every GL call succeeds,
//! every swap returns success, and the screen stays black. The home screen's
//! ordinary Java views do display, so the Java window path is known good on
//! this device and the activity-window path is the one that has never worked.
//!
//! So the editor draws into a SurfaceView instead: Java creates it, and hands
//! its Surface here. The window pointer is kept for the loop to pick up, with a
//! generation number so the loop knows when the surface it was drawing into has
//! gone away.

use std::ffi::c_void;
use std::sync::atomic::{AtomicPtr, AtomicU32, Ordering};

static SURFACE_WINDOW: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
/// What the system bars take, in surface pixels, and the display density.
/// Zero until Java says otherwise, which is what the emulator reports.
static INSET_L: AtomicU32 = AtomicU32::new(0);
static INSET_T: AtomicU32 = AtomicU32::new(0);
static INSET_R: AtomicU32 = AtomicU32::new(0);
static INSET_B: AtomicU32 = AtomicU32::new(0);
static DENSITY: AtomicU32 = AtomicU32::new(0);
static SURFACE_GEN: AtomicU32 = AtomicU32::new(0);

extern "C" {
    fn ANativeWindow_fromSurface(env: *mut c_void, surface: *mut c_void) -> *mut c_void;
    fn ANativeWindow_release(window: *mut c_void);
}

/// Called from the Java side: a Surface when the view's surface is created or
/// changed, null when it is destroyed.
#[no_mangle]
pub extern "system" fn Java_com_mostafa_scenestudiorust_SceneActivity_nativeSurface(
    env: *mut c_void,
    _class: *mut c_void,
    surface: *mut c_void,
) {
    let window = if surface.is_null() {
        std::ptr::null_mut()
    } else {
        unsafe { ANativeWindow_fromSurface(env, surface) }
    };
    let old = SURFACE_WINDOW.swap(window, Ordering::AcqRel);
    if !old.is_null() && old != window {
        unsafe { ANativeWindow_release(old) };
    }
    let gen = SURFACE_GEN.fetch_add(1, Ordering::AcqRel) + 1;
    crate::early::mark(&format!(
        "surfaceview: window {:#x}, generation {}",
        window as usize, gen
    ));
}

/// Called from the Java side with the system bars' sizes and the density.
#[no_mangle]
pub extern "system" fn Java_com_mostafa_scenestudiorust_SceneActivity_nativeInsets(
    _env: *mut c_void,
    _class: *mut c_void,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    density: f32,
) {
    INSET_L.store(left.max(0) as u32, Ordering::Relaxed);
    INSET_T.store(top.max(0) as u32, Ordering::Relaxed);
    INSET_R.store(right.max(0) as u32, Ordering::Relaxed);
    INSET_B.store(bottom.max(0) as u32, Ordering::Relaxed);
    DENSITY.store((density * 100.0) as u32, Ordering::Relaxed);
    crate::early::mark(&format!(
        "insets: {} {} {} {} at density {}",
        left, top, right, bottom, density
    ));
}

/// The system bars' sizes in surface pixels.
pub fn insets() -> (i32, i32, i32, i32) {
    (
        INSET_L.load(Ordering::Relaxed) as i32,
        INSET_T.load(Ordering::Relaxed) as i32,
        INSET_R.load(Ordering::Relaxed) as i32,
        INSET_B.load(Ordering::Relaxed) as i32,
    )
}

/// The display density, or zero when Java has not said.
pub fn density() -> f32 {
    DENSITY.load(Ordering::Relaxed) as f32 / 100.0
}

/// The window to draw into: the SurfaceView's, and nothing else. The activity's
/// own window is never given an EGL surface, because it is the one thing on this
/// phone that has never shown a frame.
pub fn window() -> Option<*mut c_void> {
    let sv = SURFACE_WINDOW.load(Ordering::Acquire);
    if sv.is_null() {
        None
    } else {
        Some(sv)
    }
}

pub fn generation() -> u32 {
    SURFACE_GEN.load(Ordering::Acquire)
}

pub fn has_surfaceview() -> bool {
    !SURFACE_WINDOW.load(Ordering::Acquire).is_null()
}

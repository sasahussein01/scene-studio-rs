//! How far startup has got, readable from the Java layer.
//!
//! The activity puts a plain view on screen before any of this runs and asks
//! for the stage every tenth of a second. If the app stops, the last step it
//! reached is on screen in words, which is the only way to tell a hang from a
//! crash when there is no logcat and no way to reach the app's files.

use std::sync::atomic::{AtomicI32, Ordering};

pub const ACTIVITY: i32 = 1;
pub const LIBRARY: i32 = 2;
pub const WINDOW: i32 = 3;
pub const CONTEXT: i32 = 4;
pub const SURFACE: i32 = 5;
pub const RENDERER: i32 = 6;
pub const SCENE: i32 = 7;
pub const TOTAL: i32 = 7;

static STAGE: AtomicI32 = AtomicI32::new(ACTIVITY);

/// Steps only ever go forwards: a later failure must not erase how far we got.
pub fn set(stage: i32) {
    let _ = STAGE.fetch_max(stage, Ordering::Relaxed);
}

pub fn get() -> i32 {
    STAGE.load(Ordering::Relaxed)
}

/// Called from SceneActivity on the Java side.
#[no_mangle]
pub extern "system" fn Java_com_mostafa_scenestudiorust_SceneActivity_nativeStage(
    _env: *mut std::ffi::c_void,
    _class: *mut std::ffi::c_void,
) -> i32 {
    get()
}

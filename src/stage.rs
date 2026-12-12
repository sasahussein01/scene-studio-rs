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

/// The last place a panic happened, as `file:line`. Written by the hook in
/// lib.rs and read by the failure screen, so a screenshot carries the place as
/// well as the code - the one thing a colour can never say. Only the source
/// location is kept: it is a constant in the binary, never anything the phone
/// was holding.
static PANIC: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

pub fn note_panic(text: &str) {
    if let Ok(mut slot) = PANIC.lock() {
        *slot = Some(text.to_string());
    }
}

pub fn last_panic() -> Option<String> {
    PANIC.lock().ok().and_then(|slot| slot.clone())
}

/// The name of a step, for the record on disk.
pub fn name(stage: i32) -> &'static str {
    match stage {
        ACTIVITY => "activity",
        LIBRARY => "library",
        WINDOW => "window",
        CONTEXT => "context",
        SURFACE => "surface",
        RENDERER => "renderer",
        SCENE => "scene",
        _ => "unknown",
    }
}

/// Steps only ever go forwards: a later failure must not erase how far we got.
///
/// Every step that goes forwards is also written to the library's own file, so
/// the last step reached survives a hang that leaves no trace file at all.
pub fn set(stage: i32) {
    let before = STAGE.fetch_max(stage, Ordering::Relaxed);
    if stage > before {
        crate::early::mark(&format!("stage {} reached ({})", stage, name(stage)));
    }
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

//! The read-out on the phone's screen, drawn by an Android view rather than by
//! GL. If our GL output never reaches the screen, this still does: it is a
//! TextView in the activity's own view tree, added before any native work and
//! never removed.
//!
//! Every push is also written to logcat, so there is a second copy that does
//! not depend on the screen at all.

use jni::objects::{JObject, JValue};
use jni::JavaVM;

/// Push a block of text to the view, and to logcat. Called from the render
/// loop's thread; the Java side hands it to the UI thread.
pub fn push(text: &str) {
    // logcat first, and every line, so the copy that does not depend on the
    // screen is written even if the view call fails.
    for line in text.lines() {
        log::info!("readout: {}", line);
    }
    let context = ndk_context::android_context();
    let vm = match unsafe { JavaVM::from_raw(context.vm().cast()) } {
        Ok(vm) => vm,
        Err(_) => return,
    };
    let mut env = match vm.attach_current_thread() {
        Ok(env) => env,
        Err(_) => return,
    };
    let activity = unsafe { JObject::from_raw(context.context().cast()) };
    if let Ok(s) = env.new_string(text) {
        let arg = JObject::from(s);
        let _ = env.call_method(
            &activity,
            "pushReadout",
            "(Ljava/lang/String;)V",
            &[JValue::Object(&arg)],
        );
    }
    if let Ok(true) = env.exception_check() {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
}

/// Shows a Toast: text in the system's own window, above everything this
/// activity draws. Used for the launch summary, because a Toast is the one
/// channel a black or broken surface cannot cover.
pub fn toast(text: &str) {
    log::info!("toast: {}", text);
    let context = ndk_context::android_context();
    let vm = match unsafe { JavaVM::from_raw(context.vm().cast()) } {
        Ok(vm) => vm,
        Err(_) => return,
    };
    let mut env = match vm.attach_current_thread() {
        Ok(env) => env,
        Err(_) => return,
    };
    let activity = unsafe { JObject::from_raw(context.context().cast()) };
    if let Ok(s) = env.new_string(text) {
        let arg = JObject::from(s);
        let _ = env.call_method(
            &activity,
            "toast",
            "(Ljava/lang/String;)V",
            &[JValue::Object(&arg)],
        );
    }
    if let Ok(true) = env.exception_check() {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
}

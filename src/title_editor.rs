//! The title field.
//!
//! Typing a title uses the phone's own keyboard, not a keyboard drawn in the
//! scene: a real EditText lives in the activity's view tree, the system IME
//! types into it, and the native side reads a copy of the text. Nothing here
//! touches a view; every call lands on the activity's UI thread.
//!
//! The three calls are the whole surface: `open` with what the field should
//! start with, `read` for what has been typed so far, `close` to put the
//! keyboard away.

use jni::objects::{JObject, JValue};

/// Runs `f` with the activity and an attached JNI environment. None when there
/// is no Android context, which is the case in tests and on the desktop.
fn with_activity<R>(f: impl FnOnce(&mut jni::JNIEnv, &JObject) -> R) -> Option<R> {
    let context = ndk_context::android_context();
    let vm = unsafe { jni::JavaVM::from_raw(context.vm().cast()) }.ok()?;
    let mut env = vm.attach_current_thread().ok()?;
    let activity = unsafe { JObject::from_raw(context.context().cast()) };
    let out = f(&mut env, &activity);
    // A Java exception left set would take down the next call on this thread.
    if let Ok(true) = env.exception_check() {
        let _ = env.exception_clear();
    }
    Some(out)
}

/// Shows the field with `initial` in it and raises the keyboard.
pub fn open(initial: &str) {
    with_activity(|env, activity| {
        if let Ok(s) = env.new_string(initial) {
            let _ = env.call_method(
                activity,
                "openTitleEditor",
                "(Ljava/lang/String;)V",
                &[JValue::Object(&s)],
            );
        }
    });
}

/// What has been typed so far, or None when the field is not open.
pub fn read() -> Option<String> {
    let out = with_activity(|env, activity| {
        let value = env
            .call_method(activity, "readTitleEditor", "()Ljava/lang/String;", &[])
            .ok()?;
        let obj = value.l().ok()?;
        if obj.is_null() {
            return None;
        }
        env.get_string(&obj.into()).ok().map(|s| s.to_string_lossy().into_owned())
    });
    out.flatten()
}

/// Hides the field and the keyboard.
pub fn close() {
    with_activity(|env, activity| {
        let _ = env.call_method(activity, "closeTitleEditor", "()V", &[]);
    });
}

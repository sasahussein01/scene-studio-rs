//! Choosing a track for the clip.
//!
//! The picking itself is the system's own file dialog, opened by the activity;
//! this is only the two calls across to it. Nothing here reads the file yet:
//! the URI comes back and the scene keeps it, and the decoding that turns it
//! into samples is the next piece.

use jni::objects::{JObject, JValue};

fn with_activity<R>(f: impl FnOnce(&mut jni::JNIEnv, &JObject) -> R) -> Option<R> {
    let context = ndk_context::android_context();
    let vm = unsafe { jni::JavaVM::from_raw(context.vm().cast()) }.ok()?;
    let mut env = vm.attach_current_thread().ok()?;
    let activity = unsafe { JObject::from_raw(context.context().cast()) };
    let out = f(&mut env, &activity);
    if let Ok(true) = env.exception_check() {
        let _ = env.exception_clear();
    }
    Some(out)
}

/// Opens the system picker for an audio file.
pub fn open() {
    with_activity(|env, activity| {
        let _ = env.call_method(activity, "openMusicPicker", "()V", &[]);
    });
}

/// The track he has chosen, or None while he has not chosen one. The picker
/// answers on its own screen, so this is asked every frame while the sheet is
/// open and simply stays None until there is an answer.
pub fn chosen() -> Option<String> {
    let out = with_activity(|env, activity| {
        let value = env
            .call_method(activity, "readMusicUri", "()Ljava/lang/String;", &[])
            .ok()?;
        let obj = value.l().ok()?;
        if obj.is_null() {
            return None;
        }
        env.get_string(&obj.into())
            .ok()
            .map(|s| s.to_string_lossy().into_owned())
    });
    let _ = JValue::Void;
    out.flatten()
}

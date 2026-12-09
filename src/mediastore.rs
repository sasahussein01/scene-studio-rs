//! Publishing the export into the phone's gallery.
//!
//! Android has no NDK API for MediaStore, so this calls the framework
//! directly through JNI: insert a row into `MediaStore.Video.Media`, take the
//! file descriptor back, and let MediaMuxer write into it. No Java class of
//! our own, so the APK still has no dex.

use jni::objects::{JObject, JValue};
use jni::JavaVM;

pub struct MediaTarget {
    pub fd: i32,
    pub uri: String,
}

fn put_string(env: &mut jni::JNIEnv, values: &JObject, key: &str, value: &str) -> bool {
    let key = match env.new_string(key) {
        Ok(s) => JObject::from(s),
        Err(_) => return false,
    };
    let value = match env.new_string(value) {
        Ok(s) => JObject::from(s),
        Err(_) => return false,
    };
    env.call_method(
        values,
        "put",
        "(Ljava/lang/String;Ljava/lang/String;)V",
        &[JValue::Object(&key), JValue::Object(&value)],
    )
    .is_ok()
}

fn inner(env: &mut jni::JNIEnv, activity: &JObject, name: &str) -> Option<MediaTarget> {
    let resolver = env
        .call_method(
            activity,
            "getContentResolver",
            "()Landroid/content/ContentResolver;",
            &[],
        )
        .ok()?
        .l()
        .ok()?;

    let version = env.find_class("android/os/Build$VERSION").ok()?;
    let sdk = env.get_static_field(version, "SDK_INT", "I").ok()?.i().ok()?;
    if sdk < 29 {
        // Before scoped storage the insert needs WRITE_EXTERNAL_STORAGE, which
        // is a runtime permission. Fall back to app storage instead of asking
        // for it behind his back.
        log::info!("API {} has no scoped storage, using app storage", sdk);
        return None;
    }

    let media = env.find_class("android/provider/MediaStore$Video$Media").ok()?;
    let collection = env
        .get_static_field(media, "EXTERNAL_CONTENT_URI", "Landroid/net/Uri;")
        .ok()?
        .l()
        .ok()?;

    let values = env
        .new_object("android/content/ContentValues", "()V", &[])
        .ok()?;
    if !put_string(env, &values, "display_name", name)
        || !put_string(env, &values, "mime_type", "video/mp4")
        || !put_string(env, &values, "relative_path", "Movies/Scene Studio")
    {
        return None;
    }

    let uri = env
        .call_method(
            &resolver,
            "insert",
            "(Landroid/net/Uri;Landroid/content/ContentValues;)Landroid/net/Uri;",
            &[JValue::Object(&collection), JValue::Object(&values)],
        )
        .ok()?
        .l()
        .ok()?;
    if uri.is_null() {
        log::error!("MediaStore insert returned null");
        return None;
    }

    let mode = JObject::from(env.new_string("rw").ok()?);
    let pfd = env
        .call_method(
            &resolver,
            "openFileDescriptor",
            "(Landroid/net/Uri;Ljava/lang/String;)Landroid/os/ParcelFileDescriptor;",
            &[JValue::Object(&uri), JValue::Object(&mode)],
        )
        .ok()?
        .l()
        .ok()?;
    if pfd.is_null() {
        log::error!("openFileDescriptor returned null");
        return None;
    }
    let fd = env.call_method(&pfd, "detachFd", "()I", &[]).ok()?.i().ok()?;

    let uri_string = env
        .call_method(&uri, "toString", "()Ljava/lang/String;", &[])
        .ok()
        .and_then(|v| v.l().ok())
        .and_then(|s| {
            let js = jni::objects::JString::from(s);
            env.get_string(&js).ok().map(String::from)
        })
        .unwrap_or_default();

    log::info!("MediaStore target: {} fd {}", uri_string, fd);
    Some(MediaTarget {
        fd,
        uri: uri_string,
    })
}

pub fn create_video(name: &str) -> Option<MediaTarget> {
    let context = ndk_context::android_context();
    let vm = unsafe { JavaVM::from_raw(context.vm().cast()) }.ok()?;
    let mut env = vm.attach_current_thread().ok()?;
    let activity = unsafe { JObject::from_raw(context.context().cast()) };
    let result = inner(&mut env, &activity, name);
    if let Ok(true) = env.exception_check() {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
        log::error!("JNI exception while publishing to MediaStore");
        return None;
    }
    result
}

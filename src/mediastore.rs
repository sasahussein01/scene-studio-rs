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

fn inner(
    env: &mut jni::JNIEnv,
    activity: &JObject,
    name: &str,
    class: &str,
    mime: &str,
    folder: &str,
) -> Option<MediaTarget> {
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

    let media = env.find_class(class).ok()?;
    let collection = env
        .get_static_field(media, "EXTERNAL_CONTENT_URI", "Landroid/net/Uri;")
        .ok()?
        .l()
        .ok()?;

    let values = env
        .new_object("android/content/ContentValues", "()V", &[])
        .ok()?;
    if !put_string(env, &values, "display_name", name)
        || !put_string(env, &values, "mime_type", mime)
        || !put_string(env, &values, "relative_path", folder)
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

fn sdk_int(env: &mut jni::JNIEnv) -> i32 {
    let class = match env.find_class("android/os/Build$VERSION") {
        Ok(c) => c,
        Err(_) => return 0,
    };
    match env.get_static_field(class, "SDK_INT", "I") {
        Ok(value) => value.i().unwrap_or(0),
        Err(_) => 0,
    }
}

fn service_intent<'local>(
    env: &mut jni::JNIEnv<'local>,
    activity: &JObject<'local>,
) -> Option<JObject<'local>> {
    let class = env
        .find_class("com/mostafa/scenestudiorust/ExportService")
        .ok()?;
    let class_object = JObject::from(class);
    env.new_object(
        "android/content/Intent",
        "(Landroid/content/Context;Ljava/lang/Class;)V",
        &[JValue::Object(activity), JValue::Object(&class_object)],
    )
    .ok()
}

/// Opens the file the scene remembers as its track, read only.
///
/// Returns the descriptor, the offset and the length, which is what the
/// extractor takes: it can seek inside a descriptor, so the whole file never
/// has to be read into memory.
pub fn open_track(uri: &str) -> Option<(i32, i64, i64)> {
    let context = ndk_context::android_context();
    let vm = match unsafe { JavaVM::from_raw(context.vm().cast()) } {
        Ok(vm) => vm,
        Err(_) => return None,
    };
    let mut env = match vm.attach_current_thread() {
        Ok(env) => env,
        Err(_) => return None,
    };
    let activity = unsafe { JObject::from_raw(context.context().cast()) };
    let resolver = env
        .call_method(
            &activity,
            "getContentResolver",
            "()Landroid/content/ContentResolver;",
            &[],
        )
        .ok()?
        .l()
        .ok()?;
    let uri_string = env.new_string(uri).ok()?;
    let uri_object = JObject::from(uri_string);
    let parsed = env
        .call_static_method(
            "android/net/Uri",
            "parse",
            "(Ljava/lang/String;)Landroid/net/Uri;",
            &[JValue::Object(&uri_object)],
        )
        .ok()?
        .l()
        .ok()?;
    if parsed.is_null() {
        log::error!("the saved track is not a uri the phone understands");
        return None;
    }
    let mode = JObject::from(env.new_string("r").ok()?);
    let pfd = env
        .call_method(
            &resolver,
            "openFileDescriptor",
            "(Landroid/net/Uri;Ljava/lang/String;)Landroid/os/ParcelFileDescriptor;",
            &[JValue::Object(&parsed), JValue::Object(&mode)],
        )
        .ok()?
        .l()
        .ok()?;
    if pfd.is_null() {
        // The usual cause is a grant that did not survive a restart, or the
        // file being deleted since it was chosen.
        log::error!("the saved track could not be opened");
        return None;
    }
    let size = env
        .call_method(&pfd, "getStatSize", "()J", &[])
        .ok()
        .and_then(|v| v.j().ok())
        .unwrap_or(0);
    let fd = env
        .call_method(&pfd, "detachFd", "()I", &[])
        .ok()?
        .i()
        .ok()?;
    if fd < 0 {
        log::error!("the saved track gave no descriptor");
        return None;
    }
    log::info!("track opened: fd {} of {} bytes", fd, size);
    Some((fd, 0, size.max(0)))
}

/// Starts the foreground service that keeps the export alive when the app is
/// not in front, and shows the notification that says so.
pub fn start_export_service() {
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
    let sdk = sdk_int(&mut env);
    if let Some(intent) = service_intent(&mut env, &activity) {
        let method = if sdk >= 26 {
            "startForegroundService"
        } else {
            "startService"
        };
        let result = env.call_method(
            &activity,
            method,
            "(Landroid/content/Intent;)Landroid/content/ComponentName;",
            &[JValue::Object(&intent)],
        );
        if result.is_err() {
            log::error!("could not start the export service");
        } else {
            log::info!("export service started");
        }
    }
    if let Ok(true) = env.exception_check() {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
}

pub fn stop_export_service() {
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
    if let Some(intent) = service_intent(&mut env, &activity) {
        let _ = env.call_method(
            &activity,
            "stopService",
            "(Landroid/content/Intent;)Z",
            &[JValue::Object(&intent)],
        );
    }
    if let Ok(true) = env.exception_check() {
        let _ = env.exception_clear();
    }
}

/// A still goes to the pictures collection, so it shows up in the gallery next
/// to the videos rather than in a folder he has to find.
pub fn create_image(name: &str) -> Option<MediaTarget> {
    let context = ndk_context::android_context();
    let vm = unsafe { JavaVM::from_raw(context.vm().cast()) }.ok()?;
    let mut env = vm.attach_current_thread().ok()?;
    let activity = unsafe { JObject::from_raw(context.context().cast()) };
    let result = inner(
        &mut env,
        &activity,
        name,
        "android/provider/MediaStore$Images$Media",
        "image/png",
        "Pictures/Scene Studio",
    );
    if let Ok(true) = env.exception_check() {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
        log::error!("JNI exception while publishing an image to MediaStore");
        return None;
    }
    result
}

pub fn create_video(name: &str) -> Option<MediaTarget> {
    let context = ndk_context::android_context();
    let vm = unsafe { JavaVM::from_raw(context.vm().cast()) }.ok()?;
    let mut env = vm.attach_current_thread().ok()?;
    let activity = unsafe { JObject::from_raw(context.context().cast()) };
    let result = inner(
        &mut env,
        &activity,
        name,
        "android/provider/MediaStore$Video$Media",
        "video/mp4",
        "Movies/Scene Studio",
    );
    if let Ok(true) = env.exception_check() {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
        log::error!("JNI exception while publishing to MediaStore");
        return None;
    }
    result
}

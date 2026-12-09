//! Scene Studio RS: a 3D scene editor for Android, written in Rust.
//!
//! The whole app is a single `cdylib` loaded by `android.app.NativeActivity`.
//! There is no Java layer and no dex: the manifest declares the native
//! activity and the library name, and everything from here down is Rust.

mod app;
mod egl;
mod export;
mod gfx;
mod mediastore;

#[no_mangle]
pub fn android_main(app: android_activity::AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("SceneStudioRS"),
    );
    log::info!("Scene Studio RS starting");
    app::run(app);
    log::info!("Scene Studio RS main loop returned");
}

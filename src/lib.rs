//! Scene Studio RS: a 3D scene editor for Android, written in Rust.
//!
//! The whole app is a single `cdylib` loaded by `android.app.NativeActivity`.
//! There is no Java layer for the app itself: the manifest declares the
//! native activity and the library name, and everything from here down is
//! Rust. Nothing in here is allowed to take the process down: a panic is
//! caught, written to a file and shown on screen, and the activity stays up.

mod app;
mod demo;
mod diag;
mod early;
mod egl;
mod es2;
mod font;
mod export;
mod gfx;
mod glb;
mod layout;
mod mediastore;

mod music_picker;
mod obj;
mod paint;
mod readout;
mod rawprobe;
mod surfaceview;
mod png;
mod scenes;
mod shapes;
mod stage;
mod title_editor;
mod trace;
mod track_decode;
#[allow(dead_code)]
mod ui_font;

#[no_mangle]
pub fn android_main(app: android_activity::AndroidApp) {
    // The literal first statement, before the logger and before anything that
    // can fail: if this line is the last one on disk, the library was entered
    // and something after it stopped the thread.
    early::mark("android_main entered");
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("SceneStudioRS"),
    );
    early::mark("android_logger initialised");
    log::info!("Scene Studio RS starting");
    early::mark("logcat line written");
    let external = app.external_data_path();
    early::mark(&format!("external_data_path = {:?}", external));
    let internal = app.internal_data_path();
    early::mark(&format!("internal_data_path = {:?}", internal));
    if let Some(dir) = internal {
        // The second copy goes in the external directory when there is one, and
        // next to the first when there is not: a log that was never written and
        // a log with nothing in it must not look the same.
        let mirror = external.clone().unwrap_or_else(|| dir.clone());
        trace::start(&dir, Some(&mirror));
        early::mark(&format!("trace started, mirror = {:?}", mirror));
    } else {
        early::mark("no internal data path: the trace file was never opened");
    }
    trace::line("android_main entered, library loaded");
    stage::set(stage::LIBRARY);

    std::panic::set_hook(Box::new(|info| {
        let where_ = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_else(|| "unknown".to_string());
        let what = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "unknown panic".to_string()
        };
        // The place goes on screen; the words go to the file. A panic payload
        // can hold anything the failing code was handed, and the screen is
        // read by whoever is holding the phone.
        stage::note_panic(&where_);
        trace::dump(&format!("PANIC at {}: {}", where_, what));
    }));

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| app::run(app)));
    match result {
        // The loop only returns when the activity is being destroyed, which is
        // the one time the app is supposed to go away.
        Ok(()) => trace::line("main loop returned"),
        Err(_) => {
            trace::line("main loop caught a panic and stayed up");
            // Returning from android_main finishes the activity, which the
            // person sees as the app closing. So this thread parks instead:
            // the window keeps its last frame, the crash file has the reason,
            // and nothing here can take the app down.
            loop {
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
        }
    }
}

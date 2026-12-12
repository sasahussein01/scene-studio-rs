//! A line on disk before anything else in the library can fail.
//!
//! Everything else in this app writes its record through the trace module, and
//! the trace module needs the app's data directory, which it asks the glue for.
//! If the glue never answers, or if the first line of `android_main` panics,
//! there is no file anywhere and a black screen with nothing in it. This module
//! has no such dependency: it knows the package name, and it opens the file
//! itself, from the very first instruction the library runs.
//!
//! Each line is flushed and fsynced before the next step, so a hang leaves the
//! last step that ran on disk, in order, with no guessing.

use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// The package name is fixed at build time, so the paths below are constants:
/// this is the one piece of the app that can write before it has been told
/// anything by Android.
const PKG: &str = "com.mostafa.scenestudiorust";
const FILE: &str = "early.txt";

fn dirs() -> [PathBuf; 3] {
    [
        PathBuf::from(format!("/data/data/{}/files", PKG)),
        PathBuf::from(format!("/data/user/0/{}/files", PKG)),
        PathBuf::from(format!("/storage/emulated/0/Android/data/{}/files", PKG)),
    ]
}

fn stamp() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// One step, on disk, before the next one runs. The first directory that
/// accepts the write wins; the others are only there because the first may not
/// exist yet on the first launch.
pub fn mark(tag: &str) {
    let entry = format!("{} {}\n", stamp(), tag);
    for dir in dirs().iter() {
        let _ = std::fs::create_dir_all(dir);
        let path = dir.join(FILE);
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            if f.write_all(entry.as_bytes()).is_ok() {
                // Flushed here, not at exit: a hang after this line must not
                // take the line with it.
                let _ = f.sync_all();
                return;
            }
        }
    }
}

/// Runs when the library is loaded, before `ANativeActivity_onCreate` is
/// called. It answers one question on its own: did the code in this file run
/// at all, or did the activity never reach the library.
extern "C" fn loaded() {
    mark("library loaded (init_array ran, before ANativeActivity_onCreate)");
}

#[used]
#[link_section = ".init_array"]
static LOADED: extern "C" fn() = loaded;

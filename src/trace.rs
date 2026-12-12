//! Startup trace. Every step of the way in goes to logcat and to a file in
//! the app's own directory, so a failure that kills the process still leaves
//! a record of how far it got. The last few lines are kept in memory too, so
//! a caught panic can write them out next to its own message.

use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

// Set once, before any thread can panic, and never changed: a panic hook that
// has to take a mutex can deadlock when the panic happened while that mutex was
// held, and then there is no crash file and no last frame either.
static LOG_PATH: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
static RING: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn stamp() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// The second copy, on shared storage where the Java side can always read it.
static MIRROR_PATH: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Opens a fresh session log, keeping the previous one for comparison.
///
/// Two files, in two places: the app's internal directory, which is always
/// writable, and the external one, which the diagnostic screen can read without
/// any permission. An empty log and a log that was never written look identical
/// from the outside, and that ambiguity has already cost a round.
pub fn start(dir: &std::path::Path, mirror: Option<&std::path::Path>) {
    let path = dir.join("startup.txt");
    let _ = std::fs::rename(&path, dir.join("startup-prev.txt"));
    let _ = LOG_PATH.set(path);
    if let Some(m) = mirror {
        let _ = std::fs::create_dir_all(m);
        let p = m.join("startup.txt");
        let _ = std::fs::remove_file(&p);
        let _ = MIRROR_PATH.set(p);
    }
    line("---- session start ----");
}

/// Where the second copy lives, for the diagnostic screen to name. When the
/// phone will not give an external directory, the second copy goes next to the
/// first and this says so: "no path" reads like a separate bug, and it is not.
pub fn mirror_path_text() -> String {
    match MIRROR_PATH.get() {
        Some(p) => p.display().to_string(),
        None => match LOG_PATH.get() {
            Some(p) => format!(
                "{} (the external directory was not available, so the second copy is next to the first)",
                p.display()
            ),
            None => "(no log file at all: the library has not started a session)".to_string(),
        },
    }
}

/// One step. Goes to logcat (tag SceneStudioRS) and to the session file.
pub fn line(msg: &str) {
    log::info!("{}", msg);
    let entry = format!("{} {}", stamp(), msg);
    if let Ok(mut ring) = RING.lock() {
        ring.push(entry.clone());
        if ring.len() > 80 {
            ring.remove(0);
        }
    }
    if let Some(path) = LOG_PATH.get() {
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(f, "{}", entry);
        }
    }
    if let Some(path) = MIRROR_PATH.get() {
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(f, "{}", entry);
        }
    }
}

/// Writes the message and everything leading up to it to crash.txt.
pub fn dump(header: &str) {
    let path = match LOG_PATH.get() {
        Some(p) => p.with_file_name("crash.txt"),
        None => return,
    };
    let mut text = String::new();
    text.push_str(&format!("{} {}\n\n", stamp(), header));
    // try_lock: the thread that panicked may be the one holding this.
    if let Ok(ring) = RING.try_lock() {
        for entry in ring.iter() {
            text.push_str(entry);
            text.push('\n');
        }
    }
    let _ = std::fs::write(&path, text);
    log::error!("{}", header);
}

/// The last `n` entries of the session log, newest last, as one block. The ring
/// keeps eighty; the file keeps everything.
pub fn tail(n: usize) -> String {
    let mut out = String::new();
    if let Ok(ring) = RING.lock() {
        let start = ring.len().saturating_sub(n);
        for entry in ring[start..].iter() {
            out.push_str(entry);
            out.push('\n');
        }
        if ring.is_empty() {
            out.push_str("(the native log is empty)\n");
        }
    }
    out
}

/// Where the session log is, for the diagnostic screen to name.
pub fn log_path_text() -> String {
    match LOG_PATH.get() {
        Some(p) => p.display().to_string(),
        None => "(no log file: the library has not started a session)".to_string(),
    }
}

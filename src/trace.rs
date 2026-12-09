//! Startup trace. Every step of the way in goes to logcat and to a file in
//! the app's own directory, so a failure that kills the process still leaves
//! a record of how far it got. The last few lines are kept in memory too, so
//! a caught panic can write them out next to its own message.

use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

static LOG_PATH: Mutex<Option<PathBuf>> = Mutex::new(None);
static RING: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn stamp() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// Opens a fresh session log, keeping the previous one for comparison.
pub fn start(dir: &std::path::Path) {
    let path = dir.join("startup.txt");
    let _ = std::fs::rename(&path, dir.join("startup-prev.txt"));
    if let Ok(mut guard) = LOG_PATH.lock() {
        *guard = Some(path);
    }
    line("---- session start ----");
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
    if let Ok(guard) = LOG_PATH.lock() {
        if let Some(path) = guard.as_ref() {
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
            {
                let _ = writeln!(f, "{}", entry);
            }
        }
    }
}

/// Writes the message and everything leading up to it to crash.txt.
pub fn dump(header: &str) {
    let path = match LOG_PATH.lock() {
        Ok(guard) => match guard.as_ref() {
            Some(p) => p.with_file_name("crash.txt"),
            None => return,
        },
        Err(_) => return,
    };
    let mut text = String::new();
    text.push_str(&format!("{} {}\n\n", stamp(), header));
    if let Ok(ring) = RING.lock() {
        for entry in ring.iter() {
            text.push_str(entry);
            text.push('\n');
        }
    }
    let _ = std::fs::write(&path, text);
    log::error!("{}", header);
}

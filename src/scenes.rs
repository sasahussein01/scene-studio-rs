//! Where scenes live on disk, and the rules that stop one being lost.
//!
//! This module knows nothing about Android or about the editor: it takes a
//! directory and the text of a scene. That is deliberate. The rules here are
//! about what happens to a scene when a new project starts and when a save
//! cannot be made safe, and rules like that need to be run, not reasoned
//! about. `tools/scene-store-check.rs` runs them against this exact code.
//!
//! The layout is three files and a directory:
//!
//! * `scene.txt` - the working scene, written on every change
//! * `scenes/<NAME>.txt` - one file per named scene, a copy of the working one
//! * `current.txt` - the name the working scene belongs to
//! * `new_project` - a marker the home screen leaves when New Project is tapped
//!
//! The rule the rest of this module exists to keep: a new project must never
//! cost him the scene he was working on, and opening one must change nothing
//! until he actually changes something.

use std::fs;
use std::path::{Path, PathBuf};

/// The working scene.
pub const WORKING: &str = "scene.txt";
/// The name the working scene belongs to.
pub const CURRENT: &str = "current.txt";
/// Named scenes.
pub const NAMED: &str = "scenes";
/// Left by the home screen when New Project is tapped.
pub const MARKER: &str = "new_project";

/// What a save did.
#[derive(Debug, PartialEq)]
pub enum Saved {
    /// Written. `name` is the scene it belongs to, when it has one, and
    /// `listed` says whether the named copy is on disk - the file the scene
    /// list is drawn from. A save can land in the working scene and not in the
    /// list, and then the next save puts the name there.
    Done { name: Option<String>, listed: bool },
    /// A new project's first save could not make room for itself: the scene
    /// it would have replaced is not safely kept yet, so nothing was written.
    /// Nothing is lost, and the next save tries again.
    Held,
    /// The working scene itself could not be written.
    Failed,
}

pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: impl Into<PathBuf>) -> Store {
        Store { dir: dir.into() }
    }

    fn working_path(&self) -> PathBuf {
        self.dir.join(WORKING)
    }

    fn named_dir(&self) -> PathBuf {
        self.dir.join(NAMED)
    }

    fn current_path(&self) -> PathBuf {
        self.dir.join(CURRENT)
    }

    fn marker_path(&self) -> PathBuf {
        self.dir.join(MARKER)
    }

    /// Where a scene came from on load.
    pub fn load_with_backup(&self) -> Option<Loaded> {
        if let Ok(text) = fs::read_to_string(self.working_path()) {
            if looks_like_scene(&text) {
                return Some(Loaded { text, from: LoadSource::Working });
            }
            // It is not a scene. Keep the bytes beside the good ones before
            // anything replaces them, and only the first time: an older broken
            // copy is not worth more than the one that made him fall back.
            let bad = PathBuf::from(format!("{}.bad", self.working_path().display()));
            if !bad.exists() {
                let _ = fs::write(&bad, &text);
            }
        }
        let (bak, bak2) = backup_paths(&self.working_path());
        if let Ok(text) = fs::read_to_string(&bak) {
            if looks_like_scene(&text) {
                return Some(Loaded { text, from: LoadSource::Backup });
            }
        }
        if let Ok(text) = fs::read_to_string(&bak2) {
            if looks_like_scene(&text) {
                return Some(Loaded { text, from: LoadSource::Backup2 });
            }
        }
        None
    }

    /// The working scene, as written.
    pub fn working(&self) -> Option<String> {
        fs::read_to_string(self.working_path()).ok()
    }

    /// The name the working scene belongs to, if the name still has a file.
    pub fn current(&self) -> Option<String> {
        let name = fs::read_to_string(self.current_path()).ok()?;
        let name = name.trim().to_string();
        if name.is_empty() {
            None
        } else {
            Some(name)
        }
    }

    /// Records which name the working scene belongs to.
    pub fn set_current(&self, name: &str) -> bool {
        write_atomic(&self.current_path(), name).is_ok()
    }

    /// The names of the saved scenes, sorted.
    pub fn files(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Ok(entries) = fs::read_dir(self.named_dir()) {
            for entry in entries.flatten() {
                if let Some(name) = entry.file_name().to_str() {
                    if let Some(stem) = name.strip_suffix(".txt") {
                        out.push(stem.to_string());
                    }
                }
            }
        }
        out.sort();
        out
    }

    pub fn read_named(&self, name: &str) -> Option<String> {
        fs::read_to_string(self.named_dir().join(format!("{}.txt", name))).ok()
    }

    /// Writes one named scene.
    pub fn write_named(&self, name: &str, text: &str) -> bool {
        if fs::create_dir_all(self.named_dir()).is_err() {
            return false;
        }
        write_atomic(&self.named_dir().join(format!("{}.txt", name)), text).is_ok()
    }

    /// The first name in the SCENE n series that is not taken.
    pub fn next_name(&self, taken: &[String]) -> String {
        let mut n = 1;
        loop {
            let candidate = format!("SCENE {}", n);
            if !taken.iter().any(|s| s == &candidate) {
                return candidate;
            }
            n += 1;
        }
    }

    /// Saves the working scene, and a named copy of it.
    ///
    /// With `new_project`, this is the first save of a project that was
    /// started from the home screen: it makes room first, by keeping whatever
    /// the working scene held under a name of its own if that content is not
    /// already saved under one, and only then writes. If making room fails,
    /// nothing is written and the save is held, because writing the working
    /// scene would replace the only copy of the old one.
    pub fn save(&self, text: &str, new_project: bool) -> Saved {
        let name = if new_project {
            match self.make_room() {
                Ok(name) => Some(name),
                Err(()) => return Saved::Held,
            }
        } else {
            self.current()
        };
        if write_atomic(&self.working_path(), text).is_err() {
            return Saved::Failed;
        }
        // A named copy that fails to write is not a lost scene: the working
        // scene is already written, and the next save writes the same name
        // again, so the list catches up without a second copy.
        let listed = match &name {
            Some(name) => self.write_named(name, text),
            None => true,
        };
        Saved::Done { name, listed }
    }

    /// Keeps what the new project is about to replace, then gives the new one
    /// a name. Idempotent: content already saved under a name is not copied
    /// again, so a retry after a half-finished attempt cannot pile up copies.
    fn make_room(&self) -> Result<String, ()> {
        self.keep_working()?;
        let name = self.next_name(&self.files());
        if !self.set_current(&name) {
            return Err(());
        }
        Ok(name)
    }

    /// Gives the working scene a name of its own, if it does not have one
    /// already, so that whatever is about to replace it cannot take the only
    /// copy with it. Content already saved under a name is left alone.
    fn keep_working(&self) -> Result<Option<String>, ()> {
        let old = match self.working() {
            Some(old) if !old.trim().is_empty() => old,
            _ => return Ok(None),
        };
        let list = self.files();
        if list
            .iter()
            .any(|n| self.read_named(n).as_deref() == Some(old.as_str()))
        {
            return Ok(None);
        }
        let name = self.next_name(&list);
        if self.write_named(&name, &old) {
            Ok(Some(name))
        } else {
            Err(())
        }
    }

    /// The same rule for the editor's own scene actions, which name the scene
    /// themselves: keep the working scene if nothing on disk holds it, and say
    /// what it was kept as.
    pub fn keep(&self) -> Option<String> {
        self.keep_working().ok().flatten()
    }

    /// True when the home screen has asked for a new project and the editor
    /// has not acted on it yet. Reading it takes the marker away, so one tap
    /// can only ever start one new project.
    pub fn take_new_project(&self) -> bool {
        let marker = self.marker_path();
        if !marker.exists() {
            return false;
        }
        let _ = fs::remove_file(&marker);
        true
    }

}

/// Writes through a temporary file and a rename, so a scene is either the old
/// one or the new one and never half of each.
///
/// Before it replaces anything, the file it is about to replace is kept beside
/// it. Two generations are kept, so a save that writes something wrong costs
/// one save rather than the scene: `scene.txt.bak` is the save before this one
/// and `scene.txt.bak2` the one before that, and it takes two bad saves in a
/// row to push a good copy out. A file that does not look like a scene is not
/// copied over a good backup, so garbage cannot overwrite the last good one.
fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    keep_previous(path);
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, text)?;
    fs::rename(&tmp, path)
}

/// `<NAME>.txt` -> `<NAME>.txt.bak` and `<NAME>.txt.bak2`.
fn backup_paths(path: &Path) -> (PathBuf, PathBuf) {
    let bak = PathBuf::from(format!("{}.bak", path.display()));
    let bak2 = PathBuf::from(format!("{}.bak2", path.display()));
    (bak, bak2)
}

/// Where a scene came from, so the app can say when it had to fall back.
#[derive(Debug, PartialEq)]
pub enum LoadSource {
    Working,
    Backup,
    Backup2,
}

/// A scene as read from disk, and which file it came from.
#[derive(Debug, PartialEq)]
pub struct Loaded {
    pub text: String,
    pub from: LoadSource,
}

/// Whether this still looks like a scene: the header, and at least one line
/// that reads as an object. Deliberately structural rather than a full parse,
/// because this module knows nothing about the format beyond its shape.
pub fn looks_like_scene(text: &str) -> bool {
    let mut lines = text.lines();
    match lines.next().map(str::trim) {
        Some("scenestudio 2") | Some("scenestudio 1") => {}
        _ => return false,
    }
    lines.any(|line| {
        let mut words = line.split_whitespace();
        let first = match words.next() {
            Some(w) => w,
            None => return false,
        };
        first.parse::<f32>().is_ok() && words.count() + 1 >= 6
    })
}

fn keep_previous(path: &Path) {
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(_) => return,
    };
    // Only a file that still looks like a scene is worth keeping: if the last
    // save wrote something that is not one, the good backup behind it is worth
    // more than this one.
    if !looks_like_scene(&text) {
        return;
    }
    let (bak, bak2) = backup_paths(path);
    if bak.exists() {
        let _ = fs::copy(&bak, &bak2);
    }
    let _ = fs::write(&bak, &text);
}

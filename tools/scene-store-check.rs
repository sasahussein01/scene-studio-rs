//! Runs the scene-store rules against the code the app ships.
//!
//! The rules that matter here are about what happens when a new project starts
//! and when a save cannot be made safe, and those are not things to reason
//! about: they are things to run. This includes `src/scenes.rs` itself, the
//! same file the app compiles, and drives it through the sequences that can
//! cost him a scene.
//!
//!     rustc --edition 2021 -o /tmp/storecheck tools/scene-store-check.rs
//!     /tmp/storecheck
//!
//! Exit code 0 means every check passed.

#![allow(dead_code)]

#[path = "../src/scenes.rs"]
mod scenes;

use scenes::{Saved, Store};
use std::fs;
use std::sync::atomic::{AtomicU32, Ordering};
use std::path::{Path, PathBuf};

/// The home screen, read as it will ship: the marker rules on that side are
/// part of the same promise, so the file is checked here too.
const HOME: &str = include_str!("../android/HomeActivity.java");

const OLD: &str = "scenestudio 2\n0.0 0.0 0.0 1.0 0.0 0.0 0 0.0 1.0\nexport 16 9 6\n";
const OLD_EDITED: &str = "scenestudio 2\n1.0 0.0 0.0 1.0 0.0 0.0 0 0.0 1.0\nexport 16 9 6\n";
const NEW: &str = "scenestudio 2\nexport 9 16 3\n";

static PASSED: AtomicU32 = AtomicU32::new(0);
static FAILED: AtomicU32 = AtomicU32::new(0);

fn check(what: &str, ok: bool, detail: &str) {
    if ok {
        PASSED.fetch_add(1, Ordering::SeqCst);
        println!("  ok   {}", what);
    } else {
        FAILED.fetch_add(1, Ordering::SeqCst);
        println!("  FAIL {} ({})", what, detail);
    }
}

/// Every file that is not the same in both snapshots, in either direction, so
/// a file that disappeared counts as a change.
fn diff(before: &[(String, String)], after: &[(String, String)]) -> Vec<String> {
    let mut out = Vec::new();
    for (name, text) in after {
        if !before.iter().any(|(n, t)| n == name && t == text) {
            out.push(name.clone());
        }
    }
    for (name, _) in before {
        if !after.iter().any(|(n, _)| n == name) {
            out.push(name.clone());
        }
    }
    out.sort();
    out
}

fn dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("scene-store-check-{}", tag));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn put(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, text).unwrap();
}

fn get(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_default()
}

/// Every file under the directory, with its bytes, so "nothing changed" can be
/// said about the whole layout rather than one file.
fn snapshot(root: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    fn walk(base: &Path, at: &Path, out: &mut Vec<(String, String)>) {
        if let Ok(entries) = fs::read_dir(at) {
            for entry in entries.flatten() {
                let p = entry.path();
                let rel = p.strip_prefix(base).unwrap().display().to_string();
                if p.is_dir() {
                    out.push((rel, String::from("<dir>")));
                    walk(base, &p, out);
                } else {
                    out.push((rel, fs::read_to_string(&p).unwrap_or_default()));
                }
            }
        }
    }
    walk(root, root, &mut out);
    out.sort();
    out
}

fn marker(d: &Path) {
    put(&d.join("new_project"), "");
}

fn main() {
    println!("scene store: the sequences that can cost a scene\n");

    // 1. A scene that was never named, then New Project, then the first change.
    //    The old scene is the only copy of itself and the new project's first
    //    save would otherwise write over it.
    {
        println!("1. unnamed scene, new project, first change");
        let d = dir("unnamed");
        put(&d.join("scene.txt"), OLD);
        let store = Store::new(&d);
        marker(&d);

        check("marker taken", store.take_new_project(), "marker not taken");
        check(
            "opening writes nothing",
            get(&d.join("scene.txt")) == OLD && store.files().is_empty(),
            &format!("working={:?} files={:?}", get(&d.join("scene.txt")), store.files()),
        );
        check("no name yet", store.current().is_none(), "a name was recorded on open");

        match store.save(NEW, true) {
            Saved::Done { name: Some(name), listed: true } => check(
                "new project named past the kept scene",
                name == "SCENE 2",
                &format!("got {}", name),
            ),
            other => check("new project saved", false, &format!("{:?}", other)),
        }
        check(
            "old scene kept",
            store.read_named("SCENE 1").as_deref() == Some(OLD),
            &format!("{:?}", store.read_named("SCENE 1")),
        );
        check(
            "new project saved separately",
            store.read_named("SCENE 2").as_deref() == Some(NEW)
                && get(&d.join("scene.txt")) == NEW,
            "the new project is not the working scene and its name",
        );
        check(
            "two files, no duplicates",
            store.files() == vec![String::from("SCENE 1"), String::from("SCENE 2")],
            &format!("{:?}", store.files()),
        );
        check(
            "working scene belongs to the new project",
            store.current().as_deref() == Some("SCENE 2"),
            &format!("{:?}", store.current()),
        );
    }

    // 2. A named scene, New Project opened and backed out of with no change,
    //    then the old scene edited. Nothing may move, and the edit must not
    //    leave a second copy of the old scene behind.
    {
        println!("\n2. named scene, new project opened then backed out");
        let d = dir("backout");
        put(&d.join("scene.txt"), OLD);
        put(&d.join("scenes/SCENE 1.txt"), OLD);
        put(&d.join("current.txt"), "SCENE 1");
        let store = Store::new(&d);
        marker(&d);

        let before = snapshot(&d);
        check("marker taken", store.take_new_project(), "marker not taken");
        let after = snapshot(&d);
        let changed = diff(&before, &after);
        check(
            "backing out changed nothing but the marker",
            changed == vec![String::from("new_project")],
            &format!("changed {:?}", changed),
        );

        match store.save(OLD_EDITED, false) {
            Saved::Done { name: Some(name), listed: true } => check(
                "the old scene is edited under its own name",
                name == "SCENE 1",
                &format!("got {}", name),
            ),
            other => check("edit saved", false, &format!("{:?}", other)),
        }
        check(
            "no duplicate scene",
            store.files() == vec![String::from("SCENE 1")],
            &format!("{:?}", store.files()),
        );
        check(
            "the edit is in the old scene",
            store.read_named("SCENE 1").as_deref() == Some(OLD_EDITED),
            &format!("{:?}", store.read_named("SCENE 1")),
        );
    }

    // 3. A named scene, New Project, first change: exactly one copy of the old
    //    scene, the new project in a file of its own.
    {
        println!("\n3. named scene, new project, first change");
        let d = dir("named");
        put(&d.join("scene.txt"), OLD);
        put(&d.join("scenes/SCENE 1.txt"), OLD);
        put(&d.join("current.txt"), "SCENE 1");
        let store = Store::new(&d);
        marker(&d);
        store.take_new_project();

        match store.save(NEW, true) {
            Saved::Done { name: Some(name), listed: true } => check(
                "new project takes the next free name",
                name == "SCENE 2",
                &format!("got {}", name),
            ),
            other => check("new project saved", false, &format!("{:?}", other)),
        }
        check(
            "old scene untouched",
            store.read_named("SCENE 1").as_deref() == Some(OLD),
            &format!("{:?}", store.read_named("SCENE 1")),
        );
        check(
            "old scene not copied a second time",
            store.files() == vec![String::from("SCENE 1"), String::from("SCENE 2")],
            &format!("{:?}", store.files()),
        );
    }

    // 4. Changes the old scene never saved. Starting a new project must keep
    //    those too, not just the last saved state.
    {
        println!("\n4. unsaved changes, then new project");
        let d = dir("unsaved");
        put(&d.join("scene.txt"), OLD_EDITED);
        put(&d.join("scenes/SCENE 1.txt"), OLD);
        put(&d.join("current.txt"), "SCENE 1");
        let store = Store::new(&d);
        store.take_new_project();

        store.save(NEW, true);
        let kept: Vec<String> = store
            .files()
            .into_iter()
            .filter(|n| store.read_named(n).as_deref() == Some(OLD_EDITED))
            .collect();
        check(
            "the unsaved change is kept under a name",
            kept.len() == 1,
            &format!("kept as {:?}", kept),
        );
        check(
            "the last saved version is still there",
            store.read_named("SCENE 1").as_deref() == Some(OLD),
            &format!("{:?}", store.read_named("SCENE 1")),
        );
        check(
            "the new project is in the working scene",
            get(&d.join("scene.txt")) == NEW,
            "the working scene was not written",
        );
    }

    // 5. The backup cannot be written. Nothing may be written over the only
    //    copy of the old scene, and the next save must succeed once the
    //    obstacle is gone.
    {
        println!("\n5. backup cannot be written");
        let d = dir("nobackup");
        put(&d.join("scene.txt"), OLD);
        // A file where the scenes directory has to go: no named scene can be
        // written at all.
        put(&d.join("scenes"), "not a directory");
        let store = Store::new(&d);
        store.take_new_project();

        match store.save(NEW, true) {
            Saved::Held => check("the save is held", true, ""),
            other => check("the save is held", false, &format!("{:?}", other)),
        }
        check(
            "the old scene was not overwritten",
            get(&d.join("scene.txt")) == OLD,
            &format!("working={:?}", get(&d.join("scene.txt"))),
        );
        check("no name was recorded", store.current().is_none(), "a name was recorded");

        fs::remove_file(d.join("scenes")).unwrap();
        match store.save(NEW, true) {
            Saved::Done { name: Some(name), listed: true } => check(
                "the retry saves",
                name == "SCENE 2",
                &format!("got {}", name),
            ),
            other => check("the retry saves", false, &format!("{:?}", other)),
        }
        check(
            "the old scene survived and was kept",
            store.read_named("SCENE 1").as_deref() == Some(OLD),
            &format!("{:?}", store.read_named("SCENE 1")),
        );
        check(
            "no duplicate from the retry",
            store.files() == vec![String::from("SCENE 1"), String::from("SCENE 2")],
            &format!("{:?}", store.files()),
        );
    }

    // 6. The marker is a one-shot: one tap, one new project, and a launch that
    //    does not take it writes nothing.
    {
        println!("\n6. one tap, one new project");
        let d = dir("marker");
        put(&d.join("scene.txt"), OLD);
        let store = Store::new(&d);
        marker(&d);
        check("first take", store.take_new_project(), "not taken");
        check("second take", !store.take_new_project(), "taken twice");
        check(
            "no marker, nothing written",
            get(&d.join("scene.txt")) == OLD && store.files().is_empty(),
            "taking the marker wrote something",
        );
    }

    // 7. The home screen side of the same promise. The marker rules themselves
    //    are run on a JVM by tools/NewProjectMarkerCheck.java, against the
    //    class the app ships; this checks the wiring that reaches them.
    {
        println!("\n7. home screen wiring for the marker");
        let created = HOME.matches("new NewProjectMarker(getFilesDir())").count();
        check(
            "the marker is created once, on the home screen",
            created == 1,
            &format!("{}", created),
        );
        check(
            "a fresh home screen clears a stale one",
            HOME.contains("marker.clearStale();"),
            "onCreate does not clear it",
        );
        check(
            "a returning home screen clears one",
            HOME.matches("marker.clearStale();").count() >= 2,
            "onResume does not clear it",
        );
        check(
            "a pause marks the launch as possibly over",
            HOME.contains("marker.paused();"),
            "onPause does not mark it",
        );
        check(
            "new project leaves it, any other launch throws it away",
            HOME.contains("marker.leave();") && HOME.contains("marker.discard();"),
            "openEditor does not distinguish the two launches",
        );
        check(
            "a launch that never started takes it back",
            HOME.matches("marker.discard();").count() >= 2,
            "the failure path does not take it back",
        );
    }

    // 8. The editor's own scene actions. New scene replaces the working one,
    //    so an unnamed working scene has to be kept first - and the new name
    //    has to be taken after that, or it lands on the name just used.
    {
        println!("\n8. in-editor new scene, unnamed working scene");
        let d = dir("editor-new");
        put(&d.join("scene.txt"), OLD);
        let store = Store::new(&d);

        let kept = store.keep();
        check("the working scene is kept", kept.as_deref() == Some("SCENE 1"), &format!("{:?}", kept));
        let name = store.next_name(&store.files());
        check("the new name clears the kept one", name == "SCENE 2", &format!("got {}", name));
        store.write_named(&name, "");
        store.set_current(&name);
        store.save("", false);
        check(
            "the old scene survives the new one",
            store.read_named("SCENE 1").as_deref() == Some(OLD),
            &format!("{:?}", store.read_named("SCENE 1")),
        );
        check(
            "one new scene, no extra copies",
            store.files() == vec![String::from("SCENE 1"), String::from("SCENE 2")],
            &format!("{:?}", store.files()),
        );
    }

    // 9. The same action on a scene that already has a name must not copy it.
    {
        println!("\n9. in-editor new scene, named working scene");
        let d = dir("editor-new-named");
        put(&d.join("scene.txt"), OLD);
        put(&d.join("scenes/SCENE 1.txt"), OLD);
        put(&d.join("current.txt"), "SCENE 1");
        let store = Store::new(&d);
        check("nothing to keep", store.keep().is_none(), "a copy was made");
        check(
            "still one file",
            store.files() == vec![String::from("SCENE 1")],
            &format!("{:?}", store.files()),
        );
    }

    // 10. Duplicate is the other way of naming the working scene, and it must
    //     not leave a second copy of the same content behind.
    {
        println!("\n10. duplicate an unnamed working scene");
        let d = dir("editor-dup");
        put(&d.join("scene.txt"), OLD);
        let store = Store::new(&d);
        let name = store.next_name(&store.files());
        store.write_named(&name, OLD);
        store.set_current(&name);
        check(
            "one copy under the new name",
            store.files() == vec![String::from("SCENE 1")]
                && store.read_named("SCENE 1").as_deref() == Some(OLD),
            &format!("{:?}", store.files()),
        );
        check(
            "a later save does not copy it again",
            store.keep().is_none(),
            "keep made a copy of content already saved",
        );
    }

    // 11. The named copy fails after the working scene was written. The change
    //     is safe, the list is one save behind, and the next save puts the name
    //     there once - not a second copy of the scene.
    {
        println!("\n11. named copy fails, then catches up");
        let d = dir("unlisted");
        put(&d.join("scene.txt"), OLD);
        put(&d.join("current.txt"), "SCENE 1");
        put(&d.join("scenes"), "not a directory");
        let store = Store::new(&d);

        match store.save(OLD_EDITED, false) {
            Saved::Done { name: Some(name), listed } => {
                check("the save names the scene", name == "SCENE 1", &format!("got {}", name));
                check("and says the list is behind", !listed, "listed as written");
            }
            other => check("the save is not lost", false, &format!("{:?}", other)),
        }
        check(
            "the change is in the working scene",
            get(&d.join("scene.txt")) == OLD_EDITED,
            &format!("{:?}", get(&d.join("scene.txt"))),
        );

        fs::remove_file(d.join("scenes")).unwrap();
        match store.save(OLD_EDITED, false) {
            Saved::Done { name: Some(name), listed: true } => {
                check("the next save writes the same name", name == "SCENE 1", &format!("got {}", name))
            }
            other => check("the next save lists it", false, &format!("{:?}", other)),
        }
        check(
            "the list catches up once, with the newest content",
            store.files() == vec![String::from("SCENE 1")]
                && store.read_named("SCENE 1").as_deref() == Some(OLD_EDITED),
            &format!("{:?} {:?}", store.files(), store.read_named("SCENE 1")),
        );
    }

    // 12. Every save keeps the version it replaces, so a save that writes
    //     something wrong costs one save rather than the scene.
    {
        println!("\n12. the save before this one is kept beside the scene");
        let d = dir("backup");
        put(&d.join("scene.txt"), OLD);
        let store = Store::new(&d);
        store.save(OLD_EDITED, false);
        check(
            "the replaced scene is beside it as scene.txt.bak",
            get(&d.join("scene.txt.bak")) == OLD,
            &format!("{:?}", get(&d.join("scene.txt.bak"))),
        );
        // A second save pushes the first backup to .bak2 and keeps one
        // generation behind it, so two saves back is still on disk.
        let third = "scenestudio 2\n0.0 0.0 0.0 1.0 0.0 0.0 0 0.0 1.0\nexport 16 9 8\n";
        store.save(third, false);
        check(
            "the backup follows the saves",
            get(&d.join("scene.txt.bak")) == OLD_EDITED,
            &format!("{:?}", get(&d.join("scene.txt.bak"))),
        );
        check(
            "and one generation older is kept too",
            get(&d.join("scene.txt.bak2")) == OLD,
            &format!("{:?}", get(&d.join("scene.txt.bak2"))),
        );
        check(
            "the working scene is the newest save",
            get(&d.join("scene.txt")) == third,
            &format!("{:?}", get(&d.join("scene.txt"))),
        );
        // A file that is not a scene must not push a good backup out.
        fs::write(d.join("scene.txt"), "half a line, no header").unwrap();
        store.save(OLD_EDITED, false);
        check(
            "a file that is not a scene is not kept as a backup",
            get(&d.join("scene.txt.bak")) == OLD_EDITED,
            &format!("{:?}", get(&d.join("scene.txt.bak"))),
        );
        check(
            "and the good one behind it is still there",
            get(&d.join("scene.txt.bak2")) == OLD,
            &format!("{:?}", get(&d.join("scene.txt.bak2"))),
        );
    }

    // 13. A named scene gets the same treatment, because it is his work too.
    {
        println!("\n13. a named scene keeps the version it replaces");
        let d = dir("backup-named");
        let store = Store::new(&d);
        store.write_named("SCENE 1", OLD);
        store.write_named("SCENE 1", OLD_EDITED);
        check(
            "the named copy keeps its previous version",
            get(&d.join("scenes/SCENE 1.txt.bak")) == OLD,
            &format!("{:?}", get(&d.join("scenes/SCENE 1.txt.bak"))),
        );
        check(
            "and the named scene is the new one",
            store.read_named("SCENE 1").as_deref() == Some(OLD_EDITED),
            &format!("{:?}", store.read_named("SCENE 1")),
        );
        check(
            "the backups are not listed as scenes",
            store.files() == vec![String::from("SCENE 1")],
            &format!("{:?}", store.files()),
        );
    }

    // 14. A scene that does not read as a scene falls back to the backup
    //     beside it, keeps the broken bytes, and says which file it used.
    {
        println!("\n14. a broken scene falls back to its backup");
        let d = dir("fallback");
        put(&d.join("scene.txt"), "this is not a scene at all");
        put(&d.join("scene.txt.bak"), OLD);
        let store = Store::new(&d);
        let loaded = store.load_with_backup().expect("the backup must be used");
        check("the backup is what loads", loaded.text == OLD, &format!("{:?}", loaded.text));
        check(
            "and it says it came from the backup",
            loaded.from == scenes::LoadSource::Backup,
            &format!("{:?}", loaded.from),
        );
        check(
            "the broken file is kept untouched beside it",
            get(&d.join("scene.txt.bad")) == "this is not a scene at all",
            &format!("{:?}", get(&d.join("scene.txt.bad"))),
        );
        check(
            "and the working file is left alone until a save replaces it",
            get(&d.join("scene.txt")) == "this is not a scene at all",
            &format!("{:?}", get(&d.join("scene.txt"))),
        );

        // A header with no objects in it is not a scene either.
        let d2 = dir("fallback-empty");
        put(&d2.join("scene.txt"), "scenestudio 2\nexport 16 9 6\n");
        put(&d2.join("scene.txt.bak"), OLD);
        let loaded = Store::new(&d2).load_with_backup().expect("backup");
        check("a scene with no objects falls back too", loaded.text == OLD, &format!("{:?}", loaded.from));
    }

    // 15. No working scene at all: the backup is still worth loading.
    {
        println!("\n15. a missing scene file falls back to the backup");
        let d = dir("fallback-missing");
        put(&d.join("scene.txt.bak"), OLD);
        let loaded = Store::new(&d).load_with_backup().expect("backup");
        check("the backup loads", loaded.text == OLD, &format!("{:?}", loaded.text));
        check(
            "and says so",
            loaded.from == scenes::LoadSource::Backup,
            &format!("{:?}", loaded.from),
        );
        check(
            "no broken file is invented",
            !d.join("scene.txt.bad").exists(),
            "a .bad file was written for a missing scene",
        );
        check(
            "and nothing is created in its place",
            !d.join("scene.txt").exists(),
            "the working file was created by a load",
        );
    }

    // 16. Both copies broken: nothing is invented, and nothing is lost.
    {
        println!("\n16. a broken scene whose backup is also broken");
        let d = dir("fallback-both");
        put(&d.join("scene.txt"), "garbage");
        put(&d.join("scene.txt.bak"), "more garbage");
        put(&d.join("scene.txt.bak2"), "still garbage");
        let store = Store::new(&d);
        check("nothing is loaded", store.load_with_backup().is_none(), "something loaded");
        check(
            "every file is still on disk as it was",
            get(&d.join("scene.txt")) == "garbage"
                && get(&d.join("scene.txt.bak")) == "more garbage"
                && get(&d.join("scene.txt.bak2")) == "still garbage",
            "a file changed",
        );
    }

    // 17. A good scene never falls back, even when a backup is sitting there.
    {
        println!("\n17. a good scene is never replaced by a backup");
        let d = dir("no-fallback");
        put(&d.join("scene.txt"), OLD_EDITED);
        put(&d.join("scene.txt.bak"), OLD);
        let loaded = Store::new(&d).load_with_backup().expect("the scene itself");
        check("the working scene loads", loaded.text == OLD_EDITED, &format!("{:?}", loaded.text));
        check(
            "and it is not reported as a restore",
            loaded.from == scenes::LoadSource::Working,
            &format!("{:?}", loaded.from),
        );
    }

    let (passed, failed) = (PASSED.load(Ordering::SeqCst), FAILED.load(Ordering::SeqCst));
    println!("\n{} passed, {} failed", passed, failed);
    if failed > 0 {
        std::process::exit(1);
    }
}

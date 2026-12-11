"""The screens the user opens have to be in the APK, not just in the source.

The failure this exists for: an activity that was in no build for days while
every check said green. Two questions are asked of the built APK:

 1. Is every Java class the app opens actually in the dex? A missing activity is
    a screen that cannot open at all.
 2. Is the text he must read in the native library? Not as a whole word: the
    optimizer writes short literals straight into the machine code as
    immediates, so "GRID" arrives as one four byte store and "ZZ" as another and
    a search for the whole word fails on a string that is plainly there. Four
    characters is the unit that survives - every store is at least that wide.

Usage: python3 tools/strings_check.py <apk> [--list FILE]
"""
import subprocess, sys, tempfile, zipfile
from pathlib import Path

# Row labels and the values they show. Kept here rather than read from the
# source on purpose: this is the list of what he must be able to read, and it
# should only change when the screen changes.
MUST_READ = [
    # The sheet's own words, eight characters or longer. Shorter literals are
    # written into the machine code as immediates - on arm64 a four byte word
    # becomes two 16-bit halves in separate instructions - so they cannot be
    # found by searching the file at all, and this check does not pretend
    # otherwise. The harness renders the short ones from the app's own drawing
    # code; these long ones prove the drawing code itself is in the build.
    "CONTROLS", "DUPLICATE", "MATERIAL", "CAMERA A", "ADD SHOT", "DEL SHOT",
    "NO SAVED SCENES", "SEND A SCREENSHOT OF THIS SCREEN", "DRAG TO LOOK AROUND",
    "TAP AN OBJECT TO PICK IT", "DRAG IT TO MOVE IT", "PINCH AND TWIST ON IT",
    "TAP ANYWHERE TO START",
]


CLASSES = [
    "com/mostafa/scenestudiorust/SceneActivity",
    "com/mostafa/scenestudiorust/HomeActivity",
    "com/mostafa/scenestudiorust/ExportService",
]


def blobs(apk: Path):
    out = []
    with zipfile.ZipFile(apk) as z:
        for name in z.namelist():
            if name.endswith(".so") or name.endswith(".dex"):
                out.append((name, z.read(name)))
    return out


def main():
    apk = Path(sys.argv[1])
    words = MUST_READ
    if "--list" in sys.argv:
        f = Path(sys.argv[sys.argv.index("--list") + 1])
        words = [w.strip() for w in f.read_text().splitlines() if w.strip()]
    parts = blobs(apk)
    if not parts:
        print("no .so and no .dex in %s" % apk)
        return 1
    missing = []
    for c in CLASSES:
        where = [n for n, b in parts if c.encode() in b]
        if not where:
            missing.append(c)
            print("MISSING  class %-40s not in the dex" % c)
        else:
            print("ok       class %-40s %s" % (c, ", ".join(where)))
    for w in words:
        where = [n for n, b in parts if w.encode() in b]
        if not where:
            missing.append(w)
            print("MISSING  %-34s nowhere in the APK" % w)
        else:
            print("ok       %-34s %s" % (w, ", ".join(where)))
    if missing:
        print("\n%d of %d are not in the APK: %s" % (len(missing), len(words) + len(CLASSES), ", ".join(missing)))
        print("Something he is supposed to see is not in the build. Do not ship this.")
        return 1
    print("\nall %d words and %d classes are in the APK" % (len(words), len(CLASSES)))
    return 0


if __name__ == "__main__":
    sys.exit(main())

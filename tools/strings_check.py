"""Every word the user has to read on the screen has to be inside the APK.

The failure this exists for: code that is not in the build at all while every
check says green. A label or a value can only be drawn if its text is in the
library or the dex, so each one is looked for in both, and a missing one fails
the build instead of being found on a phone.

Usage: python3 tools/strings_check.py <apk> [--list FILE]
"""
import subprocess, sys, tempfile, zipfile
from pathlib import Path

# Row labels and the values they show. Kept here rather than read from the
# source on purpose: this is the list of what he must be able to read, and it
# should only change when the screen changes.
MUST_READ = [
    # The sheet's rows and keys.
    "CONTROLS", "OBJECT", "FRAME", "LENGTH", "TITLE", "PLACE", "LIGHT +",
    "LIGHT -", "MUSIC", "VOLUME", "SOUND", "SCENES", "MODELS", "BACK", "FLOOR",
    "SHAPE", "MATERIAL", "DUPLICATE", "UNDO", "REDO", "STILL", "CAMERA A",
    "ADD SHOT", "DEL SHOT", "EXPORT", "DEMO", "COLOR", "RESET", "ADD",
    # The values those rows show.
    "NO TRACK", "MUTED", "GRID", "CLEAN", "STUDIO", "BOTTOM", "16:9", "HIGH",
    "MEDIUM", "SMALL", "NONE",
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
    for w in words:
        where = [n for n, b in parts if w.encode() in b]
        if not where:
            missing.append(w)
            print("MISSING  %-12s not in the library or the dex" % w)
        else:
            print("ok       %-12s %s" % (w, ", ".join(where)))
    if missing:
        print("\n%d of %d words are not in the APK: %s" % (len(missing), len(words), ", ".join(missing)))
        print("A word that is not in the build cannot be drawn. Do not ship this.")
        return 1
    print("\nall %d words are in the APK" % len(words))
    return 0


if __name__ == "__main__":
    sys.exit(main())

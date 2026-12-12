#!/usr/bin/env python3
"""Catch the failure that costs a CI run: a Java file that uses an Android
class without importing it (d8/javac then dies with 'cannot find symbol').

Every simple class name that exists in android.jar is collected, then each
android/*.java file is scanned for uses of those names. A use is fine when the
file imports that exact class (or its package), or names it fully qualified.
"""
import os
import re
import sys
import zipfile
from pathlib import Path


def find_jar():
    env = os.environ.get("SCENE_ANDROID_JAR")
    if env:
        return Path(env)
    local = Path("/tmp/sdk/android-34/android.jar")
    if local.exists():
        return local
    home = os.environ.get("ANDROID_HOME") or os.environ.get("ANDROID_SDK_ROOT")
    if home:
        hits = sorted(Path(home).glob("platforms/*/android.jar"))
        if hits:
            return hits[-1]
    return local


JAR = find_jar()
JAVA_DIR = Path("android")

def jar_classes():
    if not JAR.exists():
        print(f"skip: {JAR} not present")
        return None
    names = {}
    with zipfile.ZipFile(JAR) as z:
        for n in z.namelist():
            if not n.endswith(".class") or "$" in n:
                continue
            pkg, _, cls = n[:-6].rpartition("/")
            names.setdefault(cls, set()).add(pkg.replace("/", "."))
    return names

def main():
    classes = jar_classes()
    if classes is None:
        return 0
    files = sorted(JAVA_DIR.glob("*.java"))
    own = set()
    for f in files:
        own |= set(re.findall(r"\b(?:class|interface|enum)\s+([A-Z][A-Za-z0-9_]*)", f.read_text()))
    bad = 0
    for f in files:
        src = f.read_text()
        body = re.sub(r"/\*.*?\*/", "", src, flags=re.S)
        body = re.sub(r"//[^\n]*", "", body)
        body = re.sub(r'"(?:\\.|[^"\\])*"', '""', body)
        body = re.sub(r"'(?:\\.|[^'\\])*'", "''", body)
        imports = set(re.findall(r"^import\s+(?:static\s+)?([\w.]+);", body, re.M))
        used = set(re.findall(r"\b([A-Z][A-Za-z0-9_]*)\b", body))
        for name in sorted(used & classes.keys()):
            pkgs = classes[name]
            if name in own or "java.lang" in pkgs:
                continue
            if any(i == f"{p}.{name}" for p in pkgs for i in imports):
                continue
            if any(i == p + ".*" for p in pkgs for i in imports):
                continue
            if re.search(r"\b(?:[\w.]+\.)" + name + r"\b", body):
                continue
            print(f"{f}: uses {name} without import (candidates: {', '.join(sorted(pkgs))[:120]})")
            bad += 1
    if bad:
        print(f"{bad} missing import(s)")
        return 1
    print(f"imports ok in {len(files)} file(s)")
    return 0

sys.exit(main())

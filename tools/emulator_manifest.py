#!/usr/bin/env python3
"""Make the editor launchable from adb, for the emulator build only.

The shipped manifest keeps SceneActivity unexported, so only the home screen can
start it. On the emulator that would mean tapping a button through the UI, which
has already failed twice for reasons that have nothing to do with the app. This
rewrites the manifest in the checkout so the job can start the editor directly.
"""
import sys

PATH = 'android/AndroidManifest.xml'

s = open(PATH, encoding='utf-8').read()
before = s
s = s.replace(
    'android:name=".SceneActivity"\n            android:exported="false"',
    'android:name=".SceneActivity"\n            android:exported="true"',
)
s = s.replace(
    'android:name=".EditorActivity"\n            android:exported="false"',
    'android:name=".EditorActivity"\n            android:exported="true"',
)
s = s.replace(
    'android:name=".DesignActivity"\n            android:exported="false"',
    'android:name=".DesignActivity"\n            android:exported="true"',
)
if s == before:
    sys.exit('neither editor block found in ' + PATH)
open(PATH, 'w', encoding='utf-8').write(s)
print('the editors are exported for the emulator build')

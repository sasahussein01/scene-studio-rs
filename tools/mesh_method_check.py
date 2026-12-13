#!/usr/bin/env python3
"""Flag bare calls to methods a class does not declare.

The 0.173.2 build died on `quad(...)` inside Meshes.Builder because a rewrite
deleted the helper while three other builders still called it. javac catches
that; nothing local could. This is the cheap local version of that check for
the one file where a rewrite is routine.
"""
import re, sys

def check(path, cls):
    src = open(path).read()
    m = re.search(r'class\s+' + cls + r'\b[^{]*\{', src)
    if not m:
        print('no class %s in %s' % (cls, path)); return 1
    i = m.end(); depth = 1
    while depth and i < len(src):
        if src[i] == '{': depth += 1
        elif src[i] == '}': depth -= 1
        i += 1
    body = src[m.end():i-1]
    declared = set(re.findall(r'^\s*(?:public|private|protected|static|final|abstract|\s)*[\w\[\]]+\s+(\w+)\s*\(', body, re.M))
    bad = []
    for call in re.finditer(r'(?<![\w.])([a-z]\w*)\s*\(', body):
        name = call.group(1)
        if name in declared: continue
        if name in ('if','for','while','switch','return','new','catch','synchronized','assert','super','this'): continue
        line = body[:call.start()].count('\n') + 1
        bad.append((line, name))
    if bad:
        for line, name in bad:
            print('%s:%s in %s: call to undeclared %s()' % (path, line, cls, name))
        return 1
    print('%s %s: %d methods, every bare call resolves' % (path, cls, len(declared)))
    return 0

rc = 0
for path, cls in [('android/Meshes.java', 'Builder')]:
    rc |= check(path, cls)
sys.exit(rc)

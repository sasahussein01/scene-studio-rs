#!/usr/bin/env python3
"""Fail the run when the layout guard found a fault.

The app registers every rectangle it fills and refuses a caption that does not
fit its key; both write a line to the trace. A run that has one of those lines
is a failed run, so nobody has to spot it in a picture twenty minutes later.
"""
import sys

# Only the guard's complaints. Its liveness line ("layout: guard on, N
# rectangles") starts with the same word and is not a fault, so the patterns
# are explicit rather than a prefix.
BAD = ("layout: text too wide:", "layout: \"", " is not inside \"")


def main(path: str) -> int:
    try:
        with open(path, "r", encoding="utf-8", errors="replace") as f:
            lines = f.read().splitlines()
    except OSError as e:
        print(f"layout check: cannot read {path}: {e}")
        return 2
    hits = [l for l in lines if any(m in l for m in BAD)]
    for l in hits[:20]:
        print(l)
    if hits:
        print(f"layout check: {len(hits)} layout fault(s) in {path}")
        return 1
    print(f"layout check: clean ({len(lines)} trace lines)")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1] if len(sys.argv) > 1 else "early.txt"))

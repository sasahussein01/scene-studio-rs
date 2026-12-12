//! What was drawn this frame, and what it ran into.
//!
//! Every layout fault today was the same fault: something drawn without
//! knowing whether it fits. A chip over the frame, the status strip over
//! itself, a caption wider than its key, a key printing two words in one seat.
//! Each one was found by looking at a picture twenty minutes after a run.
//!
//! So every text run and every key registers the rectangle it fills, and at the
//! end of the frame any two rectangles that intersect are named in the trace,
//! once each. A run of text wider than the room it was given is refused rather
//! than drawn, and named the same way.

use std::cell::RefCell;
use std::collections::HashSet;

/// The guard costs a pairwise pass over the frame's rectangles. It is on for
/// the builds we verify with, and it says nothing when the frame is clean.
pub const GUARD: bool = true;

struct Rect {
    name: String,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

thread_local! {
    static FRAME: RefCell<Vec<Rect>> = const { RefCell::new(Vec::new()) };
    static SEEN: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
}

/// Start a frame's list.
pub fn begin() {
    if !GUARD {
        return;
    }
    FRAME.with(|f| f.borrow_mut().clear());
}

/// A rectangle that was filled this frame.
pub fn rect(name: &str, x: f32, y: f32, w: f32, h: f32) {
    if !GUARD || w <= 0.0 || h <= 0.0 {
        return;
    }
    FRAME.with(|f| {
        let mut f = f.borrow_mut();
        if f.len() < 900 {
            f.push(Rect {
                name: name.chars().take(28).collect(),
                x,
                y,
                w,
                h,
            });
        }
    });
}

/// A run of text wider than the room it has. Refused, and named once.
pub fn too_wide(name: &str, measured: f32, room: f32) -> bool {
    if !GUARD || measured <= room + 0.5 {
        return false;
    }
    let key = format!("wide:{}", name);
    let first = SEEN.with(|s| s.borrow_mut().insert(key));
    if first {
        crate::trace::line(&format!(
            "layout: text too wide: \"{}\" measures {:.0} in {:.0}",
            name, measured, room
        ));
    }
    true
}

/// Every pair that intersects, named once each.
pub fn report() {
    if !GUARD {
        return;
    }
    {
        // Proof the guard is alive, once, with the count it saw. Without this
        // an empty trace is ambiguous: a clean frame, or a guard that never ran.
        let n = FRAME.with(|f| f.borrow().len());
        let first = SEEN.with(|s| s.borrow_mut().insert("alive".to_string()));
        if first {
            crate::trace::line(&format!("layout: guard on, {} rectangles this frame", n));
        }
    }
    FRAME.with(|f| {
        let f = f.borrow();
        for i in 0..f.len() {
            for j in (i + 1)..f.len() {
                let (a, b) = (&f[i], &f[j]);
                // A key's own background and its label are meant to touch, and
                // a plate behind a word is meant to contain it. Only two
                // *peers* count: both are text runs, or both are keys.
                let overlap = a.x < b.x + b.w
                    && b.x < a.x + a.w
                    && a.y < b.y + b.h
                    && b.y < a.y + a.h;
                if !overlap {
                    continue;
                }
                // A container and the thing inside it are meant to overlap:
                // that is what a caption is, and what a strip is. A chip that
                // merely sticks into the frame is not contained by it, so the
                // frame stays a plain rectangle.
                let contains = |outer: &Rect, inner: &Rect| {
                    outer.x <= inner.x + 0.5
                        && outer.y <= inner.y + 0.5
                        && outer.x + outer.w >= inner.x + inner.w - 0.5
                        && outer.y + outer.h >= inner.y + inner.h - 0.5
                };
                let is_key = |r: &Rect| r.name.starts_with("key:");
                // A frame and a strip hold words by design: a hint card over
                // the frame is not a fault, and neither is a caption in its
                // key. A *key* over the frame is a fault, so the frame stays a
                // container for text and a peer for keys.
                let is_container = |r: &Rect| is_key(r) || r.name == "strip" || r.name == "frame";
                let holds_text = |a: &Rect, b: &Rect| is_container(a) && !is_key(b);
                if holds_text(a, b) || holds_text(b, a) {
                    continue;
                }
                if (is_container(a) && contains(a, b)) || (is_container(b) && contains(b, a)) {
                    continue;
                }
                // Touching edges are not an overlap.
                let w = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
                let h = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
                if w < 1.5 || h < 1.5 {
                    continue;
                }
                // A caption that pokes out of the key or strip it belongs to
                // is the case a containment rule would otherwise hide. Name
                // both rectangles so the number says which one is lying.
                let (outer, inner) = if is_container(a) {
                    (a, b)
                } else if is_container(b) {
                    (b, a)
                } else {
                    (&*a, &*b)
                };
                if is_container(outer) && !contains(outer, inner) {
                    let key = format!("escape:{}|{}", outer.name, inner.name);
                    let first = SEEN.with(|s| s.borrow_mut().insert(key));
                    if first {
                        crate::trace::line(&format!(
                            "layout: \"{}\" {:.0}x{:.0} at {:.0},{:.0} is not inside \"{}\" {:.0}x{:.0} at {:.0},{:.0}",
                            inner.name, inner.w, inner.h, inner.x, inner.y,
                            outer.name, outer.w, outer.h, outer.x, outer.y
                        ));
                    }
                }
                let key = format!("overlap:{}|{}", a.name, b.name);
                let first = SEEN.with(|s| s.borrow_mut().insert(key));
                if first {
                    crate::trace::line(&format!(
                        "layout: \"{}\" {:.0}x{:.0} at {:.0},{:.0} overlaps \"{}\" {:.0}x{:.0} at {:.0},{:.0} by {:.0}x{:.0}",
                        a.name, a.w, a.h, a.x, a.y, b.name, b.w, b.h, b.x, b.y, w, h
                    ));
                }
            }
        }
    });
}

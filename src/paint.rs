//! Painting the window without OpenGL, and the layout of a failure screen.
//!
//! The system splash is only taken away when the app puts a frame on screen,
//! and every colour path in the main loop needs a GL context to draw with. So
//! when EGL is the thing that failed, the app had no way to say so and the
//! splash stayed up for ever. This posts a frame straight into the window
//! buffer instead: no context, no shader, no driver. It is the only drawing
//! the app can do when there is nothing to draw with.
//!
//! The layout lives in `plan`, which returns a background colour and a list of
//! rectangles. That is the whole screen, and both painters draw it: this file
//! writes it into the window buffer, and `gfx::failure` draws the same list
//! with the scissor rectangle when there is a context but no renderer. One
//! definition, so a screenshot from either path says the same thing.

use std::ffi::c_void;

use crate::font;

#[repr(C)]
struct Buffer {
    width: i32,
    height: i32,
    stride: i32,
    format: i32,
    bits: *mut c_void,
    reserved: [u32; 6],
}

#[repr(C)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

// WINDOW_FORMAT_RGB_565. Everything else the framework hands a normal
// activity window is 32 bits a pixel.
const FORMAT_RGB_565: i32 = 4;

/// The two formats an activity window is handed to us in, as the platform
/// numbers them. These are also the numbers a config reports as its native
/// visual id, so a config's format can be compared with a window's directly.
pub const WINDOW_RGBA_8888: i32 = 1;
/// WINDOW_FORMAT_RGBX_8888: 32 bits a pixel with no alpha channel at all, so
/// the compositor has nothing to blend the frame into.
pub const WINDOW_RGBX_8888: i32 = 2;
pub const WINDOW_RGB_565: i32 = 4;

#[link(name = "android")]
extern "C" {
    fn ANativeWindow_getFormat(window: *mut c_void) -> i32;
    fn ANativeWindow_getWidth(window: *mut c_void) -> i32;
    fn ANativeWindow_getHeight(window: *mut c_void) -> i32;
    fn ANativeWindow_setBuffersGeometry(
        window: *mut c_void,
        width: i32,
        height: i32,
        format: i32,
    ) -> i32;
    fn ANativeWindow_acquire(window: *mut c_void);
    fn ANativeWindow_release(window: *mut c_void);
    fn ANativeWindow_lock(window: *mut c_void, out: *mut Buffer, dirty: *mut Rect) -> i32;
    fn ANativeWindow_unlockAndPost(window: *mut c_void) -> i32;
}

/// A failure as a screenshot has to carry it: the colour he already has a key
/// for, a short code that names the step, and the words the failure came with
/// when there are any. The colour alone cannot tell one panic from another;
/// the code and the note can, without counting anything.
pub struct Failure {
    pub colour: [f32; 4],
    pub code: &'static str,
    pub note: String,
}

impl Failure {
    pub fn new(colour: [f32; 4], code: &'static str, note: &str) -> Failure {
        Failure {
            colour,
            code,
            note: note.to_string(),
        }
    }
}

/// One filled rectangle of the report, in window pixels, top left origin.
pub struct Block {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub rgb: (u32, u32, u32),
}

fn to8(v: f32) -> u32 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32
}

/// Every startup screen the app can show, as a background and rectangles.
///
/// With no failure this is the screen the app has always shown while it
/// starts: near-black, with one green block per step reached. With a failure
/// the background is the failure colour, the code is written across the middle
/// in large letters, the reason sits under it, and the same row of blocks
/// stays at the bottom - so one screenshot carries the failure class, the
/// reason, and how far startup got, which the colour alone could not.
pub fn plan(
    w: i32,
    h: i32,
    stage: i32,
    total: i32,
    fail: Option<&Failure>,
) -> ((u32, u32, u32), Vec<Block>) {
    let w = w.max(1);
    let h = h.max(1);
    let mut out: Vec<Block> = Vec::new();
    let total = total.max(1);
    let stage = stage.clamp(0, total);

    let (bg, reached, unreached) = match fail {
        None => ((0x0B, 0x0D, 0x12), (0x35, 0xC4, 0x6A), (0x22, 0x26, 0x30)),
        Some(f) => {
            let c = (to8(f.colour[0]), to8(f.colour[1]), to8(f.colour[2]));
            // White reads on every failure colour the app uses.
            let unreached = (c.0 * 45 / 100, c.1 * 45 / 100, c.2 * 45 / 100);
            (c, (0xF2, 0xF2, 0xF2), unreached)
        }
    };

    if let Some(f) = fail {
        // The code, as large as the width allows.
        let n = f.code.chars().count().max(1) as f32;
        let px = ((w as f32 * 0.82) / (6.0 * n - 1.0))
            .min(h as f32 * 0.16)
            .clamp(2.0, 72.0);
        let tw = font::width(f.code, px);
        text(
            &mut out,
            f.code,
            ((w as f32 - tw) * 0.5).max(w as f32 * 0.04),
            h as f32 * 0.16,
            px,
            reached,
        );

        // The reason. Its size comes from the room it has to fit in, not the
        // other way round: a message cut in half is worse than a small one,
        // and the message is the whole point of the screen.
        let step_px = (h as f32 * 0.030).clamp(2.0, 10.0);
        let blocks_top = h as f32 - h as f32 / 8.0 - (h as f32 / 40.0).max(4.0);
        let mut y = h as f32 * 0.16 + 7.0 * px + h as f32 * 0.07;
        let avail = (blocks_top - 9.0 * step_px - h as f32 * 0.04 - y).max(1.0);
        let mut npx = (px * 0.30).clamp(2.0, 11.0);
        let mut lines = wrap(&f.note, ((w as f32 * 0.90) / (6.0 * npx)).max(8.0) as usize);
        while lines.len() as f32 * 9.0 * npx > avail && npx > 2.5 {
            npx = (npx * 0.90).max(2.0);
            lines = wrap(&f.note, ((w as f32 * 0.90) / (6.0 * npx)).max(8.0) as usize);
        }
        let line_h = 9.0 * npx;
        for line in lines.iter() {
            let lw = font::width(line, npx);
            text(
                &mut out,
                line,
                ((w as f32 - lw) * 0.5).max(w as f32 * 0.03),
                y,
                npx,
                reached,
            );
            y += line_h;
        }
        // The step, in words, under the reason and above the row.
        let step = format!("STEP {}/{}", stage, total);
        let sw = font::width(&step, step_px);
        text(
            &mut out,
            &step,
            ((w as f32 - sw) * 0.5).max(w as f32 * 0.03),
            (y + h as f32 * 0.02).min(blocks_top - 9.0 * step_px - h as f32 * 0.02),
            step_px,
            reached,
        );
    }

    // The row of steps. Under a failure it sits low and thin, with the step
    // written above it, so the row is never the only thing saying where
    // startup stopped.
    let margin = w / 10;
    let span = w - 2 * margin;
    let gap = span / 40;
    let bw = (span - gap * (total - 1)) / total;
    let bh = if fail.is_some() {
        (h / 40).max(4)
    } else {
        (h / 14).max(6)
    };
    let y0 = if fail.is_some() {
        h - h / 8 - bh
    } else {
        h / 2 - bh / 2
    };
    for i in 0..total {
        out.push(Block {
            x: margin + i * (bw + gap),
            y: y0,
            w: bw,
            h: bh,
            rgb: if i < stage { reached } else { unreached },
        });
    }
    (bg, coalesce(out))
}

fn text(
    out: &mut Vec<Block>,
    s: &str,
    x: f32,
    y: f32,
    px: f32,
    rgb: (u32, u32, u32),
) {
    for (rx, ry, rw, rh) in font::runs(s, x, y, px) {
        out.push(Block {
            x: rx.round() as i32,
            y: ry.round() as i32,
            w: (rw.round() as i32).max(1),
            h: (rh.round() as i32).max(1),
            rgb,
        });
    }
}

/// Breaks a sentence into lines of at most `cols` characters, on spaces where
/// there is one, so the reason is readable instead of one long line.
fn wrap(s: &str, cols: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in s.split_whitespace() {
        let mut word = word.to_string();
        if word.chars().count() > cols {
            // A single long word (a path, a symbol) is cut rather than lost.
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            let chars: Vec<char> = word.chars().collect();
            for chunk in chars.chunks(cols) {
                lines.push(chunk.iter().collect());
            }
            word.clear();
            continue;
        }
        if line.is_empty() {
            line = word;
        } else if line.chars().count() + 1 + word.chars().count() <= cols {
            line.push(' ');
            line.push_str(&word);
        } else {
            lines.push(std::mem::take(&mut line));
            line = word;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// Merges rectangles that share a row, a height and a colour and touch, so a
/// run of glyph pixels is one rectangle instead of one per column. The
/// scissor path draws each of these as one clear, and a phone should not spend
/// a frame's budget on a screen that is not moving.
fn coalesce(mut blocks: Vec<Block>) -> Vec<Block> {
    blocks.sort_by_key(|b| (b.y, b.h, b.rgb, b.x));
    let mut out: Vec<Block> = Vec::with_capacity(blocks.len());
    for b in blocks {
        match out.last_mut() {
            Some(last)
                if last.y == b.y
                    && last.h == b.h
                    && last.rgb == b.rgb
                    && b.x <= last.x + last.w =>
            {
                let right = (b.x + b.w).max(last.x + last.w);
                last.w = right - last.x;
            }
            _ => out.push(b),
        }
    }
    out
}

/// Fills the whole window with one colour and posts it. Returns false if the
/// window would not give us a buffer, which is not worth retrying in a tight
/// loop but is worth a line in the trace.
///
/// Only call this while the window has no EGL surface on it: locking a window
/// that a context is drawing into is a fight the app would lose.
pub fn fill(window: *mut c_void, rgb: [f32; 3]) -> bool {
    if window.is_null() {
        return false;
    }
    let (r, g, b) = (to8(rgb[0]), to8(rgb[1]), to8(rgb[2]));

    unsafe {
        ANativeWindow_acquire(window);
        let mut buf = Buffer {
            width: 0,
            height: 0,
            stride: 0,
            format: 0,
            bits: std::ptr::null_mut(),
            reserved: [0; 6],
        };
        let mut rect = Rect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let locked = ANativeWindow_lock(window, &mut buf, &mut rect);
        if locked != 0 || buf.bits.is_null() || buf.stride <= 0 || buf.height <= 0 {
            ANativeWindow_release(window);
            return false;
        }
        if buf.format == FORMAT_RGB_565 {
            let p = buf.bits as *mut u16;
            let v = (((r as u16) >> 3) << 11) | (((g as u16) >> 2) << 5) | ((b as u16) >> 3);
            for y in 0..buf.height {
                let row = p.offset((y as isize) * (buf.stride as isize));
                for x in 0..buf.stride {
                    *row.offset(x as isize) = v;
                }
            }
        } else {
            // RGBA_8888 and RGBX_8888 in memory are R, G, B, then alpha or a
            // byte nobody reads. Little endian, so red is the low byte.
            let p = buf.bits as *mut u32;
            let v = r | (g << 8) | (b << 16) | (0xFF << 24);
            for y in 0..buf.height {
                let row = p.offset((y as isize) * (buf.stride as isize));
                for x in 0..buf.stride {
                    *row.offset(x as isize) = v;
                }
            }
        }
        ANativeWindow_unlockAndPost(window);
        ANativeWindow_release(window);
        true
    }
}

unsafe fn put(buf: &Buffer, x: i32, y: i32, r: u32, g: u32, b: u32) {
    if x < 0 || y < 0 || x >= buf.stride || y >= buf.height {
        return;
    }
    let at = (y as isize) * (buf.stride as isize) + x as isize;
    if buf.format == FORMAT_RGB_565 {
        let p = (buf.bits as *mut u16).offset(at);
        *p = (((r as u16) >> 3) << 11) | (((g as u16) >> 2) << 5) | ((b as u16) >> 3);
    } else {
        let p = (buf.bits as *mut u32).offset(at);
        *p = r | (g << 8) | (b << 16) | (0xFF << 24);
    }
}

/// The pixel format the window is in right now.
pub fn window_format(window: *mut c_void) -> i32 {
    if window.is_null() {
        return 0;
    }
    unsafe { ANativeWindow_getFormat(window) }
}

/// Asks the window for a pixel format, and returns what the window said: 0
/// when it accepted, non-zero when it refused. A surface only attaches to a
/// window whose format its config presents to, so this is the lever when a
/// surface will not attach, and its answer is worth reading rather than
/// assuming.
pub fn window_width(window: *mut c_void) -> i32 {
    if window.is_null() {
        return -1;
    }
    unsafe { ANativeWindow_getWidth(window) }
}

pub fn window_height(window: *mut c_void) -> i32 {
    if window.is_null() {
        return -1;
    }
    unsafe { ANativeWindow_getHeight(window) }
}

pub fn set_window_format(window: *mut c_void, format: i32) -> i32 {
    if window.is_null() {
        return -1;
    }
    unsafe { ANativeWindow_setBuffersGeometry(window, 0, 0, format) }
}

/// Draws the startup screen straight into the window buffer and posts it, with
/// no OpenGL. Written from our own thread, so it still lands when the UI
/// thread is parked, which is the case that has been taking the app down.
pub fn report(window: *mut c_void, stage: i32, total: i32, fail: Option<&Failure>) -> bool {
    paint(window, |w, h| plan(w, h, stage, total, fail))
}

/// Draws whatever `layout` makes of the window's size, straight into the
/// window buffer, and posts it. One lock and one post: the layout is decided
/// from the buffer the window actually hands us, so what is drawn cannot be a
/// different size from the window.
pub fn paint<F>(window: *mut c_void, layout: F) -> bool
where
    F: Fn(i32, i32) -> ((u32, u32, u32), Vec<Block>),
{
    if window.is_null() {
        return false;
    }
    unsafe {
        ANativeWindow_acquire(window);
        let mut buf = Buffer {
            width: 0,
            height: 0,
            stride: 0,
            format: 0,
            bits: std::ptr::null_mut(),
            reserved: [0; 6],
        };
        let mut rect = Rect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let locked = ANativeWindow_lock(window, &mut buf, &mut rect);
        if locked != 0 || buf.bits.is_null() || buf.stride <= 0 || buf.height <= 0 {
            ANativeWindow_release(window);
            return false;
        }
        let (bg, blocks) = layout(buf.stride, buf.height);
        for y in 0..buf.height {
            for x in 0..buf.stride {
                put(&buf, x, y, bg.0, bg.1, bg.2);
            }
        }
        for b in blocks {
            for y in b.y..(b.y + b.h) {
                for x in b.x..(b.x + b.w) {
                    put(&buf, x, y, b.rgb.0, b.rgb.1, b.rgb.2);
                }
            }
        }
        ANativeWindow_unlockAndPost(window);
        ANativeWindow_release(window);
        true
    }
}

//! Painting the window without OpenGL.
//!
//! The system splash is only taken away when the app puts a frame on screen,
//! and every colour path in the main loop needs a GL context to draw with. So
//! when EGL is the thing that failed, the app had no way to say so and the
//! splash stayed up for ever. This posts a flat frame straight into the window
//! buffer instead: no context, no shader, no driver. It is the only drawing
//! the app can do when there is nothing to draw with.

use std::ffi::c_void;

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

#[link(name = "android")]
extern "C" {
    fn ANativeWindow_acquire(window: *mut c_void);
    fn ANativeWindow_release(window: *mut c_void);
    fn ANativeWindow_lock(window: *mut c_void, out: *mut Buffer, dirty: *mut Rect) -> i32;
    fn ANativeWindow_unlockAndPost(window: *mut c_void) -> i32;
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
    let to = |v: f32| -> u32 { (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32 };
    let (r, g, b) = (to(rgb[0]), to(rgb[1]), to(rgb[2]));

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

/// A row of blocks, one per startup step reached, painted straight into the
/// window with no OpenGL. The Java layer says the same thing in words, but it
/// can only draw while the UI thread is free; this one is written from our own
/// thread, so it still lands when the UI thread is parked - which is the case
/// that has been taking the app down.
pub fn bar(window: *mut c_void, stage: i32, total: i32) -> bool {
    if window.is_null() || total <= 0 {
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
        let w = buf.stride;
        let h = buf.height;
        // Background: the same near-black as the Java panel, so the two look
        // like one screen rather than two.
        for y in 0..h {
            for x in 0..w {
                put(&buf, x, y, 0x0B, 0x0D, 0x12);
            }
        }
        let margin = w / 10;
        let span = w - 2 * margin;
        let gap = span / 40;
        let bw = (span - gap * (total - 1)) / total;
        let bh = (h / 14).max(6);
        let y0 = h / 2 - bh / 2;
        for i in 0..total {
            let x0 = margin + i * (bw + gap);
            let reached = i < stage;
            let (r, g, b) = if reached {
                (0x35, 0xC4, 0x6A)
            } else {
                (0x22, 0x26, 0x30)
            };
            for y in y0..(y0 + bh) {
                for x in x0..(x0 + bw) {
                    put(&buf, x, y, r, g, b);
                }
            }
        }
        ANativeWindow_unlockAndPost(window);
        ANativeWindow_release(window);
        true
    }
}

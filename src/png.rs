//! A still frame as a PNG.
//!
//! PNG wants a zlib stream, and Android ships zlib, so the compression comes
//! from the platform instead of from a dependency of our own. Everything else
//! here is the container: signature, IHDR, IDAT, IEND, and a CRC per chunk.

use std::os::raw::{c_int, c_ulong};

#[link(name = "z")]
extern "C" {
    fn compress2(
        dest: *mut u8,
        dest_len: *mut c_ulong,
        source: *const u8,
        source_len: c_ulong,
        level: c_int,
    ) -> c_int;
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for byte in data {
        crc ^= *byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

/// Encode `rgba` (rows top down) as an 8-bit RGB PNG. Empty on failure.
pub fn encode(width: usize, height: usize, rgba: &[u8]) -> Vec<u8> {
    if width == 0 || height == 0 || rgba.len() < width * height * 4 {
        return Vec::new();
    }
    // Scanlines with filter 0, alpha dropped: the frame is opaque and three
    // channels compress better than four.
    let mut raw = Vec::with_capacity(height * (1 + width * 3));
    for y in 0..height {
        raw.push(0);
        for x in 0..width {
            let i = (y * width + x) * 4;
            raw.extend_from_slice(&rgba[i..i + 3]);
        }
    }
    // compress2 cannot tell us how much room it needs: too small a buffer is
    // a Z_BUF_ERROR and a lost still. A quarter of the raw size is not enough
    // headroom for a busy frame at phone resolution, where the grain and the
    // grid lines defeat the compressor. The full raw size plus 64 KB is always
    // above zlib's compressBound, and costs nothing next to the frame that is
    // already in memory.
    let mut dest = vec![0u8; raw.len() + 65536];
    let mut dest_len = dest.len() as c_ulong;
    let rc = unsafe {
        compress2(
            dest.as_mut_ptr(),
            &mut dest_len,
            raw.as_ptr(),
            raw.len() as c_ulong,
            6,
        )
    };
    if rc != 0 {
        crate::trace::line(&format!("png: zlib refused the frame, code {}", rc));
        return Vec::new();
    }
    dest.truncate(dest_len as usize);

    let mut out = Vec::with_capacity(dest.len() + 64);
    out.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&(width as u32).to_be_bytes());
    ihdr.extend_from_slice(&(height as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &dest);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// GL hands back rows bottom up; PNG wants them top down.
pub fn flip_rows(width: usize, height: usize, rgba: &mut [u8]) {
    let stride = width * 4;
    for y in 0..height / 2 {
        let (a, b) = (y * stride, (height - 1 - y) * stride);
        for i in 0..stride {
            rgba.swap(a + i, b + i);
        }
    }
}

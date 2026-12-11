//! His own track, decoded and re-encoded.
//!
//! The muxer wants encoded samples. His file is whatever he has: an mp3, an
//! m4a, a wav, a voice memo. So the path is: MediaExtractor opens the file,
//! MediaCodec decodes it to PCM, the level is applied to the PCM, and a
//! MediaCodec AAC encoder turns it back into samples the muxer can carry.
//!
//! None of this can run anywhere but a phone, so it is written to be read as
//! much as run: every call that can fail returns None or logs, and the caller
//! treats a missing track as "no audio" rather than as a broken export.
//!
//! Behind `export::EXPORT_OWN_TRACK`. Until that is true, nothing calls it.

use std::ffi::{c_char, c_void, CString};

#[repr(C)]
struct BufferInfo {
    offset: i32,
    size: i32,
    presentation_time_us: i64,
    flags: u32,
}

const INFO_OUTPUT_FORMAT_CHANGED: isize = -2;
const INFO_TRY_AGAIN_LATER: isize = -1;
const FLAG_CODEC_CONFIG: u32 = 2;

extern "C" {
    // ---- MediaExtractor: the file itself.
    fn AMediaExtractor_new() -> *mut c_void;
    fn AMediaExtractor_delete(extractor: *mut c_void);
    fn AMediaExtractor_setDataSourceFd(
        extractor: *mut c_void,
        fd: i32,
        offset: i64,
        length: i64,
    ) -> i32;
    fn AMediaExtractor_getTrackCount(extractor: *mut c_void) -> usize;
    fn AMediaExtractor_getTrackFormat(extractor: *mut c_void, track: usize) -> *mut c_void;
    fn AMediaExtractor_selectTrack(extractor: *mut c_void, track: usize) -> i32;
    fn AMediaExtractor_readSampleData(
        extractor: *mut c_void,
        buffer: *mut u8,
        capacity: usize,
    ) -> isize;
    fn AMediaExtractor_getSampleTime(extractor: *mut c_void) -> i64;
    fn AMediaExtractor_advance(extractor: *mut c_void) -> bool;

    // ---- MediaCodec: decode, and later encode.
    fn AMediaCodec_createDecoderByType(mime: *const c_char) -> *mut c_void;
    fn AMediaCodec_createEncoderByType(mime: *const c_char) -> *mut c_void;
    fn AMediaCodec_configure(
        codec: *mut c_void,
        format: *mut c_void,
        surface: *mut c_void,
        crypto: *mut c_void,
        flags: u32,
    ) -> i32;
    fn AMediaCodec_start(codec: *mut c_void) -> i32;
    fn AMediaCodec_stop(codec: *mut c_void) -> i32;
    fn AMediaCodec_delete(codec: *mut c_void);
    fn AMediaCodec_dequeueInputBuffer(codec: *mut c_void, timeout_us: i64) -> isize;
    fn AMediaCodec_getInputBuffer(codec: *mut c_void, index: usize, out_size: *mut usize)
        -> *mut u8;
    fn AMediaCodec_queueInputBuffer(
        codec: *mut c_void,
        index: usize,
        offset: usize,
        size: usize,
        time_us: i64,
        flags: u32,
    ) -> i32;
    fn AMediaCodec_dequeueOutputBuffer(
        codec: *mut c_void,
        info: *mut BufferInfo,
        timeout_us: i64,
    ) -> isize;
    fn AMediaCodec_getOutputBuffer(codec: *mut c_void, index: usize, out_size: *mut usize)
        -> *mut u8;
    fn AMediaCodec_releaseOutputBuffer(codec: *mut c_void, index: usize, render: bool);
    fn AMediaCodec_getOutputFormat(codec: *mut c_void) -> *mut c_void;

    // ---- MediaFormat: what the muxer and the codecs read.
    fn AMediaFormat_new() -> *mut c_void;
    fn AMediaFormat_delete(format: *mut c_void);
    fn AMediaFormat_getString(
        format: *mut c_void,
        name: *const c_char,
        out: *mut *const c_char,
    ) -> bool;
    fn AMediaFormat_getInt32(format: *mut c_void, name: *const c_char, out: *mut i32) -> bool;
}

fn name(s: &'static str) -> CString {
    CString::new(s).unwrap()
}

/// What a decoded stream looks like: the PCM and the shape of it.
pub struct Decoded {
    pub pcm: Vec<i16>,
    pub sample_rate: u32,
    pub channels: u8,
}

/// Decodes the audio track of the file behind `fd` into interleaved 16-bit PCM.
///
/// None when the file has no audio track, when its codec cannot be created, or
/// when anything along the way refuses: a track that cannot be decoded must
/// leave the export with no audio rather than with a broken file.
pub fn decode_fd(fd: i32, offset: i64, length: i64) -> Option<Decoded> {
    unsafe {
        let extractor = AMediaExtractor_new();
        if extractor.is_null() {
            return None;
        }
        if AMediaExtractor_setDataSourceFd(extractor, fd, offset, length) != 0 {
            log::error!("the chosen file could not be opened");
            AMediaExtractor_delete(extractor);
            return None;
        }
        // The first audio track, and only that one.
        let mut chosen = None;
        let mut mime = String::new();
        for t in 0..AMediaExtractor_getTrackCount(extractor) {
            let fmt = AMediaExtractor_getTrackFormat(extractor, t);
            if fmt.is_null() {
                continue;
            }
            let key = name("mime");
            let mut value: *const c_char = std::ptr::null();
            let ok = AMediaFormat_getString(fmt, key.as_ptr(), &mut value);
            if ok && !value.is_null() {
                let s = std::ffi::CStr::from_ptr(value).to_string_lossy().into_owned();
                if s.starts_with("audio/") {
                    mime = s;
                    chosen = Some((t, fmt));
                    break;
                }
            }
            AMediaFormat_delete(fmt);
        }
        let (track, format) = match chosen {
            Some(v) => v,
            None => {
                log::info!("the chosen file has no audio track");
                AMediaExtractor_delete(extractor);
                return None;
            }
        };
        if AMediaExtractor_selectTrack(extractor, track) != 0 {
            AMediaFormat_delete(format);
            AMediaExtractor_delete(extractor);
            return None;
        }
        let mime_c = CString::new(mime.clone()).ok()?;
        let codec = AMediaCodec_createDecoderByType(mime_c.as_ptr());
        if codec.is_null() {
            log::error!("no decoder for {}", mime);
            AMediaFormat_delete(format);
            AMediaExtractor_delete(extractor);
            return None;
        }
        if AMediaCodec_configure(codec, format, std::ptr::null_mut(), std::ptr::null_mut(), 0) != 0
            || AMediaCodec_start(codec) != 0
        {
            log::error!("decoder would not start for {}", mime);
            AMediaCodec_delete(codec);
            AMediaFormat_delete(format);
            AMediaExtractor_delete(extractor);
            return None;
        }
        AMediaFormat_delete(format);

        let mut pcm: Vec<i16> = Vec::new();
        let mut sample_rate = 0u32;
        let mut channels = 0u8;
        let mut input_done = false;
        let mut output_done = false;
        let mut guard = 0;
        while !output_done && guard < 100_000 {
            guard += 1;
            // Feed whatever the extractor has, one sample per turn.
            if !input_done {
                let index = AMediaCodec_dequeueInputBuffer(codec, 10_000);
                if index >= 0 {
                    let index = index as usize;
                    let mut cap = 0usize;
                    let buf = AMediaCodec_getInputBuffer(codec, index, &mut cap);
                    if !buf.is_null() {
                        let n = AMediaExtractor_readSampleData(extractor, buf, cap);
                        let time = AMediaExtractor_getSampleTime(extractor);
                        if n < 0 {
                            AMediaCodec_queueInputBuffer(codec, index, 0, 0, time, 4);
                            input_done = true;
                        } else {
                            AMediaCodec_queueInputBuffer(codec, index, 0, n as usize, time, 0);
                            AMediaExtractor_advance(extractor);
                        }
                    }
                }
            }
            // Take whatever the decoder has ready.
            let mut info = BufferInfo {
                offset: 0,
                size: 0,
                presentation_time_us: 0,
                flags: 0,
            };
            let out = AMediaCodec_dequeueOutputBuffer(codec, &mut info, 10_000);
            if out == INFO_OUTPUT_FORMAT_CHANGED {
                let f = AMediaCodec_getOutputFormat(codec);
                if !f.is_null() {
                    let (mut rate, mut ch) = (0i32, 0i32);
                    let kr = name("sample-rate");
                    let kc = name("channel-count");
                    AMediaFormat_getInt32(f, kr.as_ptr(), &mut rate);
                    AMediaFormat_getInt32(f, kc.as_ptr(), &mut ch);
                    if rate > 0 {
                        sample_rate = rate as u32;
                    }
                    if ch > 0 {
                        channels = ch as u8;
                    }
                    AMediaFormat_delete(f);
                }
                continue;
            }
            if out == INFO_TRY_AGAIN_LATER {
                if input_done {
                    // The stream is in and the decoder has nothing yet; give it
                    // a moment rather than spinning.
                    continue;
                }
                continue;
            }
            if out < 0 {
                continue;
            }
            let index = out as usize;
            let eos = (info.flags & 4) != 0;
            if info.size > 0 && (info.flags & FLAG_CODEC_CONFIG) == 0 {
                let mut size = 0usize;
                let data = AMediaCodec_getOutputBuffer(codec, index, &mut size);
                if !data.is_null() {
                    let bytes = info.size as usize;
                    let bytes = bytes.min(size);
                    let start = info.offset.max(0) as usize;
                    let slice = std::slice::from_raw_parts(data.add(start) as *const i16, bytes / 2);
                    pcm.extend_from_slice(slice);
                }
            }
            AMediaCodec_releaseOutputBuffer(codec, index, false);
            if eos {
                output_done = true;
            }
        }

        AMediaCodec_stop(codec);
        AMediaCodec_delete(codec);
        AMediaExtractor_delete(extractor);

        if pcm.is_empty() {
            log::info!("the chosen file decoded to nothing");
            return None;
        }
        Some(Decoded {
            pcm,
            sample_rate: if sample_rate == 0 { 44100 } else { sample_rate },
            channels: if channels == 0 { 2 } else { channels },
        })
    }
}

/// Encodes PCM to AAC, ready for the muxer. Returns the encoded samples with
/// their times, and the decoder config the muxer's audio track needs.
///
/// Not written yet: this is the next piece, and it is deliberately a hole
/// rather than a guess, because an encoder configured wrongly produces a file
/// that plays as noise and that is worse than a file with no audio.
pub fn encode_aac(_decoded: &Decoded, _volume: f32) -> Option<(Vec<u8>, Vec<u8>)> {
    log::info!("the AAC encoder is not built yet");
    None
}

#[allow(dead_code)]
fn keep_the_encoder_symbols(codec: *mut c_void) {
    // Referenced so the declarations above stay honest about what this module
    // will use, and so a missing symbol is a link error rather than a surprise
    // on a phone.
    unsafe {
        let _ = AMediaCodec_createEncoderByType(std::ptr::null());
        let _ = codec;
    }
}

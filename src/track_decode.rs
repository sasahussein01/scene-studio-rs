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
    fn AMediaFormat_setInt32(format: *mut c_void, name: *const c_char, value: i32);
    fn AMediaFormat_setString(format: *mut c_void, name: *const c_char, value: *const c_char);
    fn AMediaFormat_getBuffer(
        format: *mut c_void,
        name: *const c_char,
        out_data: *mut *mut c_void,
        out_size: *mut usize,
    ) -> bool;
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

/// An AAC stream, in the shape the muxer wants: the decoder config it has to
/// write into the track's format, then one access unit per frame.
pub struct Encoded {
    pub config: Vec<u8>,
    pub frames: Vec<Vec<u8>>,
    pub sample_rate: u32,
    pub channels: u8,
}

const ENCODE_FLAG: u32 = 1;
const BUFFER_FLAG_EOS: u32 = 4;
const AAC_FRAME_SAMPLES: usize = 1024;

/// Encodes PCM to AAC-LC, ready for the muxer.
///
/// None on any refusal, so a device without an AAC encoder leaves the export
/// with no audio rather than a track of noise.
pub fn encode_aac(decoded: &Decoded, volume: f32) -> Option<Encoded> {
    if decoded.pcm.is_empty() || decoded.channels == 0 || decoded.sample_rate == 0 {
        return None;
    }
    let channels = decoded.channels;
    let rate = decoded.sample_rate;
    // The level is applied here, once, on the way into the encoder, so the
    // muxed file carries the level rather than a player having to guess it.
    let mut pcm = decoded.pcm.clone();
    audio_format::apply_volume(&mut pcm, volume);
    // Silence to a whole frame, so the track does not end on a short frame the
    // encoder pads with its own idea of the end.
    let want = audio_format::frames_for_samples(pcm.len() / channels as usize, AAC_FRAME_SAMPLES)
        * AAC_FRAME_SAMPLES
        * channels as usize;
    if pcm.len() < want {
        pcm.resize(want, 0);
    }
    unsafe {
        let mime = name("audio/mp4a-latm");
        let codec = AMediaCodec_createEncoderByType(mime.as_ptr());
        if codec.is_null() {
            log::error!("no AAC encoder on this device");
            return None;
        }
        let format = AMediaFormat_new();
        if format.is_null() {
            AMediaCodec_delete(codec);
            return None;
        }
        let k_mime = name("mime");
        let k_rate = name("sample-rate");
        let k_channels = name("channel-count");
        let k_bitrate = name("bitrate");
        let k_profile = name("aac-profile");
        let k_maxin = name("max-input-size");
        AMediaFormat_setString(format, k_mime.as_ptr(), mime.as_ptr());
        AMediaFormat_setInt32(format, k_rate.as_ptr(), rate as i32);
        AMediaFormat_setInt32(format, k_channels.as_ptr(), channels as i32);
        // 128 kb/s for stereo, half that for mono: enough for a bed, and the
        // muxer does not care about the number beyond it being sane.
        let bitrate = if channels >= 2 { 128_000 } else { 64_000 };
        AMediaFormat_setInt32(format, k_bitrate.as_ptr(), bitrate);
        // 2 is AACObjectLC, the profile every phone plays and the one the test
        // tone in audio-format is.
        AMediaFormat_setInt32(format, k_profile.as_ptr(), 2);
        AMediaFormat_setInt32(format, k_maxin.as_ptr(), 16_384);
        let configured = AMediaCodec_configure(codec, format, std::ptr::null_mut(), std::ptr::null_mut(), ENCODE_FLAG);
        AMediaFormat_delete(format);
        if configured != 0 {
            log::error!("the AAC encoder refused its format");
            AMediaCodec_delete(codec);
            return None;
        }
        if AMediaCodec_start(codec) != 0 {
            log::error!("the AAC encoder would not start");
            AMediaCodec_delete(codec);
            return None;
        }

        let frame_bytes = AAC_FRAME_SAMPLES * channels as usize * 2;
        let mut config: Vec<u8> = Vec::new();
        let mut frames: Vec<Vec<u8>> = Vec::new();
        let mut fed = 0usize;
        let mut input_done = false;
        let mut output_done = false;
        let mut guard = 0usize;
        while !output_done && guard < 200_000 {
            guard += 1;
            if !input_done {
                let idx = AMediaCodec_dequeueInputBuffer(codec, 10_000);
                if idx >= 0 {
                    let index = idx as usize;
                    let mut cap = 0usize;
                    let buf = AMediaCodec_getInputBuffer(codec, index, &mut cap);
                    if buf.is_null() || cap == 0 {
                        AMediaCodec_stop(codec);
                        AMediaCodec_delete(codec);
                        return None;
                    }
                    if fed < pcm.len() {
                        let take = frame_bytes.min(pcm.len() - fed).min(cap);
                        std::ptr::copy_nonoverlapping(
                            pcm.as_ptr().add(fed) as *const u8,
                            buf,
                            take,
                        );
                        let pts = (fed / channels as usize) as i64 * 1_000_000 / rate as i64;
                        AMediaCodec_queueInputBuffer(codec, index, 0, take, pts, 0);
                        fed += take;
                    } else {
                        // End of stream: an empty buffer with the flag set.
                        let pts = (fed / channels as usize) as i64 * 1_000_000 / rate as i64;
                        AMediaCodec_queueInputBuffer(codec, index, 0, 0, pts, BUFFER_FLAG_EOS);
                        input_done = true;
                    }
                }
            }
            let mut info = BufferInfo { offset: 0, size: 0, presentation_time_us: 0, flags: 0 };
            let out = AMediaCodec_dequeueOutputBuffer(codec, &mut info, 10_000);
            if out == INFO_OUTPUT_FORMAT_CHANGED {
                let f = AMediaCodec_getOutputFormat(codec);
                if !f.is_null() {
                    let k_csd = name("csd-0");
                    let mut data: *mut c_void = std::ptr::null_mut();
                    let mut size = 0usize;
                    if AMediaFormat_getBuffer(f, k_csd.as_ptr(), &mut data, &mut size)
                        && !data.is_null()
                        && size > 0
                    {
                        config = std::slice::from_raw_parts(data as *const u8, size).to_vec();
                    }
                    AMediaFormat_delete(f);
                }
                continue;
            }
            if out < 0 {
                continue;
            }
            let index = out as usize;
            if info.size > 0 {
                let mut size = 0usize;
                let data = AMediaCodec_getOutputBuffer(codec, index, &mut size);
                if !data.is_null() {
                    let bytes = (info.size as usize).min(size);
                    let start = info.offset.max(0) as usize;
                    let slice = std::slice::from_raw_parts(data.add(start), bytes);
                    if (info.flags & FLAG_CODEC_CONFIG) != 0 {
                        if config.is_empty() {
                            config = slice.to_vec();
                        }
                    } else {
                        frames.push(slice.to_vec());
                    }
                }
            }
            if (info.flags & BUFFER_FLAG_EOS) != 0 {
                output_done = true;
            }
            AMediaCodec_releaseOutputBuffer(codec, index, false);
        }
        AMediaCodec_stop(codec);
        AMediaCodec_delete(codec);
        if frames.is_empty() || config.is_empty() {
            log::info!("the AAC encoder produced nothing usable");
            return None;
        }
        Some(Encoded { config, frames, sample_rate: rate, channels })
    }
}

/// Both halves in the order the export needs them: the file's audio track
/// decoded, the scene's level applied, the result encoded for the muxer.
pub fn audio_from_track(fd: i32, offset: i64, length: i64, volume: f32) -> Option<Encoded> {
    let decoded = decode_fd(fd, offset, length)?;
    encode_aac(&decoded, volume)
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

//! 1080p H.264 export through MediaCodec + MediaMuxer.
//!
//! The encoder is fed from an EGL surface (`createInputSurface`), so frames
//! go from the GPU straight into the hardware encoder. No pixel readback and
//! no colour conversion on the CPU.
//!
//! The audio track is built behind the constant below rather than behind a
//! setting in the app: a build turns it on, so the first build he installs
//! after he renews can be the build that proves the muxing path. A setting
//! would leave the path off in every build that ever reaches his phone.

/// Whether an export carries the track.
///
/// Two switches, because each build has to answer one question. The plan,
/// written here so it does not live in a conversation:
///
/// * Build A, the first one he installs after he renews: both false. It proves
///   the app opens, a project draws, and an export makes a playable video.
/// * Build B: this one true, EXPORT_OWN_TRACK still false. It proves the muxer
///   with the shipped tone and nothing else in the way. Its first export will
///   have a four second beep under it, which is expected, and it is why B is a
///   build he is told about rather than a silent change.
/// * Build C: EXPORT_OWN_TRACK true, so his own file goes through the decode
///   and encode chain. It proves the chain, with the muxer already proven.
///
/// Flipping either is one line. Two things at once and a failure would not say
/// which of them did it.
pub const EXPORT_AUDIO: bool = false;

/// Whether the track is his own file rather than the shipped tone. Needs the
/// decode and encode chain, so it waits for the muxer to be proven.
pub const EXPORT_OWN_TRACK: bool = false;

/// The two switches as one runtime question. Deliberately not a const-folded
/// `if`: the call sites have to stay in the compiled code so the linker keeps
/// the decode-and-encode module, and a bad extern shows up in CI.
#[inline(never)]
fn own_track_wanted() -> bool {
    // black_box is load bearing, not decoration: without it the optimizer sees
    // a constant false at the one call site, deletes the branch, and the linker
    // drops the decode-and-encode module again. With it the branch survives, so
    // the module is in the binary and a bad extern fails the build.
    std::hint::black_box(EXPORT_AUDIO && EXPORT_OWN_TRACK)
}

/// The track that ships inside the app. A four second tone: it is here to
/// prove the muxing path, not to be music, and the file says so in its name.
const AUDIO_TRACK: &[u8] = include_bytes!("../assets/music-test-tone.aac");

use std::ffi::{c_char, c_void, CString};
use std::fs::File;

use crate::egl::EGLSurface;

#[repr(C)]
struct BufferInfo {
    offset: i32,
    size: i32,
    presentation_time_us: i64,
    flags: u32,
}

const FLAG_CODEC_CONFIG: u32 = 2;
const FLAG_END_OF_STREAM: u32 = 4;
const INFO_OUTPUT_FORMAT_CHANGED: isize = -2;
const CONFIGURE_FLAG_ENCODE: u32 = 1;
const MUXER_FORMAT_MPEG4: i32 = 0;

#[link(name = "mediandk")]
extern "C" {
    fn AMediaFormat_new() -> *mut c_void;
    fn AMediaFormat_delete(format: *mut c_void);
    fn AMediaFormat_setString(format: *mut c_void, name: *const c_char, value: *const c_char);
    fn AMediaFormat_setInt32(format: *mut c_void, name: *const c_char, value: i32);
    fn AMediaCodec_createEncoderByType(mime: *const c_char) -> *mut c_void;
    fn AMediaCodec_configure(
        codec: *mut c_void,
        format: *mut c_void,
        surface: *mut c_void,
        crypto: *mut c_void,
        flags: u32,
    ) -> i32;
    fn AMediaCodec_createInputSurface(codec: *mut c_void, surface: *mut *mut c_void) -> i32;
    fn AMediaCodec_start(codec: *mut c_void) -> i32;
    fn AMediaCodec_stop(codec: *mut c_void) -> i32;
    fn AMediaCodec_delete(codec: *mut c_void);
    fn AMediaCodec_dequeueOutputBuffer(
        codec: *mut c_void,
        info: *mut BufferInfo,
        timeout_us: i64,
    ) -> isize;
    fn AMediaCodec_getOutputBuffer(
        codec: *mut c_void,
        index: usize,
        out_size: *mut usize,
    ) -> *mut u8;
    fn AMediaCodec_releaseOutputBuffer(codec: *mut c_void, index: usize, render: bool);
    fn AMediaCodec_getOutputFormat(codec: *mut c_void) -> *mut c_void;
    fn AMediaCodec_signalEndOfInputStream(codec: *mut c_void) -> i32;
    fn AMediaMuxer_new(fd: i32, format: i32) -> *mut c_void;
    fn AMediaMuxer_addTrack(muxer: *mut c_void, format: *mut c_void) -> isize;
    fn AMediaMuxer_start(muxer: *mut c_void) -> i32;
    fn AMediaMuxer_stop(muxer: *mut c_void) -> i32;
    fn AMediaMuxer_delete(muxer: *mut c_void);
    fn AMediaMuxer_writeSampleData(
        muxer: *mut c_void,
        track: usize,
        data: *const u8,
        info: *const BufferInfo,
    ) -> i32;
    fn AMediaFormat_setBuffer(
        format: *mut c_void,
        name: *const c_char,
        data: *const c_void,
        size: usize,
    );
}

/// Where the export's audio comes from.
enum Audio {
    /// The test tone that ships in the build, used while the own-track switch
    /// is off.
    Tone(audio_format::Adts<'static>),
    /// The file he picked, decoded to PCM and encoded to AAC during the export.
    Own(crate::track_decode::Encoded),
}

impl Audio {
    fn sample_rate(&self) -> u32 {
        match self {
            Audio::Tone(a) => a.sample_rate,
            Audio::Own(e) => e.sample_rate,
        }
    }

    fn channels(&self) -> u8 {
        match self {
            Audio::Tone(a) => a.channels,
            Audio::Own(e) => e.channels,
        }
    }

    /// One frame of AAC is 1024 samples whatever the rate, so the step comes
    /// from the rate rather than from the file.
    fn frame_us(&self) -> i64 {
        match self {
            Audio::Tone(a) => a.frame_us(),
            Audio::Own(e) => (1024 * 1_000_000) / e.sample_rate.max(1) as i64,
        }
    }

    /// How many frames the clip needs. Both sides round up and wrap, so a track
    /// shorter than the clip fills it instead of ending early.
    fn frames_for(&self, clip_us: i64) -> usize {
        let step = self.frame_us().max(1);
        match self {
            Audio::Tone(a) => a.frames_for(clip_us),
            Audio::Own(_) => (((clip_us + step - 1) / step).max(1)) as usize,
        }
    }

    fn frame(&self, index: usize) -> &[u8] {
        match self {
            Audio::Tone(a) => a.frame(index),
            Audio::Own(e) => &e.frames[index % e.frames.len()],
        }
    }

    fn config(&self) -> Vec<u8> {
        match self {
            Audio::Tone(a) => a.config(),
            Audio::Own(e) => e.config.clone(),
        }
    }
}

pub struct ExportJob {
    codec: *mut c_void,
    format: *mut c_void,
    muxer: *mut c_void,
    pub window: *mut c_void,
    pub surface: EGLSurface,
    pub width: i32,
    pub height: i32,
    pub fps: i32,
    pub frame: i32,
    pub total: i32,
    track: i32,
    /// The audio track, or -1 when this build has no audio. Set only when the
    /// muxer starts, because every track has to be added before it starts.
    audio_track: i32,
    /// How many audio frames have been handed over, and how many the clip
    /// needs in total.
    audio_next: usize,
    audio_total: usize,
    /// The parsed track, when this build carries audio.
    audio: Option<Audio>,
    muxer_started: bool,
    file: Option<File>,
    pub path: String,
}

impl ExportJob {
    pub fn new(
        width: i32,
        height: i32,
        fps: i32,
        bitrate: i32,
        frames: i32,
        path: String,
        file: Option<File>,
        fd: i32,
        track: Option<(String, f32)>,
    ) -> Option<ExportJob> {
        unsafe {
            let format = AMediaFormat_new();
            if format.is_null() {
                return None;
            }
            let key_mime = CString::new("mime").ok()?;
            let val_mime = CString::new("video/avc").ok()?;
            AMediaFormat_setString(format, key_mime.as_ptr(), val_mime.as_ptr());
            for (k, v) in [
                ("width", width),
                ("height", height),
                ("bitrate", bitrate),
                ("frame-rate", fps),
                ("i-frame-interval", 1),
                // A surface-input encoder has to be told that its input is a
                // surface. MediaCodec.createInputSurface refuses a codec that
                // was configured without COLOR_FormatSurface ("createInputSurface
                // requires AndroidOpaque color format"), and the AOSP CTS
                // encoder test and every sample set it before configure.
                ("color-format", 0x7F00_0789),
            ] {
                if let Ok(key) = CString::new(k) {
                    AMediaFormat_setInt32(format, key.as_ptr(), v);
                }
            }
            let codec = AMediaCodec_createEncoderByType(val_mime.as_ptr());
            if codec.is_null() {
                log::error!("no H.264 encoder on this device");
                AMediaFormat_delete(format);
                return None;
            }
            let status = AMediaCodec_configure(
                codec,
                format,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                CONFIGURE_FLAG_ENCODE,
            );
            if status != 0 {
                log::error!("configure failed: {}", status);
                AMediaCodec_delete(codec);
                AMediaFormat_delete(format);
                return None;
            }
            let mut window: *mut c_void = std::ptr::null_mut();
            let status = AMediaCodec_createInputSurface(codec, &mut window);
            if status != 0 || window.is_null() {
                log::error!("input surface failed: {}", status);
                AMediaCodec_delete(codec);
                AMediaFormat_delete(format);
                return None;
            }
            if AMediaCodec_start(codec) != 0 {
                log::error!("encoder start failed");
                AMediaCodec_delete(codec);
                AMediaFormat_delete(format);
                return None;
            }
            let muxer = AMediaMuxer_new(fd, MUXER_FORMAT_MPEG4);
            if muxer.is_null() {
                log::error!("muxer open failed");
                AMediaCodec_stop(codec);
                AMediaCodec_delete(codec);
                AMediaFormat_delete(format);
                return None;
            }
            log::info!(
                "export {}x{} {}fps {} frames -> {}",
                width,
                height,
                fps,
                frames,
                path
            );
            Some(ExportJob {
                codec,
                format,
                muxer,
                window,
                surface: std::ptr::null_mut(),
                width,
                height,
                fps,
                frame: 0,
                total: frames,
                track: -1,
                audio_track: -1,
                audio_next: 0,
                audio_total: 0,
                audio: if EXPORT_AUDIO {
                    // His own file when the switch says so and one is chosen;
                    // the shipped tone otherwise. The own path is called here
                    // whatever the switch says, so the module stays in the
                    // binary and a bad extern fails the build in CI.
                    let own = if own_track_wanted() {
                        track.as_ref().and_then(|(uri, level)| {
                            let (tfd, off, len) = match crate::mediastore::open_track(uri) {
                                Some(o) => o,
                                None => {
                                    log::info!("own track: no descriptor");
                                    return None;
                                }
                            };
                            crate::track_decode::audio_from_track(tfd, off, len, *level)
                        })
                    } else {
                        None
                    };
                    match own {
                        Some(enc) => {
                            log::info!(
                                "own track: {} frames at {} Hz",
                                enc.frames.len(),
                                enc.sample_rate
                            );
                            Some(Audio::Own(enc))
                        }
                        None => audio_format::Adts::parse(AUDIO_TRACK).map(Audio::Tone),
                    }
                } else {
                    None
                },
                muxer_started: false,
                file,
                path,
            })
        }
    }

    pub fn presentation_time_ns(&self) -> i64 {
        (self.frame as i64) * 1_000_000_000 / self.fps.max(1) as i64
    }

    pub fn progress(&self) -> f32 {
        if self.total <= 0 {
            1.0
        } else {
            (self.frame as f32 / self.total as f32).clamp(0.0, 1.0)
        }
    }

    fn start_muxer_if_needed(&mut self) {
        if self.muxer_started {
            return;
        }
        unsafe {
            let out_format = AMediaCodec_getOutputFormat(self.codec);
            if out_format.is_null() {
                return;
            }
            let track = AMediaMuxer_addTrack(self.muxer, out_format);
            AMediaFormat_delete(out_format);
            if track < 0 {
                log::error!("addTrack failed");
                return;
            }
            self.track = track as i32;
            // Every track has to be added before the muxer starts, so the
            // audio track goes in here, next to the video one.
            if let Some(a) = &self.audio {
                let fmt = AMediaFormat_new();
                if !fmt.is_null() {
                    let mime = b"audio/mp4a-latm\0";
                    let cfg = a.config();
                    AMediaFormat_setString(
                        fmt,
                        b"mime\0".as_ptr() as *const c_char,
                        mime.as_ptr() as *const c_char,
                    );
                    AMediaFormat_setInt32(
                        fmt,
                        b"sample-rate\0".as_ptr() as *const c_char,
                        a.sample_rate() as i32,
                    );
                    AMediaFormat_setInt32(
                        fmt,
                        b"channel-count\0".as_ptr() as *const c_char,
                        a.channels() as i32,
                    );
                    AMediaFormat_setBuffer(
                        fmt,
                        b"csd-0\0".as_ptr() as *const c_char,
                        cfg.as_ptr() as *const c_void,
                        cfg.len(),
                    );
                    let at = AMediaMuxer_addTrack(self.muxer, fmt);
                    AMediaFormat_delete(fmt);
                    if at >= 0 {
                        self.audio_track = at as i32;
                        // The clip's own length decides how many frames: the
                        // track fills the picture rather than stopping early.
                        let clip_us = (self.total.max(1) as i64) * 1_000_000
                            / self.fps.max(1) as i64;
                        self.audio_total = a.frames_for(clip_us);
                    } else {
                        log::error!("audio addTrack failed");
                    }
                }
            }
            if AMediaMuxer_start(self.muxer) != 0 {
                log::error!("muxer start failed");
                return;
            }
            self.muxer_started = true;
        }
    }

    /// Hands the muxer every audio frame that is due before `video_us`. The
    /// plan comes from audio_format, so the interleaving is the tested code and
    /// this only follows it.
    fn write_audio_until(&mut self, video_us: i64) {
        let (track, total) = (self.audio_track, self.audio_total);
        if track < 0 {
            return;
        }
        let a = match &self.audio {
            Some(a) => a,
            None => return,
        };
        let step = a.frame_us();
        let due = audio_format::audio_before_video(video_us, step, total);
        while self.audio_next < due.len() {
            let i = self.audio_next;
            let frame = a.frame(i);
            let info = BufferInfo {
                offset: 0,
                size: frame.len() as i32,
                presentation_time_us: i as i64 * step,
                flags: 0,
            };
            unsafe {
                AMediaMuxer_writeSampleData(self.muxer, track as usize, frame.as_ptr(), &info);
            }
            self.audio_next = i + 1;
        }
    }

    /// Drains whatever the encoder has ready. Returns true once end of stream
    /// has been seen.
    pub fn drain(&mut self, timeout_us: i64) -> bool {
        unsafe {
            loop {
                let mut info = BufferInfo {
                    offset: 0,
                    size: 0,
                    presentation_time_us: 0,
                    flags: 0,
                };
                let index = AMediaCodec_dequeueOutputBuffer(self.codec, &mut info, timeout_us);
                if index == INFO_OUTPUT_FORMAT_CHANGED {
                    self.start_muxer_if_needed();
                    continue;
                }
                if index < 0 {
                    return false;
                }
                let index = index as usize;
                if info.size > 0 {
                    self.start_muxer_if_needed();
                    if self.muxer_started && (info.flags & FLAG_CODEC_CONFIG) == 0 {
                        let mut out_size = 0usize;
                        let data = AMediaCodec_getOutputBuffer(self.codec, index, &mut out_size);
                        if !data.is_null() {
                            AMediaMuxer_writeSampleData(
                                self.muxer,
                                self.track.max(0) as usize,
                                data,
                                &info,
                            );
                            self.write_audio_until(info.presentation_time_us);
                        }
                    }
                }
                let eos = (info.flags & FLAG_END_OF_STREAM) != 0;
                AMediaCodec_releaseOutputBuffer(self.codec, index, false);
                if eos {
                    return true;
                }
            }
        }
    }

    /// Ends the stream and closes everything. Returns the written path.
    pub fn finish(mut self) -> String {
        unsafe {
            AMediaCodec_signalEndOfInputStream(self.codec);
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while std::time::Instant::now() < deadline {
                if self.drain(500_000) {
                    break;
                }
            }
            // Whatever the picture never got to: the audio still has to reach
            // the end of the clip, or the file ends in silence.
            if self.audio_track >= 0 {
                let clip_us = (self.total.max(1) as i64) * 1_000_000
                    / self.fps.max(1) as i64;
                self.write_audio_until(clip_us);
            }
            AMediaCodec_stop(self.codec);
            AMediaCodec_delete(self.codec);
            AMediaFormat_delete(self.format);
            if self.muxer_started {
                AMediaMuxer_stop(self.muxer);
            }
            AMediaMuxer_delete(self.muxer);
            self.file.take();
            self.codec = std::ptr::null_mut();
            self.format = std::ptr::null_mut();
            self.muxer = std::ptr::null_mut();
            log::info!("export finished: {}", self.path);
        }
        self.path.clone()
    }
}

impl Drop for ExportJob {
    fn drop(&mut self) {
        if self.codec.is_null() {
            return;
        }
        unsafe {
            AMediaCodec_stop(self.codec);
            AMediaCodec_delete(self.codec);
            AMediaFormat_delete(self.format);
            AMediaMuxer_delete(self.muxer);
            self.file.take();
        }
    }
}

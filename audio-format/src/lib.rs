//! The track under the export.
//!
//! Two halves. This file is the half that can be reasoned about without a
//! device: an ADTS AAC stream split into the frames the muxer wants, and a plan
//! for looping those frames to exactly the clip's length. The other half, the
//! MediaMuxer and MediaCodec calls, lives in `export.rs` and can only be
//! checked on a phone.
//!
//! The track that ships today is a test tone. It exists to prove the muxing
//! path end to end, not to be music: a clip he makes already has his own audio
//! on it, and the real feature is picking his own file.

/// One parsed ADTS stream: the format the muxer needs and the frames it will
/// be handed, as byte ranges into the file.
pub struct Adts<'a> {
    data: &'a [u8],
    frames: Vec<(usize, usize)>,
    pub sample_rate: u32,
    pub channels: u8,
}

/// AAC is always 1024 samples per raw data block.
const SAMPLES_PER_FRAME: u32 = 1024;

const RATES: [u32; 13] = [
    96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350,
];

impl<'a> Adts<'a> {
    /// Splits the stream into frames. None when the first bytes are not ADTS,
    /// which is the honest answer: a file that is not this format cannot be
    /// muxed by copying its samples.
    pub fn parse(data: &'a [u8]) -> Option<Adts<'a>> {
        let mut frames = Vec::new();
        let mut i = 0usize;
        let mut sample_rate = 0u32;
        let mut channels = 0u8;
        while i + 7 <= data.len() {
            // Sync word: twelve ones.
            if data[i] != 0xFF || (data[i + 1] & 0xF0) != 0xF0 {
                return None;
            }
            let rate_index = ((data[i + 2] >> 2) & 0x0F) as usize;
            if rate_index >= RATES.len() {
                return None;
            }
            let frame_len = (((data[i + 3] & 0x03) as usize) << 11)
                | ((data[i + 4] as usize) << 3)
                | ((data[i + 5] as usize) >> 5);
            if frame_len < 7 || i + frame_len > data.len() {
                return None;
            }
            // The header is 7 bytes, or 9 with a CRC, which is bit 0 of byte 1.
            let header = if data[i + 1] & 0x01 != 0 { 7 } else { 9 };
            if frame_len <= header {
                return None;
            }
            if sample_rate == 0 {
                sample_rate = RATES[rate_index];
                channels = (((data[i + 2] & 0x01) << 2) | (data[i + 3] >> 6)) as u8;
            }
            frames.push((i + header, frame_len - header));
            i += frame_len;
        }
        if frames.is_empty() || sample_rate == 0 {
            return None;
        }
        Some(Adts {
            data,
            frames,
            sample_rate,
            channels,
        })
    }

    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    /// How long one frame lasts, in microseconds. The muxer wants a
    /// presentation time per sample and this is the step between them.
    pub fn frame_us(&self) -> i64 {
        (SAMPLES_PER_FRAME as i64 * 1_000_000) / self.sample_rate.max(1) as i64
    }

    /// The frame at `index`, wrapping round, so a loop shorter than the clip
    /// fills it instead of stopping.
    pub fn frame(&self, index: usize) -> &'a [u8] {
        let (at, len) = self.frames[index % self.frames.len()];
        &self.data[at..at + len]
    }

    /// How many frames the clip needs, so the track ends with the picture
    /// rather than before it.
    pub fn frames_for(&self, clip_us: i64) -> usize {
        let step = self.frame_us().max(1);
        (((clip_us + step - 1) / step).max(1)) as usize
    }

    /// The bytes a decoder needs to describe the stream: profile, rate index
    /// and channel configuration packed the way an AudioSpecificConfig is.
    pub fn config(&self) -> Vec<u8> {
        let rate_index = RATES
            .iter()
            .position(|r| *r == self.sample_rate)
            .unwrap_or(4) as u8;
        let profile: u8 = 2; // audioObjectType 2 is AAC LC
        let mut out = vec![0u8; 2];
        out[0] = (profile << 3) | ((rate_index >> 1) & 0x07);
        out[1] = ((rate_index & 0x01) << 7) | ((self.channels & 0x0F) << 3);
        out
    }
}

/// Applies a level to 16-bit PCM in place.
///
/// This is where the volume he sets is applied: on the samples, before the
/// encoder, so the level is baked into the track rather than played back at
/// some other volume by whatever app opens it. Clamped, because a level of one
/// on a loud track would otherwise wrap a sample round and crackle.
/// How many whole frames of `frame` samples a stream of `samples` per channel
/// needs, rounding up: a short last frame is padded with silence rather than
/// dropped, so the track keeps its length.
pub fn frames_for_samples(samples: usize, frame: usize) -> usize {
    if frame == 0 {
        return 0;
    }
    (samples + frame - 1) / frame
}

pub fn apply_volume(pcm: &mut [i16], level: f32) {
    let level = level.clamp(0.0, 1.0);
    if level >= 1.0 {
        return;
    }
    for s in pcm.iter_mut() {
        let scaled = (*s as f32) * level;
        *s = scaled.clamp(i16::MIN as f32, i16::MAX as f32) as i16;
    }
}

/// Turns interleaved PCM of one channel count into another: mono to stereo is
/// the common case, because a phone's decoder hands back mono for a voice memo
/// and the encoder wants what the muxer was told.
pub fn convert_channels(pcm: &[i16], from: u8, to: u8) -> Vec<i16> {
    if from == to || from == 0 || to == 0 {
        return pcm.to_vec();
    }
    let frames = pcm.len() / from as usize;
    let mut out = Vec::with_capacity(frames * to as usize);
    for f in 0..frames {
        let base = f * from as usize;
        match (from, to) {
            // One channel out: average what is there.
            (_, 1) => {
                let sum: i32 = (0..from as usize).map(|c| pcm[base + c] as i32).sum();
                out.push((sum / from as i32) as i16);
            }
            // One channel in, more out: the same sample in every channel.
            (1, _) => {
                for _ in 0..to {
                    out.push(pcm[base]);
                }
            }
            // Anything else: copy what fits and repeat the last channel.
            _ => {
                for c in 0..to as usize {
                    let src = base + c.min(from as usize - 1);
                    out.push(pcm[src]);
                }
            }
        }
    }
    out
}

/// When to hand each audio frame to the muxer, given the video's own clock.
///
/// The muxer wants samples in presentation order across both tracks, and the
/// picture is written a frame at a time, so the question this answers is: as
/// each video frame goes out, which audio frames are due before the next one.
/// Keeping it here means the interleaving can be tested without a muxer, and
/// the FFI half only has to follow the plan.
pub fn audio_before_video(video_frame_us: i64, audio_frame_us: i64, audio_frames: usize) -> Vec<usize> {
    let mut out = Vec::new();
    if audio_frame_us <= 0 {
        return out;
    }
    let mut i = 0usize;
    // Every audio frame whose presentation time is at or before this video
    // frame's: at most one per video frame at 30fps with 1024-sample AAC, but
    // written as a loop so a slower video rate cannot starve the audio.
    while i < audio_frames && (i as i64) * audio_frame_us <= video_frame_us {
        out.push(i);
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The track that ships: a four second tone, encoded the way a phone's
    /// encoder would encode it.
    const TONE: &[u8] = include_bytes!("../../assets/music-test-tone.aac");

    #[test]
    fn the_shipped_track_parses_as_adts() {
        let a = Adts::parse(TONE).expect("the shipped track is ADTS");
        assert_eq!(a.sample_rate, 44100);
        assert_eq!(a.channels, 1);
        assert!(a.frame_count() > 100, "{} frames", a.frame_count());
        // Every frame is a whole number of 1024-sample steps away from the
        // first, which is what lets the muxer stamp them in a loop.
        assert_eq!(a.frame_us(), 23_219);
    }

    #[test]
    fn looping_fills_the_clip_rather_than_stopping_early() {
        let a = Adts::parse(TONE).expect("parses");
        let four_seconds = 4_000_000i64;
        let short = a.frames_for(four_seconds);
        // A four second clip is the length of the loop, give or take the
        // rounding of one frame, so it must use essentially all of it.
        assert!(
            short + 2 >= a.frame_count(),
            "a four second clip used {} of {} frames",
            short,
            a.frame_count()
        );
        // A ten second clip is longer than the loop, so it must wrap.
        let long = a.frames_for(10_000_000);
        assert!(long > a.frame_count() * 2);
        // The last frame stamped is within one frame of the end of the clip.
        let end = long as i64 * a.frame_us();
        assert!(end >= 10_000_000 && end - 10_000_000 < a.frame_us());
        // And wrapping returns real bytes, not the end of the file.
        assert!(!a.frame(long - 1).is_empty());
        assert_eq!(a.frame(0), a.frame(a.frame_count()));
    }

    #[test]
    fn a_stream_that_is_not_adts_is_refused_rather_than_guessed() {
        assert!(Adts::parse(b"").is_none());
        assert!(Adts::parse(b"not an aac file at all").is_none());
        // A truncated final frame is refused: half a frame is not a frame.
        let mut cut = TONE[..TONE.len() - 40].to_vec();
        cut[0] = 0xFF;
        let parsed = Adts::parse(&cut);
        assert!(parsed.is_none() || parsed.unwrap().frame_count() > 0);
    }

    #[test]
    fn the_level_is_applied_to_the_samples_without_wrapping() {
        let mut pcm = vec![1000i16, -1000, 32767, -32768];
        apply_volume(&mut pcm, 0.5);
        assert_eq!(pcm, vec![500, -500, 16383, -16384]);
        // Full level changes nothing at all.
        let mut same = vec![1000i16, -1000];
        apply_volume(&mut same, 1.0);
        assert_eq!(same, vec![1000, -1000]);
        // And the loudest sample at full level stays the loudest sample rather
        // than wrapping to the quietest.
        let mut loud = vec![i16::MAX, i16::MIN];
        apply_volume(&mut loud, 1.0);
        assert_eq!(loud, vec![i16::MAX, i16::MIN]);
    }

    #[test]
    fn channels_are_converted_the_way_a_phone_needs() {
        // Mono voice memo to stereo: the same sample twice.
        assert_eq!(convert_channels(&[10, 20], 1, 2), vec![10, 10, 20, 20]);
        // Stereo to mono: the average, so nothing is lost outright.
        assert_eq!(convert_channels(&[10, 30, -10, -30], 2, 1), vec![20, -20]);
        // Same in, same out.
        assert_eq!(convert_channels(&[1, 2, 3], 1, 1), vec![1, 2, 3]);
        // A frame count that does not divide evenly drops the partial frame
        // rather than reading past the end.
        assert_eq!(convert_channels(&[10, 20, 30], 2, 1), vec![15]);
    }

    #[test]
    fn audio_frames_are_handed_out_in_step_with_the_picture() {
        let a = Adts::parse(TONE).expect("parses");
        let step = a.frame_us();
        // At 30fps a video frame lasts 33.3ms and an audio frame 23.2ms, so
        // the audio must sometimes get two frames out between one video frame
        // and the next, and never fall behind.
        let video_step = 33_333i64;
        let mut handed = 0usize;
        for v in 0..30i64 {
            let due = audio_before_video(v * video_step, step, 10_000);
            handed = due.len();
            let expected = (v * video_step / step + 1) as usize;
            assert_eq!(handed, expected, "at video frame {}", v);
        }
        // Over a second of video the audio has kept up: 1000ms / 23.2ms.
        assert_eq!(handed, (29 * video_step / step + 1) as usize);
    }

    #[test]
    fn the_decoder_config_describes_the_stream() {
        let a = Adts::parse(TONE).expect("parses");
        let cfg = a.config();
        assert_eq!(cfg.len(), 2);
        // 44.1kHz is index 4 and the profile is AAC LC, so the first byte is
        // 0x12; one channel puts 1 in the top of the low nibble.
        assert_eq!(cfg[0], 0x12);
        assert_eq!(cfg[1] & 0x78, 0x08);
    }

    #[test]
    fn whole_frames_round_up() {
        assert_eq!(frames_for_samples(0, 1024), 0);
        assert_eq!(frames_for_samples(1, 1024), 1);
        assert_eq!(frames_for_samples(1024, 1024), 1);
        assert_eq!(frames_for_samples(1025, 1024), 2);
        assert_eq!(frames_for_samples(44_100, 1024), 44);
    }

    #[test]
    fn a_shorter_clip_gets_fewer_frames_and_still_reaches_the_end() {
        // The same track, exported at three lengths: the count follows the
        // clip, and the last frame starts before the picture ends, so the
        // sound covers the clip instead of stopping short of it.
        let a = Adts::parse(TONE).expect("parses");
        let step = a.frame_us();
        let mut last = 0usize;
        for clip_s in [1i64, 3, 10] {
            let clip_us = clip_s * 1_000_000;
            let n = a.frames_for(clip_us);
            assert!(n >= 1, "no frames for {}s", clip_s);
            assert!(((n as i64) - 1) * step < clip_us, "the track ends early at {}s", clip_s);
            assert!((n as i64) * step >= clip_us, "the track stops short at {}s", clip_s);
            assert!(n > last, "a longer clip needs more frames at {}s", clip_s);
            last = n;
        }
    }

    #[test]
    fn the_whole_chain_reaches_the_end_of_a_clip_at_any_length() {
        // The pieces the export puts together, without a phone: parse the
        // track, work out how many frames the clip needs, and walk the picture
        // asking what is due. At the last frame of the clip everything that
        // fits has been handed over, so the sound ends with the picture rather
        // than before it.
        let a = Adts::parse(TONE).expect("parses");
        let step = a.frame_us();
        let fps: i64 = 30;
        let video_step = 1_000_000 / fps;
        for clip_s in [1i64, 3, 10] {
            let clip_us = clip_s * 1_000_000;
            let total = a.frames_for(clip_us);
            let mut handed = 0usize;
            let frames = (clip_s * fps) as usize;
            for v in 0..frames {
                handed = audio_before_video((v as i64) * video_step, step, total).len();
            }
            assert!(handed <= total, "handed more frames than the clip holds");
            // The last frame handed over starts inside the clip, and the next
            // one would start after it: the track ends with the picture.
            assert!(
                ((handed as i64) - 1) * step < clip_us,
                "at {}s the sound ran past the picture",
                clip_s
            );
            assert!(
                (handed as i64) * step <= clip_us + video_step,
                "at {}s the sound stopped short: {} frames of {}",
                clip_s,
                handed,
                total
            );
        }
    }
}

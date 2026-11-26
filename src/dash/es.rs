//! Samples as a decoder takes them when it is fed directly, the way a browser
//! feeds a television from a DASH stream: pictures as units behind start codes
//! with their parameter sets before every key frame, AAC sound frames each
//! behind a small header of their own.
use super::mp4::{Codec, Run, Sample, Track};

/// One picture or one frame of sound, ready for the decoder.
pub struct Frame {
    pub video: bool,
    /// When it is shown or heard, and when it must be decoded (the order frames are fed in), in nanoseconds of the stream.
    pub pts: u64,
    pub dts: u64,
    pub key: bool,
    pub data: Vec<u8>,
}

const START: [u8; 4] = [0, 0, 0, 1];

/// The seven bytes that head an AAC frame of `len` bytes when it travels on its own (ADTS).
pub fn adts(kind: u8, rate: u8, channels: u8, len: usize) -> [u8; 7] {
    // Kinds beyond the plain ones (the "high efficiency" variants) are carried as the low-complexity frames they extend.
    let profile = if (1..=4).contains(&kind) { kind - 1 } else { 1 };
    let total = len + 7;
    [0xFF, 0xF1, profile << 6 | (rate & 15) << 2 | (channels >> 2) & 1, (channels & 3) << 6 | (total >> 11) as u8 & 3, (total >> 3) as u8, ((total & 7) as u8) << 5 | 0x1F, 0xFC]
}

/// A picture sample, its units each headed by their length, as units behind start codes.
fn units(sample: &[u8], length: usize, out: &mut Vec<u8>) {
    let mut at = 0;
    while at + length <= sample.len() {
        let len = sample[at..at + length].iter().fold(0usize, |n, b| n << 8 | *b as usize);
        at += length;
        let Some(unit) = sample.get(at..at + len) else { break };
        out.extend_from_slice(&START);
        out.extend_from_slice(unit);
        at += len;
    }
}

/// The frames of one piece of a track. `seg` holds the piece's bytes, already decrypted.
pub fn frames(seg: &[u8], track: &Track, run: &Run, video: bool) -> Vec<Frame> {
    let scale = track.timescale.max(1) as u128;
    let mut time = run.time;
    let mut out = Vec::with_capacity(run.samples.len());
    for s in &run.samples {
        let Sample { at, len, duration, flags, shift, .. } = *s;
        let Some(sample) = seg.get(at..at + len) else { continue };
        // Shown at its decoding time plus its shift (which may be negative in the newer form of the table).
        let shown = if run.version == 0 { time as i128 + shift as i128 } else { time as i128 + shift as i32 as i128 }.max(0) as u128;
        let pts = (shown * 1_000_000_000 / scale) as u64;
        // "Not a sync sample" is one bit of the flags; a sound frame is always a place to start.
        let key = !video || flags & 0x0001_0000 == 0;
        let mut data = Vec::with_capacity(len + 64);
        match &track.codec {
            Codec::Avc { length, sets } | Codec::Hevc { length, sets } => {
                if key {
                    for set in sets {
                        data.extend_from_slice(&START);
                        data.extend_from_slice(set);
                    }
                }
                units(sample, *length, &mut data);
            }
            Codec::Aac { kind, rate, channels, .. } => {
                data.extend_from_slice(&adts(*kind, *rate, *channels, len));
                data.extend_from_slice(sample);
            }
            _ => data.extend_from_slice(sample),
        }
        out.push(Frame { video, pts, dts: (time as u128 * 1_000_000_000 / scale) as u64, key, data });
        time += duration as u64;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sound_frames_header_says_what_it_is_and_how_long() {
        // Low-complexity AAC, 48 kHz (place 3 in the table), stereo, a frame of 371 bytes: 378 with its header.
        let h = adts(2, 3, 2, 371);
        assert_eq!(h, [0xFF, 0xF1, 0x4C, 0x80, 0x2F, 0x5F, 0xFC]);
        // Six channels spill their top bit into the byte before.
        assert_eq!(adts(2, 3, 6, 0)[2..4], [0x4D, 0x80]);
        // A "high efficiency" kind travels as the low-complexity frames it is built on.
        assert_eq!(adts(5, 6, 2, 0)[2] >> 6, 1);
    }

    #[test]
    fn a_picture_becomes_units_behind_start_codes_with_its_sets_at_a_key_frame() {
        let track = Track { trak: Vec::new(), trex: Vec::new(), timescale: 1000, protection: None, defaults: (0, 0, 0), default_entry: 1, codec: Codec::Avc { length: 4, sets: vec![vec![0x67, 1], vec![0x68, 2]] }, size: (640, 360), locked: vec![false] };
        // Two samples: a key frame of two units, then a frame shown before it is... no: shown 80 after its decoding.
        let seg = [&[0, 0, 0, 2, 0x65, 9, 0, 0, 0, 1, 0x06][..], &[0, 0, 0, 3, 0x41, 7, 7]].concat();
        let run = Run { time: 2000, version: 0, samples: vec![Sample { at: 0, len: 11, duration: 40, flags: 0x0200_0000, shift: 80, ..Sample::default() }, Sample { at: 11, len: 7, duration: 40, flags: 0x0101_0000, shift: 0, ..Sample::default() }] };
        let got = frames(&seg, &track, &run, true);
        assert_eq!(got[0].data, [&START[..], &[0x67, 1], &START, &[0x68, 2], &START, &[0x65, 9], &START, &[0x06]].concat());
        assert_eq!((got[0].key, got[0].pts), (true, 2_080_000_000));
        assert_eq!(got[1].data, [&START[..], &[0x41, 7, 7]].concat());
        assert_eq!((got[1].key, got[1].pts), (false, 2_040_000_000));
    }
}

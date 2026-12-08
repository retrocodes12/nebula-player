//! What a track's samples are, read from its description: the codec, and what
//! a decoder that is fed the samples one by one must be told before the first.
use super::mp4::find;

/// What a track's samples are, with what its decoder needs to know first.
#[derive(Clone, Debug, PartialEq)]
pub enum Codec {
    /// H.264 or H.265: how many bytes head each unit with its length, and the parameter sets
    /// (for H.265 the video, sequence and picture sets, in that order).
    Avc { length: usize, sets: Vec<Vec<u8>> },
    Hevc { length: usize, sets: Vec<Vec<u8>> },
    /// AAC: the kind of AAC (2 = the common low-complexity kind), the sampling rate's place in the
    /// standard table, the number of channels, and the rate it is heard at (twice the table's for the
    /// "high efficiency" kinds, which carry half of the sound as hints).
    Aac { kind: u8, rate: u8, channels: u8, plays: u32 },
    Ac3,
    Eac3,
    Other,
}

/// The sampling rates AAC knows, by their place in its table.
pub const AAC_RATES: [u32; 13] = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350];

/// Reads a sample entry (its real name already restored): the codec and, for pictures, the size.
pub(super) fn codec_of(trak: &[u8], entry: usize, end: usize) -> (Codec, (u32, u32)) {
    let name = [trak[entry - 4], trak[entry - 3], trak[entry - 2], trak[entry - 1]];
    let u16at = |at: usize| trak.get(at..at + 2).map_or(0, |b| u16::from_be_bytes([b[0], b[1]])) as usize;
    match &name {
        b"avc1" | b"avc3" | b"hvc1" | b"hev1" | b"dvh1" | b"dvhe" => {
            let size = (u16at(entry + 24) as u32, u16at(entry + 26) as u32);
            let mut sets = Vec::new();
            if let Some((_, c, c_end)) = find(trak, entry + 78, end, b"avcC") {
                // version, profile, compatibility, level, the length size, then the sequence sets and the picture sets.
                let mut q = c + 5;
                for mask in [0x1F, 0xFF] {
                    let n = trak.get(q).map_or(0, |b| b & mask);
                    q += 1;
                    for _ in 0..n {
                        let len = u16at(q);
                        sets.extend(trak.get(q + 2..q + 2 + len).filter(|_| q + 2 + len <= c_end).map(<[u8]>::to_vec));
                        q += 2 + len;
                    }
                }
                return (Codec::Avc { length: (trak[c + 4] & 3) as usize + 1, sets }, size);
            }
            if let Some((_, c, c_end)) = find(trak, entry + 78, end, b"hvcC") {
                // Twenty-one bytes of profile and layout, the length size, then arrays of sets by kind.
                let mut q = c + 23;
                for _ in 0..trak.get(c + 22).copied().unwrap_or(0) {
                    let n = u16at(q + 1);
                    q += 3;
                    for _ in 0..n {
                        let len = u16at(q);
                        sets.extend(trak.get(q + 2..q + 2 + len).filter(|_| q + 2 + len <= c_end).map(<[u8]>::to_vec));
                        q += 2 + len;
                    }
                }
                return (Codec::Hevc { length: (trak[c + 21] & 3) as usize + 1, sets }, size);
            }
            (Codec::Other, size)
        }
        b"mp4a" => {
            // esds: descriptors nested by tag (3, then 4, then 5); the last holds the audio's own configuration.
            let Some((_, esds, esds_end)) = find(trak, entry + 28, end, b"esds") else { return (Codec::Other, (0, 0)) };
            let mut q = esds + 4;
            let mut config: &[u8] = &[];
            while q + 2 <= esds_end {
                let tag = trak[q];
                q += 1;
                let mut len = 0usize;
                while q < esds_end {
                    let b = trak[q];
                    q += 1;
                    len = len << 7 | (b & 0x7F) as usize;
                    if b & 0x80 == 0 {
                        break;
                    }
                }
                match tag {
                    3 => q += 3,
                    4 => q += 13,
                    5 => {
                        config = trak.get(q..(q + len).min(esds_end)).unwrap_or(&[]);
                        break;
                    }
                    _ => q += len,
                }
            }
            if config.len() < 2 {
                return (Codec::Other, (0, 0));
            }
            let (kind, rate) = (config[0] >> 3, (config[0] & 7) << 1 | config[1] >> 7);
            // The high-efficiency kinds name the rate they are heard at right after the channels.
            let heard = if matches!(kind, 5 | 29) && config.len() >= 3 { (config[1] & 7) << 1 | config[2] >> 7 } else { rate };
            let plays = AAC_RATES.get(heard as usize).or(AAC_RATES.get(rate as usize)).copied().unwrap_or(48000);
            (Codec::Aac { kind, rate, channels: (config[1] >> 3) & 15, plays }, (0, 0))
        }
        b"ac-3" => (Codec::Ac3, (0, 0)),
        b"ec-3" => (Codec::Eac3, (0, 0)),
        _ => (Codec::Other, (0, 0)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sound sample entry (`mp4a`) whose `esds` carries `config`, as `codec_of` is handed it.
    fn entry(config: &[u8]) -> (Vec<u8>, usize, usize) {
        let mut esds = vec![0, 0, 0, 0, 3, (config.len() + 20) as u8, 0, 1, 0, 4, (config.len() + 15) as u8, 0x40, 0x15, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 5, config.len() as u8];
        esds.extend_from_slice(config);
        let mut b = vec![0u8; 4];
        b.extend_from_slice(b"mp4a");
        b.extend_from_slice(&[0; 28]);
        b.extend_from_slice(&((esds.len() + 8) as u32).to_be_bytes());
        b.extend_from_slice(b"esds");
        b.extend_from_slice(&esds);
        let end = b.len();
        (b, 8, end)
    }

    #[test]
    fn the_sound_is_read_from_its_configuration() {
        // Low complexity, 48 kHz (place 3), stereo.
        let (b, at, end) = entry(&[0x11, 0x90]);
        assert_eq!(codec_of(&b, at, end).0, Codec::Aac { kind: 2, rate: 3, channels: 2, plays: 48000 });
        // High efficiency: 24 kHz carried (place 6), stereo, heard at 48 kHz (place 3).
        let (b, at, end) = entry(&[0x2B, 0x11, 0x88]);
        assert_eq!(codec_of(&b, at, end).0, Codec::Aac { kind: 5, rate: 6, channels: 2, plays: 48000 });
    }
}

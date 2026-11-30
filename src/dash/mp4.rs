//! The few things this app does to MP4 boxes: reading what a track is, taking
//! the encryption marks out of it, and renumbering tracks and pieces so that a
//! picture stream and a sound stream fetched apart can be sent as one.
use super::codec::codec_of;
pub use super::codec::Codec;

pub fn be32(d: &[u8], at: usize) -> u32 {
    d.get(at..at + 4).map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

pub fn be64(d: &[u8], at: usize) -> u64 {
    d.get(at..at + 8).map_or(0, |b| u64::from_be_bytes(b.try_into().unwrap()))
}

fn put32(d: &mut [u8], at: usize, v: u32) {
    if let Some(b) = d.get_mut(at..at + 4) {
        b.copy_from_slice(&v.to_be_bytes());
    }
}

/// The boxes lying side by side in `d[from..to]`: (type, where the box starts, where its content starts, where it ends).
pub fn boxes(d: &[u8], from: usize, to: usize) -> Vec<([u8; 4], usize, usize, usize)> {
    let mut out = Vec::new();
    let mut at = from;
    while at + 8 <= to.min(d.len()) {
        let (mut size, mut head) = (be32(d, at) as usize, 8);
        if size == 1 {
            (size, head) = (be64(d, at + 8) as usize, 16);
        } else if size == 0 {
            size = to - at;
        }
        if size < head || at + size > to {
            break;
        }
        out.push(([d[at + 4], d[at + 5], d[at + 6], d[at + 7]], at, at + head, at + size));
        at += size;
    }
    out
}

/// The first box of type `kind` among the boxes in `d[from..to]`.
pub fn find(d: &[u8], from: usize, to: usize, kind: &[u8; 4]) -> Option<(usize, usize, usize)> {
    boxes(d, from, to).into_iter().find(|(k, ..)| k == kind).map(|(_, a, b, c)| (a, b, c))
}

/// Follows a path of nested boxes ("moov", "trak", "mdia"…) from the top of `d`.
pub fn path(d: &[u8], names: &[&[u8; 4]]) -> Option<(usize, usize, usize)> {
    let mut span = (0, 0, d.len());
    for name in names {
        span = find(d, span.1, span.2, name)?;
    }
    Some(span)
}

pub fn wrap(kind: &[u8; 4], content: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(content.len() + 8);
    out.extend_from_slice(&(content.len() as u32 + 8).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(content);
    out
}

/// The pieces a file's index (`sidx`) lists: (first byte, last byte, start, length in seconds). `after`
/// is the file position just past the index, from where the pieces are counted.
pub fn index(data: &[u8], after: u64) -> Vec<(u64, u64, f64, f64)> {
    let Some((_, body, end)) = find(data, 0, data.len(), b"sidx") else { return Vec::new() };
    let wide = data[body] == 1;
    let scale = be32(data, body + 8).max(1) as f64;
    let (mut time, first, mut q) = if wide { (be64(data, body + 12), be64(data, body + 20), body + 28) } else { (be32(data, body + 12) as u64, be32(data, body + 16) as u64, body + 20) };
    let count = u16::from_be_bytes([data[q + 2], data[q + 3]]) as usize;
    q += 4;
    let mut at = after + first;
    let mut out = Vec::new();
    for _ in 0..count {
        if q + 12 > end {
            break;
        }
        let (size, len) = ((be32(data, q) & 0x7FFF_FFFF) as u64, be32(data, q + 4) as u64);
        out.push((at, at + size - 1, time as f64 / scale, len as f64 / scale));
        at += size;
        time += len;
        q += 12;
    }
    out
}

/// How a track is protected, from its sample entry.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Protection {
    /// "cenc" (counter mode) or "cbcs" (chained blocks in a pattern).
    pub scheme: [u8; 4],
    pub kid: [u8; 16],
    pub iv_size: u8,
    /// For "cbcs": blocks encrypted, blocks left clear, and the IV every sample shares.
    pub crypt: u8,
    pub skip: u8,
    pub constant_iv: Vec<u8>,
}

/// One track of an initialisation segment, made ready to be sent in the clear.
pub struct Track {
    /// The `trak` box, its encryption marks taken out, its number set to `id`.
    pub trak: Vec<u8>,
    /// The matching `trex` box (the defaults pieces rely on), renumbered too.
    pub trex: Vec<u8>,
    pub timescale: u32,
    pub protection: Option<Protection>,
    /// Defaults a piece may lean on: a sample's duration, size and flags, and which sample description.
    pub defaults: (u32, u32, u32),
    pub default_entry: u32,
    /// What the samples are and what a decoder must be told before the first of them.
    pub codec: Codec,
    /// The picture's size, for a picture track.
    pub size: (u32, u32),
    /// For each sample description of the track, whether it is an encrypted one. A stream may begin in
    /// the clear (its first pieces then point at a clear description beside the encrypted one).
    pub locked: Vec<bool>,
}

/// Reads the (single) track of an initialisation segment and prepares it as track number `id`.
pub fn track(init: &[u8], id: u32) -> Option<Track> {
    let (trak_at, _, trak_end) = path(init, &[b"moov", b"trak"])?;
    let mut trak = init[trak_at..trak_end].to_vec();
    // tkhd: version, flags, times, then the track's number.
    let (_, tkhd, _) = path(&trak, &[b"trak", b"tkhd"])?;
    let wide = trak[tkhd] == 1;
    put32(&mut trak, tkhd + if wide { 20 } else { 12 }, id);
    let (_, mdhd, _) = path(&trak, &[b"trak", b"mdia", b"mdhd"])?;
    let timescale = be32(&trak, mdhd + if trak[mdhd] == 1 { 20 } else { 12 });
    // The sample entry: an encrypted one ("encv", "enca") names its real format and its key inside `sinf`.
    let (_, stsd, stsd_end) = path(&trak, &[b"trak", b"mdia", b"minf", b"stbl", b"stsd"])?;
    let entries = boxes(&trak, stsd + 8, stsd_end);
    let locked: Vec<bool> = entries.iter().map(|(k, ..)| k == b"encv" || k == b"enca").collect();
    let mut protection = None;
    for (kind, entry, entry_body, entry_end) in entries {
        if &kind != b"encv" && &kind != b"enca" {
            continue;
        }
        // A picture entry's own fields take 78 bytes before its child boxes, a sound entry's 28.
        let children = entry_body + if &kind == b"encv" { 78 } else { 28 };
        let (sinf, sinf_body, sinf_end) = find(&trak, children, entry_end, b"sinf")?;
        let (_, frma, _) = find(&trak, sinf_body, sinf_end, b"frma")?;
        let real = [trak[frma], trak[frma + 1], trak[frma + 2], trak[frma + 3]];
        let mut p = Protection::default();
        if let Some((_, schm, _)) = find(&trak, sinf_body, sinf_end, b"schm") {
            p.scheme.copy_from_slice(&trak[schm + 4..schm + 8]);
        }
        if let Some((_, tenc, tenc_end)) = find(&trak, sinf_body, sinf_end, b"schi").and_then(|(_, b, e)| find(&trak, b, e, b"tenc")) {
            // version, flags, reserved, then (version 1) the pattern in one byte, protected flag, IV size, key id.
            p.crypt = trak[tenc + 5] >> 4;
            p.skip = trak[tenc + 5] & 15;
            p.iv_size = trak[tenc + 7];
            p.kid.copy_from_slice(&trak[tenc + 8..tenc + 24]);
            if p.iv_size == 0 && tenc + 25 <= tenc_end {
                let n = trak[tenc + 24] as usize;
                p.constant_iv = trak.get(tenc + 25..tenc + 25 + n)?.to_vec();
            }
        }
        // The entry gets its real name back and `sinf` becomes free space: no size changes, nothing moves.
        trak[entry + 4..entry + 8].copy_from_slice(&real);
        trak[sinf + 4..sinf + 8].copy_from_slice(b"free");
        protection.get_or_insert(p);
    }
    let (codec, size) = boxes(&trak, stsd + 8, stsd_end).first().map_or((Codec::Other, (0, 0)), |(_, _, body, end)| codec_of(&trak, *body, *end));
    // One description is sent, whatever the stream had: a stream that begins in the clear carries a second,
    // clear one for its first pieces, and a television's player stumbles when the pieces change from one to
    // the other. Both describe the same picture or sound, so every piece is pointed at the first.
    let entries = boxes(&trak, stsd + 8, stsd_end);
    if entries.len() > 1 {
        let (keep_end, cut) = (entries[0].3, stsd_end - entries[0].3);
        let starts: Vec<usize> = [&[b"trak"][..], &[b"trak", b"mdia"], &[b"trak", b"mdia", b"minf"], &[b"trak", b"mdia", b"minf", b"stbl"], &[b"trak", b"mdia", b"minf", b"stbl", b"stsd"]].iter().filter_map(|p| path(&trak, p).map(|(at, ..)| at)).collect();
        for at in starts {
            let size = be32(&trak, at);
            put32(&mut trak, at, size - cut as u32);
        }
        put32(&mut trak, stsd + 4, 1);
        trak.drain(keep_end..stsd_end);
    }
    let (trex_at, trex_body, trex_end) = path(init, &[b"moov", b"mvex", b"trex"])?;
    let mut trex = init[trex_at..trex_end].to_vec();
    put32(&mut trex, 12, id);
    put32(&mut trex, 16, 1);
    let (default_entry, defaults) = (be32(init, trex_body + 8), (be32(init, trex_body + 12), be32(init, trex_body + 16), be32(init, trex_body + 20)));
    Some(Track { trak, trex, timescale, protection, defaults, default_entry, codec, size, locked })
}

/// One initialisation segment for both tracks: what a player needs before the first piece. `total`
/// is a film's length in seconds: without it a player takes the stream to be as long as its first
/// piece, and a television then shows nothing past that.
pub fn init_of(video_init: &[u8], tracks: &[&Track], total: Option<f64>) -> Option<Vec<u8>> {
    let (mvhd_at, _, mvhd_end) = path(video_init, &[b"moov", b"mvhd"])?;
    let mut moov = video_init[mvhd_at..mvhd_end].to_vec();
    // The last four bytes of mvhd say which track number comes next.
    let n = moov.len();
    put32(&mut moov, n - 4, tracks.len() as u32 + 1);
    let mut mvex = Vec::new();
    if let Some(secs) = total {
        // mvhd: version and flags, two dates, the timescale, the length (long form: eight-byte dates and length).
        // The two lengths told, here and in `mehd`, must be one and the same (`length`): cut short to fit, this one
        // would be a length nobody chose.
        let scale = be32(&moov, if moov[8] == 1 { 28 } else { 20 }).max(1);
        let length = (secs * scale as f64) as u64;
        if moov[8] != 1 && length >= u32::MAX as u64 {
            moov = long_mvhd(&moov);
        }
        if moov[8] == 1 {
            moov[32..40].copy_from_slice(&length.to_be_bytes());
        } else {
            put32(&mut moov, 24, length as u32);
        }
        mvex.extend_from_slice(&wrap(b"mehd", &[&[1, 0, 0, 0][..], &length.to_be_bytes()].concat()));
    }
    for t in tracks {
        moov.extend_from_slice(&t.trak);
        mvex.extend_from_slice(&t.trex);
    }
    moov.extend_from_slice(&wrap(b"mvex", &mvex));
    let mut out = wrap(b"ftyp", b"isom\0\0\x02\0isomiso6mp41");
    out.extend_from_slice(&wrap(b"moov", &moov));
    Some(out)
}

/// The same `mvhd` box in its long form, whose length has room for any clock.
fn long_mvhd(short: &[u8]) -> Vec<u8> {
    let b = &short[8..];
    let dates = [&[0; 4][..], &b[4..8], &[0; 4], &b[8..12]].concat();
    wrap(b"mvhd", &[&[1][..], &b[1..4], &dates, &b[12..16], &[0; 4], &b[16..20], &b[20..]].concat())
}

/// One sample of a piece: where it lies in the piece's bytes, and what a player must be told about it.
#[derive(Clone, Default)]
pub struct Sample {
    pub at: usize,
    pub len: usize,
    pub iv: Vec<u8>,
    /// (clear bytes, encrypted bytes) stretches; empty = the whole sample is encrypted.
    pub parts: Vec<(u32, u32)>,
    /// Whether the sample is encrypted at all.
    pub locked: bool,
    /// How long it lasts (in the track's timescale), its flags (key frame or not), and how far its
    /// showing is from its decoding.
    pub duration: u32,
    pub flags: u32,
    pub shift: u32,
}

/// The samples of one `moof` of a piece: when the first is decoded, how `shift` is to be read, the samples.
pub struct Run {
    pub time: u64,
    pub version: u8,
    pub samples: Vec<Sample>,
}

/// Reads the pieces (`moof` + `mdat`) of a segment: every sample's place in `seg`, its timing, and
/// how it is encrypted. Nothing is changed.
pub fn runs(seg: &[u8], track: &Track) -> Option<Vec<Run>> {
    let mut out = Vec::new();
    for (kind, moof, moof_body, moof_end) in boxes(seg, 0, seg.len()) {
        if &kind != b"moof" {
            continue;
        }
        for (k, _, traf, traf_end) in boxes(seg, moof_body, moof_end) {
            if &k != b"traf" {
                continue;
            }
            let (_, tfhd, _) = find(seg, traf, traf_end, b"tfhd")?;
            let flags = be32(seg, tfhd) & 0xFF_FFFF;
            // A piece that places its data from the start of the file cannot be cut up and joined to others.
            if flags & 1 != 0 {
                return None;
            }
            let mut q = tfhd + 8;
            let mut take = |bit: u32, fallback: u32| {
                if flags & bit != 0 {
                    q += 4;
                    be32(seg, q - 4)
                } else {
                    fallback
                }
            };
            let entry = take(2, track.default_entry);
            let (duration, size, sample_flags) = (take(8, track.defaults.0), take(0x10, track.defaults.1), take(0x20, track.defaults.2));
            let time = find(seg, traf, traf_end, b"tfdt").map_or(0, |(_, t, _)| if seg[t] == 1 { be64(seg, t + 4) } else { be32(seg, t + 4) as u64 });
            // The encryption notes: per sample an IV and, for pictures, which stretches are encrypted.
            let mut notes: Vec<(Vec<u8>, Vec<(u32, u32)>)> = Vec::new();
            if let (Some(p), Some((_, senc, senc_end))) = (&track.protection, find(seg, traf, traf_end, b"senc")) {
                let (with_parts, count) = (be32(seg, senc) & 2 != 0, be32(seg, senc + 4) as usize);
                let mut q = senc + 8;
                for _ in 0..count {
                    let iv = seg.get(q..q + p.iv_size as usize)?.to_vec();
                    q += p.iv_size as usize;
                    let mut parts = Vec::new();
                    if with_parts {
                        let n = u16::from_be_bytes([*seg.get(q)?, *seg.get(q + 1)?]) as usize;
                        q += 2;
                        for _ in 0..n {
                            parts.push((u16::from_be_bytes([*seg.get(q)?, *seg.get(q + 1)?]) as u32, be32(seg, q + 2)));
                            q += 6;
                        }
                    }
                    if q > senc_end {
                        return None;
                    }
                    notes.push((iv, parts));
                }
            }
            // Encrypted when its description is an encrypted one and it has a note of its own (or the track's one IV for all).
            let described = track.locked.get((entry as usize).saturating_sub(1)).copied().unwrap_or(true);
            let constant = notes.is_empty() && track.protection.as_ref().is_some_and(|p| !p.constant_iv.is_empty());
            let mut run = Run { time, version: 0, samples: Vec::new() };
            let mut data = moof;
            for (k, _, trun, _) in boxes(seg, traf, traf_end) {
                if &k != b"trun" {
                    continue;
                }
                let (tf, count) = (be32(seg, trun) & 0xFF_FFFF, be32(seg, trun + 4) as usize);
                run.version = seg[trun];
                let mut q = trun + 8;
                if tf & 1 != 0 {
                    data = (moof as i64 + be32(seg, q) as i32 as i64) as usize;
                    q += 4;
                }
                let first_flags = if tf & 4 != 0 {
                    q += 4;
                    Some(be32(seg, q - 4))
                } else {
                    None
                };
                for i in 0..count {
                    let mut field = |bit: u32, fallback: u32| {
                        if tf & bit != 0 {
                            q += 4;
                            be32(seg, q - 4)
                        } else {
                            fallback
                        }
                    };
                    let (d, len, f, shift) = (field(0x100, duration), field(0x200, size) as usize, field(0x400, first_flags.filter(|_| i == 0).unwrap_or(sample_flags)), field(0x800, 0));
                    let n = run.samples.len();
                    let (iv, parts) = notes.get(n).cloned().unwrap_or_default();
                    let locked = track.protection.is_some() && described && (notes.get(n).is_some() || constant);
                    if data + len <= seg.len() {
                        run.samples.push(Sample { at: data, len, iv, parts, locked, duration: d, flags: f, shift });
                    }
                    data += len;
                }
            }
            out.push(run);
        }
    }
    Some(out)
}

/// A piece of its own (`moof` + `mdat`) for `samples`, whose bytes are taken from `seg`: track `id`,
/// decoding from `time`. Every sample's timing is spelled out, so the piece leans on no defaults.
pub fn chunk(seg: &[u8], id: u32, sequence: u32, time: u64, version: u8, samples: &[Sample]) -> Vec<u8> {
    let mut trun = vec![version, 0, 0x0F, 0x01];
    trun.extend_from_slice(&(samples.len() as u32).to_be_bytes());
    trun.extend_from_slice(&[0; 4]); // where the data starts: filled in once the moof's size is known
    for s in samples {
        for v in [s.duration, s.len as u32, s.flags, s.shift] {
            trun.extend_from_slice(&v.to_be_bytes());
        }
    }
    // tfhd: only "offsets count from this moof"; tfdt: the long form.
    let mut traf = wrap(b"tfhd", &[&[0, 2, 0, 0][..], &id.to_be_bytes()].concat());
    traf.extend_from_slice(&wrap(b"tfdt", &[&[1, 0, 0, 0][..], &time.to_be_bytes()].concat()));
    let trun_at = traf.len() + 8;
    traf.extend_from_slice(&wrap(b"trun", &trun));
    let mut moof = wrap(b"mfhd", &[&[0; 4][..], &sequence.to_be_bytes()].concat());
    let traf_at = moof.len() + 8;
    moof.extend_from_slice(&wrap(b"traf", &traf));
    let mut out = wrap(b"moof", &moof);
    let total: usize = samples.iter().map(|s| s.len).sum();
    // The data begins right after this moof and the eight bytes that head the mdat.
    let data_offset = (out.len() + 8) as u32;
    put32(&mut out, 8 + traf_at + trun_at + 8, data_offset);
    out.extend_from_slice(&(total as u32 + 8).to_be_bytes());
    out.extend_from_slice(b"mdat");
    for s in samples {
        out.extend_from_slice(&seg[s.at..s.at + s.len]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_lengths_told_are_the_same_whatever_the_clock() {
        // A short mvhd: dates 1 and 2, the timescale, no length, then what follows (rate … the next track's number).
        let mvhd = |scale: u32| wrap(b"mvhd", &[&[0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 2][..], &scale.to_be_bytes(), &[0; 4], &[7; 76], &[0, 0, 0, 9]].concat());
        for (scale, secs, long) in [(1000, 186.25, false), (1000, 86_425.25, false), (90_000, 186.25, false), (90_000, 86_425.25, true), (1000, 1_796_103_324.25, true)] {
            let out = init_of(&wrap(b"moov", &mvhd(scale)), &[], Some(secs)).unwrap();
            let (at, _, end) = path(&out, &[b"moov", b"mvhd"]).unwrap();
            let m = &out[at..end];
            assert_eq!((m[8], m.len()), if long { (1, 120) } else { (0, 108) }, "{scale} {secs}");
            let told = if long { be64(m, 32) } else { be32(m, 24) as u64 };
            let (_, mehd, _) = path(&out, &[b"moov", b"mvex", b"mehd"]).unwrap();
            assert_eq!((told, be64(&out, mehd + 4)), ((secs * scale as f64) as u64, told), "{scale} {secs}");
            // Everything else stays: the dates, the clock, what follows the length, and the next track's number.
            let (created, changed, clock) = if long { (be64(m, 12), be64(m, 20), be32(m, 28)) } else { (be32(m, 12) as u64, be32(m, 16) as u64, be32(m, 20)) };
            assert_eq!((created, changed, clock), (1, 2, scale));
            assert_eq!((&m[m.len() - 80..m.len() - 4], be32(m, m.len() - 4)), (&[7u8; 76][..], 1));
        }
    }

    #[test]
    fn a_piece_is_read_and_rebuilt_sample_for_sample() {
        // A hand-made piece: three samples of 4, 6 and 5 bytes, timed 100 each, the first a key frame.
        let track = Track { trak: Vec::new(), trex: Vec::new(), timescale: 1000, protection: None, defaults: (100, 0, 0x0101_0000), default_entry: 1, codec: Codec::Other, size: (0, 0), locked: vec![false] };
        let mut trun = vec![0, 0, 0x02, 0x05, 0, 0, 0, 3, 0, 0, 0, 0, 0x02, 0, 0, 0];
        for size in [4u32, 6, 5] {
            trun.extend_from_slice(&size.to_be_bytes());
        }
        let mut traf = wrap(b"tfhd", &[0, 2, 0, 0, 0, 0, 0, 9]);
        traf.extend_from_slice(&wrap(b"tfdt", &[0, 0, 0, 0, 0, 0, 0x03, 0xE8]));
        traf.extend_from_slice(&wrap(b"trun", &trun));
        let mut moof = wrap(b"mfhd", &[0, 0, 0, 0, 0, 0, 0, 1]);
        moof.extend_from_slice(&wrap(b"traf", &traf));
        let mut seg = wrap(b"styp", b"msdh");
        let moof_at = seg.len();
        seg.extend_from_slice(&wrap(b"moof", &moof));
        // The trun's data offset: from the moof's start to the first byte after the mdat's header.
        let data_offset = (seg.len() - moof_at + 8) as u32;
        let at = seg.len() - trun.len() + 8;
        seg[at..at + 4].copy_from_slice(&data_offset.to_be_bytes());
        seg.extend_from_slice(&wrap(b"mdat", b"AAAABBBBBBCCCCC"));
        let read = runs(&seg, &track).unwrap();
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].time, 1000);
        let got: Vec<(&[u8], u32, u32)> = read[0].samples.iter().map(|s| (&seg[s.at..s.at + s.len], s.duration, s.flags)).collect();
        assert_eq!(got, [(&b"AAAA"[..], 100, 0x0200_0000), (&b"BBBBBB"[..], 100, 0x0101_0000), (&b"CCCCC"[..], 100, 0x0101_0000)]);
        // The last two samples as a piece of their own, for track 2: reading it back gives the same samples.
        let piece = chunk(&seg, 2, 7, 1100, 0, &read[0].samples[1..]);
        let back = runs(&piece, &track).unwrap();
        assert_eq!(back[0].time, 1100);
        assert_eq!(back[0].samples.iter().map(|s| (&piece[s.at..s.at + s.len], s.duration, s.flags)).collect::<Vec<_>>(), [(&b"BBBBBB"[..], 100, 0x0101_0000), (&b"CCCCC"[..], 100, 0x0101_0000)]);
        let (_, tfhd, _) = path(&piece, &[b"moof", b"traf", b"tfhd"]).unwrap();
        assert_eq!((be32(&piece, tfhd + 4), be32(&piece, path(&piece, &[b"moof", b"mfhd"]).unwrap().1 + 4)), (2, 7));
    }

    #[test]
    fn boxes_are_walked_and_found_by_path() {
        let inner = wrap(b"tkhd", &[0u8; 12]);
        let trak = wrap(b"trak", &inner);
        let mut file = wrap(b"ftyp", b"isom");
        file.extend_from_slice(&wrap(b"moov", &trak));
        assert_eq!(boxes(&file, 0, file.len()).iter().map(|b| &b.0).collect::<Vec<_>>(), [b"ftyp", b"moov"]);
        let (at, body, end) = path(&file, &[b"moov", b"trak", b"tkhd"]).unwrap();
        assert_eq!((end - body, body - at), (12, 8));
        assert!(path(&file, &[b"moov", b"mvex"]).is_none());
        // A box that claims more than there is ends the walk instead of running off.
        let mut broken = wrap(b"moov", &[0u8; 4]);
        broken[3] = 200;
        assert!(boxes(&broken, 0, broken.len()).is_empty());
    }
}

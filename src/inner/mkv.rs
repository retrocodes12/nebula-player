//! The parts of a Matroska file the player reads for itself, as the web player
//! does: the tracks, the index (where each subtitle line sits), the chapters,
//! and one block's bytes at a place the index names.

pub const EBML: u64 = 0x1A45DFA3;
pub const SEGMENT: u64 = 0x18538067;
const SEEKHEAD: u64 = 0x114D9B74;
const SEEK: u64 = 0x4DBB;
const SEEKID: u64 = 0x53AB;
const SEEKPOS: u64 = 0x53AC;
pub const INFO: u64 = 0x1549A966;
const TSCALE: u64 = 0x2AD7B1;
pub const TRACKS: u64 = 0x1654AE6B;
const TRACK: u64 = 0xAE;
const TNUM: u64 = 0xD7;
const TTYPE: u64 = 0x83;
const CODEC: u64 = 0x86;
const LANG: u64 = 0x22B59C;
const LANGBCP: u64 = 0x22B59D;
const NAME: u64 = 0x536E;
const FFORCED: u64 = 0x55AA;
const ENCODINGS: u64 = 0x6D80;
const ENCODING: u64 = 0x6240;
const ENCTYPE: u64 = 0x5033;
const ENCSCOPE: u64 = 0x5032;
const COMPRESSION: u64 = 0x5034;
const COMPALGO: u64 = 0x4254;
const COMPSET: u64 = 0x4255;
pub const CUES: u64 = 0x1C53BB6B;
const CUEPOINT: u64 = 0xBB;
const CUETIME: u64 = 0xB3;
const CUEPOS: u64 = 0xB7;
const CUETRACK: u64 = 0xF7;
const CUECLUSTER: u64 = 0xF1;
const CUEREL: u64 = 0xF0;
const CUEDUR: u64 = 0xB2;
pub const CLUSTER: u64 = 0x1F43B675;
const BLOCKGROUP: u64 = 0xA0;
const BLOCK: u64 = 0xA1;
const SIMPLEBLOCK: u64 = 0xA3;
const BLOCKDUR: u64 = 0x9B;
pub const CHAPTERS: u64 = 0x1043A770;
const EDITION: u64 = 0x45B9;
const EDHIDDEN: u64 = 0x45BD;
const EDDEFAULT: u64 = 0x45DB;
const ATOM: u64 = 0xB6;
const CHSTART: u64 = 0x91;
const CHHIDDEN: u64 = 0x98;
const CHENABLED: u64 = 0x4598;
const CHDISPLAY: u64 = 0x80;
const CHSTRING: u64 = 0x85;

/// A variable-length number at `p`: its value and length. `keep` keeps the length marker (element ids do).
fn vint(b: &[u8], p: usize, keep: bool) -> Option<(u64, usize, bool)> {
    let first = *b.get(p)?;
    let len = first.leading_zeros() as usize + 1;
    if len > 8 || p + len > b.len() {
        return None;
    }
    let mask = if len == 8 { 0 } else { 0xFFu8 >> len };
    let mut v = if keep { first as u64 } else { (first & mask) as u64 };
    let mut ones = first & mask == mask;
    for i in 1..len {
        v = v << 8 | b[p + i] as u64;
        ones &= b[p + i] == 255;
    }
    Some((v, len, !keep && ones))
}

/// An element: its id, where its data starts and ends (None when its size is unknown).
#[derive(Clone, Copy, Debug)]
pub struct El {
    pub id: u64,
    pub data: usize,
    pub end: Option<usize>,
}

pub fn el(b: &[u8], p: usize) -> Option<El> {
    let (id, il, _) = vint(b, p, true)?;
    let (size, sl, unknown) = vint(b, p + il, false)?;
    let data = p + il + sl;
    // A 20 GB segment does not fit a 32-bit offset: such an end is "past anything read", never a wrapped number.
    let end = usize::try_from(size).ok().and_then(|s| data.checked_add(s)).unwrap_or(usize::MAX);
    Some(El { id, data, end: if unknown { None } else { Some(end) } })
}

pub fn kids(b: &[u8], from: usize, to: usize) -> Vec<El> {
    let mut out = Vec::new();
    let mut p = from;
    while p < to {
        let Some(e) = el(b, p) else { break };
        let Some(end) = e.end.filter(|e| *e <= to) else { break };
        out.push(e);
        p = end;
    }
    out
}

fn uint(b: &[u8], e: &El) -> u64 {
    b[e.data..e.end.unwrap_or(e.data)].iter().fold(0, |v, x| v << 8 | *x as u64)
}

fn string(b: &[u8], e: &El) -> String {
    String::from_utf8_lossy(&b[e.data..e.end.unwrap_or(e.data)]).trim_end_matches('\0').to_string()
}

/// A line's bytes as text: UTF-8 as the format says, else the old Windows letters (a file muxed from an old text file).
pub fn text(bytes: &[u8]) -> String {
    let t = match std::str::from_utf8(bytes) {
        Ok(t) => t.to_string(),
        Err(_) => bytes.iter().map(|b| *b as char).collect(),
    };
    t.trim_start_matches('\u{feff}').trim_end_matches('\0').to_string()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Kind {
    #[default]
    Other,
    Srt,
    Ass,
    Vtt,
    Pgs,
}

/// Where one line (or one picture) is: its time in the file's units, its cluster's place in the file, its place in the
/// cluster, its length when the index tells it.
#[derive(Clone, Debug, PartialEq)]
pub struct Point {
    pub t: u64,
    pub cluster: u64,
    pub rel: u64,
    pub dur: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Track {
    pub num: u64,
    pub kind: Kind,
    pub lang: String,
    pub name: String,
    pub forced: bool,
    /// How its blocks are packed when they are: (0 = zlib, 3 = the same first bytes left out of each, those bytes).
    pub packed: Option<(u64, Vec<u8>)>,
    /// Packed some other way (encrypted, two steps): not readable here.
    pub unreadable: bool,
    pub points: Vec<Point>,
}

fn tracks(b: &[u8], e: &El) -> Vec<Track> {
    kids(b, e.data, e.end.unwrap_or(e.data)).iter().filter(|k| k.id == TRACK).map(|te| {
        let mut t = Track { lang: "eng".into(), ..Track::default() };
        let mut kind = 0;
        for k in kids(b, te.data, te.end.unwrap_or(te.data)) {
            match k.id {
                TNUM => t.num = uint(b, &k),
                TTYPE => kind = uint(b, &k),
                CODEC => {
                    t.kind = match string(b, &k).as_str() {
                        "S_TEXT/UTF8" | "S_TEXT/ASCII" => Kind::Srt,
                        "S_TEXT/ASS" | "S_TEXT/SSA" => Kind::Ass,
                        "S_TEXT/WEBVTT" | "D_WEBVTT/SUBTITLES" => Kind::Vtt,
                        "S_HDMV/PGS" => Kind::Pgs,
                        _ => Kind::Other,
                    }
                }
                LANG if t.lang == "eng" || t.lang.is_empty() => t.lang = string(b, &k),
                LANGBCP => t.lang = string(b, &k),
                NAME => t.name = string(b, &k),
                FFORCED => t.forced = uint(b, &k) == 1,
                ENCODINGS => (t.packed, t.unreadable) = match packing(b, &k) {
                    Some(p) => (Some(p), false),
                    None => (None, true),
                },
                _ => {}
            }
        }
        if kind != 0x11 {
            t.kind = Kind::Other;
        }
        t
    }).collect()
}

/// One plain compression of the blocks themselves, or None (encrypted, two steps, another method).
fn packing(b: &[u8], e: &El) -> Option<(u64, Vec<u8>)> {
    let encs: Vec<El> = kids(b, e.data, e.end?).into_iter().filter(|k| k.id == ENCODING).collect();
    let [enc] = &encs[..] else { return None };
    let (mut kind, mut scope, mut algo, mut add) = (0, 1, None, Vec::new());
    for k in kids(b, enc.data, enc.end?) {
        match k.id {
            ENCTYPE => kind = uint(b, &k),
            ENCSCOPE => scope = uint(b, &k),
            COMPRESSION => {
                algo = Some(0);
                for x in kids(b, k.data, k.end?) {
                    match x.id {
                        COMPALGO => algo = Some(uint(b, &x)),
                        COMPSET => add = b[x.data..x.end?].to_vec(),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    (kind == 0 && scope & 1 == 1 && matches!(algo, Some(0) | Some(3))).then(|| (algo.unwrap_or(0), add))
}

/// The chapters of the default edition (else the first shown one): (seconds, name), hidden and switched-off ones left out.
pub fn chapters(b: &[u8], e: &El) -> Vec<(f64, String)> {
    let mut editions = Vec::new();
    for ed in kids(b, e.data, e.end.unwrap_or(e.data)).into_iter().filter(|k| k.id == EDITION) {
        let (mut default, mut hidden, mut list) = (false, false, Vec::new());
        for k in kids(b, ed.data, ed.end.unwrap_or(ed.data)) {
            match k.id {
                EDDEFAULT => default = uint(b, &k) == 1,
                EDHIDDEN => hidden = uint(b, &k) == 1,
                ATOM => {
                    let (mut at, mut name, mut hid, mut on) = (None, String::new(), false, true);
                    for x in kids(b, k.data, k.end.unwrap_or(k.data)) {
                        match x.id {
                            CHSTART => at = Some(uint(b, &x)),
                            CHHIDDEN => hid = uint(b, &x) == 1,
                            CHENABLED => on = uint(b, &x) != 0,
                            CHDISPLAY if name.is_empty() => {
                                if let Some(s) = kids(b, x.data, x.end.unwrap_or(x.data)).iter().find(|d| d.id == CHSTRING) {
                                    name = string(b, s);
                                }
                            }
                            _ => {}
                        }
                    }
                    if let (Some(at), false, true) = (at, hid, on) {
                        // A chapter's start is in nanoseconds whatever the file's own scale.
                        list.push((at as f64 / 1e9, name));
                    }
                }
                _ => {}
            }
        }
        if !list.is_empty() {
            editions.push((default, hidden, list));
        }
    }
    let pick = editions.iter().position(|e| e.0 && !e.1).or(editions.iter().position(|e| !e.1)).or((!editions.is_empty()).then_some(0));
    pick.map(|i| editions.swap_remove(i).2).unwrap_or_default()
}

/// What the head of a file says: the scale of its times (nanoseconds a unit), its tracks and chapters when they are
/// there, and where its index, tracks, info and chapters are when they are elsewhere (places in the file).
#[derive(Debug, Default)]
pub struct Head {
    pub segment: usize,
    pub scale: u64,
    pub tracks: Option<Vec<Track>>,
    pub chapters: Option<Vec<(f64, String)>>,
    pub info_read: bool,
    pub cues_at: Option<u64>,
    pub tracks_at: Option<u64>,
    pub info_at: Option<u64>,
    pub chapters_at: Option<u64>,
}

pub fn head(b: &[u8]) -> Option<Head> {
    let ebml = el(b, 0).filter(|e| e.id == EBML)?;
    let seg = el(b, ebml.end?).filter(|e| e.id == SEGMENT)?;
    let mut h = Head { segment: seg.data, scale: 1_000_000, ..Head::default() };
    let mut p = seg.data;
    while p < b.len() {
        let Some(e) = el(b, p) else { break };
        let Some(end) = e.end else { break };
        if e.id == CLUSTER {
            break;
        }
        if end <= b.len() {
            match e.id {
                SEEKHEAD => {
                    for s in kids(b, e.data, end).iter().filter(|s| s.id == SEEK) {
                        let (mut id, mut pos) = (0, None);
                        for k in kids(b, s.data, s.end.unwrap_or(s.data)) {
                            match k.id {
                                SEEKID => id = uint(b, &k),
                                SEEKPOS => pos = Some(h.segment as u64 + uint(b, &k)),
                                _ => {}
                            }
                        }
                        match id {
                            CUES => h.cues_at = pos,
                            TRACKS => h.tracks_at = pos,
                            INFO => h.info_at = pos,
                            CHAPTERS => h.chapters_at = pos,
                            _ => {}
                        }
                    }
                }
                INFO => {
                    h.info_read = true;
                    info(b, &e, &mut h.scale);
                }
                TRACKS => h.tracks = Some(tracks(b, &e)),
                CHAPTERS => h.chapters = Some(chapters(b, &e)),
                _ => {}
            }
        }
        if e.id == CUES {
            h.cues_at = Some(p as u64);
        }
        p = end;
    }
    Some(h)
}

pub fn info(b: &[u8], e: &El, scale: &mut u64) {
    for k in kids(b, e.data, e.end.unwrap_or(e.data)) {
        if k.id == TSCALE {
            *scale = uint(b, &k).max(1);
        }
    }
}

/// The element at the start of `b` read from a place `read` found: tracks, info or chapters.
pub fn whole(b: &[u8], id: u64) -> Option<El> {
    el(b, 0).filter(|e| e.id == id && e.end.is_some_and(|end| end <= b.len()))
}

pub fn tracks_in(b: &[u8], e: &El) -> Vec<Track> {
    tracks(b, e)
}

/// Fills each subtitle track's points from the index (`b` holds the whole Cues element). A line the index names
/// twice is read once.
pub fn points(b: &[u8], segment: usize, subs: &mut [Track]) {
    let Some(cues) = el(b, 0).filter(|e| e.id == CUES) else { return };
    let mut seen = std::collections::HashSet::new();
    for cp in kids(b, cues.data, cues.end.unwrap_or(b.len()).min(b.len())).iter().filter(|k| k.id == CUEPOINT) {
        let mut time = 0;
        for k in kids(b, cp.data, cp.end.unwrap_or(cp.data)) {
            if k.id == CUETIME {
                time = uint(b, &k);
                continue;
            }
            if k.id != CUEPOS {
                continue;
            }
            let (mut track, mut cluster, mut rel, mut dur) = (0, None, None, 0);
            for x in kids(b, k.data, k.end.unwrap_or(k.data)) {
                let v = uint(b, &x);
                match x.id {
                    CUETRACK => track = v,
                    CUECLUSTER => cluster = Some(v),
                    CUEREL => rel = Some(v),
                    CUEDUR => dur = v,
                    _ => {}
                }
            }
            let (Some(cluster), Some(rel)) = (cluster, rel) else { continue };
            if let Some(t) = subs.iter_mut().find(|t| t.num == track) {
                if seen.insert((track, cluster, rel)) {
                    t.points.push(Point { t: time, cluster: segment as u64 + cluster, rel, dur });
                }
            }
        }
    }
    for t in subs.iter_mut() {
        t.points.sort_by_key(|p| p.t);
    }
}

/// Where a line's block is: its place counts from the cluster's data (after the cluster's id and its 1 to 8 byte size),
/// so one read from 5 bytes in covers every header length. `room` bytes after it are read.
pub fn piece(p: &Point, room: u64) -> (u64, u64) {
    let at = p.cluster + p.rel + 5;
    (at, at + 8 + room)
}

/// The block for track `num` in a piece read at `piece(p)`: its bytes and its length when the file tells it.
pub fn block_at(b: &[u8], num: u64) -> Option<(Vec<u8>, Option<u64>)> {
    for h in 0..=7usize {
        let Some(e) = el(b, h) else { continue };
        if e.id != BLOCKGROUP && e.id != SIMPLEBLOCK {
            continue;
        }
        let Some(end) = e.end.filter(|end| *end <= b.len()) else { continue };
        let (mut blk, mut dur) = (None, None);
        if e.id == BLOCKGROUP {
            for k in kids(b, e.data, end) {
                match k.id {
                    BLOCK => blk = Some(k),
                    BLOCKDUR => dur = Some(uint(b, &k)),
                    _ => {}
                }
            }
        } else {
            blk = Some(e);
        }
        let Some(blk) = blk else { continue };
        let bend = blk.end.unwrap_or(end);
        let Some((tn, tl, _)) = vint(b, blk.data, false) else { continue };
        if tn != num || blk.data + tl + 3 > bend || b[blk.data + tl + 2] & 0x06 != 0 {
            continue;
        }
        return Some((b[blk.data + tl + 3..bend].to_vec(), dur));
    }
    None
}

/// How far a block for track `num` that starts in `b` runs past it (bytes from the start of `b`), when it does.
pub fn needs(b: &[u8], num: u64) -> Option<usize> {
    (0..=7usize).find_map(|h| {
        let e = el(b, h).filter(|e| e.id == BLOCKGROUP || e.id == SIMPLEBLOCK)?;
        let end = e.end.filter(|end| *end > b.len() && *end <= 4 << 20)?;
        let first = if e.id == SIMPLEBLOCK { e } else { el(b, e.data).filter(|k| k.id == BLOCK)? };
        let (tn, _, _) = vint(b, first.data, false)?;
        (tn == num).then_some(end)
    })
}

/// A block's bytes as they were before packing.
pub fn unpack(bytes: Vec<u8>, packed: &Option<(u64, Vec<u8>)>) -> Option<Vec<u8>> {
    match packed {
        None => Some(bytes),
        Some((3, add)) => Some([add.as_slice(), &bytes].concat()),
        Some(_) => crate::inner::inflate(&bytes),
    }
}

#[cfg(test)]
pub mod build {
    //! Tiny Matroska pieces for the tests.
    pub fn el(id: u64, body: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let idb = id.to_be_bytes();
        out.extend(idb.iter().skip_while(|b| **b == 0));
        // An 8-byte size, which every reader must take.
        out.push(0x01);
        out.extend(&(body.len() as u64).to_be_bytes()[1..]);
        out.extend_from_slice(body);
        out
    }
    pub fn uint(id: u64, v: u64) -> Vec<u8> {
        el(id, &v.to_be_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::build::{el, uint};
    use super::{block_at, head, points, text, unpack, Kind, Point, Track, ATOM, BLOCK, BLOCKDUR, BLOCKGROUP, CHAPTERS, CHDISPLAY, CHSTART, CHSTRING, CODEC, CUECLUSTER, CUEPOINT, CUEPOS, CUEREL, CUES, CUETIME, CUETRACK, EBML, EDITION, INFO, LANG, SEGMENT, TNUM, TRACK, TRACKS, TSCALE, TTYPE};

    #[test]
    fn a_file_names_its_subtitles_lines_and_chapters() {
        let track = |num, codec: &str, lang: &str| el(TRACK, &[uint(TNUM, num), uint(TTYPE, 0x11), el(CODEC, codec.as_bytes()), el(LANG, lang.as_bytes())].concat());
        let video = el(TRACK, &[uint(TNUM, 1), uint(TTYPE, 1), el(CODEC, b"V_MPEG4/ISO/AVC")].concat());
        let tracks_el = el(TRACKS, &[video, track(2, "S_TEXT/UTF8", "ger"), track(3, "S_HDMV/PGS", "eng")].concat());
        let chap = |at: u64, name: &str| el(ATOM, &[uint(CHSTART, at), el(CHDISPLAY, &el(CHSTRING, name.as_bytes()))].concat());
        let chapters_el = el(CHAPTERS, &el(EDITION, &[chap(0, "Opening"), chap(90_000_000_000, "Intro")].concat()));
        let info_el = el(INFO, &uint(TSCALE, 1_000_000));
        let seg_body = [info_el, tracks_el, chapters_el].concat();
        let file = [el(EBML, &[]), el(SEGMENT, &seg_body)].concat();
        let h = head(&file).unwrap();
        let t = h.tracks.unwrap();
        assert_eq!(t.iter().map(|t| (t.num, t.kind.clone(), t.lang.as_str())).collect::<Vec<_>>(), [(1, Kind::Other, "eng"), (2, Kind::Srt, "ger"), (3, Kind::Pgs, "eng")]);
        assert_eq!(h.chapters.unwrap(), [(0.0, "Opening".to_string()), (90.0, "Intro".to_string())]);
        assert!(h.info_read);

        // The index: two lines of track 2, one named twice.
        let pos = |track, cluster, rel| el(CUEPOS, &[uint(CUETRACK, track), uint(CUECLUSTER, cluster), uint(CUEREL, rel)].concat());
        let cues = el(CUES, &[el(CUEPOINT, &[uint(CUETIME, 5000), pos(2, 100, 7)].concat()), el(CUEPOINT, &[uint(CUETIME, 2000), pos(2, 50, 3), pos(1, 50, 0)].concat()), el(CUEPOINT, &[uint(CUETIME, 2000), pos(2, 50, 3)].concat())].concat());
        let mut subs = vec![Track { num: 2, ..Track::default() }];
        points(&cues, 40, &mut subs);
        assert_eq!(subs[0].points, [Point { t: 2000, cluster: 90, rel: 3, dur: 0 }, Point { t: 5000, cluster: 140, rel: 7, dur: 0 }]);
    }

    #[test]
    fn a_line_is_found_whatever_the_clusters_header_length() {
        // A block group for track 2: track number, 16-bit time, flags, then the words; and its length.
        let blk = el(BLOCKGROUP, &[el(BLOCK, &[&[0x82, 0, 0, 0][..], b"Hello there"].concat()), uint(BLOCKDUR, 1500)].concat());
        // Read from 5 bytes into the cluster: a cluster header of 4 + 2 bytes leaves one byte before the block.
        let piece = [&[0x00][..], &blk].concat();
        let (bytes, dur) = block_at(&piece, 2).unwrap();
        assert_eq!((text(&bytes), dur), ("Hello there".to_string(), Some(1500)));
        assert!(block_at(&piece, 3).is_none());
        // Packed with the same first bytes left out of each block.
        assert_eq!(unpack(b"lo".to_vec(), &Some((3, b"Hel".to_vec()))).unwrap(), b"Hello");
    }
}

//! A file's own subtitles and chapters, read by the app as the web player
//! reads them: the Matroska index first, then each line's block where the
//! index says it is, by byte ranges straight from the stream's server. The
//! lines take the viewer's subtitle style like any other file's.
pub mod mkv;
pub mod pgs;

use crate::subs::Cue;
use mkv::{Kind, Track};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};

pub fn inflate(b: &[u8]) -> Option<Vec<u8>> {
    miniz_oxide::inflate::decompress_to_vec_zlib(b).ok()
}

/// Where the file is read from.
pub struct Source {
    pub agent: ureq::Agent,
    pub url: String,
    pub headers: Vec<(String, String)>,
    /// The add-on's own address when `url` is where it led: asked again should `url` stop answering (a debrid
    /// link's target runs out; the add-on's address looks it up afresh).
    pub first: Option<String>,
}

impl Source {
    /// Bytes [from, to) of the file.
    pub fn read(&self, from: u64, to: u64) -> Option<Vec<u8>> {
        self.read_at(&self.url, from, to).or_else(|| self.first.as_deref().and_then(|first| self.read_at(first, from, to)))
    }

    fn read_at(&self, url: &str, from: u64, to: u64) -> Option<Vec<u8>> {
        let ask = || {
            let mut req = self.agent.get(url).header("Range", &format!("bytes={from}-{}", to.saturating_sub(1)));
            for (k, v) in &self.headers {
                req = req.header(k.as_str(), v.as_str());
            }
            req.call()
        };
        let mut resp = crate::images::with_retry(ask).ok()?;
        // A server that ignores the range sends the whole file: that is not read here.
        if resp.status().as_u16() != 206 {
            return None;
        }
        resp.body_mut().with_config().limit((to - from + 1024).max(1 << 16)).read_to_vec().ok()
    }

    /// An element starting at `at`, read whole (up to `cap` bytes).
    fn element(&self, at: u64, id: u64, cap: u64) -> Option<Vec<u8>> {
        let first = self.read(at, at + 65536)?;
        let e = mkv::el(&first, 0).filter(|e| e.id == id)?;
        let end = e.end? as u64;
        if end <= first.len() as u64 {
            return Some(first);
        }
        (end <= cap).then(|| self.read(at, at + end)).flatten()
    }
}

/// What a file holds for the player: its times' scale (nanoseconds a unit), its readable subtitle tracks with their
/// lines' places, its chapters.
#[derive(Default)]
pub struct Index {
    pub scale: u64,
    pub tracks: Vec<Track>,
    pub chapters: Vec<(f64, String)>,
}

/// Reads a Matroska file's index (None when the file is not one, or its server will not give ranges).
pub fn index(src: &Source) -> Option<Index> {
    let head = src.read(0, 262_144)?;
    let mut h = mkv::head(&head)?;
    if h.tracks.is_none() {
        if let Some(b) = h.tracks_at.and_then(|at| src.element(at, mkv::TRACKS, 4 << 20)) {
            h.tracks = mkv::whole(&b, mkv::TRACKS).map(|e| mkv::tracks_in(&b, &e));
        }
    }
    if !h.info_read {
        if let Some(b) = h.info_at.and_then(|at| src.element(at, mkv::INFO, 1 << 20)) {
            if let Some(e) = mkv::whole(&b, mkv::INFO) {
                mkv::info(&b, &e, &mut h.scale);
            }
        }
    }
    if h.chapters.is_none() {
        if let Some(b) = h.chapters_at.and_then(|at| src.element(at, mkv::CHAPTERS, 1 << 20)) {
            h.chapters = mkv::whole(&b, mkv::CHAPTERS).map(|e| mkv::chapters(&b, &e));
        }
    }
    // Text as it is written; pictures also when packed the usual way.
    let mut subs: Vec<Track> = h.tracks.unwrap_or_default().into_iter().filter(|t| t.kind != Kind::Other && !t.unreadable && (t.packed.is_none() || t.kind == Kind::Pgs)).collect();
    if !subs.is_empty() {
        if let Some(b) = h.cues_at.and_then(|at| src.element(at, mkv::CUES, 8 << 20)) {
            mkv::points(&b, h.segment, &mut subs);
        }
    }
    // A track the index only partly covers (an FFmpeg-made file indexes picture key frames only) cannot be read this way.
    subs.retain(|t| t.points.len() >= 5);
    Some(Index { scale: h.scale, tracks: subs, chapters: h.chapters.unwrap_or_default() })
}

/// Starts reading `url`'s index in the background.
pub fn start(agent: ureq::Agent, url: &str, first: Option<String>, headers: Vec<(String, String)>) -> (Arc<Source>, Receiver<Index>) {
    let src = Arc::new(Source { agent, url: url.to_string(), headers, first: first.filter(|f| f != url) });
    let (tx, rx) = channel();
    let s = src.clone();
    std::thread::spawn(move || {
        match index(&s) {
            Some(ix) => {
                crate::log(&format!("inner: {} subtitle track(s) and {} chapter(s) in the file", ix.tracks.len(), ix.chapters.len()));
                let _ = tx.send(ix);
            }
            None => crate::log("inner: the file's own index could not be read"),
        }
    });
    (src, rx)
}

/// A line as the player draws it: ASS fields, override tags and drawings go, `\N` breaks the line; SRT and WebVTT
/// markup goes. Nothing left to read: no line at all.
pub fn clean(kind: &Kind, raw: &str) -> Vec<String> {
    let mut t = raw.replace('\r', "");
    if *kind == Kind::Ass {
        let f: Vec<&str> = t.splitn(9, ',').collect();
        if f.len() == 9 {
            t = f[8].to_string();
        }
        let mut out = String::new();
        let (mut depth, mut tag, mut drawing) = (0, String::new(), false);
        for c in t.chars() {
            match c {
                '{' => (depth, tag) = (depth + 1, String::new()),
                '}' if depth > 0 => {
                    depth -= 1;
                    // \p1 starts a shape (not words), \p0 ends it.
                    if let Some(at) = tag.find("\\p") {
                        drawing = tag[at + 2..].chars().next().is_some_and(|d| d.is_ascii_digit() && d != '0');
                    }
                }
                _ if depth > 0 => tag.push(c),
                _ if !drawing => out.push(c),
                _ => {}
            }
        }
        t = out.replace("\\N", "\n").replace("\\n", " ").replace("\\h", "\u{a0}");
    } else {
        // Markup is a `<` that starts a tag and has its `>`, or a `{…}`; any other `<` is a word ("A < B").
        let chars: Vec<char> = t.chars().collect();
        let mut out = String::new();
        let mut i = 0;
        while i < chars.len() {
            let close = match chars[i] {
                '<' if chars.get(i + 1).is_some_and(|n| n.is_ascii_alphabetic() || *n == '/') => chars[i..].iter().position(|c| *c == '>'),
                '{' => chars[i..].iter().position(|c| *c == '}'),
                _ => None,
            };
            match close {
                Some(n) => i += n + 1,
                None => {
                    out.push(chars[i]);
                    i += 1;
                }
            }
        }
        t = out;
    }
    t.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect()
}

/// Reads a text track's lines: those from `from_ms` first (the first batch on `first`), then the rest, three
/// pieces at a time, each batch on `more`, until `stop` is set or every line is read.
pub fn lines(src: Arc<Source>, track: Track, scale: u64, from_ms: i64, stop: Arc<Mutex<bool>>) -> (Receiver<Option<Vec<Cue>>>, Receiver<Vec<Cue>>) {
    let (first_tx, first) = channel();
    let (more_tx, more) = channel();
    let ms = move |t: u64| (t as u128 * scale as u128 / 1_000_000) as i64;
    let pts = track.points.clone();
    // The line on screen now and those after it, then those before.
    let here = pts.partition_point(|p| ms(p.t) < from_ms).saturating_sub(1);
    let order: Vec<usize> = (here..pts.len()).chain(0..here).collect();
    let queue = Arc::new(Mutex::new(order.chunks(12).map(<[usize]>::to_vec).collect::<std::collections::VecDeque<_>>()));
    let sent_first = Arc::new(Mutex::new(Some(first_tx)));
    for _ in 0..3 {
        let (src, pts, queue, stop, more_tx, sent_first, kind, num, packed) = (src.clone(), pts.clone(), queue.clone(), stop.clone(), more_tx.clone(), sent_first.clone(), track.kind.clone(), track.num, track.packed.clone());
        std::thread::spawn(move || loop {
            if stop.lock().map(|s| *s).unwrap_or(true) {
                return;
            }
            let Some(batch) = queue.lock().ok().and_then(|mut q| q.pop_front()) else { return };
            let mut cues = Vec::new();
            for i in batch {
                let p = &pts[i];
                let (a, b) = mkv::piece(p, 8192);
                let Some((bytes, dur)) = src.read(a, b).and_then(|buf| mkv::block_at(&buf, num)) else { continue };
                let Some(bytes) = mkv::unpack(bytes, &packed) else { continue };
                let words = clean(&kind, &mkv::text(&bytes));
                if words.is_empty() || words.iter().any(|w| w.chars().any(|c| c.is_control())) {
                    continue;
                }
                let start = ms(p.t);
                // A line that tells no length lasts until the next one, four seconds at most.
                let next = pts.get(i + 1).map_or(start + 4000, |n| ms(n.t));
                let end = dur.or((p.dur > 0).then_some(p.dur)).map_or(next.min(start + 4000).max(start + 700), |d| start + ms(d));
                cues.push(Cue { start, end, lines: words });
            }
            let first = sent_first.lock().ok().and_then(|mut f| f.take());
            match first {
                Some(tx) => {
                    let _ = tx.send(Some(cues));
                }
                None if !cues.is_empty() => {
                    if more_tx.send(cues).is_err() {
                        return;
                    }
                }
                None => {}
            }
        });
    }
    drop(more_tx);
    (first, more)
}

/// Reads one display set: the piece where the index says, and the rest of a block that runs past it.
pub fn read_set(src: &Source, t: &Track, i: usize) -> Option<pgs::Set> {
    let p = t.points.get(i)?;
    let (a, b) = mkv::piece(p, 32768);
    let mut buf = src.read(a, b)?;
    if let Some(end) = mkv::needs(&buf, t.num) {
        buf.extend(src.read(a + buf.len() as u64, a + end as u64)?);
    }
    let (bytes, _) = mkv::block_at(&buf, t.num)?;
    pgs::set(&mkv::unpack(bytes, &t.packed)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_read_plainly_whatever_their_kind() {
        assert_eq!(clean(&Kind::Ass, "0,0,Default,,0,0,0,,{\\i1}Hello{\\i0}\\Nthere, you"), ["Hello", "there, you"]);
        assert!(clean(&Kind::Ass, "0,0,Sign,,0,0,0,,{\\p1}m 0 0 l 100 0 100 100{\\p0}").is_empty());
        assert_eq!(clean(&Kind::Srt, "<i>Quiet</i> now\n<font color=\"red\">Run</font>"), ["Quiet now", "Run"]);
        assert_eq!(clean(&Kind::Srt, "A < B"), ["A < B"]);
    }
}

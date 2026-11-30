//! DASH streams, live or not, clear or protected with keys the stream itself
//! supplies (ClearKey). The television's own player cannot be trusted with
//! them, so this app plays the part of the player's front half: it reads the
//! manifest, fetches the picture and the sound pieces, decrypts them, and joins
//! them into one plain stream that the television reads from the loopback.
mod abr;
mod cenc;
mod codec;
pub mod es;
pub mod frames;
pub mod hls;
mod lane;
mod lang;
mod length;
pub use lang::{audio, same_lang, set_audio, two_letter};
mod mp4;
pub mod mpd;
mod net;

use crate::ahead::{Engine, FeedHandle};
use frames::Frames;
use lane::{Lane, Sink};
use mpd::Rep;
use net::{now, Fetches, Got, Net};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Pairs of key id and key.
pub type Keys = Vec<([u8; 16], [u8; 16])>;

/// How far behind a live stream's newest piece playback starts: room to ride out a slow piece.
const LIVE_DELAY: f64 = 12.0;
const UNREADABLE: &str = "The stream is in a form this app does not read";

/// What the picture and the sound are, for a decoder that is fed frames.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    /// The codec's name as the television knows it ("H264", "H265") and the size.
    pub video: Option<(&'static str, u32, u32)>,
    /// The codec's name ("AAC", "AC3", "AC3 PLUS"), the channels, the sampling rate, and for AAC its kind.
    pub audio: Option<(&'static str, u8, u32, u8)>,
}

pub struct Session {
    /// The joined stream the television reads from the loopback (one of the two ways out).
    pub handle: Option<FeedHandle>,
    /// The frames for a decoder fed directly (the other way out).
    pub frames: Option<Arc<Frames>>,
    /// What the stream is ("Live · 1920×1080"), or why it could not be played.
    pub status: Arc<Mutex<(String, bool)>>,
    /// Whether it is live, and a film's length in milliseconds, once the manifest has been read.
    pub shape: Arc<Mutex<Option<(bool, Option<i64>)>>>,
    pub info: Arc<Mutex<Option<Info>>>,
    /// The picture sizes the stream offers as (width, height), tallest first (for the Quality list).
    pub heights: Arc<Mutex<Vec<(u32, u32)>>>,
    /// The sound languages the stream offers, in its order, and the one being played (a stream with several:
    /// the player's Audio list; the joined stream carries only one, so a change opens it again).
    pub audios: Arc<Mutex<(Vec<String>, String)>>,
    /// A place (in seconds) the viewer asked to jump to, taken up by the maker of the stream.
    pub seek: Arc<Mutex<Option<f64>>>,
    /// An HLS stream this engine does not make (the TV reads it itself): open it through the relay instead.
    pub handed_back: Arc<std::sync::atomic::AtomicBool>,
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(f) = &self.frames {
            f.close();
        }
    }
}

pub fn is_dash(url: &str) -> bool {
    url.split(['?', '#']).next().unwrap_or("").to_lowercase().ends_with(".mpd")
}

/// Sixteen bytes from how add-ons write them: 32 hex digits (dashes allowed) or base64.
pub fn sixteen(text: &str) -> Option<[u8; 16]> {
    let hex: String = text.trim().chars().filter(|c| *c != '-').collect();
    if hex.len() == 32 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        let bytes: Vec<u8> = (0..16).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap_or(0)).collect();
        return bytes.try_into().ok();
    }
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.trim().bytes().filter(|c| *c != b'=') {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out.try_into().ok()
}

/// The keys in a ClearKey licence: `{"keys":[{"kid":…,"k":…}]}`, each written in base64.
pub fn licence_keys(body: &[u8]) -> Keys {
    let doc: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
    let keys = doc["keys"].as_array().cloned().unwrap_or_default();
    keys.iter().filter_map(|k| Some((sixteen(k["kid"].as_str()?)?, sixteen(k["k"].as_str()?)?))).collect()
}

/// The stream's address without the keys an add-on hangs on it ("…mpd#clearkey=id:key,id:key"), and those keys.
pub fn keys_of(url: &str, more: &[(String, String)]) -> (String, Keys) {
    let (clean, hung) = match url.find("#clearkey=") {
        Some(at) => (&url[..at], &url[at + 10..]),
        None => (url, ""),
    };
    let unescaped = hung.replace("%3A", ":").replace("%3a", ":").replace("%2C", ",").replace("%2c", ",");
    let pairs = unescaped.split(',').filter_map(|p| p.split_once(':')).map(|(a, b)| (a.to_string(), b.to_string()));
    let keys = pairs.chain(more.iter().cloned()).filter_map(|(kid, key)| Some((sixteen(&kid)?, sixteen(&key)?))).collect();
    (clean.to_string(), keys)
}

/// The viewer's choice in the player's Quality list: a picture height, 0 = Auto (the best up to full HD).
static CAP: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub fn set_cap(height: u32) {
    CAP.store(height, std::sync::atomic::Ordering::Relaxed);
}

pub fn cap() -> u32 {
    CAP.load(std::sync::atomic::Ordering::Relaxed)
}

/// The picture stream to play: the best one a television decodes, up to full HD (or the height the viewer chose).
fn best_video(reps: &[Rep]) -> Option<&Rep> {
    let known = |r: &&Rep| ["avc", "hvc", "hev", "dvh"].iter().any(|c| r.codecs.starts_with(c)) || r.codecs.is_empty();
    let pool: Vec<&Rep> = if reps.iter().any(|r| known(&r)) { reps.iter().filter(known).collect() } else { reps.iter().collect() };
    let limit = match cap() {
        0 => 1080,
        h => h,
    };
    pool.iter().filter(|r| r.height <= limit).max_by_key(|r| r.bandwidth).or(pool.iter().min_by_key(|r| r.height)).copied()
}

/// The sound stream to play: the viewer's language when there is one, the fullest in it.
fn best_audio<'a>(reps: &'a [Rep], lang: &str) -> Option<&'a Rep> {
    let known = |r: &&Rep| ["mp4a", "ec-3", "ac-3"].iter().any(|c| r.codecs.starts_with(c)) || r.codecs.is_empty();
    let reps: Vec<&Rep> = if reps.iter().any(|r| known(&r)) { reps.iter().filter(known).collect() } else { reps.iter().collect() };
    let mine = |r: &&&Rep| same_lang(&r.lang, lang);
    let pool: Vec<&Rep> = if reps.iter().any(|r| mine(&r)) { reps.iter().filter(mine).copied().collect() } else { reps.clone() };
    pool.iter().max_by_key(|r| r.bandwidth).copied()
}

fn set(status: &Mutex<(String, bool)>, text: &str, failed: bool) {
    if let Ok(mut s) = status.lock() {
        *s = (text.to_string(), failed);
    }
}

/// Everything the maker of a stream shares with its player.
struct Shared {
    status: Arc<Mutex<(String, bool)>>,
    shape: Arc<Mutex<Option<(bool, Option<i64>)>>>,
    info: Arc<Mutex<Option<Info>>>,
    heights: Arc<Mutex<Vec<(u32, u32)>>>,
    audios: Arc<Mutex<(Vec<String>, String)>>,
    seek: Arc<Mutex<Option<f64>>>,
    handed_back: Arc<std::sync::atomic::AtomicBool>,
}

/// Why `open_rep` gives an HLS stream back: the TV reads it itself (TS pieces, a film).
const HLS_ELSEWHERE: &str = "HLS for the relay";

/// Opens one stream of the presentation: its first part (and its index, when it is kept as one file),
/// what its samples are, and its key when it is protected.
fn open_rep(net: &Net, mut rep: Rep, id: u32, keys: &mut Keys, ask_at: &std::cell::RefCell<Option<String>>) -> Result<(Rep, mp4::Track, Option<[u8; 16]>, Vec<u8>), &'static str> {
    let first = match (rep.init_range, rep.index_range) {
        // One file: its first part, and its index, which says where the pieces are.
        (Some(init), Some(index)) => net.stretch(&rep.base, Some(init)).and_then(|(head, _)| {
            let (listing, _) = net.stretch(&rep.base, Some(index))?;
            rep.ranges = mp4::index(&listing, index.1 + 1);
            (!rep.ranges.is_empty()).then_some(head)
        }),
        // HLS: its playlist is read first, which names its init piece (perhaps sealed).
        _ if !rep.playlist.is_empty() => {
            if !hls::renew(net, &mut rep, now()) || rep.closed {
                return Err(HLS_ELSEWHERE);
            }
            net.get(&rep.init).and_then(|(mut head, _)| rep.init_sealed.as_ref().map_or(true, |s| net.open(&mut head, s)).then_some(head))
        }
        _ => net.get(&mpd::join(&rep.base, &mpd::fill(&rep.init, &rep.id, 0, 0, rep.bandwidth))).map(|(head, _)| head),
    };
    let init = first.ok_or("The stream's first piece did not come")?;
    let track = mp4::track(&init, id).ok_or(UNREADABLE)?;
    // A protected stream that came without its key: the manifest's licence address is asked once.
    if track.protection.as_ref().is_some_and(|p| !keys.iter().any(|(kid, _)| *kid == p.kid) && keys.len() != 1) {
        if let Some(at) = ask_at.borrow_mut().take() {
            keys.extend(net.get(&at).map_or(Vec::new(), |(body, _)| licence_keys(&body)));
        }
    }
    let key = match &track.protection {
        Some(p) => Some(keys.iter().find(|(kid, _)| *kid == p.kid).or(keys.first().filter(|_| keys.len() == 1)).ok_or("This stream is protected and came without its key")?.1),
        None => None,
    };
    Ok((rep, track, key, init))
}

/// Makes the stream until it ends or nobody is watching.
fn run(sink: &Sink, url: &str, keys: &Keys, headers: Vec<(String, String)>, lang: &str, shared: &Shared) {
    let status = &*shared.status;
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(12))).timeout_recv_response(Some(Duration::from_secs(20))).timeout_recv_body(Some(Duration::from_secs(30))).http_status_as_error(false).user_agent("Nebula").build().into();
    let net = Arc::new(Net::new(agent, headers));
    let mut fetches = Fetches::new(net.clone());
    // The manifest may name a place its keys can be asked from (a ClearKey licence address).
    let ask_at = std::cell::RefCell::new(None::<String>);
    let read = |net: &Net| {
        net.get(url).and_then(|(body, date)| {
            let text = String::from_utf8_lossy(&body);
            if hls::is_list(&body) {
                return Some((hls::master(&text, url)?, date));
            }
            *ask_at.borrow_mut() = mpd::laurl(&text);
            Some((mpd::parse(&text, url)?, date))
        })
    };
    let Some((mut list, date)) = read(&net) else { return set(status, "The stream's list could not be read", true) };
    let mut keys = keys.clone();
    if let Ok(mut s) = shared.shape.lock() {
        *s = Some((list.live, list.total.filter(|_| !list.live).map(|t| (t * 1000.0) as i64)));
    }
    // The server's clock, when it differs from this device's, decides which live pieces exist.
    let skew = date.map_or(0.0, |d| d - now());
    if let Ok(mut h) = shared.heights.lock() {
        let mut all: Vec<(u32, u32)> = list.video.iter().map(|r| (r.width, r.height)).filter(|s| s.1 > 0).collect();
        all.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(b.0.cmp(&a.0)));
        all.dedup_by_key(|s| s.1);
        *h = all;
    }
    // The language chosen in the player's Audio list, else the profile's.
    let chosen = audio();
    let lang = if chosen.is_empty() { lang } else { chosen.as_str() };
    let sound = best_audio(&list.audio, lang);
    if let Ok(mut a) = shared.audios.lock() {
        *a = (lang::offered(&list.audio), sound.map(|r| r.lang.clone()).unwrap_or_default());
    }
    let picked: Vec<(Rep, u32)> = best_video(&list.video).map(|r| (r.clone(), 1)).into_iter().chain(sound.map(|r| (r.clone(), 2))).collect();
    // What is put together, for the TV's log (a picture the TV does not show is read from here and its answers).
    let said: Vec<String> = picked.iter().map(|(r, id)| if *id == 1 { format!("picture {}\u{d7}{} {} {:.1} Mb/s", r.width, r.height, r.codecs, r.bandwidth as f64 / 1e6) } else { format!("sound {} {}", if r.lang.is_empty() { "-" } else { &r.lang }, r.codecs) }).collect();
    crate::log(&format!("dash: {}{} of {} picture and {} sound streams", said.join(", "), if list.live { " (live)" } else { "" }, list.video.len(), list.audio.len()));
    let mut lanes: Vec<Lane> = Vec::new();
    let mut video_init = Vec::new();
    for (rep, id) in picked {
        let (rep, track, key, init) = match open_rep(&net, rep, id, &mut keys, &ask_at) {
            Ok(opened) => opened,
            Err(HLS_ELSEWHERE) => {
                hls::hand_to_relay(url);
                return shared.handed_back.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            Err(why) => return set(status, why, true),
        };
        if video_init.is_empty() {
            video_init = init;
        }
        lanes.push(Lane { rep, track, key, id, next: 0, ready: Default::default(), over: false, fetch_as: id, end: 0.0 });
    }
    let mut told = Info::default();
    lanes.iter().for_each(|l| l.told(&mut told));
    if let Ok(mut i) = shared.info.lock() {
        *i = Some(told);
    }
    // A film's head goes out at once; a live one's with its first piece, whose time its length counts from (`length`).
    let total = list.total.filter(|_| !list.live);
    if total.is_some_and(|t| !sink.head(&video_init, &lanes, length::film(t))) {
        return set(status, UNREADABLE, true);
    }
    let mut headless = total.is_none();
    let what = lanes.first().filter(|l| l.id == 1).map_or(String::new(), |l| format!(" · {}\u{d7}{}", l.rep.width, l.rep.height));
    set(status, &format!("{}{what}", if list.live { "Live" } else { "Stream" }), false);

    // Where to begin: a film at its start, a live stream a little behind its newest piece.
    let first = list.pieces(&lanes[0].rep, now() + skew);
    let begin = if list.live { first.last().map_or(0.0, |s| s.start - LIVE_DELAY).max(first.first().map_or(0.0, |s| s.start)) } else { 0.0 };
    let aim = |lanes: &mut Vec<Lane>, list: &mpd::Mpd, at: f64| {
        for lane in lanes.iter_mut() {
            let pieces = list.pieces(&lane.rep, now() + skew);
            lane.next = pieces.iter().find(|s| s.start + s.len > at + 0.01).or(pieces.last()).map_or(lane.rep.start_number, |s| s.number);
            lane.ready.clear();
            lane.over = false;
        }
    };
    aim(&mut lanes, &list, begin);
    let as_frames = matches!(sink, Sink::Frames(_));
    // The picture's other qualities, lightest first, for a line that cannot carry the chosen one. Frames only:
    // a joined stream is described once, at its head.
    let mut ladder = lanes.first().filter(|l| as_frames && l.id == 1).map_or(Vec::new(), |l| abr::ladder(&list.video, &l.rep));
    let mut rung = ladder.len().saturating_sub(1);
    let mut opened: Vec<Option<(Rep, mp4::Track, Option<[u8; 16]>)>> = ladder.iter().map(|_| None).collect();
    let (mut sequence, mut read_at, mut misses) = (1u32, now(), 0u32);
    // Frames begin with a picture: sound from before the first one (the two streams' pieces need not
    // start together) is not sent. `None` until the first picture after a start or a jump is known.
    let mut first_picture: Option<f64> = None;
    while !sink.closed() {
        // A jump the viewer asked for: everything made so far is dropped and the lanes start again from there.
        if let Some(to) = shared.seek.lock().ok().and_then(|mut s| s.take()) {
            if let Sink::Frames(f) = sink {
                f.flush(false);
            }
            fetches.clear();
            aim(&mut lanes, &list, to);
            first_picture = None;
        }
        // Every lane must have something queued before a choice can be made between them.
        let (mut waiting, mut coming) = (false, false);
        for i in 0..lanes.len() {
            if !lanes[i].ready.is_empty() || lanes[i].over {
                continue;
            }
            let (id, next) = (lanes[i].fetch_as, lanes[i].next);
            let mut upcoming = list.pieces(&lanes[i].rep, now() + skew).into_iter().filter(|s| s.number >= next);
            let Some(seg) = upcoming.next() else {
                if list.live {
                    waiting = true;
                } else {
                    lanes[i].over = true;
                }
                continue;
            };
            // The piece needed and the ones after it are fetched side by side, picture and sound alike.
            fetches.want(id, &seg, !list.live);
            upcoming.take(net::AT_ONCE - 1).for_each(|s| fetches.want(id, &s, !list.live));
            match fetches.take(id, seg.number) {
                Got::Coming => {
                    coming = true;
                    continue;
                }
                Got::Here(bytes) => {
                    (lanes[i].next, lanes[i].end) = (seg.number + 1, seg.start + seg.len);
                    lanes[i].take(bytes, &mut sequence, as_frames);
                    // After every piece of the picture: is this still the quality the line carries?
                    let want = if lanes[i].id == 1 && ladder.len() > 1 { abr::choose(&ladder.iter().map(|r| r.bandwidth).collect::<Vec<_>>(), rung, fetches.rate(), sink.held(), list.live) } else { rung };
                    if want != rung {
                        let fresh = opened[want].take().map(Ok).unwrap_or_else(|| open_rep(&net, ladder[want].clone(), 1, &mut keys, &ask_at).map(|(rep, track, key, _)| (rep, track, key)));
                        // A quality that will not open is left alone: the one playing goes on.
                        if let Ok((rep, track, key)) = fresh {
                            let lane = &mut lanes[i];
                            crate::log(&format!("dash: picture now {}\u{d7}{} at {:.1} Mb/s (the line carries {:.1} Mb/s, {:.0} s held)", rep.width, rep.height, rep.bandwidth as f64 / 1e6, fetches.rate().unwrap_or(0.0) / 1e6, sink.held()));
                            let (old_rep, old_track, old_key) = (std::mem::replace(&mut lane.rep, rep), std::mem::replace(&mut lane.track, track), std::mem::replace(&mut lane.key, key));
                            opened[rung] = Some((old_rep, old_track, old_key));
                            fetches.forget(lane.fetch_as);
                            // The same moment in the other quality's pieces; they are fetched under a name of their own.
                            let pieces = list.pieces(&lane.rep, now() + skew);
                            lane.next = pieces.iter().find(|s| s.start + s.len > lane.end + 0.01).or(pieces.last()).map_or(lane.next, |s| s.number);
                            (rung, lane.fetch_as) = (want, 1 | (want as u32 + 1) << 8);
                        }
                    }
                }
                // A piece that will not come is passed over on a live stream (the next is already due); a film cannot go on without it.
                Got::Lost if list.live => (lanes[i].next, waiting) = (seg.number + 1, true),
                Got::Lost => return set(status, "A piece of the stream did not come", true),
            }
            if lanes[i].ready.is_empty() && !lanes[i].over {
                waiting = true;
            }
        }
        if lanes.iter().all(|l| l.over && l.ready.is_empty()) {
            // A film is over; the maker stays for a jump back into it.
            sink.finish();
            if as_frames {
                std::thread::sleep(Duration::from_millis(200));
                continue;
            }
            return;
        }
        if coming && !waiting {
            std::thread::sleep(Duration::from_millis(5));
            continue;
        }
        if waiting && lanes.iter().any(|l| l.ready.is_empty() && !l.over) {
            // Nothing new yet on a live stream: the manifest is read again in its own time.
            std::thread::sleep(Duration::from_millis(300));
            if list.live && now() - read_at >= list.refresh {
                read_at = now();
                // HLS: each stream's own playlist is read again (its master never changes).
                if !lanes[0].rep.playlist.is_empty() {
                    let renewed = lanes.iter_mut().map(|l| hls::renew(&net, &mut l.rep, now())).fold(true, |a, b| a && b);
                    opened.iter_mut().for_each(|o| *o = None);
                    misses = if renewed { 0 } else { misses + 1 };
                    if misses > 20 {
                        return set(status, "The live stream stopped answering", true);
                    }
                    continue;
                }
                match read(&net) {
                    Some((fresh, _)) => {
                        // The streams keep their place: only their lists of pieces are renewed.
                        for lane in &mut lanes {
                            if let Some(r) = fresh.video.iter().chain(&fresh.audio).find(|r| r.id == lane.rep.id) {
                                lane.rep = r.clone();
                            }
                        }
                        for rep in ladder.iter_mut() {
                            if let Some(r) = fresh.video.iter().find(|r| r.id == rep.id) {
                                *rep = r.clone();
                            }
                        }
                        opened.iter_mut().for_each(|o| *o = None);
                        list = fresh;
                        misses = 0;
                    }
                    None => {
                        misses += 1;
                        if misses > 20 {
                            return set(status, "The live stream stopped answering", true);
                        }
                    }
                }
            }
            continue;
        }
        // Of the lanes' next things, the one that starts first goes first: picture and sound side by side.
        let begins = *first_picture.get_or_insert_with(|| lanes.iter().find(|l| l.id == 1).and_then(|l| l.ready.front()).map_or(f64::MIN, |r| r.0));
        let Some(lane) = lanes.iter_mut().filter(|l| !l.ready.is_empty()).min_by(|a, b| a.ready[0].0.total_cmp(&b.ready[0].0)) else { continue };
        let Some((at, out)) = lane.ready.pop_front() else { continue };
        if as_frames && lane.id != 1 && at < begins - 0.001 {
            continue;
        }
        if std::mem::take(&mut headless) && !sink.head(&video_init, &lanes, length::live(at)) {
            return set(status, UNREADABLE, true);
        }
        if !sink.push(out) {
            return;
        }
    }
}

/// Starts making `url` into something the television can play: frames for a decoder fed directly
/// (`as_frames`, from `start_at` seconds when told), or a joined stream it reads from `handle.url`.
pub fn start(engine: &Engine, url: &str, keys: Keys, headers: Vec<(String, String)>, lang: &str, as_frames: bool, start_at: Option<f64>) -> Session {
    let (handle, frames) = if as_frames { (None, Some(Arc::new(Frames::default()))) } else { (Some(engine.feed()), None) };
    let sink = match (&handle, &frames) {
        (Some(h), _) => Sink::Joined(h.feed.clone()),
        (_, Some(f)) => Sink::Frames(f.clone()),
        _ => unreachable!("one way out is always chosen"),
    };
    let session = Session { handle, frames, status: Arc::default(), shape: Arc::default(), info: Arc::default(), heights: Arc::default(), audios: Arc::default(), seek: Arc::new(Mutex::new(start_at.filter(|at| as_frames && *at > 1.0))), handed_back: Arc::default() };
    let shared = Shared { status: session.status.clone(), shape: session.shape.clone(), info: session.info.clone(), heights: session.heights.clone(), audios: session.audios.clone(), seek: session.seek.clone(), handed_back: session.handed_back.clone() };
    let (url, lang) = (url.to_string(), lang.to_string());
    std::thread::spawn(move || {
        run(&sink, &url, &keys, headers, &lang, &shared);
        if shared.status.lock().is_ok_and(|s| s.1) {
            crate::log(&format!("dash: {}", shared.status.lock().map(|s| s.0.clone()).unwrap_or_default()));
            sink.finish();
        }
    });
    session
}

#[cfg(test)]
mod tests {
    use super::net::http_date;
    use super::*;

    #[test]
    fn a_licence_gives_its_keys() {
        // The W3C example pair, base64 without padding.
        let got = licence_keys(br#"{"keys":[{"kty":"oct","kid":"LwVHf8JLtPrv2GUXFW2v_A","k":"97b9Ps41_YHFY-0n-0pt1g"},{"kid":"bad","k":"x"}],"type":"temporary"}"#);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].0[..4], [0x2F, 0x05, 0x47, 0x7F]);
        assert!(licence_keys(b"not json").is_empty());
    }

    #[test]
    fn keys_come_off_the_address_and_out_of_the_stream() {
        let (url, keys) = keys_of("https://h/live.mpd?x=1#clearkey=feedf00deedeadbeeff0baadf00dd00d:00112233445566778899aabbccddeeff,bad:pair", &[("nrQFDeRLSAKTLifXUIPiZg".into(), "FmY0xnWCPCNaSpRG-tUuTQ".into())]);
        assert_eq!(url, "https://h/live.mpd?x=1");
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[0].0[..4], [0xfe, 0xed, 0xf0, 0x0d]);
        assert_eq!(keys[0].1[15], 0xff);
        // The same key id as dash.js's well-known test vector, written in base64 there and with dashes elsewhere.
        assert_eq!(Some(keys[1].0), sixteen("9eb4050d-e44b-4802-932e-27d75083e266"));
        assert_eq!(Some(keys[1].1), sixteen("166634c675823c235a4a9446fad52e4d"));
        assert!(is_dash("https://h/a/Manifest.MPD?t=1#clearkey=a:b") && !is_dash("https://h/a/film.mkv"));
        assert_eq!(sixteen("short"), None);
    }

    #[test]
    fn the_streams_a_tv_plays_are_chosen() {
        let rep = |id: &str, codecs: &str, height: u32, bandwidth: u64, lang: &str| Rep { id: id.into(), codecs: codecs.into(), height, bandwidth, lang: lang.into(), ..Rep::default() };
        let video = [rep("a", "avc1.64001f", 720, 3_000_000, ""), rep("b", "avc1.640028", 1080, 6_000_000, ""), rep("c", "hvc1.2.4", 2160, 16_000_000, ""), rep("d", "vp09.00", 1080, 5_000_000, "")];
        assert_eq!(best_video(&video).map(|r| r.id.as_str()), Some("b"));
        assert_eq!(best_video(&video[2..3]).map(|r| r.id.as_str()), Some("c"));
        assert_eq!(best_video(&video[3..]).map(|r| r.id.as_str()), Some("d"));
        let audio = [rep("x", "mp4a.40.2", 0, 128_000, "es"), rep("y", "mp4a.40.2", 0, 96_000, "en"), rep("z", "ec-3", 0, 384_000, "en-US")];
        assert_eq!(best_audio(&audio, "en").map(|r| r.id.as_str()), Some("z"));
        assert_eq!(best_audio(&audio, "ml").map(|r| r.id.as_str()), Some("z"));
        assert_eq!(http_date("Wed, 25 Nov 2026 10:00:00 GMT"), Some(1_795_600_800.0));
    }
}

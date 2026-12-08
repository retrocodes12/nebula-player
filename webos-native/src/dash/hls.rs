//! Live HLS whose pieces are fMP4 (an `#EXT-X-MAP` init piece, often a separate
//! sound rendition, often sealed with AES-128): the TV's own player dies on
//! these at load ("pipeline died abnormally"), so this engine reads them the way
//! it reads a DASH manifest and joins picture and sound into one stream. Plain
//! (TS) HLS and HLS films are handed back to the relay: the TV plays those
//! itself, and can jump in a film.
use super::mpd::{join, Mpd, Rep, Seg, Sealed};
use crate::ahead::relay::{attr, iv_of};
use std::collections::HashSet;
use std::sync::Mutex;

/// Addresses found to be HLS the TV reads itself, so they go to the relay at once next time.
static FOR_RELAY: Mutex<Option<HashSet<String>>> = Mutex::new(None);

pub fn for_relay(url: &str) -> bool {
    FOR_RELAY.lock().ok().is_some_and(|s| s.as_ref().is_some_and(|s| s.contains(url)))
}

pub fn hand_to_relay(url: &str) {
    if let Ok(mut s) = FOR_RELAY.lock() {
        s.get_or_insert_with(HashSet::new).insert(url.to_string());
    }
}

pub fn is_list(body: &[u8]) -> bool {
    let start = body.iter().position(|b| !b.is_ascii_whitespace() && *b != 0xEF && *b != 0xBB && *b != 0xBF).unwrap_or(0);
    body[start..].starts_with(b"#EXTM3U")
}

/// The codecs of a variant split into its picture's and its sound's.
fn codecs_of(all: &str) -> (String, String) {
    let parts: Vec<&str> = all.split(',').map(str::trim).filter(|c| !c.is_empty()).collect();
    let sound = |c: &&str| ["mp4a", "ec-3", "ac-3"].iter().any(|s| c.starts_with(s));
    let video = parts.iter().find(|c| !sound(c)).map_or(String::new(), |c| c.to_string());
    let audio = parts.iter().find(|c| sound(c)).map_or(String::new(), |c| c.to_string());
    (video, audio)
}

/// The streams a master playlist offers (or the one stream a media playlist is). Their pieces are read by `renew`.
pub fn master(text: &str, url: &str) -> Option<Mpd> {
    let mut mpd = Mpd { live: true, refresh: 2.0, ..Mpd::default() };
    let one = |id: &str| Rep { id: id.to_string(), playlist: id.to_string(), base: id.to_string(), ..Rep::default() };
    if !text.contains("#EXT-X-STREAM-INF") {
        if !text.contains("#EXTINF") {
            return None;
        }
        mpd.video.push(one(url));
        return Some(mpd);
    }
    let (mut pending, mut groups, mut group_codec) = (None::<String>, Vec::new(), Vec::<(String, String)>::new());
    for line in text.lines().map(str::trim) {
        if let Some(tag) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            pending = Some(tag.to_string());
        } else if let Some(tag) = line.strip_prefix("#EXT-X-MEDIA:") {
            let Some(uri) = attr(tag, "URI").filter(|_| attr(tag, "TYPE").as_deref() == Some("AUDIO")) else { continue };
            let id = join(url, &uri);
            if !mpd.audio.iter().any(|r| r.id == id) {
                groups.push(attr(tag, "GROUP-ID").unwrap_or_default());
                mpd.audio.push(Rep { lang: attr(tag, "LANGUAGE").unwrap_or_default(), ..one(&id) });
            }
        } else if !line.is_empty() && !line.starts_with('#') {
            let Some(tag) = pending.take() else { continue };
            let id = join(url, line);
            let (video, audio) = codecs_of(&attr(&tag, "CODECS").unwrap_or_default());
            if let (Some(g), false) = (attr(&tag, "AUDIO"), audio.is_empty()) {
                group_codec.push((g, audio));
            }
            if mpd.video.iter().any(|r| r.id == id) {
                continue;
            }
            let (width, height) = attr(&tag, "RESOLUTION").and_then(|r| r.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))).unwrap_or((0, 0));
            mpd.video.push(Rep { bandwidth: attr(&tag, "BANDWIDTH").and_then(|b| b.parse().ok()).unwrap_or(0), codecs: video, width, height, ..one(&id) });
        }
    }
    for (rep, group) in mpd.audio.iter_mut().zip(groups) {
        rep.codecs = group_codec.iter().find(|(g, _)| *g == group).map_or(String::new(), |(_, c)| c.clone());
    }
    (!mpd.video.is_empty()).then_some(mpd)
}

/// Reads `rep`'s media playlist (`text`) into its pieces, numbered by the media sequence and timed on one clock
/// with what was read of it before; a live playlist read for the first time ends at `now`. False when it is not a
/// stream for this engine: TS pieces, pieces as byte ranges, or a sealing other than AES-128.
pub fn media(text: &str, rep: &mut Rep, now: f64) -> bool {
    let base = rep.playlist.clone();
    let (mut key, mut seq, mut dur, mut target) = (None::<(String, Option<[u8; 16]>)>, 0u64, None::<f64>, 0.0f64);
    let (mut map, mut closed, mut fresh, mut at) = (None::<(String, Option<Sealed>)>, false, Vec::<Seg>::new(), 0.0f64);
    let sealed = |key: &Option<(String, Option<[u8; 16]>)>, seq: u64| key.as_ref().map(|(k, iv)| Sealed { key: k.clone(), iv: iv.unwrap_or_else(|| (seq as u128).to_be_bytes()) });
    for line in text.lines().map(str::trim) {
        if let Some(tag) = line.strip_prefix("#EXT-X-KEY:") {
            key = match attr(tag, "METHOD").as_deref() {
                Some("NONE") => None,
                Some("AES-128") => attr(tag, "URI").map(|u| (join(&base, &u), attr(tag, "IV").and_then(|v| iv_of(&v)))),
                _ => return false,
            };
        } else if let Some(n) = line.strip_prefix("#EXT-X-MEDIA-SEQUENCE:") {
            seq = n.trim().parse().unwrap_or(0);
        } else if let Some(n) = line.strip_prefix("#EXT-X-TARGETDURATION:") {
            target = n.trim().parse().unwrap_or(0.0);
        } else if let Some(n) = line.strip_prefix("#EXTINF:") {
            dur = n.split(',').next().and_then(|d| d.trim().parse().ok());
        } else if let Some(tag) = line.strip_prefix("#EXT-X-MAP:") {
            if attr(tag, "BYTERANGE").is_some() {
                return false;
            }
            map = attr(tag, "URI").map(|u| (join(&base, &u), sealed(&key, seq)));
        } else if line.starts_with("#EXT-X-BYTERANGE") {
            return false;
        } else if line == "#EXT-X-ENDLIST" {
            closed = true;
        } else if !line.is_empty() && !line.starts_with('#') {
            let len = dur.take().unwrap_or(target);
            fresh.push(Seg { number: seq, url: join(&base, line), start: at, len, range: None, sealed: sealed(&key, seq) });
            (at, seq) = (at + len, seq + 1);
        }
    }
    let Some((init, init_sealed)) = map else { return false };
    let Some(first) = fresh.first() else { return false };
    // One clock across readings: a piece read before keeps its start; after a gap the count goes on from the last.
    let shift = match rep.listed.iter().find_map(|o| fresh.iter().find(|f| f.number == o.number).map(|f| o.start - f.start)) {
        Some(s) => s,
        None => match rep.listed.last() {
            Some(last) => last.start + last.len + first.number.saturating_sub(last.number + 1) as f64 * target - first.start,
            None if closed => 0.0,
            None => now - at,
        },
    };
    fresh.iter_mut().for_each(|s| s.start += shift);
    (rep.listed, rep.init, rep.init_sealed, rep.closed) = (fresh, init, init_sealed, closed);
    true
}

/// Reads `rep`'s playlist again through `net`.
pub fn renew(net: &super::net::Net, rep: &mut Rep, now: f64) -> bool {
    net.get(&rep.playlist).is_some_and(|(body, _)| media(&String::from_utf8_lossy(&body), rep, now))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MASTER: &str = "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"audio\",NAME=\"1. English\",LANGUAGE=\"en\",DEFAULT=YES,URI=\"a/1.m3u8?t=1\"\n#EXT-X-STREAM-INF:BANDWIDTH=9500000,CODECS=\"avc1.64002A,mp4a.40.2\",RESOLUTION=1920x1080,AUDIO=\"audio\"\nv1080/1.m3u8?t=1\n#EXT-X-STREAM-INF:BANDWIDTH=9500000,CODECS=\"avc1.64002A,mp4a.40.2\",RESOLUTION=1920x1080,AUDIO=\"audio\"\nv1080/1.m3u8?t=1\n#EXT-X-STREAM-INF:BANDWIDTH=2000000,CODECS=\"avc1.640020,mp4a.40.2\",RESOLUTION=960x540,AUDIO=\"audio\"\nhttps://other.example/v540/1.m3u8\n";

    #[test]
    fn a_master_playlist_reads_as_picture_and_sound_streams() {
        let m = master(MASTER, "https://h.example/live/master.m3u8?k=2").unwrap();
        assert_eq!(m.video.len(), 2, "the same variant twice is one stream");
        assert_eq!((m.video[0].width, m.video[0].height, m.video[0].bandwidth, m.video[0].codecs.as_str()), (1920, 1080, 9_500_000, "avc1.64002A"));
        assert_eq!(m.video[0].playlist, "https://h.example/live/v1080/1.m3u8?t=1");
        assert_eq!(m.video[1].playlist, "https://other.example/v540/1.m3u8");
        assert_eq!((m.audio.len(), m.audio[0].lang.as_str(), m.audio[0].codecs.as_str()), (1, "en", "mp4a.40.2"));
        assert_eq!(m.audio[0].playlist, "https://h.example/live/a/1.m3u8?t=1");
        assert!(m.live);
        // A media playlist on its own is one stream.
        assert_eq!(master("#EXTM3U\n#EXTINF:2,\ns1.ts\n", "https://h/x.m3u8").unwrap().video[0].playlist, "https://h/x.m3u8");
        assert!(master("<html>", "https://h/x.m3u8").is_none());
        assert!(is_list(b"\xEF\xBB\xBF#EXTM3U\n") && !is_list(b"<?xml"));
    }

    #[test]
    fn a_live_playlist_keeps_one_clock_and_its_keys() {
        let list = |seq: u64, from: u64| {
            let mut t = format!("#EXTM3U\n#EXT-X-TARGETDURATION:3\n#EXT-X-MEDIA-SEQUENCE:{seq}\n#EXT-X-KEY:METHOD=AES-128,URI=\"k.bin\"\n#EXT-X-MAP:URI=\"init.m4s\"\n");
            for n in from..from + 3 {
                t.push_str(&format!("#EXTINF:2.5,\np{n}.m4s\n"));
            }
            t
        };
        let mut rep = Rep { playlist: "https://h.example/v/1.m3u8".into(), ..Rep::default() };
        assert!(media(&list(100, 100), &mut rep, 1000.0));
        assert_eq!(rep.listed.len(), 3);
        assert_eq!((rep.listed[0].number, rep.listed[2].start + rep.listed[2].len), (100, 1000.0), "first reading: the newest piece ends now");
        assert_eq!(rep.listed[1].sealed, Some(Sealed { key: "https://h.example/v/k.bin".into(), iv: (101u128).to_be_bytes() }));
        assert_eq!((rep.init.as_str(), rep.init_sealed.as_ref().map(|s| s.iv)), ("https://h.example/v/init.m4s", Some((100u128).to_be_bytes())));
        assert!(!rep.closed);
        let start_101 = rep.listed[1].start;
        // Read again later: the pieces it had keep their times, whatever this device's clock says.
        assert!(media(&list(101, 101), &mut rep, 5000.0));
        assert_eq!((rep.listed[0].number, rep.listed[0].start), (101, start_101));
        // After a gap with nothing in common, the count goes on.
        assert!(media(&list(110, 110), &mut rep, 9000.0));
        assert_eq!(rep.listed[0].start, start_101 + 2.5 * 3.0 + 6.0 * 3.0);
    }

    #[test]
    fn plain_and_unusual_playlists_go_to_the_relay() {
        let mut rep = Rep { playlist: "https://h/x.m3u8".into(), ..Rep::default() };
        assert!(!media("#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXTINF:6,\ns1.ts\n", &mut rep, 0.0), "TS pieces");
        assert!(!media("#EXTM3U\n#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"k\"\n#EXT-X-MAP:URI=\"i.mp4\"\n#EXTINF:6,\ns1.m4s\n", &mut rep, 0.0));
        assert!(!media("#EXTM3U\n#EXT-X-MAP:URI=\"f.mp4\",BYTERANGE=\"700@0\"\n#EXTINF:6,\n#EXT-X-BYTERANGE:900@700\nf.mp4\n", &mut rep, 0.0));
        // A film: complete, timed from its start.
        assert!(media("#EXTM3U\n#EXT-X-MAP:URI=\"i.mp4\"\n#EXTINF:6,\ns1.m4s\n#EXTINF:4,\ns2.m4s\n#EXT-X-ENDLIST\n", &mut rep, 777.0));
        assert!(rep.closed && rep.listed[1].start == 6.0 && rep.listed[1].sealed.is_none());
        hand_to_relay("https://h/x.m3u8");
        assert!(for_relay("https://h/x.m3u8") && !for_relay("https://h/y.m3u8"));
    }
}

//! Reading a DASH manifest: which picture and sound streams there are, and the
//! addresses of their pieces, for a film and for a live stream that keeps growing.

/// An XML element: its name without a prefix, its attributes, what is inside it.
#[derive(Default, Debug)]
pub struct Node {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Node>,
    pub text: String,
}

fn unescape(s: &str) -> String {
    s.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'")
}

impl Node {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == name || k.rsplit(':').next() == Some(name)).map(|(_, v)| v.as_str())
    }

    pub fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.name == name)
    }

    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> {
        self.children.iter().filter(move |c| c.name == name)
    }
}

/// Parses XML as far as a manifest needs it: elements, attributes, text. Comments and declarations are skipped.
pub fn xml(text: &str) -> Option<Node> {
    let mut stack: Vec<Node> = vec![Node::default()];
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        if let Some(top) = stack.last_mut() {
            top.text.push_str(rest[..open].trim());
        }
        rest = &rest[open..];
        if rest.starts_with("<!--") {
            rest = &rest[rest.find("-->")? + 3..];
            continue;
        }
        if rest.starts_with("<?") || rest.starts_with("<!") {
            rest = &rest[rest.find('>')? + 1..];
            continue;
        }
        let close = rest.find('>')?;
        let tag = &rest[1..close];
        rest = &rest[close + 1..];
        if let Some(_name) = tag.strip_prefix('/') {
            let done = stack.pop()?;
            stack.last_mut()?.children.push(done);
            continue;
        }
        let (tag, empty) = match tag.strip_suffix('/') {
            Some(t) => (t, true),
            None => (tag, false),
        };
        let (name, mut attrs_text) = tag.split_once(char::is_whitespace).unwrap_or((tag, ""));
        let mut node = Node { name: name.rsplit(':').next().unwrap_or(name).to_string(), ..Node::default() };
        while let Some(eq) = attrs_text.find('=') {
            let key = attrs_text[..eq].trim().to_string();
            let after = attrs_text[eq + 1..].trim_start();
            let quote = after.chars().next()?;
            let end = after[1..].find(quote)? + 1;
            node.attrs.push((key, unescape(&after[1..end])));
            attrs_text = &after[end + 1..];
        }
        if empty {
            stack.last_mut()?.children.push(node);
        } else {
            stack.push(node);
        }
    }
    stack.into_iter().next()?.children.into_iter().next()
}

/// "PT1H2M3.5S" in seconds.
pub fn duration(text: &str) -> Option<f64> {
    let t = text.trim().strip_prefix('P')?;
    let (days, time) = t.split_once('T').unwrap_or((t, ""));
    let mut total = 0.0;
    for (part, units) in [(days, [('Y', 31_536_000.0), ('M', 2_592_000.0), ('D', 86_400.0)]), (time, [('H', 3600.0), ('M', 60.0), ('S', 1.0)])] {
        let mut num = String::new();
        for c in part.chars() {
            if c.is_ascii_digit() || c == '.' {
                num.push(c);
            } else {
                total += num.parse::<f64>().ok()? * units.iter().find(|(u, _)| *u == c)?.1;
                num.clear();
            }
        }
    }
    Some(total)
}

/// "2026-11-25T10:00:00.5Z" as seconds since 1970.
pub fn moment(text: &str) -> Option<f64> {
    let t = text.trim().trim_end_matches('Z');
    let (date, time) = t.split_once('T')?;
    let mut d = date.split('-').map(|p| p.parse::<i64>().ok());
    let (y, m, day) = (d.next()??, d.next()??, d.next()??);
    let mut c = time.split(':');
    let (h, min, s) = (c.next()?.parse::<f64>().ok()?, c.next()?.parse::<f64>().ok()?, c.next().and_then(|s| s.split(['+', '-']).next()).and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0));
    // Days since 1970 from a calendar date (the well-known civil-date arithmetic).
    let (y, m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * m + 2) / 5 + day - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    Some(days as f64 * 86_400.0 + h * 3600.0 + min * 60.0 + s)
}

/// An address inside a manifest, made whole against the address it is relative to.
pub fn join(base: &str, rel: &str) -> String {
    if rel.contains("://") {
        return rel.to_string();
    }
    let (scheme_host, path) = match base.find("://").map(|i| i + 3).and_then(|i| base[i..].find('/').map(|j| i + j)) {
        Some(at) => (&base[..at], &base[at..]),
        None => (base, "/"),
    };
    if let Some(abs) = rel.strip_prefix('/') {
        return format!("{scheme_host}/{abs}");
    }
    let path = path.split(['?', '#']).next().unwrap_or("/");
    let dir = &path[..path.rfind('/').map_or(0, |i| i + 1)];
    format!("{scheme_host}{dir}{rel}")
}

/// "$RepresentationID$-$Number%05d$.m4s" with the piece's own values put in.
pub fn fill(template: &str, id: &str, number: u64, time: u64, bandwidth: u64) -> String {
    let mut out = String::new();
    let mut parts = template.split('$');
    out.push_str(parts.next().unwrap_or(""));
    while let Some(name) = parts.next() {
        let (key, width) = match name.split_once("%0") {
            Some((k, w)) => (k, w.trim_end_matches('d').parse::<usize>().unwrap_or(1)),
            None => (name, 1),
        };
        match key {
            "" => out.push('$'),
            "RepresentationID" => out.push_str(id),
            "Number" => out.push_str(&format!("{number:0width$}")),
            "Time" => out.push_str(&format!("{time:0width$}")),
            "Bandwidth" => out.push_str(&format!("{bandwidth:0width$}")),
            other => out.push_str(other),
        }
        out.push_str(parts.next().unwrap_or(""));
    }
    out
}

#[derive(Clone, Debug, Default)]
pub struct Rep {
    pub id: String,
    pub bandwidth: u64,
    pub codecs: String,
    pub height: u32,
    pub width: u32,
    pub lang: String,
    /// The address its pieces' addresses are relative to.
    pub base: String,
    pub init: String,
    pub media: String,
    pub timescale: u64,
    pub start_number: u64,
    /// Every piece's length in the timescale, when all are alike (0 when the timeline lists them).
    pub seg_duration: u64,
    pub offset: u64,
    /// The listed pieces: (start, length) in the timescale.
    pub timeline: Vec<(u64, u64)>,
    /// A stream kept as one file: the byte stretches of its first part and of its index.
    pub init_range: Option<(u64, u64)>,
    pub index_range: Option<(u64, u64)>,
    /// That file's pieces, once its index has been read: (first byte, last byte, start, length in seconds).
    pub ranges: Vec<(u64, u64, f64, f64)>,
    /// An HLS stream (`dash/hls.rs`): its playlist's address, the pieces it listed at its last reading, how
    /// its init piece is sealed, and whether the playlist said it is complete.
    pub playlist: String,
    pub listed: Vec<Seg>,
    pub init_sealed: Option<Sealed>,
    pub closed: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Mpd {
    pub live: bool,
    /// When the stream's clock started (seconds since 1970) and when this period starts on that clock.
    pub available_from: f64,
    pub period_start: f64,
    /// How often a live manifest should be read again.
    pub refresh: f64,
    pub total: Option<f64>,
    pub video: Vec<Rep>,
    pub audio: Vec<Rep>,
}

/// A piece to fetch.
#[derive(Clone, Debug, PartialEq)]
pub struct Seg {
    /// Its place in the stream's own count.
    pub number: u64,
    pub url: String,
    /// When it starts and how long it lasts, in seconds of the stream.
    pub start: f64,
    pub len: f64,
    /// The stretch of the address that is this piece, when the stream is one file.
    pub range: Option<(u64, u64)>,
    /// How it is decrypted, when an HLS playlist sealed it with AES-128.
    pub sealed: Option<Sealed>,
}

pub use crate::ahead::relay::Sealed;

pub fn parse(text: &str, url: &str) -> Option<Mpd> {
    let root = xml(text)?;
    if root.name != "MPD" {
        return None;
    }
    let base_of = |node: &Node, base: &str| node.child("BaseURL").map_or(base.to_string(), |b| join(base, b.text.trim()));
    let top = base_of(&root, url);
    let live = root.attr("type") == Some("dynamic");
    // A live stream is followed in its newest period; a film is played from its first.
    let period = if live { root.all("Period").last()? } else { root.all("Period").next()? };
    let period_base = base_of(period, &top);
    let mut mpd = Mpd {
        live,
        available_from: root.attr("availabilityStartTime").and_then(moment).unwrap_or(0.0),
        period_start: period.attr("start").and_then(duration).unwrap_or(0.0),
        refresh: root.attr("minimumUpdatePeriod").and_then(duration).unwrap_or(2.0).clamp(1.0, 30.0),
        total: period.attr("duration").or(root.attr("mediaPresentationDuration")).and_then(duration),
        ..Mpd::default()
    };
    for set in period.all("AdaptationSet") {
        let set_base = base_of(set, &period_base);
        for rep in set.all("Representation") {
            let get = |name: &str| rep.attr(name).or(set.attr(name)).unwrap_or("");
            let kind = format!("{} {}", get("mimeType"), get("contentType"));
            // Only MP4 streams are read here (a manifest often offers the same thing as WebM beside them).
            if kind.contains("webm") {
                continue;
            }
            let span = |text: Option<&str>| text.and_then(|t| t.split_once('-')).and_then(|(a, b)| Some((a.trim().parse::<u64>().ok()?, b.trim().parse::<u64>().ok()?)));
            let Some(tpl) = rep.child("SegmentTemplate").or(set.child("SegmentTemplate")).or(period.child("SegmentTemplate")) else {
                // One file for the whole stream, with an index inside it that says where its pieces are.
                let Some(file) = rep.child("SegmentBase").or(set.child("SegmentBase")) else { continue };
                let Some(index) = span(file.attr("indexRange")) else { continue };
                let r = Rep { id: get("id").to_string(), bandwidth: get("bandwidth").parse().unwrap_or(0), codecs: get("codecs").to_string(), height: get("height").parse().unwrap_or(0), width: get("width").parse().unwrap_or(0), lang: get("lang").to_string(), base: base_of(rep, &set_base), timescale: 1, init_range: Some(span(file.child("Initialization").and_then(|i| i.attr("range"))).unwrap_or((0, index.0.saturating_sub(1)))), index_range: Some(index), ..Rep::default() };
                if kind.contains("video") {
                    mpd.video.push(r);
                } else if kind.contains("audio") {
                    mpd.audio.push(r);
                }
                continue;
            };
            let num = |name: &str, fallback: u64| tpl.attr(name).and_then(|v| v.parse::<u64>().ok()).unwrap_or(fallback);
            let mut r = Rep {
                id: get("id").to_string(),
                bandwidth: get("bandwidth").parse().unwrap_or(0),
                codecs: get("codecs").to_string(),
                height: get("height").parse().unwrap_or(0),
                width: get("width").parse().unwrap_or(0),
                lang: get("lang").to_string(),
                base: base_of(rep, &set_base),
                init: tpl.attr("initialization").unwrap_or("").to_string(),
                media: tpl.attr("media").unwrap_or("").to_string(),
                timescale: num("timescale", 1).max(1),
                start_number: num("startNumber", 1),
                seg_duration: num("duration", 0),
                offset: num("presentationTimeOffset", 0),
                ..Rep::default()
            };
            if let Some(line) = tpl.child("SegmentTimeline") {
                let mut at = 0u64;
                for s in line.all("S") {
                    let d = s.attr("d").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
                    at = s.attr("t").and_then(|v| v.parse::<u64>().ok()).unwrap_or(at);
                    // A repeat count of -1 ("until the next one") is taken as none: the next reading brings the rest.
                    for _ in 0..=s.attr("r").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0).max(0) {
                        r.timeline.push((at, d));
                        at += d;
                    }
                }
            }
            if r.media.is_empty() || (r.seg_duration == 0 && r.timeline.is_empty()) {
                continue;
            }
            if kind.contains("video") {
                mpd.video.push(r);
            } else if kind.contains("audio") {
                mpd.audio.push(r);
            }
        }
    }
    (!mpd.video.is_empty() || !mpd.audio.is_empty()).then_some(mpd)
}

impl Mpd {
    /// The pieces of `rep` that exist at `now` (seconds since 1970), oldest first.
    pub fn pieces(&self, rep: &Rep, now: f64) -> Vec<Seg> {
        if !rep.playlist.is_empty() {
            return rep.listed.clone();
        }
        if rep.index_range.is_some() {
            return rep.ranges.iter().enumerate().map(|(i, (from, to, start, len))| Seg { number: i as u64, url: rep.base.clone(), start: *start, len: *len, range: Some((*from, *to)), sealed: None }).collect();
        }
        let scale = rep.timescale as f64;
        let url = |number: u64, time: u64| join(&rep.base, &fill(&rep.media, &rep.id, number, time, rep.bandwidth));
        if !rep.timeline.is_empty() {
            return rep.timeline.iter().enumerate().map(|(i, (t, d))| Seg { number: rep.start_number + i as u64, url: url(rep.start_number + i as u64, *t), start: (*t as f64 - rep.offset as f64) / scale, len: *d as f64 / scale, range: None, sealed: None }).collect();
        }
        let len = rep.seg_duration as f64 / scale;
        let count = if self.live {
            // Pieces that have wholly come to be since the stream's clock started; the last five minutes of them.
            ((now - self.available_from - self.period_start) / len).floor().max(0.0) as u64
        } else {
            (self.total.unwrap_or(0.0) / len).ceil() as u64
        };
        let first = if self.live { count.saturating_sub((300.0 / len) as u64) } else { 0 };
        (first..count).map(|i| Seg { number: rep.start_number + i, url: url(rep.start_number + i, i * rep.seg_duration), start: i as f64 * len, len, range: None, sealed: None }).collect()
    }
}

/// The address a manifest names for asking its keys (`<…:Laurl>address</…:Laurl>`), when it names one.
pub fn laurl(xml: &str) -> Option<String> {
    let low = xml.to_ascii_lowercase();
    let mut from = 0;
    while let Some(at) = low[from..].find("laurl").map(|i| i + from) {
        from = at + 5;
        // An opening tag: "<laurl" or "<prefix:laurl", then its attributes up to ">".
        let open = low[..at].rfind('<')?;
        if low[open + 1..at].contains(['/', '>', ' ']) {
            continue;
        }
        let begins = low[at..].find('>')? + at + 1;
        let ends = low[begins..].find('<')? + begins;
        let address = xml[begins..ends].trim().replace("&amp;", "&");
        if address.starts_with("http") {
            return Some(address);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_place_to_ask_for_keys_is_read_from_the_manifest() {
        let xml = r#"<ContentProtection schemeIdUri="urn:uuid:e2719d58-a985-b3c9-781a-b030af78d30e"><dashif:Laurl Lic_type="EME-1.0">https://keys.example/ask?a=1&amp;b=2</dashif:Laurl></ContentProtection>"#;
        assert_eq!(laurl(xml).as_deref(), Some("https://keys.example/ask?a=1&b=2"));
        assert_eq!(laurl("<MPD><Period/></MPD>"), None);
        assert_eq!(laurl("<clearkey:Laurl>  http://k/x </clearkey:Laurl>").as_deref(), Some("http://k/x"));
    }

    const FILM: &str = r#"<?xml version="1.0"?>
<!-- a film -->
<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" xmlns:cenc="urn:mpeg:cenc:2013" type="static" mediaPresentationDuration="PT1M4S">
 <BaseURL>media/</BaseURL>
 <Period>
  <AdaptationSet mimeType="video/mp4" codecs="avc1.64001f">
   <ContentProtection schemeIdUri="urn:mpeg:dash:mp4protection:2011" value="cenc" cenc:default_KID="9eb4050d-e44b-4802-932e-27d75083e266"/>
   <SegmentTemplate timescale="1000" duration="4000" startNumber="1" initialization="$RepresentationID$/init.mp4" media="$RepresentationID$/$Number%04d$.m4s?a=1&amp;b=2"/>
   <Representation id="v720" bandwidth="2000000" width="1280" height="720"/>
   <Representation id="v1080" bandwidth="5000000" width="1920" height="1080"/>
  </AdaptationSet>
  <AdaptationSet contentType="audio" lang="en">
   <Representation id="a1" bandwidth="128000" codecs="mp4a.40.2" mimeType="audio/mp4">
    <SegmentTemplate timescale="48000" initialization="a-init.mp4" media="a-$Time$.m4s">
     <SegmentTimeline><S t="0" d="96000" r="2"/><S d="48000"/></SegmentTimeline>
    </SegmentTemplate>
   </Representation>
  </AdaptationSet>
 </Period>
</MPD>"#;

    #[test]
    fn a_films_manifest_lists_its_streams_and_pieces() {
        let mpd = parse(FILM, "https://host.example/path/film.mpd?x=1").unwrap();
        assert!(!mpd.live);
        assert_eq!(mpd.total, Some(64.0));
        assert_eq!(mpd.video.iter().map(|r| (r.id.as_str(), r.height)).collect::<Vec<_>>(), [("v720", 720), ("v1080", 1080)]);
        let v = &mpd.video[1];
        assert_eq!(join(&v.base, &fill(&v.init, &v.id, 0, 0, v.bandwidth)), "https://host.example/path/media/v1080/init.mp4");
        let segs = mpd.pieces(v, 0.0);
        assert_eq!(segs.len(), 16);
        assert_eq!(segs[2], Seg { number: 3, url: "https://host.example/path/media/v1080/0003.m4s?a=1&b=2".into(), start: 8.0, len: 4.0, range: None, sealed: None });
        // The sound's pieces are listed one by one, addressed by their start.
        let a = mpd.pieces(&mpd.audio[0], 0.0);
        assert_eq!(a.iter().map(|s| (s.start, s.len)).collect::<Vec<_>>(), [(0.0, 2.0), (2.0, 2.0), (4.0, 2.0), (6.0, 1.0)]);
        assert_eq!(a[3].url, "https://host.example/path/media/a-288000.m4s");
        assert_eq!(mpd.audio[0].lang, "en");
    }

    #[test]
    fn a_live_manifest_knows_which_pieces_exist_now() {
        let live = r#"<MPD type="dynamic" availabilityStartTime="1970-01-01T00:01:40Z" minimumUpdatePeriod="PT2S"><Period start="PT0S">
          <AdaptationSet mimeType="video/mp4"><SegmentTemplate timescale="1" duration="2" startNumber="50" media="v-$Number$.m4s" initialization="v-i.mp4"/>
          <Representation id="v" bandwidth="1"/></AdaptationSet></Period></MPD>"#;
        let mpd = parse(live, "http://h/live/m.mpd").unwrap();
        assert!(mpd.live);
        assert_eq!((mpd.available_from, mpd.refresh), (100.0, 2.0));
        // 21 seconds after the clock started: ten whole pieces exist.
        let segs = mpd.pieces(&mpd.video[0], 121.0);
        assert_eq!((segs.len(), segs[0].number, segs[9].number), (10, 50, 59));
        assert_eq!(segs[9].url, "http://h/live/v-59.m4s");
        assert_eq!(segs[9].start, 18.0);
    }

    #[test]
    fn a_stream_kept_as_one_file_is_addressed_by_stretches() {
        let text = r#"<MPD type="static" mediaPresentationDuration="PT60S"><Period><AdaptationSet contentType="video">
          <Representation id="7" bandwidth="900" codecs="avc1.4d401f" mimeType="video/mp4" height="480"><BaseURL>v-480.mp4</BaseURL>
          <SegmentBase indexRange="1084-1295" timescale="12800"><Initialization range="0-1083"/></SegmentBase></Representation></AdaptationSet></Period></MPD>"#;
        let mut mpd = parse(text, "https://h/x/dash.mpd").unwrap();
        let v = &mut mpd.video[0];
        assert_eq!((v.base.as_str(), v.init_range, v.index_range), ("https://h/x/v-480.mp4", Some((0, 1083)), Some((1084, 1295))));
        v.ranges = vec![(1296, 5000, 0.0, 4.0), (5001, 9000, 4.0, 4.0)];
        let segs = mpd.pieces(&mpd.video[0], 0.0);
        assert_eq!(segs[1], Seg { number: 1, url: "https://h/x/v-480.mp4".into(), start: 4.0, len: 4.0, range: Some((5001, 9000)), sealed: None });
    }

    #[test]
    fn times_addresses_and_templates() {
        assert_eq!(duration("PT1H2M3.5S"), Some(3723.5));
        assert_eq!(duration("P1DT1S"), Some(86_401.0));
        assert_eq!(moment("1970-01-02T00:00:01Z"), Some(86_401.0));
        assert_eq!(moment("2026-11-25T10:00:00.5Z"), Some(1_795_600_800.5));
        assert_eq!(join("http://h/a/b.mpd", "c/d.m4s"), "http://h/a/c/d.m4s");
        assert_eq!(join("http://h/a/b.mpd", "/root.m4s"), "http://h/root.m4s");
        assert_eq!(join("http://h/a/b.mpd", "https://other/x"), "https://other/x");
        assert_eq!(fill("$RepresentationID$_$Number%05d$_$Time$_$Bandwidth$_$$", "v1", 7, 900, 5), "v1_00007_900_5_$");
    }
}

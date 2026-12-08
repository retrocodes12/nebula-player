//! The streams page's Filters (nebula-player#23, the web player's `sfFacets`): every row is read once for what its
//! name, release lines and file say, and each category offers only the values this title's rows have, with how many
//! rows have each. What is switched off is the `streamFilt` setting, the same one the web player keeps, so it holds on
//! every title and follows the profile; a value no row has never hides anything. The row played last is never hidden.
use serde_json::{json, Map, Value};

/// (key, heading, the values in the order they are offered; empty = as the rows bring them, most common first).
pub const CATS: [(&str, &str, &[&str]); 12] = [
    ("res", "Quality", &["4K", "1080p", "720p", "SD", "Unknown"]),
    ("type", "Stream type", &["Instant (debrid)", "Debrid, not ready", "Torrent (P2P)", "Direct link", "Other"]),
    ("size", "File size", &["Under 2 GB", "2\u{2013}5 GB", "5\u{2013}10 GB", "10\u{2013}20 GB", "20\u{2013}50 GB", "50 GB +", "Unknown"]),
    ("vcodec", "Video codec", &["HEVC (H.265)", "AVC (H.264)", "AV1", "VP9", "Unknown"]),
    ("hdr", "HDR", &["Dolby Vision", "HDR10+", "HDR10", "HDR", "SDR or unmarked"]),
    ("audio", "Audio", &["Atmos", "TrueHD", "DTS-HD / DTS:X", "DTS", "DD+ (E-AC-3)", "DD (AC-3)", "AAC", "FLAC", "Opus", "Unknown"]),
    ("ch", "Channels", &["7.1", "5.1", "2.0", "Unknown"]),
    ("src", "Rip type", &["BDRemux", "Remux", "BluRay", "BDRip", "WEB-DL", "WEBRip", "WEB", "HDTV", "DVDRip", "CAM", "Unknown"]),
    ("lang", "Languages", &[]),
    ("subs", "Subtitles", &["Subtitles", "Hardcoded", "Not said"]),
    ("box", "Container", &["MKV", "MP4", "AVI", "TS", "WEBM", "HLS", "Unknown"]),
    ("group", "Release group", &[]),
];
pub const SEEDS: [i64; 4] = [0, 5, 20, 100];
const INSTANT: &str = "Instant (debrid)";
const LANGS: &[&str] = &["English", "French", "Italian", "Spanish", "German", "Hindi", "Tamil", "Telugu", "Malayalam", "Kannada", "Polish", "Portuguese", "Russian", "Japanese", "Korean", "Chinese", "Arabic", "Turkish", "Dutch", "Latino", "Multi"];

/// What one row is, category by category (in `CATS` order), and its seeds (-1: not said).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facets {
    pub vals: Vec<Vec<String>>,
    pub seeds: i64,
}

fn one(v: &str) -> Vec<String> {
    vec![v.to_string()]
}

/// A debrid service's tag in a row's name: "[TB⚡]" / "[RD+]" ready, "[TB⬇️]" / "[TB download]" / "[TB⏳]" not yet.
fn debrid(name: &str) -> Option<bool> {
    let mut rest = name;
    while let Some(at) = rest.find('[') {
        let tag = &rest[at + 1..];
        let letters = tag.chars().take_while(|c| c.is_ascii_alphabetic()).count();
        if (2..=3).contains(&letters) {
            let after = tag[letters..].trim_start_matches(' ');
            if after.starts_with('\u{26a1}') || after.starts_with('+') {
                return Some(true);
            }
            if after.starts_with('\u{2b07}') || after.starts_with('\u{23f3}') || after.to_lowercase().starts_with("download") {
                return Some(false);
            }
        }
        rest = &tag[letters.min(tag.len())..];
    }
    None
}

fn size_gb(size: &str) -> f64 {
    let mut parts = size.split_whitespace();
    let (Some(n), Some(u)) = (parts.next().and_then(|n| n.replace(',', ".").parse::<f64>().ok()), parts.next()) else { return -1.0 };
    match u.chars().next().map(|c| c.to_ascii_uppercase()) {
        Some('T') => n * 1024.0,
        Some('G') => n,
        Some('M') => n / 1024.0,
        _ => -1.0,
    }
}

/// Reads a row: its add-on's name for it, its release lines, its address and file name, and what `release::parse`
/// found (quality, size, seeds).
pub fn facets(name: &str, title: &str, url: &str, file: &str, res: &str, size: &str, seeds: &str) -> Facets {
    let all = format!("{name}\n{title}\n{file}");
    let lower = all.to_lowercase();
    let toks: Vec<&str> = lower.split(|c: char| !c.is_ascii_alphanumeric() && c != '+').filter(|t| !t.is_empty()).collect();
    let has = |w: &[&str]| toks.iter().any(|t| w.contains(t));
    let pair = |a: &str, b: &str| toks.windows(2).any(|p| p[0] == a && p[1] == b);
    let starts = |p: &str| toks.iter().any(|t| t.starts_with(p));
    // "DDP5.1", "AAC2.0", ".7.1-": a number ending a word, then ".1" / ".0"
    let chans = |d: char, after: &str| toks.windows(2).any(|p| p[1] == after && p[0].ends_with(d) && !p[0][..p[0].len() - 1].ends_with(|c: char| c.is_ascii_digit()));
    let mut vals: Vec<Vec<String>> = Vec::new();
    vals.push(one(match res {
        "4K" | "1080p" | "720p" | "SD" => res,
        _ => "Unknown",
    }));
    vals.push(one(match debrid(name) {
        Some(true) => INSTANT,
        Some(false) => "Debrid, not ready",
        None if url.starts_with("http://") || url.starts_with("https://") => "Direct link",
        None => "Other",
    }));
    let gb = size_gb(size);
    vals.push(one(if gb < 0.0 {
        "Unknown"
    } else if gb < 2.0 {
        "Under 2 GB"
    } else if gb < 5.0 {
        "2\u{2013}5 GB"
    } else if gb < 10.0 {
        "5\u{2013}10 GB"
    } else if gb < 20.0 {
        "10\u{2013}20 GB"
    } else if gb < 50.0 {
        "20\u{2013}50 GB"
    } else {
        "50 GB +"
    }));
    vals.push(one(if has(&["av1"]) {
        "AV1"
    } else if has(&["hevc", "x265", "h265"]) || pair("h", "265") {
        "HEVC (H.265)"
    } else if has(&["avc", "x264", "h264"]) || pair("h", "264") {
        "AVC (H.264)"
    } else if has(&["vp9"]) {
        "VP9"
    } else {
        "Unknown"
    }));
    let mut hdr = Vec::new();
    if has(&["dv", "dovi"]) || pair("dolby", "vision") {
        hdr.push("Dolby Vision".to_string());
    }
    if has(&["hdr10+", "hdr10plus"]) {
        hdr.push("HDR10+".into());
    } else if has(&["hdr10"]) {
        hdr.push("HDR10".into());
    } else if has(&["hdr", "hdr+"]) {
        hdr.push("HDR".into());
    }
    vals.push(if hdr.is_empty() { one("SDR or unmarked") } else { hdr });
    let mut au = Vec::new();
    if lower.contains("atmos") {
        au.push("Atmos");
    }
    if has(&["truehd"]) || pair("true", "hd") {
        au.push("TrueHD");
    }
    if pair("dts", "hd") || pair("dts", "ma") || pair("dts", "x") || has(&["dtshd", "dtsx"]) {
        au.push("DTS-HD / DTS:X");
    } else if has(&["dts"]) || toks.iter().any(|t| t.starts_with("dts") && t[3..].chars().all(|c| c.is_ascii_digit())) {
        au.push("DTS");
    }
    if starts("ddp") || has(&["dd+", "eac3"]) || pair("e", "ac3") {
        au.push("DD+ (E-AC-3)");
    } else if toks.iter().any(|t| *t == "dd" || *t == "ac3" || (t.starts_with("dd") && t[2..].chars().all(|c| c.is_ascii_digit()) && t.len() > 2)) || pair("dolby", "digital") {
        au.push("DD (AC-3)");
    }
    if toks.iter().any(|t| t.starts_with("aac") && t[3..].chars().all(|c| c.is_ascii_digit())) {
        au.push("AAC");
    }
    if has(&["flac"]) {
        au.push("FLAC");
    }
    if has(&["opus"]) {
        au.push("Opus");
    }
    vals.push(if au.is_empty() { one("Unknown") } else { au.into_iter().map(str::to_string).collect() });
    vals.push(one(if chans('7', "1") {
        "7.1"
    } else if chans('5', "1") {
        "5.1"
    } else if chans('2', "0") || has(&["stereo"]) {
        "2.0"
    } else {
        "Unknown"
    }));
    let remux = has(&["remux", "bdremux"]);
    let disc = has(&["bd", "bluray", "uhd", "bdremux"]) || pair("blu", "ray");
    vals.push(one(if remux && disc {
        "BDRemux"
    } else if remux {
        "Remux"
    } else if has(&["bluray"]) || pair("blu", "ray") {
        "BluRay"
    } else if has(&["bdrip", "brrip"]) {
        "BDRip"
    } else if has(&["webdl"]) || pair("web", "dl") {
        "WEB-DL"
    } else if has(&["webrip"]) || pair("web", "rip") {
        "WEBRip"
    } else if has(&["web"]) {
        "WEB"
    } else if has(&["hdtv"]) {
        "HDTV"
    } else if has(&["dvdrip"]) || pair("dvd", "rip") {
        "DVDRip"
    } else if has(&["hdcam", "camrip", "cam"]) {
        "CAM"
    } else {
        "Unknown"
    }));
    let mut langs: Vec<String> = LANGS.iter().filter(|l| toks.contains(&l.to_lowercase().as_str())).map(|l| l.to_string()).collect();
    if pair("dual", "audio") {
        langs.push("Dual Audio".into());
    }
    for (flag, l) in [("\u{1f1ec}\u{1f1e7}", "English"), ("\u{1f1fa}\u{1f1f8}", "English"), ("\u{1f1eb}\u{1f1f7}", "French"), ("\u{1f1ee}\u{1f1f9}", "Italian"), ("\u{1f1ea}\u{1f1f8}", "Spanish"), ("\u{1f1e9}\u{1f1ea}", "German"), ("\u{1f1ee}\u{1f1f3}", "Hindi"), ("\u{1f1ef}\u{1f1f5}", "Japanese"), ("\u{1f1f0}\u{1f1f7}", "Korean")] {
        if all.contains(flag) && !langs.iter().any(|x| x == l) {
            langs.push(l.into());
        }
    }
    vals.push(if langs.is_empty() { one("Unknown") } else { langs });
    vals.push(one(if has(&["hc", "hcsub", "hcsubs", "hardsub", "hardsubs", "hardcoded"]) || pair("hard", "coded") {
        "Hardcoded"
    } else if has(&["esub", "esubs", "sub", "subs", "subtitle", "subtitles", "multisub", "multisubs"]) {
        "Subtitles"
    } else {
        "Not said"
    }));
    let ext = |s: &str| {
        let s = s.split(['?', '#']).next().unwrap_or("").to_lowercase();
        ["mkv", "mp4", "avi", "ts", "m2ts", "webm"].into_iter().find(|e| s.ends_with(&format!(".{e}"))).map(|e| if e == "m2ts" { "TS".to_string() } else { e.to_uppercase() })
    };
    vals.push(one(&ext(file).or_else(|| ext(url)).unwrap_or_else(|| if url.split(['?', '#']).next().unwrap_or("").to_lowercase().ends_with(".m3u8") { "HLS".into() } else { "Unknown".into() })));
    // the release group: the file's last "-GROUP" before its extension
    let stem = file.trim().rsplit_once('.').filter(|(_, e)| e.len() <= 4).map_or(file.trim(), |(s, _)| s);
    let group = stem.rsplit_once('-').map(|(_, g)| g).filter(|g| (2..=20).contains(&g.len()) && g.chars().all(|c| c.is_ascii_alphanumeric()) && !["dl", "rip", "hd", "sd"].contains(&g.to_lowercase().as_str()));
    vals.push(one(&group.map(str::to_string).unwrap_or_else(|| if has(&["yts"]) { "YTS".into() } else { "Unknown".into() })));
    Facets { vals, seeds: seeds.trim().parse().unwrap_or(-1) }
}

/// What is switched off: per category the values left out, and the floor on seeds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub off: Vec<Vec<String>>,
    pub seeds: i64,
}

impl State {
    pub fn from(v: &Value) -> State {
        let off = CATS.iter().map(|(k, _, _)| v["off"][*k].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_string)).collect()).collect();
        State { off, seeds: v["seeds"].as_i64().unwrap_or(0) }
    }

    /// The setting's value: Null when nothing is switched off (the key is then dropped, as the web player does).
    pub fn to_value(&self) -> Value {
        let mut off = Map::new();
        for (i, (k, _, _)) in CATS.iter().enumerate() {
            if let Some(v) = self.off.get(i).filter(|v| !v.is_empty()) {
                off.insert(k.to_string(), json!(v));
            }
        }
        if off.is_empty() && self.seeds == 0 {
            Value::Null
        } else {
            json!({ "off": off, "seeds": self.seeds })
        }
    }

    pub fn any(&self) -> bool {
        self.seeds != 0 || self.off.iter().any(|v| !v.is_empty())
    }

    pub fn passes(&self, fx: &Facets) -> bool {
        for (i, off) in self.off.iter().enumerate() {
            if off.is_empty() {
                continue;
            }
            if let Some(vs) = fx.vals.get(i) {
                if !vs.iter().any(|v| !off.contains(v)) {
                    return false;
                }
            }
        }
        // seeds say something only for a file that has to be fetched: an instant debrid row's "0" is no measure
        let instant = fx.vals.get(1).is_some_and(|v| v.first().map(String::as_str) == Some(INSTANT));
        !(self.seeds > 0 && fx.seeds >= 0 && !instant && fx.seeds < self.seeds)
    }

    pub fn toggle(&mut self, cat: usize, v: &str) {
        self.off.resize(CATS.len(), Vec::new());
        let o = &mut self.off[cat];
        match o.iter().position(|x| x == v) {
            Some(at) => {
                o.remove(at);
            }
            None => o.push(v.to_string()),
        }
    }
}

/// One line of the panel: a category with its values and counts, the seeds floor, or Show all.
#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    Cat { cat: usize, vals: Vec<(String, usize)> },
    Seeds,
    Reset,
}

/// The panel's lines for these rows: a category shows when its rows differ in it, or a value of it is switched off.
pub fn lines(rows: &[&Facets], st: &State) -> Vec<Line> {
    let mut out = Vec::new();
    for (ci, (_, _, order)) in CATS.iter().enumerate() {
        let mut counts: Vec<(String, usize)> = Vec::new();
        for fx in rows {
            for v in fx.vals.get(ci).into_iter().flatten() {
                match counts.iter_mut().find(|c| &c.0 == v) {
                    Some(c) => c.1 += 1,
                    None => counts.push((v.clone(), 1)),
                }
            }
        }
        if order.is_empty() {
            counts.sort_by(|a, b| (a.0 == "Unknown").cmp(&(b.0 == "Unknown")).then(b.1.cmp(&a.1)).then(a.0.cmp(&b.0)));
            counts.truncate(24);
        } else {
            counts.sort_by_key(|c| order.iter().position(|o| *o == c.0).unwrap_or(order.len()));
        }
        let off = st.off.get(ci).cloned().unwrap_or_default();
        if counts.len() >= 2 || counts.iter().any(|c| off.contains(&c.0)) {
            out.push(Line::Cat { cat: ci, vals: counts });
        }
    }
    if rows.iter().any(|fx| fx.seeds >= 0 && fx.vals.get(1).and_then(|v| v.first()).map(String::as_str) != Some(INSTANT)) {
        out.push(Line::Seeds);
    }
    out.push(Line::Reset);
    out
}

impl Line {
    /// The chips of the line: All and None, then the values; the seed floors; Show all.
    pub fn labels(&self, st: &State) -> Vec<(String, bool)> {
        match self {
            Line::Cat { cat, vals } => {
                let off = st.off.get(*cat).cloned().unwrap_or_default();
                let mut v = vec![("All".to_string(), false), ("None".to_string(), false)];
                v.extend(vals.iter().map(|(name, n)| (format!("{name}  {n}"), !off.contains(name))));
                v
            }
            Line::Seeds => SEEDS.iter().map(|n| (if *n == 0 { "Any".to_string() } else { format!("{n}+") }, st.seeds == *n)).collect(),
            Line::Reset => vec![("Show all".to_string(), false)],
        }
    }

    pub fn heading(&self) -> &'static str {
        match self {
            Line::Cat { cat, .. } => CATS[*cat].1,
            Line::Seeds => "Seeders at least",
            Line::Reset => "",
        }
    }

    /// OK on chip `col`: the new state.
    pub fn press(&self, col: usize, st: &State) -> State {
        let mut s = st.clone();
        s.off.resize(CATS.len(), Vec::new());
        match self {
            Line::Cat { cat, vals } => match col {
                0 => s.off[*cat].clear(),
                1 => s.off[*cat] = vals.iter().map(|v| v.0.clone()).collect(),
                c => {
                    if let Some((v, _)) = vals.get(c - 2) {
                        s.toggle(*cat, v);
                    }
                }
            },
            Line::Seeds => s.seeds = SEEDS.get(col).copied().unwrap_or(0),
            Line::Reset => s = State { off: vec![Vec::new(); CATS.len()], seeds: 0 },
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fx(name: &str, title: &str) -> Facets {
        let rel = crate::release::parse(name, title);
        facets(name, title, "https://x.test/v.mkv", &rel.file, rel.res, &rel.size, &rel.seeds)
    }

    #[test]
    fn a_release_reads_as_its_parts() {
        let f = fx("[TB\u{26a1}] Comet 2160p", "The.Movie.2024.2160p.UHD.BluRay.REMUX.DV.HDR10.HEVC.TrueHD.Atmos.7.1-FraMeSToR.mkv\n58.2 GB");
        let at = |k: &str| f.vals[CATS.iter().position(|c| c.0 == k).unwrap()].clone();
        assert_eq!(at("res"), vec!["4K"]);
        assert_eq!(at("type"), vec!["Instant (debrid)"]);
        assert_eq!(at("vcodec"), vec!["HEVC (H.265)"]);
        assert_eq!(at("hdr"), vec!["Dolby Vision", "HDR10"]);
        assert_eq!(at("audio"), vec!["Atmos", "TrueHD"]);
        assert_eq!(at("ch"), vec!["7.1"]);
        assert_eq!(at("src"), vec!["BDRemux"]);
        assert_eq!(at("box"), vec!["MKV"]);
        assert_eq!(at("group"), vec!["FraMeSToR"]);
        let g = fx("Torrentio 1080p", "The.Movie.2024.1080p.WEB-DL.DDP5.1.H.264-NTb.mkv\n\u{1f464} 42 \u{1f4be} 6.3 GB");
        let at = |k: &str| g.vals[CATS.iter().position(|c| c.0 == k).unwrap()].clone();
        assert_eq!((at("src"), at("audio"), at("ch"), at("vcodec")), (vec!["WEB-DL".to_string()], vec!["DD+ (E-AC-3)".to_string()], vec!["5.1".to_string()], vec!["AVC (H.264)".to_string()]));
        assert_eq!(at("size"), vec!["5\u{2013}10 GB"]);
    }

    #[test]
    fn switched_off_values_hide_rows_and_travel_as_the_web_setting() {
        let cam = fx("T 720p", "Movie.720p.HDCAM.x264.AAC-GalaxyRG.mkv");
        let web = fx("T 1080p", "Movie.1080p.WEBRip.x265.AAC2.0-YTS.mp4");
        let v = json!({"off": {"src": ["CAM"]}, "seeds": 0});
        let st = State::from(&v);
        assert!(!st.passes(&cam) && st.passes(&web));
        assert_eq!(st.to_value(), v);
        assert_eq!(State::from(&Value::Null).to_value(), Value::Null);
        // a category whose rows agree is not offered, unless a value of it is off
        let ls = lines(&[&cam, &web], &State::default());
        assert!(ls.iter().any(|l| matches!(l, Line::Cat { cat, .. } if CATS[*cat].0 == "src")));
        assert!(!lines(&[&web], &State::default()).iter().any(|l| matches!(l, Line::Cat { .. })));
        assert!(lines(&[&cam], &st).iter().any(|l| matches!(l, Line::Cat { cat, .. } if CATS[*cat].0 == "src")));
        // None then All on a line
        let src = ls.iter().find(|l| matches!(l, Line::Cat { cat, .. } if CATS[*cat].0 == "src")).unwrap();
        let none = src.press(1, &State::default());
        assert!(!none.passes(&cam) && !none.passes(&web));
        assert!(src.press(0, &none).passes(&cam));
    }
}

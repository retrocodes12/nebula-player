//! Subtitles from add-ons: asking for the files, reading them (SubRip, WebVTT,
//! SubStation), naming their languages the way the settings do, and finding
//! the lines that belong on screen at a given moment.
use crate::addon::{self, Addon};
use crate::prefs::LANGS;
use crate::render::Color;
use serde_json::Value;
use std::sync::mpsc::Sender;
use std::sync::Arc;

/// At most this many files are kept per language.
const PER_LANG: usize = 40;

#[derive(Clone, Default, Debug)]
pub struct Track {
    /// The language's name ("English"), by which files are grouped.
    pub lang: String,
    /// What the row says: the add-on's own name for the file, else "English 2".
    pub label: String,
    pub url: String,
    pub addon: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    pub start: i64,
    pub end: i64,
    pub lines: Vec<String>,
}

/// Three-letter and odd codes add-ons send, as the settings' two-letter ones.
const ISO3: [(&str, &str); 77] = [
    ("eng", "en"), ("spa", "es"), ("spn", "es"), ("spl", "es"), ("ea", "es"), ("fre", "fr"), ("fra", "fr"), ("ger", "de"), ("deu", "de"), ("ita", "it"), ("por", "pt"), ("pob", "pt"), ("pb", "pt"),
    ("dut", "nl"), ("nld", "nl"), ("swe", "sv"), ("dan", "da"), ("nor", "no"), ("nob", "no"), ("nno", "no"), ("nb", "no"), ("nn", "no"), ("fin", "fi"), ("ice", "is"), ("isl", "is"), ("pol", "pl"),
    ("cze", "cs"), ("ces", "cs"), ("slo", "sk"), ("slk", "sk"), ("hun", "hu"), ("rum", "ro"), ("ron", "ro"), ("bul", "bg"), ("gre", "el"), ("ell", "el"), ("hrv", "hr"), ("scr", "hr"), ("srp", "sr"),
    ("scc", "sr"), ("slv", "sl"), ("est", "et"), ("lav", "lv"), ("lit", "lt"), ("rus", "ru"), ("ukr", "uk"), ("tur", "tr"), ("ara", "ar"), ("heb", "he"), ("iw", "he"), ("per", "fa"), ("fas", "fa"),
    ("hin", "hi"), ("tam", "ta"), ("tel", "te"), ("mal", "ml"), ("kan", "kn"), ("ben", "bn"), ("mar", "mr"), ("guj", "gu"), ("pan", "pa"), ("urd", "ur"), ("chi", "zh"), ("zho", "zh"), ("zht", "zh"),
    ("zhs", "zh"), ("zhe", "zh"), ("ze", "zh"), ("jpn", "ja"), ("kor", "ko"), ("tha", "th"), ("vie", "vi"), ("ind", "id"), ("in", "id"), ("may", "ms"), ("msa", "ms"), ("fil", "tl"),
];

/// The settings' code for whatever an add-on calls a language: "eng", "en-US", "English".
pub fn lang_key(code: &str) -> Option<&'static str> {
    let c = code.trim().to_lowercase();
    let head = c.split(['-', '_']).next().unwrap_or("");
    if let Some((_, k)) = LANGS.iter().find(|(_, k)| *k == head) {
        return Some(*k);
    }
    if let Some((_, k)) = ISO3.iter().find(|(three, _)| *three == head) {
        return Some(*k);
    }
    // A name where a code belongs ("german", "Portuguese (BR)"): the longest name it starts with.
    LANGS.iter().filter(|(name, _)| c.starts_with(&name.to_lowercase())).max_by_key(|(name, _)| name.len()).map(|(_, k)| *k)
}

pub fn lang_name(code: &str) -> String {
    match lang_key(code) {
        Some(k) => LANGS.iter().find(|(_, c)| *c == k).map_or_else(|| k.to_uppercase(), |(n, _)| n.to_string()),
        None if code.trim().is_empty() || code == "und" => "Unknown".to_string(),
        None => code.trim().to_string(),
    }
}

/// Files grouped by language: the preferred languages first, the rest by name; each row gets its label.
pub fn rank(list: Vec<Track>, preferred: &[String]) -> Vec<Track> {
    let place = |lang: &str| preferred.iter().position(|code| lang_name(code) == lang).unwrap_or(99);
    let mut langs: Vec<String> = Vec::new();
    for t in &list {
        if !langs.contains(&t.lang) {
            langs.push(t.lang.clone());
        }
    }
    langs.sort_by(|a, b| place(a).cmp(&place(b)).then_with(|| a.cmp(b)));
    let mut out = Vec::new();
    for lang in langs {
        for (i, mut t) in list.iter().filter(|t| t.lang == lang).take(PER_LANG).cloned().enumerate() {
            if t.label.is_empty() {
                t.label = if i == 0 { lang.clone() } else { format!("{lang} {}", i + 1) };
            }
            out.push(t);
        }
    }
    out
}

/// Asks every add-on that offers subtitles for this title, all at once; each answer is sent as it comes.
pub fn fetch_list(agent: ureq::Agent, addons: &[Arc<Addon>], kind: &str, id: &str, tx: Sender<Vec<Track>>) -> usize {
    let asked: Vec<Arc<Addon>> = addons.iter().filter(|a| a.offers("subtitles", kind, id)).cloned().collect();
    for a in &asked {
        let (agent, tx, a, url) = (agent.clone(), tx.clone(), a.clone(), format!("{}/subtitles/{}/{}.json", a.base, addon::url_part(kind), addon::url_part(id)));
        std::thread::spawn(move || {
            let found = addon::get_json(&agent, &url).map(|v| tracks_of(&v, &a.name)).unwrap_or_default();
            let _ = tx.send(found);
        });
    }
    asked.len()
}

pub fn tracks_of(v: &Value, addon: &str) -> Vec<Track> {
    let mut out = Vec::new();
    for s in v["subtitles"].as_array().into_iter().flatten() {
        let Some(url) = s["url"].as_str().filter(|u| u.starts_with("http")) else { continue };
        let lang = s["lang"].as_str().or(s["language"].as_str()).unwrap_or("und");
        let label = s["name"].as_str().or(s["title"].as_str()).unwrap_or("").trim().to_string();
        out.push(Track { lang: lang_name(lang), label, url: url.to_string(), addon: addon.to_string() });
    }
    out
}

/// Fetches and reads one subtitle file in the background. None when it could not be fetched or held no lines.
pub fn fetch_file(agent: ureq::Agent, url: String, tx: Sender<Option<Vec<Cue>>>) {
    std::thread::spawn(move || {
        let cues = crate::images::fetch(&agent, &url).map(|bytes| parse(&decode(&bytes))).filter(|c| !c.is_empty());
        let _ = tx.send(cues);
    });
}

/// A file's bytes as text: UTF-8 (with or without its mark), UTF-16 by its mark, else Western European.
pub fn decode(bytes: &[u8]) -> String {
    let wide = |be: bool| {
        let units: Vec<u16> = bytes[2..].chunks_exact(2).map(|p| if be { u16::from_be_bytes([p[0], p[1]]) } else { u16::from_le_bytes([p[0], p[1]]) }).collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xFF, 0xFE, ..] => wide(false),
        [0xFE, 0xFF, ..] => wide(true),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => match std::str::from_utf8(bytes) {
            Ok(s) => s.to_string(),
            Err(_) => bytes.iter().map(|b| *b as char).collect(),
        },
    }
}

/// "00:01:02,345", "01:02.345" or "0:01:02.34" in milliseconds.
fn stamp(s: &str) -> Option<i64> {
    let s = s.trim().replace(',', ".");
    let (clock, frac) = s.split_once('.').unwrap_or((s.as_str(), "0"));
    let mut secs = 0i64;
    for part in clock.split(':') {
        secs = secs * 60 + part.trim().parse::<i64>().ok()?;
    }
    let digits: String = frac.chars().take_while(char::is_ascii_digit).take(3).collect();
    let ms = digits.parse::<i64>().unwrap_or(0) * [1, 100, 10, 1][digits.len().min(3)];
    Some(secs * 1000 + ms)
}

/// A line without its markup: `<i>`, `{\an8}`, and the few entities subtitle files use.
fn clean(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut depth = (0u32, 0u32);
    for c in line.chars() {
        match c {
            '<' => depth.0 += 1,
            '>' if depth.0 > 0 => depth.0 -= 1,
            '{' => depth.1 += 1,
            '}' if depth.1 > 0 => depth.1 -= 1,
            _ if depth == (0, 0) => out.push(c),
            _ => {}
        }
    }
    out.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&nbsp;", " ").replace('\u{200e}', "").trim().to_string()
}

pub fn parse(text: &str) -> Vec<Cue> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut cues: Vec<Cue> = Vec::new();
    if text.contains("\nDialogue:") || text.starts_with("Dialogue:") {
        // SubStation: "Dialogue: layer,start,end,style,name,l,r,v,effect,text".
        for line in text.lines().filter_map(|l| l.strip_prefix("Dialogue:")) {
            let f: Vec<&str> = line.splitn(10, ',').collect();
            let (Some(start), Some(end)) = (f.get(1).and_then(|s| stamp(s)), f.get(2).and_then(|s| stamp(s))) else { continue };
            let lines: Vec<String> = f.get(9).unwrap_or(&"").replace("\\N", "\n").replace("\\n", "\n").lines().map(clean).filter(|l| !l.is_empty()).collect();
            if end > start && !lines.is_empty() {
                cues.push(Cue { start, end, lines });
            }
        }
    } else {
        for block in text.split("\n\n") {
            let mut rows = block.lines().skip_while(|l| !l.contains("-->"));
            let Some((a, b)) = rows.next().and_then(|l| l.split_once("-->")) else { continue };
            let (Some(start), Some(end)) = (stamp(a), b.split_whitespace().next().and_then(stamp)) else { continue };
            let lines: Vec<String> = rows.map(clean).filter(|l| !l.is_empty()).collect();
            if end > start && !lines.is_empty() {
                cues.push(Cue { start, end, lines });
            }
        }
    }
    cues.sort_by_key(|c| c.start);
    cues
}

/// The lines on screen at `ms`, the earliest cue's first.
pub fn at(cues: &[Cue], ms: i64) -> Vec<&str> {
    let upto = cues.partition_point(|c| c.start <= ms);
    cues[upto.saturating_sub(6)..upto].iter().filter(|c| c.end > ms).flat_map(|c| c.lines.iter().map(String::as_str)).collect()
}

/// How subtitles are drawn: the choices of the web player's Subtitles panel.
#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub size: usize,
    pub color: usize,
    pub bg: usize,
    pub edge: usize,
    pub pos: usize,
    pub bold: bool,
}

pub const SIZES: [(&str, &str, f32); 5] = [("small", "Small", 0.75), ("normal", "Normal", 1.0), ("large", "Large", 1.3), ("xl", "Extra large", 1.65), ("huge", "Huge", 2.0)];
pub const COLORS: [(&str, &str, Color); 4] = [("white", "White", [255, 255, 255, 255]), ("yellow", "Yellow", [255, 230, 0, 255]), ("cyan", "Cyan", [98, 240, 255, 255]), ("green", "Green", [125, 255, 138, 255])];
pub const BGS: [(&str, &str, u8); 3] = [("dark", "Dark", 204), ("light", "Translucent", 115), ("none", "None", 0)];
pub const EDGES: [(&str, &str); 3] = [("shadow", "Shadow"), ("outline", "Outline"), ("none", "None")];
/// How far above the bottom the lines sit, in 1080p units.
pub const POSITIONS: [(&str, &str, f32); 4] = [("bottom", "Bottom", 0.0), ("raised", "Raised", 86.0), ("high", "High", 194.0), ("centre", "Centre", 432.0)];

impl Default for Style {
    fn default() -> Style {
        Style { size: 1, color: 0, bg: 0, edge: 0, pos: 0, bold: false }
    }
}

impl Style {
    pub fn from(doc: &Value) -> Style {
        let find = |key: &str, names: &[&str], fallback: usize| doc[key].as_str().and_then(|v| names.iter().position(|n| *n == v)).unwrap_or(fallback);
        Style {
            size: find("size", &SIZES.map(|s| s.0), 1),
            color: find("color", &COLORS.map(|s| s.0), 0),
            bg: find("bg", &BGS.map(|s| s.0), 0),
            edge: find("edge", &EDGES.map(|s| s.0), 0),
            pos: find("pos", &POSITIONS.map(|s| s.0), 0),
            bold: doc["bold"].as_str() == Some("on"),
        }
    }

    pub fn to_doc(&self) -> Value {
        serde_json::json!({ "size": SIZES[self.size].0, "color": COLORS[self.color].0, "bg": BGS[self.bg].0, "edge": EDGES[self.edge].0, "pos": POSITIONS[self.pos].0, "bold": if self.bold { "on" } else { "off" } })
    }
}

/// Makes `style` the look in force and keeps it for the next launch (on this device only).
pub fn save_style(shared: &crate::progress::Shared, style: &Style) {
    if let Ok(mut doc) = shared.lock() {
        *doc = style.to_doc();
        let _ = std::fs::create_dir_all(crate::account::data_dir());
        let _ = std::fs::write(crate::account::data_dir().join("sub_style.json"), doc.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subrip_and_webvtt_read_the_same() {
        let srt = "1\r\n00:00:01,000 --> 00:00:03,500\r\n<i>Hello</i> there\r\nsecond line\r\n\r\n2\r\n00:01:00,250 --> 00:01:02,000\r\n{\\an8}Up top\r\n";
        let vtt = "WEBVTT\n\nNOTE made by hand\n\n00:01.000 --> 00:03.500 line:90%\nHello there\nsecond line\n\ncue-2\n01:00.250 --> 01:02.000\nUp top\n";
        let want = vec![Cue { start: 1000, end: 3500, lines: vec!["Hello there".into(), "second line".into()] }, Cue { start: 60_250, end: 62_000, lines: vec!["Up top".into()] }];
        assert_eq!(parse(srt), want);
        assert_eq!(parse(vtt), want);
    }

    #[test]
    fn substation_lines_keep_their_commas_and_breaks() {
        let ass = "[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: 0,0:00:05.50,0:00:07.00,Default,,0,0,0,,{\\i1}Wait, what?{\\i0}\\NReally\n";
        assert_eq!(parse(ass), vec![Cue { start: 5500, end: 7000, lines: vec!["Wait, what?".into(), "Really".into()] }]);
    }

    #[test]
    fn the_lines_for_a_moment() {
        let cues = parse("1\n00:00:01,000 --> 00:00:03,000\nOne\n\n2\n00:00:02,000 --> 00:00:04,000\nTwo\n\n3\n00:00:10,000 --> 00:00:11,000\nThree\n");
        assert!(at(&cues, 500).is_empty());
        assert_eq!(at(&cues, 1500), ["One"]);
        assert_eq!(at(&cues, 2500), ["One", "Two"]);
        assert_eq!(at(&cues, 3500), ["Two"]);
        assert!(at(&cues, 5000).is_empty());
        assert_eq!(at(&cues, 10_500), ["Three"]);
    }

    #[test]
    fn languages_are_named_once_whatever_the_addon_calls_them() {
        assert_eq!(lang_name("eng"), "English");
        assert_eq!(lang_name("en-US"), "English");
        assert_eq!(lang_name("English"), "English");
        assert_eq!(lang_name("mal"), "Malayalam");
        assert_eq!(lang_name("pob"), "Portuguese");
        assert_eq!(lang_name("und"), "Unknown");
        assert_eq!(lang_name("tlh"), "tlh");
    }

    #[test]
    fn files_are_grouped_with_the_preferred_languages_first() {
        let t = |lang: &str, label: &str| Track { lang: lang_name(lang), label: label.into(), url: "http://x".into(), addon: "A".into() };
        let ranked = rank(vec![t("fre", ""), t("eng", ""), t("mal", "Named"), t("eng", ""), t("dut", "")], &["ml".into(), "en".into()]);
        assert_eq!(ranked.iter().map(|t| t.label.as_str()).collect::<Vec<_>>(), ["Named", "English", "English 2", "Dutch", "French"]);
    }

    #[test]
    fn text_in_other_encodings_is_read() {
        assert_eq!(decode(b"\xEF\xBB\xBFhi"), "hi");
        assert_eq!(decode(&[0xFF, 0xFE, b'h', 0, b'i', 0]), "hi");
        assert_eq!(decode(&[b'c', b'a', b'f', 0xE9]), "café");
        assert_eq!(stamp("1:02:03.5"), Some(3_723_500));
        assert_eq!(stamp("02:03,45"), Some(123_450));
    }

    #[test]
    fn the_look_comes_from_the_accounts_document() {
        let s = Style::from(&serde_json::json!({ "size": "large", "color": "yellow", "bg": "none", "edge": "outline", "pos": "raised", "bold": "on", "font": "serif" }));
        assert_eq!(s, Style { size: 2, color: 1, bg: 2, edge: 1, pos: 1, bold: true });
        assert_eq!(Style::from(&s.to_doc()), s);
        assert_eq!(Style::from(&Value::Null), Style::default());
    }
}

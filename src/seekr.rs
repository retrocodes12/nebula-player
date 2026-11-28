//! Seekr: ready-made scrub pictures with the viewer's own key, as the web player
//! shows them. seekr.tv keeps a picture every ~10 s of films and episodes, looked
//! up by the title's id and the length of what plays. The key is the profile's
//! synced document `seekr` ({key, at}), so a key typed on a phone reaches the TV;
//! the TV asks Seekr itself (nothing goes through Nebula's server). A lookup is
//! asked once per title and length while the app runs (Seekr's allowance is a
//! day's handful). Its sheets (~100 pictures each) are fetched in the background
//! nearest the playhead first, and a picture is cut from its sheet when a scrub
//! needs it, with the few around it.
use crate::render::Renderer;
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Mutex;
use std::time::Duration;

const API: &str = "https://api.seekr.tv";
const SHEETS: &str = "https://sprites.seekr.tv/";

/// Seekr's two addresses (development: `NEBULA_SEEKR=<a stand-in's address>` serves both).
fn api() -> String {
    std::env::var("NEBULA_SEEKR").unwrap_or_else(|_| API.to_string())
}

fn sheets_at() -> String {
    std::env::var("NEBULA_SEEKR").unwrap_or_else(|_| SHEETS.to_string())
}
/// Textures kept, pictures uploaded a frame, and how wide a picture is kept.
const KEEP: usize = 40;
const PER_FRAME: usize = 3;
const WIDTH: u32 = 320;

static KEY: Mutex<String> = Mutex::new(String::new());
/// Lookups answered while the app runs, by title and length: (cues, sheets, scale).
type Answer = (Vec<Cue>, Vec<String>, f64);
static ANSWERS: Mutex<Vec<(String, Answer)>> = Mutex::new(Vec::new());
/// Textures of lookups let go, freed at the next chance the renderer gives.
static GONE: Mutex<Vec<u32>> = Mutex::new(Vec::new());

fn valid(key: &str) -> bool {
    key.strip_prefix("sk_live_").is_some_and(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

/// The profile's `seekr` document arrived.
pub fn arrived(doc: &str) {
    let v: serde_json::Value = serde_json::from_str(doc).unwrap_or_default();
    let key = v["key"].as_str().filter(|k| valid(k)).unwrap_or("");
    *KEY.lock().unwrap_or_else(|e| e.into_inner()) = key.to_string();
}

pub fn free_gone(r: &mut Renderer) {
    for tex in std::mem::take(&mut *GONE.lock().unwrap_or_else(|e| e.into_inner())) {
        r.delete_texture(tex);
    }
}

/// The lookup's query for what plays (the web player's `seekrQuery`): films by tt…/tmdb:N, episodes by the show's
/// id + season + episode; nothing for a channel, an add-on's own ids, or a special (Seekr counts seasons from 1).
pub fn query(kind: &str, id: &str) -> Option<String> {
    fn num(s: &str, max: usize) -> Option<&str> {
        (!s.is_empty() && s.len() <= max && s.bytes().all(|b| b.is_ascii_digit()) && !s.starts_with('0')).then_some(s)
    }
    fn imdb(s: &str) -> Option<&str> {
        (s.len() >= 7 && s.len() <= 12 && s.starts_with("tt") && s[2..].bytes().all(|b| b.is_ascii_digit())).then_some(s)
    }
    let parts: Vec<&str> = id.split(':').collect();
    match (kind, parts.as_slice()) {
        ("movie", [one]) => imdb(one).map(|i| format!("imdb_id={i}")),
        ("movie", ["tmdb", n]) => num(n, 10).map(|n| format!("tmdb_id={n}")),
        ("series", [show, s, e]) => Some(format!("show_imdb_id={}&season={}&episode={}", imdb(show)?, num(s, 4)?, num(e, 5)?)),
        ("series", ["tmdb", show, s, e]) => Some(format!("show_tmdb_id={}&season={}&episode={}", num(show, 10)?, num(s, 4)?, num(e, 5)?)),
        _ => None,
    }
}

/// One picture: when it starts and ends (seconds), its sheet, and where on the sheet it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    pub s: f64,
    pub e: f64,
    pub sheet: usize,
    pub xywh: (u32, u32, u32, u32),
}

fn secs(t: &str) -> Option<f64> {
    t.split(':').try_fold(0.0, |acc, p| p.parse::<f64>().ok().map(|v| acc * 60.0 + v))
}

/// WEBVTT: a timing line, then one line naming the picture on its sheet (`<sheet>#xywh=x,y,w,h`).
pub fn parse_vtt(text: &str) -> (Vec<Cue>, Vec<String>) {
    let (mut cues, mut sheets) = (Vec::new(), Vec::<String>::new());
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    for pair in lines.windows(2) {
        let Some((a, b)) = pair[0].split_once("-->") else { continue };
        let (Some(s), Some(e)) = (secs(a.trim()), b.split_whitespace().next().and_then(secs)) else { continue };
        let Some((url, at)) = pair[1].split_once("#xywh=") else { continue };
        let n: Vec<u32> = at.split(',').filter_map(|v| v.parse().ok()).collect();
        if !url.starts_with(&sheets_at()) || n.len() != 4 || n[2] == 0 || n[3] == 0 || e <= s {
            continue;
        }
        let sheet = sheets.iter().position(|u| u == url).unwrap_or_else(|| {
            sheets.push(url.to_string());
            sheets.len() - 1
        });
        cues.push(Cue { s, e, sheet, xywh: (n[0], n[1], n[2], n[3]) });
    }
    cues.sort_by(|a, b| a.s.total_cmp(&b.s));
    (cues, sheets)
}

/// The picture for media time `t`: the last starting at or before it, or the next once `t` is past the middle.
pub fn index(cues: &[Cue], scale: f64, t: f64) -> Option<usize> {
    let p = t / scale.max(0.01);
    let first = cues.first()?;
    if p <= first.s {
        return Some(0);
    }
    let i = cues.partition_point(|c| c.s <= p).saturating_sub(1);
    Some(match cues.get(i + 1) {
        Some(_) if p - cues[i].s > cues[i].e - p => i + 1,
        _ => i,
    })
}

enum Msg {
    Ready(Vec<Cue>, f64),
    Tile(usize, u32, u32, Vec<u8>),
}

pub struct Seekr {
    ask: Sender<usize>,
    got: Receiver<Msg>,
    cues: Vec<Cue>,
    scale: f64,
    waiting: Vec<(usize, u32, u32, Vec<u8>)>,
    /// Uploaded pictures: cue → (texture, size, last used).
    tiles: HashMap<usize, (u32, (u32, u32), f32)>,
    asked: Option<usize>,
}

impl Drop for Seekr {
    fn drop(&mut self) {
        GONE.lock().unwrap_or_else(|e| e.into_inner()).extend(self.tiles.values().map(|t| t.0));
    }
}

impl Seekr {
    /// Starts the lookup for `query` at this length, when the viewer brought a key.
    pub fn start(query: String, dur_ms: i64) -> Option<Seekr> {
        let key = KEY.lock().ok()?.clone();
        if key.is_empty() {
            return None;
        }
        let (ask, asks) = channel();
        let (give, got) = channel();
        std::thread::spawn(move || {
            crate::ui::background();
            work(&key, &query, dur_ms, &asks, &give)
        });
        Some(Seekr { ask, got, cues: Vec::new(), scale: 1.0, waiting: Vec::new(), tiles: HashMap::new(), asked: None })
    }

    /// Takes what the worker made and uploads a few pictures. True when something changed.
    pub fn pump(&mut self, r: &mut Renderer, now: f32) -> bool {
        while let Ok(msg) = self.got.try_recv() {
            match msg {
                Msg::Ready(cues, scale) => (self.cues, self.scale) = (cues, scale),
                Msg::Tile(i, w, h, rgb) => self.waiting.push((i, w, h, rgb)),
            }
        }
        let n = self.waiting.len().min(PER_FRAME);
        for (i, w, h, rgb) in self.waiting.drain(..n).collect::<Vec<_>>() {
            if let Some((old, ..)) = self.tiles.remove(&i) {
                r.delete_texture(old);
            }
            self.tiles.insert(i, (r.texture(w as i32, h as i32, crate::gl::RGB, Some(&rgb)), (w, h), now));
        }
        while self.tiles.len() > KEEP {
            let Some((&old, _)) = self.tiles.iter().min_by(|a, b| a.1 .2.total_cmp(&b.1 .2)) else { break };
            if let Some((tex, ..)) = self.tiles.remove(&old) {
                r.delete_texture(tex);
            }
        }
        n > 0
    }

    /// The picture for `ms` into what plays: (texture, size, whether it is that moment's own or the nearest one made).
    pub fn picture(&mut self, ms: i64, now: f32) -> Option<(u32, (u32, u32), bool)> {
        let i = index(&self.cues, self.scale, ms as f64 / 1000.0)?;
        if let Some(t) = self.tiles.get_mut(&i) {
            t.2 = now;
            return Some((t.0, t.1, true));
        }
        if self.asked != Some(i) {
            self.asked = Some(i);
            let _ = self.ask.send(i);
        }
        let near = self.tiles.iter().filter(|(j, _)| j.abs_diff(i) <= 6).min_by_key(|(j, _)| j.abs_diff(i))?;
        Some((near.1 .0, near.1 .1, false))
    }
}

fn get(agent: &ureq::Agent, url: &str, key: Option<&str>) -> Result<Vec<u8>, u16> {
    let mut resp = crate::images::with_retry(|| {
        let req = agent.get(url);
        match key {
            Some(k) => req.header("X-API-Key", k).call(),
            None => req.call(),
        }
    })
    .map_err(|_| 0u16)?;
    if !resp.status().is_success() {
        return Err(resp.status().as_u16());
    }
    resp.body_mut().with_config().limit(8 << 20).read_to_vec().map_err(|_| 0)
}

fn lookup(agent: &ureq::Agent, key: &str, query: &str, dur_ms: i64) -> Option<Answer> {
    let ck = format!("{query}|{}", dur_ms / 1000);
    if let Some((_, a)) = ANSWERS.lock().ok()?.iter().find(|(c, _)| *c == ck) {
        return Some(a.clone());
    }
    let body = match get(agent, &format!("{}/sprites?duration_ms={dur_ms}&{query}", api().trim_end_matches('/')), Some(key)) {
        Ok(b) => b,
        Err(401) => {
            crate::log("seekr: the key was turned down (add it again in Settings on another device)");
            return None;
        }
        Err(code) => {
            crate::log(&format!("seekr: no pictures for this title ({code})"));
            return None;
        }
    };
    let j: serde_json::Value = serde_json::from_slice(&body).ok()?;
    let vtt = j["vtt_url"].as_str().filter(|u| u.starts_with(&sheets_at()))?;
    let scale = j["scale"].as_f64().filter(|s| *s > 0.5 && *s < 2.0).unwrap_or(1.0);
    let (cues, sheets) = parse_vtt(&String::from_utf8_lossy(&get(agent, vtt, None).ok()?));
    if cues.is_empty() {
        return None;
    }
    crate::log(&format!("seekr: {} pictures on {} sheets", cues.len(), sheets.len()));
    let answer = (cues, sheets, scale);
    if let Ok(mut a) = ANSWERS.lock() {
        a.push((ck, answer.clone()));
        let over = a.len().saturating_sub(12);
        a.drain(..over);
    }
    Some(answer)
}

/// A sheet that did not come is asked for again only by a scrub that needs it, and no sooner than this.
const MISSED_FOR: Duration = Duration::from_secs(20);

/// One sheet of pictures: not asked for yet, here, or it did not come (and when).
enum Sheet {
    Not,
    Here(Vec<u8>),
    Missed(std::time::Instant),
}

impl Sheet {
    fn got(answer: Result<Vec<u8>, u16>) -> Sheet {
        answer.map_or_else(|_| Sheet::Missed(std::time::Instant::now()), Sheet::Here)
    }

    fn here(&self) -> Option<&Vec<u8>> {
        match self {
            Sheet::Here(b) => Some(b),
            _ => None,
        }
    }

    /// A scrub needs this sheet: is it to be fetched now?
    fn due(&self) -> bool {
        match self {
            Sheet::Not => true,
            Sheet::Here(_) => false,
            Sheet::Missed(at) => at.elapsed() > MISSED_FOR,
        }
    }
}

/// The sheet to fetch ahead while nothing is asked: the nearest to the last wish that was never asked for. One that
/// did not come is left alone here: it was asked for again five times a second for as long as the film played.
fn next_ahead(sheets: &[Sheet], home: usize) -> Option<usize> {
    (0..sheets.len()).filter(|s| matches!(sheets[*s], Sheet::Not)).min_by_key(|s| s.abs_diff(home))
}

/// The worker: the lookup, then sheets fetched nearest the wanted picture first, and pictures cut when asked.
fn work(key: &str, query: &str, dur_ms: i64, asks: &Receiver<usize>, give: &Sender<Msg>) {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(10))).timeout_recv_body(Some(Duration::from_secs(30))).http_status_as_error(false).user_agent("Nebula").build().into();
    let Some((cues, sheets, scale)) = lookup(&agent, key, query, dur_ms) else { return };
    if give.send(Msg::Ready(cues.clone(), scale)).is_err() {
        return;
    }
    let mut bytes: Vec<Sheet> = sheets.iter().map(|_| Sheet::Not).collect();
    let mut open: Option<(usize, image::RgbImage)> = None;
    let mut home = 0usize;
    loop {
        let want = match asks.recv_timeout(Duration::from_millis(200)) {
            Ok(mut i) => {
                while let Ok(j) = asks.try_recv() {
                    i = j;
                }
                Some(i)
            }
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let Some(i) = want.filter(|i| *i < cues.len()) else {
            // Nothing asked: the next sheet nearest the last wish is fetched ahead.
            match next_ahead(&bytes, home) {
                Some(s) => bytes[s] = Sheet::got(get(&agent, &sheets[s], None)),
                None => std::thread::sleep(Duration::from_millis(300)),
            }
            continue;
        };
        let sheet = cues[i].sheet;
        home = sheet;
        if bytes[sheet].due() {
            bytes[sheet] = Sheet::got(get(&agent, &sheets[sheet], None));
        }
        if open.as_ref().map(|o| o.0) != Some(sheet) {
            open = bytes[sheet].here().and_then(|b| image::load_from_memory(b).ok()).map(|img| (sheet, img.to_rgb8()));
        }
        let Some((_, img)) = &open else { continue };
        // The picture asked for, then the ones either side of it on the same sheet.
        let around = (i.saturating_sub(4)..=(i + 6).min(cues.len() - 1)).filter(|j| *j != i && cues[*j].sheet == sheet);
        for j in std::iter::once(i).chain(around) {
            let (x, y, w, h) = cues[j].xywh;
            if x + w > img.width() || y + h > img.height() {
                continue;
            }
            let mut tile = image::imageops::crop_imm(img, x, y, w, h).to_image();
            if w > WIDTH {
                tile = image::imageops::resize(&tile, WIDTH, (h * WIDTH / w).max(1), image::imageops::FilterType::Triangle);
            }
            if give.send(Msg::Tile(j, tile.width(), tile.height(), tile.into_raw())).is_err() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sheet_that_did_not_come_is_not_fetched_ahead_again() {
        let mut sheets = vec![Sheet::Not, Sheet::got(Err(404)), Sheet::got(Ok(vec![1])), Sheet::Not];
        // The nearest never-asked sheet, past the missed one right beside the playhead.
        assert_eq!(next_ahead(&sheets, 1), Some(0));
        sheets[0] = Sheet::got(Err(0));
        assert_eq!(next_ahead(&sheets, 1), Some(3));
        sheets[3] = Sheet::got(Ok(vec![2]));
        assert_eq!(next_ahead(&sheets, 1), None, "only missed sheets are left: nothing is asked");
        // A scrub that needs a missed sheet asks once more, but not at once.
        assert!(Sheet::Not.due() && !sheets[1].due() && !sheets[2].due());
        assert!(Sheet::Missed(std::time::Instant::now() - MISSED_FOR - Duration::from_secs(1)).due());
        assert!(sheets[2].here().is_some() && sheets[1].here().is_none());
    }

    #[test]
    fn the_query_and_the_key_as_the_web_player_reads_them() {
        assert_eq!(query("movie", "tt0111161").as_deref(), Some("imdb_id=tt0111161"));
        assert_eq!(query("movie", "tmdb:278").as_deref(), Some("tmdb_id=278"));
        assert_eq!(query("series", "tt0903747:2:5").as_deref(), Some("show_imdb_id=tt0903747&season=2&episode=5"));
        assert_eq!(query("series", "tmdb:1396:1:1").as_deref(), Some("show_tmdb_id=1396&season=1&episode=1"));
        assert_eq!(query("series", "tt0903747:0:1"), None, "a special");
        assert_eq!(query("tv", "ch:42"), None);
        assert!(valid(&format!("sk_live_{}", "0a".repeat(32))) && !valid("sk_live_short") && !valid(&format!("sk_test_{}", "0a".repeat(32))));
    }

    #[test]
    fn a_sheet_list_reads_into_pictures_and_a_moment_finds_its_own() {
        let vtt = "WEBVTT\n\n00:00.000 --> 00:10.000\nhttps://sprites.seekr.tv/a/s0.jpg#xywh=0,0,320,180\n\n00:10.000 --> 00:20.000\nhttps://sprites.seekr.tv/a/s0.jpg#xywh=320,0,320,180\n\n1:00:00.000 --> 1:00:10.000\nhttps://sprites.seekr.tv/a/s1.jpg#xywh=0,180,320,180\n\n00:30.000 --> 00:40.000\nhttps://elsewhere.example/x.jpg#xywh=0,0,320,180\n";
        let (cues, sheets) = parse_vtt(vtt);
        assert_eq!(sheets.len(), 2);
        assert_eq!(cues.len(), 3, "a picture from anywhere but Seekr's sheets is left out");
        assert_eq!(cues[2], Cue { s: 3600.0, e: 3610.0, sheet: 1, xywh: (0, 180, 320, 180) });
        assert_eq!(index(&cues, 1.0, 3.0), Some(0));
        assert_eq!(index(&cues, 1.0, 6.0), Some(1), "past the middle: the next picture is nearer");
        assert_eq!(index(&cues, 1.0, 12.0), Some(1));
        assert_eq!(index(&cues, 1.0, 9000.0), Some(2));
        assert_eq!(index(&cues, 2.0, 24.0), Some(1), "a cut of another length is scaled");
        assert_eq!(index(&[], 1.0, 5.0), None);
    }
}

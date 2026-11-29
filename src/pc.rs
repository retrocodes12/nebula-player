//! My List › On your computer, as the web player has it on a TV: a Nebula on a
//! computer that shares with this profile (its Settings › Share with your TV)
//! lists its finished downloads, and a row plays the copy straight from that
//! computer, under the title's own resume point, with the subtitles kept beside
//! it. The computer is found through the account (`relay_v1`) and only ever at
//! a private address on this network.
use crate::account;
use crate::addon::{Item, Stream};
use crate::grid::{Grid, Move};
use crate::play::Play;
use crate::player::PlayerScreen;
use crate::progress::Watch;
use crate::render::{Renderer, BLACK};
use crate::text::Text;
use crate::theme;
use crate::ui::{Button, Nav, Screen, Services, CONTENT_X};
use serde_json::Value;
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

/// A private address on a home network: the only kind ever asked.
pub fn lan(host: &str) -> bool {
    let p: Vec<u32> = host.split('.').filter_map(|x| x.parse().ok()).filter(|x| *x < 256).collect();
    p.len() == 4 && host.split('.').count() == 4 && (p[0] == 10 || (p[0] == 192 && p[1] == 168) || (p[0] == 172 && (16..=31).contains(&p[1])))
}

/// The sharing computer that answered: its address, its key, its name.
#[derive(Clone, Debug)]
pub struct Live {
    pub base: String,
    pub token: String,
    pub name: String,
}

/// The account's word on the sharing computer, then each of its home-network addresses asked (1.8 s each).
pub fn find(agent: &ureq::Agent) -> Option<Live> {
    let creds = account::load_creds()?;
    let d: Value = serde_json::from_str(&account::kv_read(agent, &creds, "relay_v1").ok()??).ok()?;
    let port = d["port"].as_u64().filter(|p| (1..65536).contains(p))?;
    let token = d["token"].as_str().filter(|t| !t.is_empty() && d["off"] != true)?.to_string();
    let quick: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_millis(1800))).build().into();
    d["hosts"].as_array()?.iter().filter_map(Value::as_str).filter(|h| lan(h)).take(6).find_map(|h| {
        let base = format!("http://{h}:{port}");
        let j: Value = quick.get(&format!("{base}/relay/healthz?k={}", url(&token))).call().ok()?.body_mut().read_to_vec().ok().and_then(|b| serde_json::from_slice(&b).ok())?;
        // An older desktop says nothing about downloads: it has none to show.
        (j["ok"] == true && j["dl"]["v"].as_u64().unwrap_or(0) >= 1).then(|| Live { base, token: token.clone(), name: d["name"].as_str().or(j["name"].as_str()).unwrap_or("Your PC").to_string() })
    })
}

fn url(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// One saved copy, and the stream it plays as.
#[derive(Clone)]
pub struct Copy {
    pub item: Item,
    pub stream: Stream,
}

/// This viewer's finished downloads on that computer.
pub fn list(agent: &ureq::Agent, live: &Live, viewer: &str) -> Option<Vec<Copy>> {
    let j: Value = agent.get(&format!("{}/relay/dl/list?v={viewer}&k={}", live.base, url(&live.token))).call().ok()?.body_mut().read_to_vec().ok().and_then(|b| serde_json::from_slice(&b).ok())?;
    Some(copies(&j, live))
}

pub fn copies(j: &Value, live: &Live) -> Vec<Copy> {
    let k = format!("?k={}", url(&live.token));
    j["items"].as_array().into_iter().flatten().filter_map(|r| {
        let key = r["key"].as_str().filter(|k| k.len() == 16 && k.bytes().all(|b| b.is_ascii_hexdigit()))?;
        let ext = r["ext"].as_str().filter(|e| e.starts_with('.') && (3..=6).contains(&e.len()) && e[1..].bytes().all(|b| b.is_ascii_alphanumeric()))?;
        let (id, kind, name) = (r["id"].as_str()?, r["type"].as_str()?, r["name"].as_str().unwrap_or(""));
        let base = format!("{}/relay/dl/{key}", live.base);
        let subs = r["subs"].as_array().into_iter().flatten().filter_map(|x| {
            let i = x["i"].as_u64()?;
            let e = x["ext"].as_str().map(str::to_lowercase).filter(|e| e == ".srt" || e == ".vtt").unwrap_or_default();
            Some((x["lang"].as_str().unwrap_or("").to_string(), format!("{base}/sub/{i}{e}{k}")))
        }).collect();
        let stream = Stream { name: r["streamName"].as_str().or(r["source"].as_str()).unwrap_or("").to_string(), title: r["streamTitle"].as_str().unwrap_or("").to_string(), url: format!("{base}/video{ext}{k}"), file: r["fileName"].as_str().unwrap_or("").to_string(), subs, ..Stream::default() };
        let poster = r["poster"].as_str().filter(|p| p.starts_with("http")).unwrap_or("").to_string();
        Some(Copy { item: Item { id: id.into(), kind: kind.into(), name: name.into(), poster, note: key.into(), ..Item::default() }, stream })
    }).collect()
}

pub struct Pc {
    grid: Grid,
    rx: Option<Receiver<Option<(Live, Vec<Copy>)>>>,
    found: Option<(Live, Vec<Copy>)>,
    status: String,
}

impl Pc {
    pub fn new(sv: &Services) -> Pc {
        let (tx, rx) = channel();
        let agent = sv.agent.clone();
        let viewer = account::viewer().0;
        std::thread::spawn(move || {
            let _ = tx.send(find(&agent).and_then(|live| list(&agent, &live, &viewer).map(|l| (live, l))));
        });
        Pc { grid: Grid::new(&sv.loader, 6, CONTENT_X, 270.0), rx: Some(rx), found: None, status: "Looking for your computer\u{2026}".into() }
    }
}

impl Screen for Pc {
    fn tab(&self) -> crate::rail::Tab {
        crate::rail::Tab::Inherit
    }

    fn key(&mut self, b: Button, sv: &Services) -> Nav {
        if matches!(b, Button::Back | Button::Exit) {
            return Nav::Pop;
        }
        match self.grid.key(b) {
            Move::Open(item) => {
                let Some(c) = self.found.as_ref().and_then(|(_, l)| l.iter().find(|c| c.item.note == item.note)).cloned() else { return Nav::Stay };
                let watch = Watch { kind: c.item.kind.clone(), id: c.item.id.clone(), name: c.item.name.clone(), poster: c.item.poster.clone(), back: String::new() };
                let from = self.found.as_ref().map_or("Your PC".to_string(), |(l, _)| format!("On {}", l.name));
                Nav::Push(Box::new(PlayerScreen::new(Play::new(watch, "", &c.stream, &from, "", None), sv)))
            }
            Move::Left => Nav::Pop,
            _ => Nav::Stay,
        }
    }

    fn update(&mut self, dt: f32, sv: &Services) -> bool {
        self.grid.update(dt, true, sv) | self.rx.is_some()
    }

    fn pump(&mut self, r: &mut Renderer, _t: &mut Text, sv: &Services) -> bool {
        let mut changed = self.grid.pump(r, sv);
        if let Some(answer) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.rx = None;
            match answer {
                Some((live, copies)) => {
                    self.status = if copies.is_empty() { format!("Nothing downloaded on {} yet.", live.name) } else { String::new() };
                    self.grid.set(r, &sv.loader, copies.iter().map(|c| c.item.clone()).collect());
                    self.found = Some((live, copies));
                }
                None => self.status = "No computer is sharing with this TV. On the computer: Nebula, Settings, Playback, Share with your TV.".into(),
            }
            changed = true;
        }
        changed
    }

    fn draw(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let s = sv.s;
        self.grid.draw(r, t, sv);
        r.fill(0.0, 0.0, 1920.0 * s, 236.0 * s, BLACK);
        crate::point::cover(0.0, 0.0, 1920.0 * s, 236.0 * s);
        theme::header(r, t, s, "My List", "On your computer");
        if let Some((live, _)) = &self.found {
            theme::draw_facts(r, t, s, CONTENT_X, 196.0, &format!("Downloaded on {} \u{b7} they play from there", live.name).to_uppercase(), theme::INK3);
        }
        if !self.status.is_empty() {
            theme::para(r, t, s, CONTENT_X, 290.0, 1300.0, &self.status, theme::INK2, 3);
        }
    }

    fn close(&mut self, r: &mut Renderer) {
        self.grid.close(r);
    }

    fn hover(&mut self, id: u64, _sv: &Services) -> bool {
        self.grid.point(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_home_network_addresses_and_well_formed_copies() {
        assert!(lan("192.168.0.20") && lan("10.0.0.5") && lan("172.20.1.1"));
        assert!(!lan("8.8.8.8") && !lan("172.32.0.1") && !lan("192.168.1") && !lan("example.com"));
        let live = Live { base: "http://192.168.0.20:7788".into(), token: "t k".into(), name: "Laptop".into() };
        let j = json!({ "items": [{ "key": "0123456789abcdef", "id": "tt0816692", "type": "movie", "name": "Interstellar", "ext": ".mkv", "subs": [{ "i": 0, "ext": ".srt", "lang": "en" }] }, { "key": "short", "id": "x", "type": "movie", "ext": ".mkv" }] });
        let c = copies(&j, &live);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].stream.url, "http://192.168.0.20:7788/relay/dl/0123456789abcdef/video.mkv?k=t%20k");
        assert_eq!(c[0].stream.subs[0].1, "http://192.168.0.20:7788/relay/dl/0123456789abcdef/sub/0.srt?k=t%20k");
    }
}

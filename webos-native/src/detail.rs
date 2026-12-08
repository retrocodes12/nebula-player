//! A title's page, laid out as the web player's: the backdrop across the top,
//! the title over it, what it is, Play and My List, its genres and cast, and
//! for a series its seasons and episodes below.
mod look;
pub use look::date_words;
mod pointer;
pub mod trailer;

use crate::addon::{self, Episode, Item, Meta};
use crate::mylist;
use crate::pics::Pics;
use crate::player::clock;
use crate::progress::{self, Watch};
use crate::render::Renderer;
use crate::streams::Streams;
use crate::text::Text;
use crate::ui::{Button, Nav, Screen, Services};
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver};

const BACKDROP: u64 = 1;
const LOGO: u64 = 2;
const THUMB: u64 = 1000;
/// An episode's row (`html.tv .eplist .stream`: 18 px padding round a 126 px picture).
const EP_H: f32 = 162.5;

#[derive(PartialEq, Clone, Copy)]
enum Zone {
    /// The round back button at the top.
    Back,
    /// The button row (`Detail::buttons`).
    Buttons(usize),
    /// One of the five stars.
    Stars(usize),
    /// A name in the cast: its place.
    Cast(usize),
    Seasons,
    Episodes,
}

/// The og's buttons under the story, in its order.
#[derive(PartialEq, Clone, Copy, Debug)]
enum Btn {
    Play,
    Surprise,
    Trailer,
    List,
    /// Recommend to a friend (signed in).
    Recommend,
}

/// Where the page's parts were last laid out (page units, before it scrolls).
#[derive(Default, Clone, Copy)]
pub(super) struct Ys {
    pub buttons: f32,
    pub stars: f32,
    pub cast: f32,
    pub seasons: f32,
    pub list: f32,
}

pub struct Detail {
    item: Item,
    meta: Option<Meta>,
    rx: Receiver<Option<Meta>>,
    waiting: bool,
    pics: Pics,
    zone: Zone,
    seasons: Vec<u32>,
    season: usize,
    episode: usize,
    scroll: f32,
    /// How fast `scroll` is moving (its spring).
    glide: f32,
    target: f32,
    title: Vec<String>,
    about: Vec<String>,
    overviews: HashMap<usize, Vec<String>>,
    laid_out: bool,
    /// What Play does: the episode to open (its place in the whole list) and the button's words.
    next: (Option<usize>, String),
    looked: f32,
    listed: bool,
    /// The trailer's panel, while it is up.
    trailer: Option<trailer::Shown>,
    ys: Ys,
    /// Surprise me's last pick (never the same twice running).
    surprised: Option<usize>,
    /// A held OK's actions: on an episode (its place in the whole list) or, None, on Play for the film.
    sheet: Option<(crate::sheet::Sheet, Option<usize>)>,
    /// Recommend: the friends being read, then the sheet to pick one from (with them).
    rec_rx: Option<std::sync::mpsc::Receiver<Option<Vec<serde_json::Value>>>>,
    rec: Option<(crate::sheet::Sheet, Vec<serde_json::Value>)>,
    note: (String, f32),
}

/// What a held OK offers on an episode or on Play (the web player's episode sheet).
const ACT_PLAY: u8 = 1;
const ACT_OVER: u8 = 2;
const ACT_WATCHED: u8 = 3;
const ACT_UNWATCHED: u8 = 4;

/// The seasons of a list of episodes, in the order they appear.
pub fn seasons_of(episodes: &[Episode]) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::new();
    for e in episodes {
        if !out.contains(&e.season) {
            out.push(e.season);
        }
    }
    out
}

fn season_name(n: u32) -> String {
    if n == 0 {
        "Specials".into()
    } else {
        format!("Season {n}")
    }
}

impl Detail {
    pub fn new(item: Item, sv: &Services) -> Detail {
        let (tx, rx) = channel();
        addon::fetch_meta(sv.agent.clone(), sv.addons.clone(), item.clone(), tx);
        let mut pics = Pics::new(&sv.loader);
        pics.want(BACKDROP, &item.background, (1280.0 * sv.s) as u32, (720.0 * sv.s) as u32);
        let listed = sv.library.lock().is_ok_and(|doc| mylist::contains(&doc, &item.kind, &item.id));
        crate::ratings::load(&sv.agent);
        Detail { item, meta: None, rx, waiting: true, pics, zone: Zone::Buttons(0), seasons: Vec::new(), season: 0, episode: 0, scroll: 0.0, glide: 0.0, target: 0.0, title: Vec::new(), about: Vec::new(), overviews: HashMap::new(), laid_out: false, next: (None, "Play".into()), looked: -10.0, listed, trailer: None, ys: Ys::default(), surprised: None, sheet: None, rec_rx: None, rec: None, note: (String::new(), 0.0) }
    }

    /// The episodes of the chosen season, with their place in the whole list.
    fn shown(&self) -> Vec<(usize, &Episode)> {
        let Some(season) = self.seasons.get(self.season) else { return Vec::new() };
        self.meta.iter().flat_map(|m| m.episodes.iter().enumerate()).filter(|(_, e)| e.season == *season).collect()
    }

    /// What Play should open, from where the viewer stopped: a film goes on from
    /// its second; a show goes on with the episode in progress, or the one after
    /// the last finished, or the first of the chosen season.
    fn plan(&self, sv: &Services) -> (Option<usize>, String) {
        let Ok(doc) = sv.progress.lock() else { return (None, "Play".into()) };
        let eps = self.meta.as_ref().map(|m| m.episodes.as_slice()).unwrap_or(&[]);
        if eps.is_empty() {
            return match progress::resume_at(&doc, &self.item.kind, &self.item.id) {
                Some(secs) => (None, format!("Resume from {}", clock((secs * 1000.0) as i64))),
                None => (None, "Play".into()),
            };
        }
        let words = |verb: &str, e: &Episode| format!("{verb} S{}E{}", e.season, e.number);
        if let Some((id, done)) = progress::last_episode(&doc, &self.item.kind, &self.item.id) {
            if let Some(at) = eps.iter().position(|e| e.id == id) {
                if !done {
                    return (Some(at), words("Resume", &eps[at]));
                }
                if let Some(next) = eps.get(at + 1).filter(|e| e.season != 0) {
                    return (Some(at + 1), words("Play", next));
                }
            }
        }
        match self.shown().first() {
            Some((at, e)) => (Some(*at), words("Play", e)),
            None => (None, "Play".into()),
        }
    }

    /// The og's buttons for this title: Play, Surprise me (a show), Trailer (when there is one), My List.
    fn buttons(&self) -> Vec<Btn> {
        let mut v = vec![Btn::Play];
        if self.meta.as_ref().is_some_and(|m| !m.episodes.is_empty()) {
            v.push(Btn::Surprise);
        }
        if self.trailer_id().is_some() {
            v.push(Btn::Trailer);
        }
        v.push(Btn::List);
        if crate::account::load_creds().is_some() {
            v.push(Btn::Recommend);
        }
        v
    }

    /// Surprise me: a random aired episode of the regular seasons (specials only when that is all there is), never
    /// the same one twice running.
    fn surprise(&mut self) -> Option<usize> {
        let eps = self.meta.as_ref().map(|m| m.episodes.as_slice()).unwrap_or(&[]);
        let today = crate::ui::today();
        let aired: Vec<usize> = (0..eps.len()).filter(|i| eps[*i].released.is_empty() || eps[*i].released.as_str() <= today.as_str()).collect();
        let regular: Vec<usize> = aired.iter().copied().filter(|i| eps[*i].season != 0).collect();
        let pool: Vec<usize> = if regular.is_empty() { aired } else { regular };
        let pool: Vec<usize> = if pool.len() > 1 { pool.into_iter().filter(|i| Some(*i) != self.surprised).collect() } else { pool };
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos() as usize);
        let pick = pool.get(nanos % pool.len().max(1)).copied();
        self.surprised = pick;
        pick
    }

    fn open_streams(&self, sv: &Services) -> Nav {
        let pick = if self.zone == Zone::Episodes { self.shown().get(self.episode).map(|(at, _)| *at) } else { self.plan(sv).0 };
        self.open_episode(sv, pick)
    }

    fn open_episode(&self, sv: &Services, at: Option<usize>) -> Nav {
        match self.episode_streams(sv, at) {
            Some(streams) => Nav::Push(Box::new(streams)),
            None => Nav::Stay,
        }
    }

    /// The streams page for an episode (its place in the whole list) or, None, the film.
    fn episode_streams(&self, sv: &Services, at: Option<usize>) -> Option<Streams> {
        let all = self.meta.as_ref().map(|m| m.episodes.as_slice()).unwrap_or(&[]);
        let pick = at.and_then(|at| all.get(at));
        // Under the title on the streams page: the episode, or the film's genres and year.
        let (id, line, episode) = match pick {
            Some(e) => (e.id.clone(), format!("S{}E{} • {}", e.season, e.number, e.title), format!("S{}E{} · {}", e.season, e.number, e.title)),
            None if self.item.kind == "series" && self.waiting => return None,
            None => {
                let mut parts: Vec<String> = self.meta.iter().flat_map(|m| m.genres.iter().take(3).cloned()).collect();
                parts.extend(Some(self.item.year.clone()).filter(|y| !y.is_empty()));
                (self.item.id.clone(), parts.join(" • "), String::new())
            }
        };
        let watch = Watch { kind: self.item.kind.clone(), id, name: self.item.name.clone(), poster: self.item.poster.clone(), back: self.item.background.clone() };
        // An episode takes the show along, so the player can move on to the next one.
        let series = pick.map(|_| std::sync::Arc::new(crate::play::Series { episodes: all.to_vec() }));
        Some(Streams::new(watch, &line, &episode, series, sv))
    }

    /// Recommend: reads the friends (only mutual ones can be sent to), then offers them in a sheet.
    fn recommend_ask(&mut self, sv: &Services) {
        let (tx, rx) = std::sync::mpsc::channel();
        let agent = sv.agent.clone();
        std::thread::spawn(move || {
            let list = crate::account::api::get(&agent, "/v1/social/friends", true).and_then(|v| v["friends"].as_array().cloned()).map(|l| l.into_iter().filter(|f| f["pending"] != true).collect());
            let _ = tx.send(list);
        });
        self.rec_rx = Some(rx);
    }

    fn recommend_key(&mut self, b: Button, sv: &Services) {
        let Some((sheet, list)) = &mut self.rec else { return };
        let to = match sheet.key(b) {
            crate::sheet::Pick::Stay => return,
            crate::sheet::Pick::Closed => None,
            crate::sheet::Pick::Chose(i) => list.get(i as usize).cloned(),
        };
        self.rec = None;
        let Some(f) = to else { return };
        let mut body = crate::friends::friend_ref(&f);
        body["item"] = serde_json::json!({ "type": self.item.kind, "id": self.item.id, "name": self.item.name, "poster": self.item.poster });
        body["note"] = serde_json::json!("");
        let agent = sv.agent.clone();
        std::thread::spawn(move || {
            if let Err((st, w)) = crate::account::api::send(&agent, "POST", "/v1/social/recommend", &body) {
                crate::log(&format!("recommend: not sent ({st} {w})"));
            }
        });
        self.note = (format!("Recommended to {}.", crate::friends::label(&f)), sv.now + 4.0);
    }

    /// The title or episode a held OK is on: (its place among the episodes, or None for the film; its record id).
    fn held(&self, sv: &Services) -> Option<(Option<usize>, String)> {
        match self.zone {
            Zone::Episodes => self.shown().get(self.episode).map(|(at, e)| (Some(*at), e.id.clone())),
            Zone::Buttons(i) if self.buttons().get(i) == Some(&Btn::Play) => match self.plan(sv).0 {
                Some(at) => self.meta.as_ref().and_then(|m| m.episodes.get(at)).map(|e| (Some(at), e.id.clone())),
                None if !self.waiting || self.item.kind != "series" => Some((None, self.item.id.clone())),
                None => None,
            },
            _ => None,
        }
    }

    fn open_sheet(&mut self, sv: &Services) {
        let Some((at, id)) = self.held(sv) else { return };
        let kind = self.item.kind.clone();
        let doc = sv.progress.lock().map(|d| d.clone()).unwrap_or_default();
        let rec = &doc[progress::key(&kind, &id)];
        let (part, done) = (progress::resumable(rec), rec["done"].as_bool() == Some(true) && rec["dismissed"].as_bool() != Some(true));
        let mut items = Vec::new();
        if part {
            items.push(("Resume".to_string(), ACT_PLAY, false));
            items.push(("Start over".to_string(), ACT_OVER, false));
        } else {
            items.push(("Play".to_string(), ACT_PLAY, false));
        }
        if !done {
            items.push(("Mark as watched".to_string(), ACT_WATCHED, false));
        }
        // Two names for one act on purpose: against a tick it is "not watched"; against a part-way one it throws a
        // place away, and says so (the web player's wording).
        if done || part {
            items.push((if done { "Mark as not watched" } else { "Forget my place" }.to_string(), ACT_UNWATCHED, false));
        }
        let ep = at.and_then(|at| self.meta.as_ref().and_then(|m| m.episodes.get(at)));
        let (title, sub) = match ep {
            Some(e) => (if e.title.is_empty() { format!("Episode {}", e.number) } else { e.title.clone() }, format!("S{} E{} · {}", e.season, e.number, self.item.name)),
            None => (self.item.name.clone(), self.item.year.clone()),
        };
        self.sheet = Some((crate::sheet::Sheet::new(&title, &sub, items), at));
    }

    fn sheet_key(&mut self, b: Button, sv: &Services) -> Nav {
        let Some((sheet, at)) = &mut self.sheet else { return Nav::Stay };
        let at = *at;
        let action = match sheet.key(b) {
            crate::sheet::Pick::Stay => return Nav::Stay,
            crate::sheet::Pick::Closed => None,
            crate::sheet::Pick::Chose(a) => Some(a),
        };
        self.sheet = None;
        let id = match at.and_then(|at| self.meta.as_ref().and_then(|m| m.episodes.get(at))) {
            Some(e) => e.id.clone(),
            None => self.item.id.clone(),
        };
        let kind = self.item.kind.clone();
        match action {
            Some(ACT_PLAY) => return self.open_episode(sv, at),
            // the streams page plays its pick from the beginning
            Some(ACT_OVER) => return self.episode_streams(sv, at).map_or(Nav::Stay, |s| Nav::Push(Box::new(s.start_over()))),
            Some(ACT_WATCHED) => progress::mark_watched(&sv.agent, &sv.progress, &kind, &id),
            Some(ACT_UNWATCHED) => progress::mark_unwatched(&sv.agent, &sv.progress, &kind, &id),
            _ => {}
        }
        // Play's words and the ticks follow at once.
        self.next = self.plan(sv);
        Nav::Stay
    }

    fn trailer_id(&self) -> Option<String> {
        self.meta.as_ref().and_then(|m| m.trailer.clone())
    }

    /// The names shown under CAST (the og's first ten).
    fn cast(&self) -> Vec<String> {
        self.meta.as_ref().map_or(Vec::new(), |m| m.cast.iter().take(10).cloned().collect())
    }

    /// The og scrolls what has the focus into sight: the top of the page for the buttons and the stars, the
    /// cast's foot to the screen's, the seasons to 516 px with the episodes under them, an episode's foot to 1069.
    fn retarget(&mut self) {
        let y = self.ys;
        let seasons = if self.seasons.len() > 1 { y.seasons } else { y.list - 10.0 };
        self.target = match self.zone {
            Zone::Back | Zone::Buttons(_) | Zone::Stars(_) => 0.0,
            Zone::Cast(_) => (y.cast + 190.0 - 1080.0).max(0.0),
            Zone::Seasons => (seasons - 516.0).max(0.0),
            Zone::Episodes => (seasons - 516.0).max(y.list + (self.episode + 1) as f32 * EP_H - 1069.0).max(0.0),
        };
    }

    /// Below the buttons and the stars: the cast, or the seasons, or the episodes.
    fn below_stars(&self, count: usize) -> Option<Zone> {
        if !self.cast().is_empty() {
            Some(Zone::Cast(0))
        } else if self.seasons.len() > 1 {
            Some(Zone::Seasons)
        } else {
            (count > 0).then_some(Zone::Episodes)
        }
    }
}

impl Screen for Detail {
    fn tab(&self) -> crate::rail::Tab {
        crate::rail::Tab::Inherit
    }

    fn key(&mut self, b: Button, sv: &Services) -> Nav {
        if self.sheet.is_some() {
            return self.sheet_key(b, sv);
        }
        if self.rec.is_some() {
            self.recommend_key(b, sv);
            return Nav::Stay;
        }
        if b == Button::Hold {
            self.open_sheet(sv);
            return Nav::Stay;
        }
        if self.trailer.is_some() {
            if matches!(b, Button::Back | Button::Exit | Button::Ok) {
                self.trailer = None;
            }
            return Nav::Stay;
        }
        let count = self.shown().len();
        let buttons = self.buttons();
        match (self.zone, b) {
            (_, Button::Back | Button::Exit) => return Nav::Pop,
            (Zone::Back, Button::Ok) => return Nav::Pop,
            (Zone::Back, Button::Down) => self.zone = Zone::Buttons(0),
            (Zone::Back, Button::Left) => return Nav::Rail,
            (Zone::Episodes, Button::Ok) => return self.open_streams(sv),
            (Zone::Buttons(i), Button::Ok) => match buttons.get(i) {
                Some(Btn::Play) => return self.open_streams(sv),
                Some(Btn::Surprise) => {
                    let pick = self.surprise();
                    return self.open_episode(sv, pick);
                }
                Some(Btn::Trailer) => {
                    self.trailer = self.trailer_id().map(|id| trailer::show(&id));
                    return Nav::Stay;
                }
                Some(Btn::List) => self.listed = mylist::toggle(&sv.agent, &sv.library, &self.item),
                Some(Btn::Recommend) => self.recommend_ask(sv),
                None => {}
            },
            (Zone::Buttons(i), Button::Right) if i + 1 < buttons.len() => self.zone = Zone::Buttons(i + 1),
            (Zone::Buttons(i), Button::Left) if i > 0 => self.zone = Zone::Buttons(i - 1),
            (Zone::Buttons(_) | Zone::Stars(0) | Zone::Cast(0) | Zone::Episodes, Button::Left) => return Nav::Rail,
            (Zone::Seasons, Button::Left) if self.season == 0 => return Nav::Rail,
            (Zone::Buttons(_), Button::Up) => self.zone = Zone::Back,
            (Zone::Buttons(_), Button::Down) if self.meta.is_some() => self.zone = Zone::Stars(0),
            (Zone::Stars(i), Button::Right) if i < 4 => self.zone = Zone::Stars(i + 1),
            (Zone::Stars(i), Button::Left) if i > 0 => self.zone = Zone::Stars(i - 1),
            (Zone::Stars(_), Button::Up) => self.zone = Zone::Buttons(0),
            (Zone::Stars(i), Button::Ok) => {
                let now = crate::ratings::of(&self.item.kind, &self.item.id);
                let stars = if now as usize == i + 1 { 0 } else { i as u8 + 1 };
                crate::ratings::set(&sv.agent, &self.item, stars);
            }
            (Zone::Stars(_), Button::Down) => match self.below_stars(count) {
                Some(z) => {
                    self.zone = z;
                    self.episode = 0;
                }
                None => return Nav::Stay,
            },
            (Zone::Cast(i), Button::Right) if i + 1 < self.cast().len() => self.zone = Zone::Cast(i + 1),
            (Zone::Cast(i), Button::Left) if i > 0 => self.zone = Zone::Cast(i - 1),
            (Zone::Cast(_), Button::Up) => self.zone = Zone::Stars(0),
            (Zone::Cast(i), Button::Ok) => {
                let name = self.cast().get(i).cloned().unwrap_or_default();
                let tt = self.item.id.split(':').next().unwrap_or("").to_string();
                return Nav::Push(Box::new(crate::person::Person::new(&name, &tt, sv)));
            }
            (Zone::Cast(_), Button::Down) if self.seasons.len() > 1 => self.zone = Zone::Seasons,
            (Zone::Cast(_) | Zone::Seasons, Button::Down) if count > 0 => {
                self.zone = Zone::Episodes;
                self.episode = 0;
            }
            (Zone::Seasons, Button::Up) => self.zone = if self.cast().is_empty() { Zone::Stars(0) } else { Zone::Cast(0) },
            (Zone::Seasons, Button::Right) if self.season + 1 < self.seasons.len() => self.season += 1,
            (Zone::Seasons, Button::Left) if self.season > 0 => self.season -= 1,
            (Zone::Episodes, Button::Down) if self.episode + 1 < count => self.episode += 1,
            (Zone::Episodes, Button::Up) if self.episode > 0 => self.episode -= 1,
            (Zone::Episodes, Button::Up) => self.zone = if self.seasons.len() > 1 { Zone::Seasons } else if self.cast().is_empty() { Zone::Stars(0) } else { Zone::Cast(0) },
            _ => return Nav::Stay,
        }
        self.retarget();
        Nav::Stay
    }

    fn update(&mut self, dt: f32, sv: &Services) -> bool {
        crate::ui::spring(&mut self.scroll, &mut self.glide, self.target, crate::ui::GLIDE, dt) | self.pics.busy(sv.now)
    }

    fn pump(&mut self, r: &mut Renderer, _t: &mut Text, sv: &Services) -> bool {
        let mut changed = self.pics.pump(r, sv.now, sv.frame);
        if let Some(got) = self.rec_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.rec_rx = None;
            changed = true;
            match got {
                None => self.note = ("Friends is off or could not be read. Turn it on in Library, Friends.".into(), sv.now + 5.0),
                Some(list) if list.is_empty() => self.note = ("No friends to recommend to yet. Add some in Library, Friends.".into(), sv.now + 5.0),
                Some(list) => {
                    let items = list.iter().enumerate().map(|(i, f)| (crate::friends::label(f), i as u8, false)).collect();
                    self.rec = Some((crate::sheet::Sheet::new(&format!("Recommend {}", self.item.name), "To which friend?", items), list));
                }
            }
        }
        if sv.now - self.looked > 2.0 {
            // Where the viewer stopped may have moved on (a player just closed over this page).
            self.looked = sv.now;
            let next = self.plan(sv);
            changed |= next != self.next;
            self.next = next;
        }
        if let Ok(answer) = self.rx.try_recv() {
            self.waiting = false;
            if let Some(meta) = answer {
                // The page opened with what the catalog knew; details may know more.
                if self.item.description.is_empty() {
                    self.item.description = meta.item.description.clone();
                }
                if self.item.year.is_empty() {
                    self.item.year = meta.item.year.clone();
                }
                if self.item.rating.is_empty() {
                    self.item.rating = meta.item.rating.clone();
                }
                if self.item.logo.is_empty() && !meta.item.logo.is_empty() {
                    self.item.logo = meta.item.logo.clone();
                }
                if self.item.background.is_empty() && !meta.item.background.is_empty() {
                    self.item.background = meta.item.background.clone();
                    self.pics.want(BACKDROP, &self.item.background, (1280.0 * sv.s) as u32, (720.0 * sv.s) as u32);
                }
                self.seasons = seasons_of(&meta.episodes);
                self.meta = Some(meta);
                self.laid_out = false;
                // Open on the season the viewer is in.
                self.next = self.plan(sv);
                if let Some(season) = self.next.0.and_then(|at| self.meta.as_ref().and_then(|m| m.episodes.get(at))).map(|e| e.season) {
                    self.season = self.seasons.iter().position(|s| *s == season).unwrap_or(0);
                }
            }
            changed = true;
        }
        changed
    }

    fn draw(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        self.paint(r, t, sv);
        if let Some((sheet, _)) = &self.sheet {
            sheet.draw(r, t, sv.s);
        }
        if let Some((sheet, _)) = &self.rec {
            sheet.draw(r, t, sv.s);
        }
        if sv.now < self.note.1 {
            crate::theme::toast(r, t, sv.s, &self.note.0);
        }
    }

    fn holds(&self) -> bool {
        self.sheet.is_none() && self.trailer.is_none() && match self.zone {
            Zone::Episodes => !self.shown().is_empty(),
            Zone::Buttons(i) => self.buttons().get(i) == Some(&Btn::Play) && self.meta.is_some(),
            _ => false,
        }
    }

    fn close(&mut self, r: &mut Renderer) {
        self.pics.close(r);
    }

    fn hover(&mut self, id: u64, _sv: &Services) -> bool {
        if let Some((sheet, _)) = &mut self.sheet {
            return crate::point::zone(id) == crate::sheet::ZONE && sheet.point(crate::point::n(id));
        }
        self.point_at(id)
    }

    fn click(&mut self, id: Option<u64>, sv: &Services) -> Nav {
        if let Some((sheet, _)) = &mut self.sheet {
            return match id.filter(|id| crate::point::zone(*id) == crate::sheet::ZONE) {
                Some(id) => {
                    sheet.point(crate::point::n(id));
                    self.sheet_key(Button::Ok, sv)
                }
                None => {
                    self.sheet = None;
                    Nav::Stay
                }
            };
        }
        self.click_at(id, sv)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seasons_keep_their_order_and_appear_once() {
        let eps: Vec<Episode> = [1, 1, 2, 2, 0].iter().map(|s| Episode { season: *s, ..Episode::default() }).collect();
        assert_eq!(seasons_of(&eps), vec![1, 2, 0]);
        assert_eq!(season_name(0), "Specials");
        assert_eq!(season_name(3), "Season 3");
    }
}

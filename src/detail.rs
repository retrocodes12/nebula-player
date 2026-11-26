//! A title's page, laid out as the web player's: the backdrop across the top,
//! the title over it, what it is, Play and My List, its genres and cast, and
//! for a series its seasons and episodes below.
mod look;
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
const THUMB: u64 = 1000;
const SEASONS_Y: f32 = 1010.0;
const LIST_Y: f32 = 1092.0;
const EP_H: f32 = 158.0;

#[derive(PartialEq, Clone, Copy)]
enum Zone {
    /// The button row: 0 = Play, 1 = My List, 2 = Trailer (when there is one).
    Buttons(usize),
    /// A name in the cast: its place.
    Cast(usize),
    Seasons,
    Episodes,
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
}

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

/// The line of facts under the title: the years, then how long or how many seasons.
pub fn facts(item: &Item, runtime: &str, seasons: usize) -> String {
    let mut out: Vec<String> = Vec::new();
    out.extend(Some(item.year.clone()).filter(|y| !y.is_empty()));
    if seasons > 0 {
        out.push(format!("{seasons} SEASON{}", if seasons == 1 { "" } else { "S" }));
    } else if !runtime.is_empty() {
        out.push(runtime.to_uppercase());
    }
    out.join(" · ")
}

impl Detail {
    pub fn new(item: Item, sv: &Services) -> Detail {
        let (tx, rx) = channel();
        addon::fetch_meta(sv.agent.clone(), sv.addons.clone(), item.clone(), tx);
        let mut pics = Pics::new(&sv.loader);
        pics.want(BACKDROP, &item.background, (1280.0 * sv.s) as u32, (720.0 * sv.s) as u32);
        let listed = sv.library.lock().is_ok_and(|doc| mylist::contains(&doc, &item.kind, &item.id));
        Detail { item, meta: None, rx, waiting: true, pics, zone: Zone::Buttons(0), seasons: Vec::new(), season: 0, episode: 0, scroll: 0.0, glide: 0.0, target: 0.0, title: Vec::new(), about: Vec::new(), overviews: HashMap::new(), laid_out: false, next: (None, "Play".into()), looked: -10.0, listed, trailer: None }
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

    fn open_streams(&self, sv: &Services) -> Nav {
        let shown = self.shown();
        let all = self.meta.as_ref().map(|m| m.episodes.as_slice()).unwrap_or(&[]);
        let pick = if self.zone == Zone::Episodes { shown.get(self.episode).map(|(_, e)| *e) } else { self.plan(sv).0.and_then(|at| all.get(at)) };
        // Under the title on the streams page: the episode, or the film's genres and year.
        let (id, line, episode) = match pick {
            Some(e) => (e.id.clone(), format!("S{}E{} • {}", e.season, e.number, e.title), format!("S{}E{} · {}", e.season, e.number, e.title)),
            None if self.item.kind == "series" && self.waiting => return Nav::Stay,
            None => {
                let mut parts: Vec<String> = self.meta.iter().flat_map(|m| m.genres.iter().take(3).cloned()).collect();
                parts.extend(Some(self.item.year.clone()).filter(|y| !y.is_empty()));
                (self.item.id.clone(), parts.join(" • "), String::new())
            }
        };
        let watch = Watch { kind: self.item.kind.clone(), id, name: self.item.name.clone(), poster: self.item.poster.clone(), back: self.item.background.clone() };
        // An episode takes the show along, so the player can move on to the next one.
        let series = pick.map(|_| std::sync::Arc::new(crate::play::Series { episodes: all.to_vec() }));
        Nav::Push(Box::new(Streams::new(watch, &line, &episode, series, sv)))
    }

    fn trailer_id(&self) -> Option<String> {
        self.meta.as_ref().and_then(|m| m.trailer.clone())
    }

    /// The names shown under CAST (five at most).
    fn cast(&self) -> Vec<String> {
        self.meta.as_ref().map_or(Vec::new(), |m| m.cast.iter().take(5).cloned().collect())
    }

    fn retarget(&mut self) {
        self.target = match self.zone {
            Zone::Buttons(_) | Zone::Cast(_) => 0.0,
            Zone::Seasons => SEASONS_Y - 300.0,
            Zone::Episodes => LIST_Y - 250.0 + self.episode as f32 * EP_H,
        };
    }
}

impl Screen for Detail {
    fn key(&mut self, b: Button, sv: &Services) -> Nav {
        if self.trailer.is_some() {
            if matches!(b, Button::Back | Button::Exit | Button::Ok) {
                self.trailer = None;
            }
            return Nav::Stay;
        }
        let count = self.shown().len();
        match (self.zone, b) {
            (_, Button::Back | Button::Exit) => return Nav::Pop,
            (Zone::Buttons(0) | Zone::Episodes, Button::Ok) => return self.open_streams(sv),
            (Zone::Buttons(1), Button::Ok) => self.listed = mylist::toggle(&sv.agent, &sv.library, &self.item),
            (Zone::Buttons(0), Button::Right) => self.zone = Zone::Buttons(1),
            (Zone::Buttons(1), Button::Left) => self.zone = Zone::Buttons(0),
            (Zone::Buttons(1), Button::Right) if self.trailer_id().is_some() => self.zone = Zone::Buttons(2),
            (Zone::Buttons(2), Button::Left) => self.zone = Zone::Buttons(1),
            (Zone::Buttons(2), Button::Ok) => {
                self.trailer = self.trailer_id().map(|id| trailer::show(&id));
                return Nav::Stay;
            }
            (Zone::Buttons(_), Button::Down) if self.cast().len() > 0 => self.zone = Zone::Cast(0),
            (Zone::Cast(i), Button::Right) if i + 1 < self.cast().len() => self.zone = Zone::Cast(i + 1),
            (Zone::Cast(i), Button::Left) if i > 0 => self.zone = Zone::Cast(i - 1),
            (Zone::Cast(_), Button::Up) => self.zone = Zone::Buttons(0),
            (Zone::Cast(i), Button::Ok) => {
                let name = self.cast().get(i).cloned().unwrap_or_default();
                let tt = self.item.id.split(':').next().unwrap_or("").to_string();
                return Nav::Push(Box::new(crate::person::Person::new(&name, &tt, sv)));
            }
            (Zone::Buttons(_) | Zone::Cast(_), Button::Down) if self.seasons.len() > 1 => self.zone = Zone::Seasons,
            (Zone::Buttons(_) | Zone::Cast(_) | Zone::Seasons, Button::Down) if count > 0 => {
                self.zone = Zone::Episodes;
                self.episode = 0;
            }
            (Zone::Seasons, Button::Up) => self.zone = if self.cast().is_empty() { Zone::Buttons(0) } else { Zone::Cast(0) },
            (Zone::Seasons, Button::Right) if self.season + 1 < self.seasons.len() => self.season += 1,
            (Zone::Seasons, Button::Left) if self.season > 0 => self.season -= 1,
            (Zone::Episodes, Button::Down) if self.episode + 1 < count => self.episode += 1,
            (Zone::Episodes, Button::Up) if self.episode > 0 => self.episode -= 1,
            (Zone::Episodes, Button::Up) => self.zone = if self.seasons.len() > 1 { Zone::Seasons } else if self.cast().is_empty() { Zone::Buttons(0) } else { Zone::Cast(0) },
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
    }

    fn close(&mut self, r: &mut Renderer) {
        self.pics.close(r);
    }

    fn hover(&mut self, id: u64, _sv: &Services) -> bool {
        self.point_at(id)
    }

    fn click(&mut self, id: Option<u64>, sv: &Services) -> Nav {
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

    #[test]
    fn the_facts_line_names_seasons_for_a_show_and_the_length_for_a_film() {
        let show = Item { year: "2022".into(), ..Item::default() };
        assert_eq!(facts(&show, "30 min", 5), "2022 · 5 SEASONS");
        assert_eq!(facts(&show, "30 min", 1), "2022 · 1 SEASON");
        assert_eq!(facts(&show, "109 min", 0), "2022 · 109 MIN");
        assert_eq!(facts(&Item::default(), "", 0), "");
    }
}

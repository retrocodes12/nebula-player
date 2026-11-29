//! Discover: one add-on catalog at a time, browsed by type, catalog and genre
//! without typing, as the web player's Search › Discover does. Three selectors
//! sit over a grid of posters; further pages are asked for as the focus nears
//! the end. The pick is kept on this TV, so Discover opens where it was left.
mod choose;

use crate::addon::{self, kind_label, url_part, Addon, Item};
use crate::detail::Detail;
use crate::grid::{Grid, Move, GRID};
use crate::render::Renderer;
use crate::text::{Text, REGULAR, SEMIBOLD};
use crate::theme::{self, INK};
use crate::ui::{px, Button, Nav, Services, CONTENT_X};
use choose::{Chooser, Pressed, Which, LIST};
use serde_json::{json, Value};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

/// The selectors' spots (`point::id(PILLS, n)`).
const PILLS: u64 = 2;
/// Under the section's name (`#discHead`, 46 px down) and the grid (145 px down).
const PILLS_DY: f32 = 46.0;
const GRID_DY: f32 = 145.0;
/// A ceiling, so a huge catalog cannot fill a TV's memory (the web player's).
const MOST: usize = 1000;

/// A catalog Discover can show.
#[derive(Clone, Debug, PartialEq)]
pub struct Opt {
    /// The add-on's place in the list (titles carry it).
    pub addon: usize,
    pub source: String,
    pub base: String,
    pub kind: String,
    pub id: String,
    pub name: String,
    pub genres: Vec<String>,
    /// It hands out further pages.
    pub pages: bool,
}

impl Opt {
    /// Names it among the others (holds the add-on's address: kept on this TV, never logged).
    pub fn key(&self) -> String {
        format!("{}|{}|{}", self.base, self.kind, self.id)
    }
}

/// Every browsable catalog of every add-on, in the add-ons' order.
pub fn options(addons: &[Arc<Addon>]) -> Vec<Opt> {
    let mut out = Vec::new();
    for (ix, a) in addons.iter().enumerate() {
        for (kind, id, name, genres, pages) in a.discoverable() {
            out.push(Opt { addon: ix, source: a.name.clone(), base: a.base.clone(), kind, id, name, genres, pages });
        }
    }
    out
}

/// Where a page of `o` is asked for: narrowed to `genre`, after the first `skip` titles.
pub fn page_url(o: &Opt, genre: Option<&str>, skip: usize) -> String {
    let mut extras = Vec::new();
    if let Some(g) = genre {
        extras.push(format!("genre={}", url_part(g)));
    }
    if skip > 0 {
        extras.push(format!("skip={skip}"));
    }
    let tail = if extras.is_empty() { String::new() } else { format!("/{}", extras.join("&")) };
    format!("{}/catalog/{}/{}{tail}.json", o.base, url_part(&o.kind), url_part(&o.id))
}

/// The catalog and genre to open on: the last pick when it is still offered, else one of the same type, else the first.
pub fn opening(opts: &[Opt], saved: &Value) -> Option<(usize, Option<String>)> {
    let key = saved["key"].as_str().unwrap_or("");
    let kind = saved["type"].as_str().unwrap_or("");
    let at = opts.iter().position(|o| o.key() == key).or_else(|| opts.iter().position(|o| o.kind == kind)).or(if opts.is_empty() { None } else { Some(0) })?;
    let genre = saved["genre"].as_str().filter(|g| opts[at].genres.iter().any(|x| x == g)).map(str::to_string);
    Some((at, genre))
}

fn saved_file() -> std::path::PathBuf {
    crate::account::data_dir().join("discover.json")
}

#[derive(Clone, Copy, PartialEq)]
enum Focus {
    Pill(usize),
    Grid,
}

/// What a press did to the Discover part of the Search page.
pub enum Did {
    Stay,
    /// The focus leaves it upwards (back to Search's own rows).
    Up,
    Nav(Nav),
}

pub struct Discover {
    /// Where the section's name stands on the Search page (before the page scrolls).
    pub top: f32,
    opts: Vec<Opt>,
    /// How many add-ons had answered when `opts` was made.
    seen: usize,
    cur: Option<usize>,
    genre: Option<String>,
    grid: Grid,
    rx: Option<Receiver<Option<Vec<Item>>>>,
    /// Titles the add-on has sent so far (the next page's `skip`).
    fetched: usize,
    ended: bool,
    /// A new pick: the grid is emptied at the next frame (that needs the renderer).
    fresh: bool,
    status: String,
    focus: Focus,
    list: Option<Chooser>,
}

impl Discover {
    pub fn new(sv: &Services) -> Discover {
        let top = 545.0;
        let grid = Grid::new(&sv.loader, 6, CONTENT_X, top + GRID_DY).on_page(1728.0, 1060.0);
        let mut me = Discover { top, opts: Vec::new(), seen: usize::MAX, cur: None, genre: None, grid, rx: None, fetched: 0, ended: true, fresh: false, status: String::new(), focus: Focus::Pill(0), list: None };
        me.refresh(sv);
        me
    }

    /// The add-ons that have answered changed: the catalogs offered are made again.
    fn refresh(&mut self, sv: &Services) {
        if self.seen == sv.addons.len() {
            return;
        }
        self.seen = sv.addons.len();
        let key = self.cur.map(|c| self.opts[c].key());
        self.opts = options(&sv.addons);
        match key {
            Some(k) => self.cur = self.opts.iter().position(|o| o.key() == k),
            None => {
                let saved: Value = std::fs::read(saved_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
                if let Some((at, genre)) = opening(&self.opts, &saved) {
                    self.choose(at, genre, sv);
                }
            }
        }
        if self.opts.is_empty() {
            self.status = if sv.addons_in { "None of your add-ons has a catalog to browse.".into() } else { "Loading…".into() };
        }
    }

    fn choose(&mut self, at: usize, genre: Option<String>, sv: &Services) {
        (self.cur, self.genre) = (Some(at), genre);
        let o = &self.opts[at];
        let _ = std::fs::create_dir_all(crate::account::data_dir());
        let _ = std::fs::write(saved_file(), json!({ "key": o.key(), "type": o.kind, "genre": self.genre.clone().unwrap_or_default() }).to_string());
        // An answer still on its way for the last pick is let go.
        (self.rx, self.fetched, self.ended, self.fresh, self.status) = (None, 0, false, true, "Loading…".into());
        self.ask(sv);
    }

    fn ask(&mut self, sv: &Services) {
        let Some(o) = self.cur.map(|c| &self.opts[c]) else { return };
        let url = page_url(o, self.genre.as_deref(), self.fetched);
        let (tx, rx) = channel();
        let (agent, ix) = (sv.agent.clone(), o.addon);
        std::thread::spawn(move || {
            let _ = tx.send(addon::get_json(&agent, &url).map(|v| addon::parse_items(&v, ix)));
        });
        self.rx = Some(rx);
    }

    fn more(&mut self, sv: &Services) {
        if self.rx.is_none() && !self.ended && self.grid.near_end() {
            self.ask(sv);
        }
    }

    /// What each selector says now.
    fn labels(&self) -> Vec<String> {
        let Some(o) = self.cur.map(|c| &self.opts[c]) else { return Vec::new() };
        let mut out = vec![kind_label(&o.kind), if o.name.is_empty() { "Catalog".into() } else { o.name.clone() }];
        if !o.genres.is_empty() {
            out.push(self.genre.clone().unwrap_or_else(|| "All genres".into()));
        }
        out
    }

    fn open_list(&mut self, n: usize) {
        let Some(cur) = self.cur else { return };
        let o = &self.opts[cur];
        self.list = Some(match n {
            0 => {
                let mut kinds: Vec<String> = Vec::new();
                for x in &self.opts {
                    if !kinds.contains(&x.kind) {
                        kinds.push(x.kind.clone());
                    }
                }
                Chooser::new(Which::Type, kinds.iter().map(|k| (kind_label(k), k.clone())).collect(), &o.kind)
            }
            1 => {
                let same: Vec<&Opt> = self.opts.iter().filter(|x| x.kind == o.kind).collect();
                // Two catalogs of one name are told apart by their add-on.
                let rows = same.iter().map(|x| {
                    let twin = same.iter().any(|y| y.key() != x.key() && y.name == x.name);
                    let name = if x.name.is_empty() { "Catalog".to_string() } else { x.name.clone() };
                    (if twin { format!("{name} \u{b7} {}", x.source) } else { name }, x.key())
                });
                Chooser::new(Which::Catalog, rows.collect(), &o.key())
            }
            _ => {
                let rows = std::iter::once(("All genres".to_string(), String::new())).chain(o.genres.iter().map(|g| (g.clone(), g.clone())));
                Chooser::new(Which::Genre, rows.collect(), self.genre.as_deref().unwrap_or(""))
            }
        });
    }

    fn chose(&mut self, which: Which, value: String, sv: &Services) {
        let Some(cur) = self.cur else { return };
        match which {
            Which::Type => {
                if let Some(at) = self.opts.iter().position(|o| o.kind == value) {
                    self.choose(at, None, sv);
                }
            }
            Which::Catalog => {
                if let Some(at) = self.opts.iter().position(|o| o.key() == value) {
                    self.choose(at, None, sv);
                }
            }
            Which::Genre => self.choose(cur, Some(value).filter(|g| !g.is_empty()), sv),
        }
        // The genre selector comes and goes with the catalog: the focus stays on one that is there.
        self.focus = Focus::Pill(match self.focus {
            Focus::Pill(n) => n.min(self.labels().len().saturating_sub(1)),
            Focus::Grid => 0,
        });
    }

    /// The selectors (`.disc-pills`): the og's chips, the value in bold with a chevron after it.
    fn draw_pills(&self, r: &mut Renderer, t: &mut Text, s: f32, y: f32, on: bool) {
        let mut x = theme::LEFT;
        for (i, label) in self.labels().iter().enumerate() {
            let lit = on && self.focus == Focus::Pill(i) && self.list.is_none();
            let w = t.width(SEMIBOLD, px(theme::SMALL, s), label) / s + 46.0 + 21.0;
            let h = theme::CHIP_H;
            r.rrect(x * s, y * s, w * s, h * s, h / 2.0 * s, theme::FILL);
            if lit {
                r.ring((x - 4.0) * s, (y - 4.0) * s, (w + 8.0) * s, (h + 8.0) * s, (h / 2.0 + 4.0) * s, 4.0 * s, [255, 255, 255, 89]);
            }
            t.draw(r, SEMIBOLD, px(theme::SMALL, s), (x + 23.0) * s, (y + 12.0 + 18.1) * s, label, INK);
            // A chevron drawn, not typed: the TV's fonts have no such glyph.
            let (cx, cy) = (x + w - 30.0, y + h / 2.0);
            r.line((cx - 5.0) * s, (cy - 2.5) * s, cx * s, (cy + 2.5) * s, 2.0 * s, theme::INK2);
            r.line(cx * s, (cy + 2.5) * s, (cx + 5.0) * s, (cy - 2.5) * s, 2.0 * s, theme::INK2);
            crate::point::spot(x * s, y * s, w * s, h * s, crate::point::id(PILLS, i as u64));
            x += w + 16.0;
        }
    }

    /// How far the page has scrolled for the grid.
    pub fn scroll(&self) -> f32 {
        self.grid.scroll()
    }

    /// The focus comes into the section from above, onto its first selector.
    pub fn enter(&mut self) {
        self.focus = Focus::Pill(0);
        self.grid.rest();
    }

    /// The section's list of values is open (it takes every press).
    pub fn choosing(&self) -> bool {
        self.list.is_some()
    }
}

impl Discover {
    pub fn key(&mut self, b: Button, sv: &Services) -> Did {
        if let Some(list) = self.list.as_mut() {
            match list.key(b) {
                Pressed::Stay => {}
                Pressed::Close => self.list = None,
                Pressed::Chose(v) => {
                    let which = list.which;
                    self.list = None;
                    self.chose(which, v, sv);
                }
            }
            return Did::Stay;
        }
        let pills = self.labels().len();
        match self.focus {
            Focus::Pill(n) => match b {
                Button::Left if n == 0 => return Did::Nav(Nav::Rail),
                Button::Left => self.focus = Focus::Pill(n - 1),
                Button::Right if n + 1 < pills => self.focus = Focus::Pill(n + 1),
                Button::Up => return Did::Up,
                Button::Down if !self.grid.is_empty() => {
                    self.focus = Focus::Grid;
                    self.grid.enter();
                }
                Button::Ok if n < pills => self.open_list(n),
                _ => {}
            },
            Focus::Grid => match self.grid.key(b) {
                Move::Open(item) => return Did::Nav(Nav::Push(Box::new(Detail::new(item, sv)))),
                Move::Left => return Did::Nav(Nav::Rail),
                Move::Up => {
                    self.focus = Focus::Pill(0);
                    self.grid.rest();
                }
                Move::Stay => self.more(sv),
            },
        }
        Did::Stay
    }

    pub fn update(&mut self, dt: f32, sv: &Services, on: bool) -> bool {
        self.grid.update(dt, on && self.focus == Focus::Grid && self.list.is_none(), sv)
    }

    pub fn pump(&mut self, r: &mut Renderer, sv: &Services) -> bool {
        let before = (self.opts.len(), self.cur);
        self.refresh(sv);
        let mut changed = before != (self.opts.len(), self.cur);
        if self.fresh {
            self.fresh = false;
            self.grid.set(r, &sv.loader, Vec::new());
            changed = true;
        }
        changed |= self.grid.pump(r, sv);
        if let Some(answer) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.rx = None;
            let first = self.grid.is_empty();
            match answer {
                None => {
                    self.ended = true;
                    if first {
                        self.status = "Could not load this catalog.".into();
                    }
                }
                Some(page) => {
                    self.fetched += page.len();
                    let fresh: Vec<Item> = page.into_iter().filter(|i| !self.grid.has(i)).collect();
                    let pages = self.cur.is_some_and(|c| self.opts[c].pages);
                    self.ended = fresh.is_empty() || !pages || self.grid.len() + fresh.len() >= MOST;
                    if first {
                        self.status = if fresh.is_empty() { "Nothing here.".into() } else { String::new() };
                        self.grid.set(r, &sv.loader, fresh);
                    } else {
                        self.grid.append(fresh);
                    }
                    // A page that does not reach past the screen: the next is asked for now, not at the first move.
                    self.more(sv);
                }
            }
            changed = true;
        }
        changed
    }

    /// Draws the section on the Search page: its name, the selectors, where the titles come from, the grid.
    /// `oy` = the page's scroll; `on` = the focus is in the section.
    pub fn draw(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services, oy: f32, on: bool) {
        let s = sv.s;
        let top = self.top + oy;
        self.grid.place(self.top + GRID_DY);
        self.grid.draw(r, t, sv);
        t.draw(r, crate::text::BOLD, px(26.0, s), theme::LEFT * s, (top + 26.1) * s, "Discover", INK);
        self.draw_pills(r, t, s, top + PILLS_DY, on);
        if let Some(o) = self.cur.map(|c| &self.opts[c]) {
            t.draw(r, REGULAR, px(14.0, s), theme::LEFT * s, (top + 113.0 + 14.1) * s, &format!("{} \u{2022} {}", o.source, kind_label(&o.kind)), theme::INK2);
        }
        if !self.status.is_empty() {
            t.draw(r, REGULAR, px(19.0, s), CONTENT_X * s, (top + GRID_DY + 40.0) * s, &self.status, theme::INK2);
        }
    }

    /// The open list of values, over everything (drawn last).
    pub fn draw_list(&self, r: &mut Renderer, t: &mut Text, s: f32) {
        if let Some(list) = &self.list {
            list.draw(r, t, s);
        }
    }

    pub fn close(&mut self, r: &mut Renderer) {
        self.grid.close(r);
    }

    pub fn hover(&mut self, id: u64, sv: &Services) -> bool {
        let n = crate::point::n(id) as usize;
        if let Some(list) = self.list.as_mut() {
            return crate::point::zone(id) == LIST && list.point(n);
        }
        match crate::point::zone(id) {
            PILLS if self.focus != Focus::Pill(n) => {
                self.focus = Focus::Pill(n);
                true
            }
            GRID => {
                let moved = self.grid.point(id) || self.focus != Focus::Grid;
                self.focus = Focus::Grid;
                self.more(sv);
                moved
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opt(base: &str, kind: &str, id: &str, genres: &[&str]) -> Opt {
        Opt { addon: 0, source: "A".into(), base: base.into(), kind: kind.into(), id: id.into(), name: id.into(), genres: genres.iter().map(|g| g.to_string()).collect(), pages: true }
    }

    #[test]
    fn a_page_is_asked_for_by_genre_and_place() {
        let o = opt("https://a.example/k=1", "movie", "top", &["Science Fiction"]);
        assert_eq!(page_url(&o, None, 0), "https://a.example/k=1/catalog/movie/top.json");
        assert_eq!(page_url(&o, Some("Science Fiction"), 0), "https://a.example/k=1/catalog/movie/top/genre=Science%20Fiction.json");
        assert_eq!(page_url(&o, Some("Action & Adventure"), 100), "https://a.example/k=1/catalog/movie/top/genre=Action%20%26%20Adventure&skip=100.json");
        assert_eq!(page_url(&o, None, 50), "https://a.example/k=1/catalog/movie/top/skip=50.json");
    }

    #[test]
    fn discover_opens_on_the_last_pick_while_it_is_offered() {
        let opts = vec![opt("a", "movie", "top", &["Drama"]), opt("a", "series", "top", &[]), opt("b", "series", "new", &["Drama"])];
        assert_eq!(opening(&opts, &json!({"key": "b|series|new", "type": "series", "genre": "Drama"})), Some((2, Some("Drama".into()))));
        // The add-on is gone: the same type; a genre that catalog does not have is let go.
        assert_eq!(opening(&opts, &json!({"key": "gone|series|x", "type": "series", "genre": "Drama"})), Some((1, None)));
        assert_eq!(opening(&opts, &Value::Null), Some((0, None)));
        assert_eq!(opening(&[], &Value::Null), None);
    }
}

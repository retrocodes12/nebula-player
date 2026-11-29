//! Search, the og's way on a TV (`#view-search`): the page's title, the search
//! field, and under it — while nothing is typed — the recent searches, the add-ons
//! one search covers (each a way into its catalogs) and Discover; once something
//! is typed, what the add-ons find. A native app has no system keyboard, so OK on
//! the field opens the app's own keyboard along the foot of the screen.
use crate::addon::{self, kind_label, Item, More};
use crate::detail::Detail;
use crate::discover::{Did, Discover};
use crate::grid::{Grid, Move};
use crate::render::{Renderer, BLACK, WHITE};
use crate::text::{Text, MEDIUM, MONO_WIDE, REGULAR, SEMIBOLD};
use crate::theme::{self, INK, INK2, INK3, LEFT};
use crate::ui::{px, Button, Nav, Screen, Services, CONTENT_X};
use std::sync::mpsc::{channel, Receiver};

const ROWS: [&str; 3] = ["ABCDEFGHIJKLM", "NOPQRSTUVWXYZ", "1234567890"];
const WIDE: [&str; 4] = ["Space", "Delete", "Clear", "Done"];
/// The keyboard along the foot: its keys, how far apart, where its rows start.
const KEY_W: f32 = 96.0;
const KEY_PITCH: f32 = 104.0;
const KEYS_TOP: f32 = 690.0;
const ROW_PITCH: f32 = 88.0;
/// How long the keyboard must rest before the add-ons are asked.
const REST: f32 = 0.7;
/// The field (`#globalSearch`) and where the page's own rows start under it.
const FIELD_Y: f32 = 107.0;
const BELOW_Y: f32 = 228.0;
const MOST_RECENT: usize = 8;
/// A line of wrapped chips (47 tall, 8 between lines).
const CHIP_LINE: f32 = 55.0;

/// Pointer spots.
const KEYS: u64 = 2;
const FIELD: u64 = 4;
const RECENT: u64 = 5;
const CLEAR: u64 = 6;
const ADDON: u64 = 7;

#[derive(Clone, Copy, PartialEq)]
enum Spot {
    Field,
    Recent(usize),
    Clear,
    Addon(usize),
    Disc,
    Results,
}

pub struct Search {
    query: String,
    /// The keyboard is open, and its lit key.
    keyboard: bool,
    kx: usize,
    ky: usize,
    spot: Spot,
    grid: Grid,
    disc: Discover,
    recent: Vec<String>,
    /// The add-on chips wrap onto this many lines (`.chips` wraps): Discover stands under the last.
    chip_lines: usize,
    rx: Option<Receiver<Vec<Item>>>,
    due: Option<f32>,
    asked: String,
    status: String,
}

/// What a press of OK on the keyboard does to the query (row 3 = Space, Delete, Clear, Done).
pub fn typed(query: &str, kx: usize, ky: usize) -> String {
    let mut q = query.to_string();
    match ky {
        0..=2 => q.extend(ROWS[ky].chars().nth(kx)),
        _ => match kx {
            0 if !q.is_empty() && !q.ends_with(' ') => q.push(' '),
            1 => {
                q.pop();
            }
            2 => q.clear(),
            _ => {}
        },
    }
    q
}

fn recent_file() -> std::path::PathBuf {
    crate::account::data_dir().join("search_recent.json")
}

/// The searches made on this TV, newest first (the og keeps them per device too).
fn load_recent() -> Vec<String> {
    std::fs::read(recent_file()).ok().and_then(|b| serde_json::from_slice::<Vec<String>>(&b).ok()).unwrap_or_default().into_iter().take(MOST_RECENT).collect()
}

fn save_recent(list: &[String]) {
    let _ = std::fs::write(recent_file(), serde_json::to_string(list).unwrap_or_default());
}

/// Where chips with these words go when they wrap within the page's 1728 px: (line, left edge) each.
fn chip_rows<'a>(t: &mut Text, s: f32, words: impl Iterator<Item = &'a str>) -> Vec<(usize, f32)> {
    let (mut row, mut x, mut out) = (0, LEFT, Vec::new());
    for w in words {
        let cw = theme::chip_w(t, s, w);
        if x > LEFT && x + cw > LEFT + 1728.0 {
            (row, x) = (row + 1, LEFT);
        }
        out.push((row, x));
        x += cw + 16.0;
    }
    out
}

/// `q` put first among the recent searches (once, case aside).
pub fn noted(list: &[String], q: &str) -> Vec<String> {
    let mut out = vec![q.to_string()];
    out.extend(list.iter().filter(|x| !x.eq_ignore_ascii_case(q)).cloned());
    out.truncate(MOST_RECENT);
    out
}

impl Search {
    pub fn new(sv: &Services) -> Search {
        let grid = Grid::new(&sv.loader, 6, CONTENT_X, BELOW_Y).on_page(1728.0, 1060.0);
        let mut me = Search { query: String::new(), keyboard: false, kx: 0, ky: 0, spot: Spot::Field, grid, disc: Discover::new(sv), recent: load_recent(), chip_lines: 1, rx: None, due: None, asked: String::new(), status: String::new() };
        me.place_disc();
        me
    }

    /// Where the idle rows stand: the recent searches (when there are some), then the add-ons.
    fn addons_y(&self) -> f32 {
        if self.recent.is_empty() { BELOW_Y } else { BELOW_Y + 131.0 }
    }

    fn place_disc(&mut self) {
        self.disc.top = self.addons_y() + 186.0 + (self.chip_lines.max(1) - 1) as f32 * CHIP_LINE;
    }

    fn idle(&self) -> bool {
        self.query.trim().is_empty()
    }

    /// The page's scroll: Discover's or the results' grid brings its lit row into sight.
    fn page_scroll(&self) -> f32 {
        if self.idle() { self.disc.scroll() } else { self.grid.scroll() }
    }

    /// Down from the field: the first of the rows under it.
    fn below_field(&self, sv: &Services) -> Spot {
        if !self.idle() {
            return if self.grid.is_empty() { Spot::Field } else { Spot::Results };
        }
        if !self.recent.is_empty() {
            Spot::Recent(0)
        } else if !sv.addons.is_empty() {
            Spot::Addon(0)
        } else {
            Spot::Disc
        }
    }

    fn open_addon(&self, i: usize, sv: &Services) -> Nav {
        let Some(a) = sv.addons.get(i) else { return Nav::Stay };
        let Some((kind, id, name)) = a.browsable().into_iter().next() else { return Nav::Stay };
        let more = More { base: a.base.clone(), kind: kind.clone(), id, addon: i };
        Nav::Push(Box::new(crate::catalog::Catalog::new(&format!("{name} \u{b7} {}", kind_label(&kind)), more, sv)))
    }

    /// The search is kept among the recent ones (when it found something: a title opened from it, or Done).
    fn remember(&mut self) {
        let q = self.query.trim().to_string();
        if q.chars().count() >= 2 && !self.grid.is_empty() {
            self.recent = noted(&self.recent, &q);
            save_recent(&self.recent);
            self.place_disc();
        }
    }

    fn keyboard_key(&mut self, b: Button, sv: &Services) {
        let len = |ky: usize| if ky < 3 { ROWS[ky].len() } else { WIDE.len() };
        match b {
            Button::Back | Button::Exit => self.keyboard = false,
            Button::Left if self.kx > 0 => self.kx -= 1,
            Button::Right if self.kx + 1 < len(self.ky) => self.kx += 1,
            Button::Up if self.ky > 0 => {
                self.kx = if self.ky == 3 { self.kx * 13 / 4 + 1 } else { self.kx };
                self.ky -= 1;
                self.kx = self.kx.min(len(self.ky) - 1);
            }
            Button::Down if self.ky < 3 => {
                self.ky += 1;
                self.kx = if self.ky == 3 { (self.kx * 4 / 13).min(3) } else { self.kx.min(len(self.ky) - 1) };
            }
            Button::Ok if self.ky == 3 && self.kx == 3 => {
                self.keyboard = false;
                self.remember();
            }
            Button::Ok => {
                self.query = typed(&self.query, self.kx, self.ky);
                self.due = Some(sv.now + REST);
            }
            _ => {}
        }
    }
}

impl Screen for Search {
    fn tab(&self) -> crate::rail::Tab {
        crate::rail::Tab::Here(crate::rail::Entry::Search)
    }

    fn key(&mut self, b: Button, sv: &Services) -> Nav {
        if self.keyboard {
            self.keyboard_key(b, sv);
            return Nav::Stay;
        }
        if self.spot == Spot::Disc && self.idle() {
            return match self.disc.key(b, sv) {
                Did::Stay => Nav::Stay,
                Did::Nav(nav) => nav,
                Did::Up => {
                    self.spot = if sv.addons.is_empty() { Spot::Field } else { Spot::Addon(0) };
                    Nav::Stay
                }
            };
        }
        if matches!(b, Button::Back | Button::Exit) {
            return Nav::Pop;
        }
        let addons = sv.addons.len();
        match (self.spot, b) {
            (Spot::Results, _) => match self.grid.key(b) {
                Move::Open(item) => {
                    self.remember();
                    return Nav::Push(Box::new(Detail::new(item, sv)));
                }
                Move::Left => return Nav::Rail,
                Move::Up => {
                    self.spot = Spot::Field;
                    self.grid.rest();
                }
                Move::Stay => {}
            },
            (Spot::Field, Button::Ok) => {
                self.keyboard = true;
                (self.kx, self.ky) = (0, 0);
            }
            (Spot::Field, Button::Down) => {
                self.spot = self.below_field(sv);
                if self.spot == Spot::Results {
                    self.grid.enter();
                }
            }
            (Spot::Field | Spot::Recent(0) | Spot::Addon(0), Button::Left) => return Nav::Rail,
            (Spot::Recent(i), Button::Left) => self.spot = Spot::Recent(i - 1),
            (Spot::Recent(i), Button::Right) if i + 1 < self.recent.len() => self.spot = Spot::Recent(i + 1),
            (Spot::Recent(_), Button::Right) => self.spot = Spot::Clear,
            (Spot::Recent(_) | Spot::Clear, Button::Up) => self.spot = Spot::Field,
            (Spot::Recent(_) | Spot::Clear, Button::Down) if addons > 0 => self.spot = Spot::Addon(0),
            (Spot::Recent(_) | Spot::Clear, Button::Down) => self.spot = Spot::Disc,
            (Spot::Clear, Button::Left) => self.spot = Spot::Recent(self.recent.len().saturating_sub(1)),
            (Spot::Recent(i), Button::Ok) => {
                self.query = self.recent.get(i).cloned().unwrap_or_default();
                self.due = Some(sv.now);
                self.spot = Spot::Field;
            }
            (Spot::Clear, Button::Ok) => {
                self.recent.clear();
                save_recent(&self.recent);
                self.place_disc();
                self.spot = if addons > 0 { Spot::Addon(0) } else { Spot::Field };
            }
            (Spot::Addon(i), Button::Left) => self.spot = Spot::Addon(i - 1),
            (Spot::Addon(i), Button::Right) if i + 1 < addons => self.spot = Spot::Addon(i + 1),
            (Spot::Addon(_), Button::Up) => self.spot = if self.recent.is_empty() { Spot::Field } else { Spot::Recent(0) },
            (Spot::Addon(_), Button::Down) => {
                self.spot = Spot::Disc;
                self.disc.enter();
            }
            (Spot::Addon(i), Button::Ok) => return self.open_addon(i, sv),
            _ => {}
        }
        Nav::Stay
    }

    fn update(&mut self, dt: f32, sv: &Services) -> bool {
        if self.due.is_some_and(|at| sv.now >= at) {
            self.due = None;
            let q = self.query.trim().to_lowercase();
            if q.len() >= 2 && q != self.asked {
                let (tx, rx) = channel();
                addon::search(sv.agent.clone(), &sv.addons, &q, tx);
                self.rx = Some(rx);
                self.status = format!("Searching for \"{}\"\u{2026}", self.query.trim());
                self.asked = q;
            }
        }
        if self.idle() && self.spot == Spot::Results {
            self.spot = Spot::Field;
        }
        let on_disc = self.spot == Spot::Disc;
        self.grid.update(dt, self.spot == Spot::Results, sv) | self.disc.update(dt, sv, on_disc) | self.due.is_some()
    }

    fn pump(&mut self, r: &mut Renderer, _t: &mut Text, sv: &Services) -> bool {
        let mut changed = self.grid.pump(r, sv) | self.disc.pump(r, sv);
        if let Some(found) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.rx = None;
            self.status = if found.is_empty() { format!("Nothing found for \"{}\".", self.asked) } else { String::new() };
            self.grid.set(r, &sv.loader, found);
            changed = true;
        }
        changed
    }

    fn draw(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let s = sv.s;
        // How many lines the add-on chips take, before Discover is placed under them.
        let lines = chip_rows(t, s, sv.addons.iter().map(|a| a.name.as_str())).last().map_or(1, |(row, _)| row + 1);
        if lines != self.chip_lines {
            self.chip_lines = lines;
            self.place_disc();
        }
        let oy = -self.page_scroll();
        if self.idle() {
            self.disc.draw(r, t, sv, oy, self.spot == Spot::Disc && !self.keyboard);
            self.draw_idle(r, t, sv, oy);
        } else {
            self.grid.draw(r, t, sv);
            if !self.status.is_empty() {
                t.draw(r, REGULAR, px(19.0, s), LEFT * s, (BELOW_Y + oy + 30.0) * s, &self.status, INK2);
            }
        }
        // The title and the field (`.page-title`, `#globalSearch`), scrolling with the page.
        t.draw(r, crate::text::BOLD, px(theme::TITLE, s), LEFT * s, (theme::TITLE_Y + oy) * s, "Search", INK);
        let (fx, fw, fh) = (LEFT, 1728.0, 56.0);
        let field_y = FIELD_Y + oy;
        r.rrect(fx * s, field_y * s, fw * s, fh * s, fh / 2.0 * s, theme::FILL);
        if self.spot == Spot::Field || self.keyboard {
            r.ring((fx - 3.0) * s, (field_y - 3.0) * s, (fw + 6.0) * s, (fh + 6.0) * s, (fh / 2.0 + 3.0) * s, 3.0 * s, WHITE);
        }
        crate::point::spot(fx * s, field_y * s, fw * s, fh * s, crate::point::id(FIELD, 0));
        crate::vicon::draw(r, &crate::vicon::SEARCH, (fx + 29.0) * s, (field_y + 28.0) * s, 18.0 * s, INK2);
        let (words, ink) = if self.query.is_empty() { ("Search across your add-ons".to_string(), INK2) } else { (format!("{}{}", self.query, if self.keyboard { "_" } else { "" }), INK) };
        let words = t.ellipsis(REGULAR, px(20.0, s), &words, (fw - 100.0) * s, false);
        t.draw(r, REGULAR, px(20.0, s), (fx + 60.0) * s, (field_y + 18.0 + 20.1) * s, &words, ink);
        if self.keyboard {
            self.draw_keyboard(r, t, s);
        }
        self.disc.draw_list(r, t, s);
    }

    fn close(&mut self, r: &mut Renderer) {
        self.grid.close(r);
        self.disc.close(r);
    }

    fn hover(&mut self, id: u64, sv: &Services) -> bool {
        let n = crate::point::n(id) as usize;
        if self.keyboard {
            let (ky, kx) = crate::point::unpair(n as u64);
            if crate::point::zone(id) != KEYS || ky > 3 || (ky, kx) == (self.ky, self.kx) {
                return false;
            }
            (self.ky, self.kx) = (ky, kx);
            return true;
        }
        if Grid::owns(id) && !self.idle() {
            let changed = self.spot != Spot::Results;
            self.spot = Spot::Results;
            return self.grid.point(id) || changed;
        }
        let to = match crate::point::zone(id) {
            FIELD => Spot::Field,
            RECENT if n < self.recent.len() => Spot::Recent(n),
            CLEAR => Spot::Clear,
            ADDON if n < sv.addons.len() => Spot::Addon(n),
            _ if self.idle() => {
                let changed = self.disc.hover(id, sv) || self.spot != Spot::Disc;
                self.spot = Spot::Disc;
                return changed;
            }
            _ => return false,
        };
        let changed = to != self.spot;
        self.spot = to;
        changed
    }
}

impl Search {
    /// The rows under the field while nothing is typed (`.search-idle`).
    fn draw_idle(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services, oy: f32) {
        let s = sv.s;
        let lit = |sp: Spot| self.spot == sp && !self.keyboard;
        if !self.recent.is_empty() {
            let y = BELOW_Y + oy;
            t.draw(r, MONO_WIDE, px(14.0, s), LEFT * s, (y + 11.0 + 14.1) * s, "RECENT", INK3);
            let (cx, cw) = (624.0, 72.0);
            if lit(Spot::Clear) {
                r.ring((cx - 4.0) * s, (y - 4.0) * s, (cw + 8.0) * s, 48.0 * s, 24.0 * s, 4.0 * s, [255, 255, 255, 89]);
            }
            t.draw(r, MEDIUM, px(17.0, s), (cx + 18.0) * s, (y + 9.0 + 17.1) * s, "Clear", if lit(Spot::Clear) { INK } else { INK2 });
            crate::point::spot(cx * s, y * s, cw * s, 40.0 * s, crate::point::id(CLEAR, 0));
            let mut x = LEFT;
            for (i, q) in self.recent.clone().iter().enumerate() {
                let w = theme::chip(r, t, s, x, y + 50.0, q, false, lit(Spot::Recent(i)), Some(crate::point::id(RECENT, i as u64)));
                x += w + 8.0;
                if x > 1800.0 {
                    break;
                }
            }
        }
        let y = self.addons_y() + oy;
        let n = sv.addons.len();
        let lbl = if n == 0 { "NOTHING TO SEARCH YET".to_string() } else { format!("ONE SEARCH \u{b7} {n} ADD-ON{}", if n == 1 { "" } else { "S" }) };
        t.draw(r, MONO_WIDE, px(14.0, s), LEFT * s, (y + 14.1) * s, &lbl, INK3);
        let words = if n == 0 { "Add an add-on first, then one search covers everything it has." } else { "Titles, series and episodes from every add-on you have added, in one place." };
        let mut ly = y + 26.0;
        for line in t.wrap(REGULAR, px(19.0, s), words, 560.0 * s, 2) {
            t.draw(r, REGULAR, px(19.0, s), LEFT * s, (ly + 5.5 + 19.1) * s, &line, INK2);
            ly += 29.5;
        }
        let places = chip_rows(t, s, sv.addons.iter().map(|a| a.name.as_str()));
        for (i, (a, (row, x))) in sv.addons.iter().zip(places).enumerate() {
            theme::chip(r, t, s, x, y + 101.0 + row as f32 * CHIP_LINE, &a.name, false, lit(Spot::Addon(i)), Some(crate::point::id(ADDON, i as u64)));
        }
    }

    /// The app's own keyboard along the foot of the screen.
    fn draw_keyboard(&self, r: &mut Renderer, t: &mut Text, s: f32) {
        let top = KEYS_TOP - 36.0;
        r.fill(0.0, top * s, 1920.0 * s, (1080.0 - top) * s, [11, 11, 15, 250]);
        r.fill(0.0, top * s, 1920.0 * s, (1.0 * s).max(1.0), theme::HAIR);
        crate::point::cover(0.0, top * s, 1920.0 * s, (1080.0 - top) * s);
        let x0 = (1920.0 - 13.0 * KEY_PITCH + 8.0) / 2.0;
        for (ky, row) in ROWS.iter().enumerate() {
            for (kx, ch) in row.chars().enumerate() {
                let (x, y) = (x0 + kx as f32 * KEY_PITCH, KEYS_TOP + ky as f32 * ROW_PITCH);
                self.key_cap(r, t, s, x, y, KEY_W, &ch.to_string(), (ky, kx));
            }
        }
        let wide = (13.0 * KEY_PITCH - 8.0 - 3.0 * 16.0) / 4.0;
        for (i, name) in WIDE.iter().enumerate() {
            let x = x0 + i as f32 * (wide + 16.0);
            self.key_cap(r, t, s, x, KEYS_TOP + 3.0 * ROW_PITCH, wide, name, (3, i));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn key_cap(&self, r: &mut Renderer, t: &mut Text, s: f32, x: f32, y: f32, w: f32, label: &str, at: (usize, usize)) {
        let h = 76.0;
        let lit = (self.ky, self.kx) == at;
        r.rrect(x * s, y * s, w * s, h * s, theme::R * s, if lit { WHITE } else { theme::L2 });
        crate::point::spot(x * s, y * s, w * s, h * s, crate::point::id(KEYS, crate::point::pair(at.0, at.1)));
        let size = if label.len() > 1 { 20.0 } else { 28.0 };
        let lw = t.width(SEMIBOLD, px(size, s), label) / s;
        t.draw(r, SEMIBOLD, px(size, s), (x + w / 2.0 - lw / 2.0) * s, (y + h / 2.0 + size * 0.36) * s, label, if lit { BLACK } else { INK });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keyboard_types_deletes_and_clears() {
        let q = typed("", 1, 0); // B
        assert_eq!(q, "B");
        let q = typed(&q, 9, 2); // 0
        assert_eq!(q, "B0");
        assert_eq!(typed(&q, 0, 3), "B0 ");
        assert_eq!(typed("B0 ", 0, 3), "B0 "); // no double space
        assert_eq!(typed("", 0, 3), ""); // no leading space
        assert_eq!(typed("B0", 1, 3), "B");
        assert_eq!(typed("B0", 2, 3), "");
    }

    #[test]
    fn a_search_goes_first_among_the_recent_ones_once() {
        let list = vec!["the bear".to_string(), "dune".to_string()];
        assert_eq!(noted(&list, "Dune"), ["Dune", "the bear"]);
    }
}

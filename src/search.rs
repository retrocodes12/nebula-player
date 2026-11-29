//! Search: an on-screen keyboard for the remote on the left, what the add-ons
//! find on the right.
use crate::addon::{self, Item};
use crate::detail::Detail;
use crate::grid::{Grid, Move};
use crate::render::{Renderer, BLACK, WHITE};
use crate::text::{Text, MEDIUM};
use crate::theme;
use crate::ui::{px, Button, Nav, Screen, Services, CONTENT_X};
use std::sync::mpsc::{channel, Receiver};

const ROWS: [&str; 6] = ["ABCDEF", "GHIJKL", "MNOPQR", "STUVWX", "YZ0123", "456789"];
const WIDE: [&str; 3] = ["Space", "Delete", "Clear"];
const KEYS_Y: f32 = 296.0;
const PITCH: f32 = 82.0;
/// How long the keyboard must rest before the add-ons are asked.
const REST: f32 = 0.7;

pub struct Search {
    query: String,
    kx: usize,
    ky: usize,
    in_results: bool,
    grid: Grid,
    rx: Option<Receiver<Vec<Item>>>,
    due: Option<f32>,
    asked: String,
    status: String,
}

/// What a press of OK on the keyboard does to the query.
pub fn typed(query: &str, kx: usize, ky: usize) -> String {
    let mut q = query.to_string();
    match (ky, kx / 2) {
        (0..=5, _) => q.push(ROWS[ky].as_bytes()[kx] as char),
        (_, 0) if !q.is_empty() && !q.ends_with(' ') => q.push(' '),
        (_, 1) => {
            q.pop();
        }
        (_, 2) => q.clear(),
        _ => {}
    }
    q
}

impl Search {
    pub fn new(sv: &Services) -> Search {
        Search { query: String::new(), kx: 0, ky: 0, in_results: false, grid: Grid::new(&sv.loader, 4, 720.0, 240.0), rx: None, due: None, asked: String::new(), status: "Type a title with the arrows and OK.".into() }
    }
}

impl Screen for Search {
    fn tab(&self) -> crate::rail::Tab {
        crate::rail::Tab::Here(crate::rail::Entry::Search)
    }

    fn key(&mut self, b: Button, sv: &Services) -> Nav {
        if matches!(b, Button::Back | Button::Exit) {
            return Nav::Pop;
        }
        if self.in_results {
            match self.grid.key(b) {
                Move::Open(item) => return Nav::Push(Box::new(Detail::new(item, sv))),
                Move::Left => self.in_results = false,
                _ => {}
            }
            return Nav::Stay;
        }
        let last = if self.ky == 6 { 4 } else { 5 };
        let by = if self.ky == 6 { 2 } else { 1 };
        match b {
            Button::Left if self.kx >= by => self.kx -= by,
            Button::Right if self.kx < last => self.kx += by,
            Button::Right if !self.grid.is_empty() => self.in_results = true,
            Button::Up if self.ky > 0 => self.ky -= 1,
            Button::Down if self.ky < 6 => {
                self.ky += 1;
                if self.ky == 6 {
                    self.kx = self.kx / 2 * 2;
                }
            }
            Button::Ok => {
                self.query = typed(&self.query, self.kx, self.ky);
                self.due = Some(sv.now + REST);
            }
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
                self.status = format!("Searching for \"{}\"…", self.query.trim());
                self.asked = q;
            }
        }
        self.grid.update(dt, self.in_results, sv) | self.due.is_some()
    }

    fn pump(&mut self, r: &mut Renderer, _t: &mut Text, sv: &Services) -> bool {
        let mut changed = self.grid.pump(r, sv);
        if let Some(found) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.rx = None;
            self.status = if found.is_empty() { format!("Nothing found for \"{}\".", self.asked) } else { String::new() };
            self.grid.set(r, &sv.loader, found);
            self.in_results = false;
            changed = true;
        }
        changed
    }

    fn draw(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let s = sv.s;
        self.grid.draw(r, t, sv);
        // The heading and keyboard stay put; results slide away under the heading.
        r.fill(700.0 * s, 0.0, 1220.0 * s, 200.0 * s, BLACK);
        r.fill(0.0, 0.0, 700.0 * s, 1080.0 * s, BLACK);
        crate::point::cover(700.0 * s, 0.0, 1220.0 * s, 200.0 * s);
        crate::point::cover(0.0, 0.0, 700.0 * s, 1080.0 * s);
        theme::header(r, t, s, "Films and series", "Search");
        r.rrect(CONTENT_X * s, 184.0 * s, 480.0 * s, 68.0 * s, theme::R * s, theme::LIFT);
        r.rrect(CONTENT_X * s, 250.0 * s, 480.0 * s, 2.0 * s, 1.0 * s, theme::accent());
        let shown = if self.query.is_empty() { "A title".to_string() } else { format!("{}_", self.query) };
        let line = t.ellipsis(MEDIUM, px(theme::BODY, s), &shown, 440.0 * s, false);
        t.draw(r, MEDIUM, px(theme::BODY, s), (CONTENT_X + 22.0) * s, 228.0 * s, &line, if self.query.is_empty() { theme::INK3 } else { WHITE });
        for (ky, row) in ROWS.iter().enumerate() {
            for (kx, ch) in row.chars().enumerate() {
                let (x, y) = (CONTENT_X + kx as f32 * PITCH, KEYS_Y + ky as f32 * PITCH);
                let lit = !self.in_results && self.ky == ky && self.kx == kx;
                r.rrect(x * s, y * s, 72.0 * s, 72.0 * s, theme::R * s, if lit { WHITE } else { [255, 255, 255, 16] });
                crate::point::spot(x * s, y * s, 72.0 * s, 72.0 * s, crate::point::id(KEYS, crate::point::pair(ky, kx)));
                let label = ch.to_string();
                let w = t.width(MEDIUM, px(28.0, s), &label);
                t.draw(r, MEDIUM, px(28.0, s), (x + 36.0) * s - w / 2.0, (y + 46.0) * s, &label, if lit { BLACK } else { WHITE });
            }
        }
        for (i, name) in WIDE.iter().enumerate() {
            let (x, y) = (CONTENT_X + i as f32 * 2.0 * PITCH, KEYS_Y + 6.0 * PITCH);
            let lit = !self.in_results && self.ky == 6 && self.kx / 2 == i;
            r.rrect(x * s, y * s, 154.0 * s, 64.0 * s, theme::R * s, if lit { WHITE } else { [255, 255, 255, 16] });
            crate::point::spot(x * s, y * s, 154.0 * s, 64.0 * s, crate::point::id(KEYS, crate::point::pair(6, i * 2)));
            let w = t.width(MEDIUM, px(theme::SMALL, s), name);
            t.draw(r, MEDIUM, px(theme::SMALL, s), (x + 77.0) * s - w / 2.0, (y + 40.0) * s, name, if lit { BLACK } else { WHITE });
        }
        if !self.status.is_empty() {
            theme::para(r, t, s, 720.0, 300.0, 1000.0, &self.status, theme::INK2, 2);
        }
    }

    fn close(&mut self, r: &mut Renderer) {
        self.grid.close(r);
    }

    fn hover(&mut self, id: u64, _sv: &Services) -> bool {
        if Grid::owns(id) {
            let changed = !self.in_results;
            self.in_results = true;
            return self.grid.point(id) || changed;
        }
        let (ky, kx) = crate::point::unpair(crate::point::n(id));
        if crate::point::zone(id) != KEYS || ky > 6 || kx > 5 || (ky == 6 && kx % 2 == 1) {
            return false;
        }
        let changed = self.in_results || (ky, kx) != (self.ky, self.kx);
        (self.in_results, self.ky, self.kx) = (false, ky, kx);
        changed
    }
}

/// The pointer spots of the keyboard's keys (`pair(row, column)`; the wide keys are row 6, columns 0, 2, 4).
const KEYS: u64 = 2;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keyboard_types_deletes_and_clears() {
        let q = typed("", 1, 0); // B
        assert_eq!(q, "B");
        let q = typed(&q, 2, 4); // 0
        assert_eq!(q, "B0");
        assert_eq!(typed(&q, 0, 6), "B0 ");
        assert_eq!(typed("B0 ", 1, 6), "B0 "); // no double space
        assert_eq!(typed("", 0, 6), ""); // no leading space
        assert_eq!(typed(&q, 2, 6), "B"); // Delete
        assert_eq!(typed(&q, 5, 6), ""); // Clear
    }
}

//! A whole catalog of an add-on as a grid ("See all"): further pages are asked
//! for as the focus nears the end.
use crate::addon::{self, Item, More};
use crate::detail::Detail;
use crate::grid::{Grid, Move};
use crate::render::{Renderer, BLACK};
use crate::text::{Text, REGULAR};
use crate::theme;
use crate::ui::{px, Button, Nav, Screen, Services, CONTENT_X};
use std::sync::mpsc::{channel, Receiver};

pub struct Catalog {
    title: String,
    more: More,
    grid: Grid,
    rx: Option<Receiver<Vec<Item>>>,
    /// The add-on has answered with nothing new: there are no further pages.
    ended: bool,
    status: String,
}

impl Catalog {
    pub fn new(title: &str, more: More, sv: &Services) -> Catalog {
        let mut me = Catalog { title: title.to_string(), more, grid: Grid::new(&sv.loader, 6, CONTENT_X, 166.0), rx: None, ended: false, status: "Loading…".into() };
        me.ask(sv);
        me
    }

    /// A fixed set of titles as a page of its own (a friend's watching): no add-on to ask, no further pages.
    pub fn of_items(title: &str, items: Vec<Item>, sv: &Services) -> Catalog {
        let (tx, rx) = channel();
        let _ = tx.send(items);
        let more = More { base: String::new(), kind: String::new(), id: String::new(), addon: 0 };
        Catalog { title: title.to_string(), more, grid: Grid::new(&sv.loader, 6, CONTENT_X, 166.0), rx: Some(rx), ended: true, status: "Loading…".into() }
    }

    /// Asks for the page after the titles already shown.
    fn ask(&mut self, sv: &Services) {
        let m = &self.more;
        let skip = self.grid.len();
        let url = if skip == 0 { format!("{}/catalog/{}/{}.json", m.base, m.kind, m.id) } else { format!("{}/catalog/{}/{}/skip={skip}.json", m.base, m.kind, m.id) };
        let (tx, rx) = channel();
        let (agent, ix) = (sv.agent.clone(), m.addon);
        std::thread::spawn(move || {
            let _ = tx.send(addon::get_json(&agent, &url).map(|v| addon::parse_items(&v, ix)).unwrap_or_default());
        });
        self.rx = Some(rx);
    }
}

impl Screen for Catalog {
    fn tab(&self) -> crate::rail::Tab {
        crate::rail::Tab::Inherit
    }

    fn key(&mut self, b: Button, sv: &Services) -> Nav {
        if matches!(b, Button::Back | Button::Exit) {
            return Nav::Pop;
        }
        let nav = match self.grid.key(b) {
            Move::Open(item) => Nav::Push(Box::new(Detail::new(item, sv))),
            Move::Left => Nav::Pop,
            _ => Nav::Stay,
        };
        if self.rx.is_none() && !self.ended && self.grid.near_end() {
            self.ask(sv);
        }
        nav
    }

    fn update(&mut self, dt: f32, sv: &Services) -> bool {
        self.grid.update(dt, true, sv)
    }

    fn pump(&mut self, r: &mut Renderer, _t: &mut Text, sv: &Services) -> bool {
        let mut changed = self.grid.pump(r, sv);
        if let Some(page) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.rx = None;
            // A catalog without pages answers with the same titles again: only new ones count.
            let fresh: Vec<Item> = page.into_iter().filter(|i| !self.grid.has(i)).collect();
            self.ended = fresh.is_empty();
            if self.grid.is_empty() {
                self.status = if fresh.is_empty() { "Nothing here.".into() } else { String::new() };
                self.grid.set(r, &sv.loader, fresh);
            } else {
                self.grid.append(fresh);
            }
            changed = true;
        }
        changed
    }

    fn draw(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let s = sv.s;
        self.grid.draw(r, t, sv);
        r.fill(0.0, 0.0, 1920.0 * s, 206.0 * s, BLACK);
        crate::point::cover(0.0, 0.0, 1920.0 * s, 132.0 * s);
        let count = if self.grid.len() == 0 { String::new() } else { format!("{} titles{}", self.grid.len(), if self.ended { "" } else { " so far" }) };
        theme::header(r, t, s, &count, &self.title);
        if !self.status.is_empty() {
            t.draw(r, REGULAR, px(theme::BODY, s), CONTENT_X * s, 206.0 * s, &self.status, theme::INK2);
        }
    }

    fn close(&mut self, r: &mut Renderer) {
        self.grid.close(r);
    }

    fn hover(&mut self, id: u64, sv: &Services) -> bool {
        let moved = self.grid.point(id);
        if moved && self.rx.is_none() && !self.ended && self.grid.near_end() {
            self.ask(sv);
        }
        moved
    }
}

//! My List: the titles the viewer saved, from the account.
use crate::account;
use crate::addon::Item;
use crate::detail::Detail;
use crate::grid::{Grid, Move};
use crate::render::{Renderer, BLACK};
use crate::text::{Text, REGULAR};
use crate::theme;
use crate::ui::{px, Button, Nav, Screen, Services, CONTENT_X};
use std::sync::mpsc::{channel, Receiver};

pub struct Library {
    grid: Grid,
    /// The "On your computer" button above the list has the focus.
    on_pc: bool,
    rx: Option<Receiver<Vec<Item>>>,
    status: String,
}

impl Library {
    pub fn new(sv: &Services) -> Library {
        let grid = Grid::new(&sv.loader, 6, CONTENT_X, 240.0);
        let Some(creds) = account::load_creds() else { return Library { grid, on_pc: false, rx: None, status: "Sign in to see My List: Settings, then Sign in.".into() } };
        let (tx, rx) = channel();
        let agent = sv.agent.clone();
        std::thread::spawn(move || {
            let _ = tx.send(account::kv_get(&agent, &creds, &account::vkey("library")).map(|doc| account::library(&doc)).unwrap_or_default());
        });
        Library { grid, on_pc: false, rx: Some(rx), status: "Loading My List…".into() }
    }
}

impl Screen for Library {
    fn tab(&self) -> crate::rail::Tab {
        crate::rail::Tab::Here(crate::rail::Entry::Library)
    }

    fn key(&mut self, b: Button, sv: &Services) -> Nav {
        if matches!(b, Button::Back | Button::Exit) {
            return Nav::Pop;
        }
        if self.on_pc {
            return match b {
                Button::Ok => Nav::Push(Box::new(crate::pc::Pc::new(sv))),
                Button::Down => {
                    self.on_pc = false;
                    Nav::Stay
                }
                _ => Nav::Stay,
            };
        }
        match self.grid.key(b) {
            Move::Open(item) => Nav::Push(Box::new(Detail::new(item, sv))),
            Move::Up => {
                self.on_pc = true;
                Nav::Stay
            }
            _ => Nav::Stay,
        }
    }

    fn update(&mut self, dt: f32, sv: &Services) -> bool {
        self.grid.update(dt, !self.on_pc, sv)
    }

    fn pump(&mut self, r: &mut Renderer, _t: &mut Text, sv: &Services) -> bool {
        let mut changed = self.grid.pump(r, sv);
        if let Some(list) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.rx = None;
            self.status = if list.is_empty() { "Nothing on My List yet.".into() } else { String::new() };
            self.grid.set(r, &sv.loader, list);
            changed = true;
        }
        changed
    }

    fn draw(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let s = sv.s;
        self.grid.draw(r, t, sv);
        r.fill(0.0, 0.0, 1920.0 * s, 206.0 * s, BLACK);
        crate::point::cover(0.0, 0.0, 1920.0 * s, 206.0 * s);
        let count = match self.grid.len() {
            0 => String::new(),
            1 => "1 title".to_string(),
            n => format!("{n} titles"),
        };
        theme::header(r, t, s, &count, "My List");
        let label = "On your computer";
        let w = theme::button_w(t, s, label);
        theme::button(r, t, s, theme::RIGHT - w, 104.0, label, false, self.on_pc, Some(crate::point::id(PC, 0)));
        if !self.status.is_empty() {
            t.draw(r, REGULAR, px(theme::BODY, s), CONTENT_X * s, 280.0 * s, &self.status, theme::INK2);
        }
    }

    fn close(&mut self, r: &mut Renderer) {
        self.grid.close(r);
    }

    fn hover(&mut self, id: u64, _sv: &Services) -> bool {
        let to_pc = crate::point::zone(id) == PC;
        let changed = to_pc != self.on_pc;
        self.on_pc = to_pc;
        self.grid.point(id) || changed
    }
}

/// The pointer spot of the "On your computer" button.
const PC: u64 = 2;

//! A person's page, as the web player has it: the films and series they are
//! in (or made), from the account service's `/v1/person`, with filters when
//! they change something.
use crate::account::api;
use crate::addon::Item;
use crate::detail::Detail;
use crate::grid::{Grid, Move};
use crate::render::{Renderer, BLACK};
use crate::text::{Text, REGULAR};
use crate::theme;
use crate::ui::{px, Button, Nav, Screen, Services, CONTENT_X};
use serde_json::Value;
use std::sync::mpsc::{channel, Receiver};

const KINDS: [(&str, &str); 5] = [("all", "All"), ("movie", "Films"), ("series", "Series"), ("director", "Directed"), ("writer", "Written")];

/// One title on the page: the item, and what the person was on it ("cast", "director"…).
type Entry = (Item, Vec<String>);

fn kind_of(e: &Entry, kind: &str) -> bool {
    kind == "all" || e.0.kind == kind || e.1.iter().any(|a| a == kind)
}

/// The titles an answer lists, each as a card (its poster from the image service the web player uses).
pub fn entries(j: &Value) -> Vec<Entry> {
    j["items"].as_array().into_iter().flatten().filter_map(|x| {
        let id = x["id"].as_str().filter(|i| i.starts_with("tt") && i[2..].bytes().all(|b| b.is_ascii_digit()) && (7..=12).contains(&i.len()))?;
        let name = x["name"].as_str().filter(|n| !n.is_empty())?;
        let kind = if x["type"] == "series" { "series" } else { "movie" };
        let year = x["year"].as_u64().map(|y| y.to_string()).unwrap_or_default();
        let item = Item { id: id.into(), kind: kind.into(), name: crate::addon::unescape(name), poster: format!("https://images.metahub.space/poster/medium/{id}/img"), year, ..Item::default() };
        Some((item, x["as"].as_array().into_iter().flatten().filter_map(|a| a.as_str().map(str::to_string)).collect()))
    }).collect()
}

pub struct Person {
    name: String,
    all: Vec<Entry>,
    kinds: Vec<usize>,
    kind: usize,
    /// The filters have the focus (else the grid).
    on_chips: bool,
    grid: Grid,
    rx: Option<Receiver<Option<Vec<Entry>>>>,
    status: String,
}

impl Person {
    /// `tt`: the title the person was chosen from, which tells namesakes apart.
    pub fn new(name: &str, tt: &str, sv: &Services) -> Person {
        let (tx, rx) = channel();
        let (agent, path) = (sv.agent.clone(), format!("/v1/person?n={}{}", escape(name), if tt.is_empty() { String::new() } else { format!("&t={}", escape(tt)) }));
        std::thread::spawn(move || {
            let _ = tx.send(api::get(&agent, &path, false).map(|j| entries(&j)));
        });
        Person { name: name.to_string(), all: Vec::new(), kinds: Vec::new(), kind: 0, on_chips: false, grid: Grid::new(&sv.loader, 6, CONTENT_X, 320.0), rx: Some(rx), status: "Loading\u{2026}".into() }
    }

    fn fill(&mut self, r: &mut Renderer, sv: &Services) {
        let k = KINDS[self.kinds.get(self.kind).copied().unwrap_or(0)].0;
        let shown: Vec<Item> = self.all.iter().filter(|e| kind_of(e, k)).map(|e| e.0.clone()).collect();
        self.status = format!("{} {}", shown.len(), if shown.len() == 1 { "TITLE" } else { "TITLES" });
        self.grid.set(r, &sv.loader, shown);
    }
}

fn escape(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

impl Screen for Person {
    fn tab(&self) -> crate::rail::Tab {
        crate::rail::Tab::Inherit
    }

    fn key(&mut self, b: Button, _sv: &Services) -> Nav {
        if matches!(b, Button::Back | Button::Exit) {
            return Nav::Pop;
        }
        if self.on_chips {
            match b {
                Button::Left if self.kind > 0 => self.kind -= 1,
                Button::Right if self.kind + 1 < self.kinds.len() => self.kind += 1,
                Button::Down | Button::Ok => {
                    self.on_chips = false;
                    // The grid is filled again on the next frame (it needs the renderer).
                    self.status.clear();
                }
                _ => {}
            }
            return Nav::Stay;
        }
        match self.grid.key(b) {
            Move::Open(item) => Nav::Push(Box::new(Detail::new(item, _sv))),
            Move::Up if self.kinds.len() > 1 => {
                self.on_chips = true;
                Nav::Stay
            }
            Move::Left => Nav::Pop,
            _ => Nav::Stay,
        }
    }

    fn update(&mut self, dt: f32, sv: &Services) -> bool {
        self.grid.update(dt, !self.on_chips, sv)
    }

    fn pump(&mut self, r: &mut Renderer, _t: &mut Text, sv: &Services) -> bool {
        let mut changed = self.grid.pump(r, sv);
        if let Some(answer) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.rx = None;
            match answer {
                Some(all) if !all.is_empty() => {
                    // A filter that would change nothing is not offered.
                    self.kinds = (0..KINDS.len()).filter(|i| *i == 0 || { let n = all.iter().filter(|e| kind_of(e, KINDS[*i].0)).count(); n > 0 && n < all.len() }).collect();
                    self.all = all;
                    self.fill(r, sv);
                }
                Some(_) => self.status = format!("No films or series found for {}.", self.name),
                None => self.status = format!("Could not load the films and series of {}.", self.name),
            }
            changed = true;
        }
        if self.status.is_empty() && !self.all.is_empty() {
            self.fill(r, sv);
            changed = true;
        }
        changed
    }

    fn draw(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let s = sv.s;
        self.grid.draw(r, t, sv);
        r.fill(0.0, 0.0, 1920.0 * s, 290.0 * s, BLACK);
        crate::point::cover(0.0, 0.0, 1920.0 * s, 290.0 * s);
        theme::header(r, t, s, &self.status, &self.name);
        if self.kinds.len() > 1 {
            let names: Vec<String> = self.kinds.iter().map(|k| KINDS[*k].1.to_string()).collect();
            let focused = self.on_chips.then_some(self.kind);
            theme::tabs(r, t, s, CONTENT_X - 18.0, 192.0, &names, self.kind, focused, &|i| crate::point::id(CHIPS, i as u64));
        }
        if self.all.is_empty() && self.rx.is_none() {
            t.draw(r, REGULAR, px(theme::BODY, s), CONTENT_X * s, 340.0 * s, &self.status, theme::INK2);
        }
    }

    fn close(&mut self, r: &mut Renderer) {
        self.grid.close(r);
    }

    /// Pointing at a filter changes nothing (it is the choice, not only the focus); a click chooses it.
    fn hover(&mut self, id: u64, _sv: &Services) -> bool {
        if crate::point::zone(id) == CHIPS {
            return false;
        }
        let changed = self.on_chips;
        self.on_chips = false;
        self.grid.point(id) || changed
    }

    fn click(&mut self, id: Option<u64>, sv: &Services) -> Nav {
        let Some(id) = id else { return Nav::Stay };
        let i = crate::point::n(id) as usize;
        if crate::point::zone(id) == CHIPS {
            if i < self.kinds.len() {
                (self.on_chips, self.kind) = (true, i);
                return self.key(Button::Ok, sv); // applies it, as OK on a filter does
            }
            return Nav::Stay;
        }
        self.hover(id, sv);
        self.key(Button::Ok, sv)
    }
}

/// The pointer spots of the filters over the grid.
const CHIPS: u64 = 2;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_persons_titles_become_cards() {
        let j = json!({ "items": [{ "id": "tt0816692", "name": "Interstellar", "year": 2014, "type": "movie", "as": ["cast"] }, { "id": "x1", "name": "Odd" }, { "id": "tt0944947", "name": "Show &amp; Tell", "type": "series", "as": ["writer"] }] });
        let e = entries(&j);
        assert_eq!(e.len(), 2);
        assert_eq!((e[0].0.year.as_str(), e[1].0.name.as_str(), e[1].0.kind.as_str()), ("2014", "Show & Tell", "series"));
        assert!(e[0].0.poster.ends_with("/tt0816692/img"));
        assert!(kind_of(&e[1], "writer") && !kind_of(&e[0], "writer"));
    }
}

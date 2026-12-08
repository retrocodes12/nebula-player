//! The action sheet a held OK opens (the web player's `openSheet`, nebula-player's hold on a card): a title, a line
//! of context, and a column of actions. Up and down move, OK does the lit one, Back puts the sheet away. A screen keeps
//! one in an `Option<Sheet>`, sends it its presses while it is up and draws it last; the pointer finds its rows in
//! zone `ZONE`.
use crate::render::{Renderer, WHITE};
use crate::text::{Text, REGULAR, SEMIBOLD};
use crate::theme;
use crate::ui::{px, Button, INK_DIM};

/// Pointer zone of a sheet's rows; a screen's own zones stay below it.
pub const ZONE: u64 = 60;
const W: f32 = 760.0;
const ROW_H: f32 = 64.0;
const GAP: f32 = 10.0;

pub struct Sheet {
    pub title: String,
    pub sub: String,
    /// What it offers: the words, the screen's own number for the action, whether it takes something away (red).
    pub items: Vec<(String, u8, bool)>,
    pub at: usize,
}

pub enum Pick {
    Stay,
    Closed,
    Chose(u8),
}

impl Sheet {
    pub fn new(title: &str, sub: &str, items: Vec<(String, u8, bool)>) -> Sheet {
        Sheet { title: title.to_string(), sub: sub.to_string(), items, at: 0 }
    }

    pub fn key(&mut self, b: Button) -> Pick {
        match b {
            Button::Back | Button::Exit => Pick::Closed,
            Button::Up if self.at > 0 => {
                self.at -= 1;
                Pick::Stay
            }
            Button::Down if self.at + 1 < self.items.len() => {
                self.at += 1;
                Pick::Stay
            }
            Button::Ok => self.items.get(self.at).map_or(Pick::Closed, |i| Pick::Chose(i.1)),
            _ => Pick::Stay,
        }
    }

    /// The pointer rests on row `n` (its spot's number). True when the lit row changed.
    pub fn point(&mut self, n: u64) -> bool {
        let n = n as usize;
        let changed = n < self.items.len() && n != self.at;
        if changed {
            self.at = n;
        }
        changed
    }

    pub fn draw(&self, r: &mut Renderer, t: &mut Text, s: f32) {
        r.fill(0.0, 0.0, 1920.0 * s, 1080.0 * s, [0, 0, 0, 200]);
        crate::point::cover_all(1920.0 * s, 1080.0 * s);
        let n = self.items.len() as f32;
        let h = 150.0 + n * (ROW_H + GAP) + 26.0;
        let (x, y) = ((1920.0 - W) / 2.0, ((1080.0 - h) / 2.0).max(40.0));
        r.rrect(x * s, y * s, W * s, h * s, theme::R_PANEL * s, [24, 24, 28, 255]);
        let title = t.ellipsis(SEMIBOLD, px(theme::HEAD, s), &self.title, (W - 80.0) * s, false);
        t.draw(r, SEMIBOLD, px(theme::HEAD, s), (x + 40.0) * s, (y + 64.0) * s, &title, WHITE);
        if !self.sub.is_empty() {
            let sub = t.ellipsis(REGULAR, px(theme::SMALL, s), &self.sub, (W - 80.0) * s, false);
            t.draw(r, REGULAR, px(theme::SMALL, s), (x + 40.0) * s, (y + 100.0) * s, &sub, INK_DIM);
        }
        let mut ry = y + 130.0;
        for (i, (words, _, bad)) in self.items.iter().enumerate() {
            let lit = i == self.at;
            let (ink, _) = theme::row(r, s, x + 32.0, ry, W - 64.0, ROW_H, lit);
            let ink = if *bad { [255, 105, 97, 255] } else { ink };
            t.draw(r, SEMIBOLD, px(theme::BODY, s), (x + 60.0) * s, (ry + ROW_H / 2.0 + 7.0) * s, words, ink);
            crate::point::spot((x + 32.0) * s, ry * s, (W - 64.0) * s, ROW_H * s, crate::point::id(ZONE, i as u64));
            ry += ROW_H + GAP;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sheet_moves_chooses_and_closes() {
        let mut sh = Sheet::new("Film", "", vec![("Resume".into(), 1, false), ("Remove".into(), 2, true)]);
        assert!(matches!(sh.key(Button::Up), Pick::Stay));
        assert!(matches!(sh.key(Button::Down), Pick::Stay));
        assert!(matches!(sh.key(Button::Down), Pick::Stay));
        assert!(matches!(sh.key(Button::Ok), Pick::Chose(2)));
        assert!(sh.point(0) && !sh.point(5));
        assert!(matches!(sh.key(Button::Back), Pick::Closed));
    }
}

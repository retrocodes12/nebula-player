//! The list a Discover selector opens: its values in a panel on the right, the
//! one in force marked, the page dimmed behind it.
use crate::render::Renderer;
use crate::text::{Text, MEDIUM, SEMIBOLD};
use crate::theme::{self, INK, INK3};
use crate::ui::{px, Button};

/// The panel's spots (`point::id(LIST, row)`).
pub const LIST: u64 = 3;
const X: f32 = 1184.0;
const W: f32 = 640.0;
const TOP: f32 = 236.0;
const ROW_H: f32 = 72.0;
/// Rows that fit in the panel.
const SHOWN: usize = 10;

/// Which selector the list belongs to.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Which {
    Type,
    Catalog,
    Genre,
}

pub struct Chooser {
    pub which: Which,
    title: &'static str,
    /// What each row says, and the value it stands for.
    pub rows: Vec<(String, String)>,
    chosen: usize,
    pub focus: usize,
    first: usize,
}

pub enum Pressed {
    Stay,
    Close,
    /// The viewer chose this value (the one in force is not reported).
    Chose(String),
}

impl Chooser {
    pub fn new(which: Which, rows: Vec<(String, String)>, now: &str) -> Chooser {
        let chosen = rows.iter().position(|(_, v)| v == now).unwrap_or(0);
        let title = match which {
            Which::Type => "Type",
            Which::Catalog => "Catalog",
            Which::Genre => "Genre",
        };
        let mut me = Chooser { which, title, rows, chosen, focus: chosen, first: 0 };
        me.keep_in_view();
        me
    }

    fn keep_in_view(&mut self) {
        if self.focus < self.first {
            self.first = self.focus;
        } else if self.focus >= self.first + SHOWN {
            self.first = self.focus + 1 - SHOWN;
        }
    }

    pub fn key(&mut self, b: Button) -> Pressed {
        match b {
            Button::Up if self.focus > 0 => self.focus -= 1,
            Button::Down if self.focus + 1 < self.rows.len() => self.focus += 1,
            Button::Back | Button::Exit | Button::Left => return Pressed::Close,
            Button::Ok if self.focus == self.chosen => return Pressed::Close,
            Button::Ok => return self.rows.get(self.focus).map_or(Pressed::Close, |(_, v)| Pressed::Chose(v.clone())),
            _ => {}
        }
        self.keep_in_view();
        Pressed::Stay
    }

    /// The pointer rests on row `n`. True when the focus moved.
    pub fn point(&mut self, n: usize) -> bool {
        if n >= self.rows.len() || n == self.focus {
            return false;
        }
        self.focus = n;
        true
    }

    pub fn draw(&self, r: &mut Renderer, t: &mut Text, s: f32) {
        r.fill(0.0, 0.0, 1920.0 * s, 1080.0 * s, [0, 0, 0, 150]);
        crate::point::cover_all(1920.0 * s, 1080.0 * s);
        r.fill(X * s, 0.0, (1920.0 - X) * s, 1080.0 * s, [16, 16, 20, 255]);
        t.draw(r, SEMIBOLD, px(theme::HEAD, s), (X + 48.0) * s, 170.0 * s, self.title, INK);
        let left = self.rows.len() - self.first.min(self.rows.len());
        for (k, (label, _)) in self.rows.iter().skip(self.first).take(SHOWN).enumerate() {
            let i = self.first + k;
            let y = TOP + k as f32 * ROW_H;
            let lit = i == self.focus;
            let (ink, _) = theme::row(r, s, X + 32.0, y, W - 80.0, ROW_H - 10.0, lit);
            if i == self.chosen {
                theme::chosen_dot_on(r, s, X + 64.0, y + (ROW_H - 10.0) / 2.0, lit);
            }
            t.draw(r, MEDIUM, px(theme::BODY, s), (X + 88.0) * s, (y + 40.0) * s, label, ink);
            crate::point::spot((X + 32.0) * s, y * s, (W - 80.0) * s, (ROW_H - 10.0) * s, crate::point::id(LIST, i as u64));
        }
        // More below or above: a quiet count, never an arrow the fonts may not have.
        if left > SHOWN || self.first > 0 {
            let line = format!("{} of {}", self.focus + 1, self.rows.len());
            t.draw(r, MEDIUM, px(theme::SMALL, s), (X + 48.0) * s, (TOP + SHOWN as f32 * ROW_H + 40.0) * s, &line, INK3);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(n: usize) -> Vec<(String, String)> {
        (0..n).map(|i| (format!("Genre {i}"), format!("g{i}"))).collect()
    }

    #[test]
    fn the_list_opens_on_the_value_in_force_and_walks_a_long_list() {
        let mut c = Chooser::new(Which::Genre, rows(30), "g14");
        assert_eq!(c.focus, 14);
        assert!(c.first <= 14 && 14 < c.first + SHOWN);
        // OK on the value in force closes the list and changes nothing.
        assert!(matches!(c.key(Button::Ok), Pressed::Close));
        for _ in 0..40 {
            c.key(Button::Down);
        }
        assert_eq!(c.focus, 29);
        assert_eq!(c.first, 30 - SHOWN);
        assert!(matches!(c.key(Button::Ok), Pressed::Chose(v) if v == "g29"));
        assert!(matches!(c.key(Button::Back), Pressed::Close));
        // A value no longer offered opens the list on its first row.
        assert_eq!(Chooser::new(Which::Type, rows(3), "gone").focus, 0);
    }
}

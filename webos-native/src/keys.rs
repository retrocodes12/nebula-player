//! An on-screen keyboard for web addresses (or, `words`, for a message: Space in place of Clear): the remote walks
//! its keys, OK types.
use crate::render::{Renderer, BLACK, WHITE};
use crate::text::{Text, MEDIUM, SEMIBOLD};
use crate::ui::{px, Button};

const ROWS: [&str; 5] = ["1234567890", "qwertyuiop", "asdfghjkl-", "zxcvbnm._/", ":?=&%@+~#,"];
const WIDE: [&str; 4] = ["ABC", "Delete", "Clear", "Done"];
/// The wide keys for words (a watch-party message): a space bar instead of Clear.
const WIDE_WORDS: [&str; 4] = ["ABC", "Space", "Delete", "Send"];
const PITCH: f32 = 86.0;
/// The pointer spots of the keys (`pair(row, column)`; the wide keys are the row after the letters).
const KEYBOARD: u64 = 60;

pub enum Typed {
    Stay,
    /// The viewer pressed Done.
    Done,
    /// The viewer backed out.
    Leave,
}

#[derive(Default)]
pub struct Keyboard {
    pub text: String,
    kx: usize,
    ky: usize,
    upper: bool,
    /// Typing words, not an address (see `WIDE_WORDS`).
    pub words: bool,
}

impl Keyboard {
    /// A keyboard for a message.
    pub fn for_words() -> Keyboard {
        Keyboard { words: true, ..Keyboard::default() }
    }

    fn wide(&self) -> [&'static str; 4] {
        if self.words { WIDE_WORDS } else { WIDE }
    }

    pub fn key(&mut self, b: Button) -> Typed {
        let last = ROWS.len();
        match b {
            Button::Back | Button::Exit => return Typed::Leave,
            Button::Left if self.kx > 0 => self.kx -= 1,
            Button::Right if self.kx + 1 < if self.ky == last { WIDE.len() } else { 10 } => self.kx += 1,
            Button::Up if self.ky > 0 => {
                // From the wide keys back to the letters above them.
                if self.ky == last {
                    self.kx = (self.kx * 10 / WIDE.len() + 1).min(9);
                }
                self.ky -= 1;
            }
            Button::Down if self.ky < last => {
                self.ky += 1;
                if self.ky == last {
                    self.kx = self.kx * WIDE.len() / 10;
                }
            }
            Button::Ok if self.ky == last => match self.wide()[self.kx] {
                "ABC" => self.upper = !self.upper,
                "Space" => self.text.push(' '),
                "Delete" => {
                    self.text.pop();
                }
                "Clear" => self.text.clear(),
                _ => return Typed::Done,
            },
            Button::Ok => {
                let ch = ROWS[self.ky].chars().nth(self.kx).unwrap_or(' ');
                self.text.push(if self.upper { ch.to_ascii_uppercase() } else { ch });
            }
            _ => {}
        }
        Typed::Stay
    }

    /// The pointer rests on a key of this keyboard (`owns`): it takes the focus. True when it moved.
    pub fn point(&mut self, id: u64) -> bool {
        let (ky, kx) = crate::point::unpair(crate::point::n(id));
        let width = if ky == ROWS.len() { WIDE.len() } else { 10 };
        if !Keyboard::owns(id) || ky > ROWS.len() || kx >= width || (ky, kx) == (self.ky, self.kx) {
            return false;
        }
        (self.ky, self.kx) = (ky, kx);
        true
    }

    pub fn owns(id: u64) -> bool {
        crate::point::zone(id) == KEYBOARD
    }

    /// Draws the keys with their top left corner at (x, y), in 1080p units.
    pub fn draw(&self, r: &mut Renderer, t: &mut Text, s: f32, x: f32, y: f32) {
        for (ky, row) in ROWS.iter().enumerate() {
            for (kx, ch) in row.chars().enumerate() {
                let (kx0, ky0, lit) = (x + kx as f32 * PITCH, y + ky as f32 * PITCH, ky == self.ky && kx == self.kx);
                r.rrect(kx0 * s, ky0 * s, 76.0 * s, 76.0 * s, 16.0 * s, if lit { WHITE } else { [255, 255, 255, 20] });
                crate::point::spot(kx0 * s, ky0 * s, 76.0 * s, 76.0 * s, crate::point::id(KEYBOARD, crate::point::pair(ky, kx)));
                let label = if self.upper { ch.to_ascii_uppercase() } else { ch }.to_string();
                let w = t.width(SEMIBOLD, px(28.0, s), &label);
                t.draw(r, SEMIBOLD, px(28.0, s), (kx0 + 38.0) * s - w / 2.0, (ky0 + 48.0) * s, &label, if lit { BLACK } else { WHITE });
            }
        }
        let wide = (PITCH * 10.0 - 10.0 - 3.0 * 10.0) / WIDE.len() as f32;
        for (i, label) in self.wide().iter().enumerate() {
            let (kx0, ky0, lit) = (x + i as f32 * (wide + 10.0), y + ROWS.len() as f32 * PITCH, self.ky == ROWS.len() && self.kx == i);
            let on = *label == "ABC" && self.upper;
            r.rrect(kx0 * s, ky0 * s, wide * s, 68.0 * s, 16.0 * s, if lit { WHITE } else if on { [255, 255, 255, 70] } else { [255, 255, 255, 20] });
            crate::point::spot(kx0 * s, ky0 * s, wide * s, 68.0 * s, crate::point::id(KEYBOARD, crate::point::pair(ROWS.len(), i)));
            let w = t.width(MEDIUM, px(22.0, s), label);
            t.draw(r, MEDIUM, px(22.0, s), (kx0 + wide / 2.0) * s - w / 2.0, (ky0 + 42.0) * s, label, if lit { BLACK } else { WHITE });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keyboard_types_an_address() {
        let mut k = Keyboard::default();
        let press = |k: &mut Keyboard, keys: &[Button]| keys.iter().for_each(|b| {
            k.key(*b);
        });
        // "1", then down to "q", right to "w".
        press(&mut k, &[Button::Ok, Button::Down, Button::Ok, Button::Right, Button::Ok]);
        assert_eq!(k.text, "1qw");
        // Down to the wide keys (under "w" sits ABC), capitals on, back up, type.
        press(&mut k, &[Button::Down, Button::Down, Button::Down, Button::Down]);
        assert!(matches!(k.key(Button::Ok), Typed::Stay));
        press(&mut k, &[Button::Up, Button::Ok]);
        assert_eq!(k.text.len(), 4);
        assert!(k.text.ends_with('?') || k.text.chars().last().unwrap().is_ascii_punctuation());
        assert!(matches!(k.key(Button::Back), Typed::Leave));
    }

    #[test]
    fn done_is_the_last_wide_key() {
        let mut k = Keyboard::default();
        for _ in 0..5 {
            k.key(Button::Down);
        }
        for _ in 0..3 {
            k.key(Button::Right);
        }
        assert!(matches!(k.key(Button::Ok), Typed::Done));
    }
}

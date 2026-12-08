//! Watch-party reactions (nebula-player#22), as the web player has them: the Party tool's Reactions opens a picker
//! over the picture, the bar's five on top (the viewer's own, kept as the `reacts` setting beside the web player's,
//! so it follows the profile) and 48 more under them. OK sends one; Edit bar puts the next ones picked in its slots,
//! slot after slot; Reset brings back the stock five. What anyone sends rises over the picture for a moment, with
//! their name. The emoji are drawn in the black-and-white Noto Emoji shipped with the program (`assets/fonts`).
use super::pointer;
use super::PlayerScreen;
use crate::party::{self, REACT_MORE};
use crate::render::{alpha, Renderer, WHITE};
use crate::text::{Text, REGULAR, SEMIBOLD};
use crate::theme;
use crate::ui::{px, Button, Services, INK_DIM};

/// How long a reaction takes to rise and fade.
const RISE: f32 = 2.8;
const COLS: usize = 8;
const CELL: f32 = 92.0;
const PANEL_W: f32 = COLS as f32 * CELL + 64.0;

pub(super) struct Picker {
    row: usize,
    col: usize,
    /// Edit bar: the slot the next pick goes into.
    edit: Option<usize>,
}

#[derive(Default)]
pub(super) struct Reacts {
    pub picker: Option<Picker>,
    /// Rising: the emoji, who sent it ("" = this TV), when it came, across the picture (0..1).
    floats: Vec<(String, String, f32, f32)>,
}

/// An emoji as the font draws it: the colour selector and joiners are for colour fonts, a box here.
fn drawn(e: &str) -> String {
    e.chars().filter(|c| *c != '\u{fe0f}' && *c != '\u{200d}').collect()
}

impl Reacts {
    /// Something rises: `who` sent `emoji`.
    pub fn rise(&mut self, emoji: &str, who: &str, now: f32) {
        // a spread across the picture that does not repeat at once (the web player's Math.random)
        let x = 0.12 + ((now * 7919.0 + self.floats.len() as f32 * 0.37) % 1.0) * 0.7;
        self.floats.push((emoji.to_string(), who.to_string(), now, x));
        if self.floats.len() > 24 {
            self.floats.remove(0);
        }
    }

    /// Frames are wanted while the picker is up or anything rises.
    pub fn busy(&mut self, now: f32) -> bool {
        self.floats.retain(|f| now - f.2 < RISE);
        self.picker.is_some() || !self.floats.is_empty()
    }
}

impl PlayerScreen {
    fn react_bar(&self, sv: &Services) -> Vec<String> {
        party::bar(&crate::prefs::get(&sv.prefs, "reacts"))
    }

    pub(super) fn react_open(&mut self) {
        self.react.picker = Some(Picker { row: 0, col: 0, edit: None });
    }

    /// How many places row `row` of the picker has: the bar's five and Edit (and Reset while editing), then the grid.
    fn react_cols(&self, row: usize) -> usize {
        match row {
            0 => if self.react.picker.as_ref().is_some_and(|p| p.edit.is_some()) { 7 } else { 6 },
            r => REACT_MORE.len().saturating_sub((r - 1) * COLS).min(COLS),
        }
    }

    fn react_send(&mut self, emoji: &str, sv: &Services) {
        let sent = sv.party.lock().ok().and_then(|mut g| g.as_mut().map(|p| p.react(emoji))).unwrap_or(false);
        if sent {
            self.react.rise(emoji, "", sv.now);
        }
    }

    pub(super) fn react_key(&mut self, b: Button, sv: &Services) {
        let Some(p) = self.react.picker.as_ref() else { return };
        let (row, col, edit) = (p.row, p.col, p.edit);
        let rows = 1 + REACT_MORE.len().div_ceil(COLS);
        let (mut row2, mut col2, mut edit2) = (row, col, edit);
        match b {
            Button::Back | Button::Exit => {
                self.react.picker = None;
                return;
            }
            Button::Up if row > 0 => row2 = row - 1,
            Button::Down if row + 1 < rows => row2 = row + 1,
            Button::Left if col > 0 => col2 = col - 1,
            Button::Right if col + 1 < self.react_cols(row) => col2 = col + 1,
            Button::Ok => match (row, col) {
                (0, c) if c < 5 => match edit {
                    Some(_) => edit2 = Some(c),
                    None => {
                        let e = self.react_bar(sv)[c].clone();
                        self.react_send(&e, sv);
                    }
                },
                (0, 5) => edit2 = if edit.is_some() { None } else { Some(0) },
                (0, _) => {
                    crate::prefs::set(&sv.agent, &sv.prefs, "reacts", serde_json::Value::Null);
                    edit2 = Some(0);
                }
                (r, c) => {
                    let Some(e) = REACT_MORE.get((r - 1) * COLS + c) else { return };
                    match edit {
                        Some(slot) => {
                            let mut bar = self.react_bar(sv);
                            bar[slot] = e.to_string();
                            crate::prefs::set(&sv.agent, &sv.prefs, "reacts", serde_json::json!(bar));
                            edit2 = Some((slot + 1) % 5);
                        }
                        None => self.react_send(e, sv),
                    }
                }
            },
            _ => {}
        }
        if let Some(p) = self.react.picker.as_mut() {
            (p.row, p.edit) = (row2, edit2);
            p.col = col2;
        }
        let n = self.react_cols(row2);
        if let Some(p) = self.react.picker.as_mut() {
            p.col = p.col.min(n.saturating_sub(1));
        }
    }

    /// The pointer on a place of the picker (`row * 16 + col`).
    pub(super) fn react_point(&mut self, n: usize) -> bool {
        let (row, col) = (n / 16, n % 16);
        if col >= self.react_cols(row) {
            return false;
        }
        let Some(p) = self.react.picker.as_mut() else { return false };
        let changed = (p.row, p.col) != (row, col);
        (p.row, p.col) = (row, col);
        changed
    }

    pub(super) fn paint_react(&mut self, r: &mut Renderer, t: &mut Text, sv: &Services) {
        let s = sv.s;
        // What rises: the emoji, then whose it is under it.
        for (e, who, at, x) in &self.react.floats {
            let k = ((sv.now - at) / RISE).clamp(0.0, 1.0);
            let a = if k > 0.75 { (1.0 - k) / 0.25 } else { 1.0 };
            let (cx, y) = (120.0 + x * 1680.0, 900.0 - k * 520.0);
            let e = drawn(e);
            let w = t.width(SEMIBOLD, px(64.0, s), &e) / s;
            t.draw(r, SEMIBOLD, px(64.0, s), (cx - w / 2.0) * s, y * s, &e, alpha(WHITE, a));
            if !who.is_empty() {
                let nw = t.width(REGULAR, px(16.0, s), who) / s;
                t.draw(r, REGULAR, px(16.0, s), (cx - nw / 2.0) * s, (y + 28.0) * s, who, alpha(INK_DIM, a));
            }
        }
        let Some(p) = &self.react.picker else { return };
        let (row, col, edit) = (p.row, p.col, p.edit);
        let grid_rows = REACT_MORE.len().div_ceil(COLS);
        let h = 150.0 + grid_rows as f32 * CELL + 40.0;
        let (x0, y0) = (1920.0 - PANEL_W - 80.0, 1080.0 - h - 150.0);
        r.rrect(x0 * s, y0 * s, PANEL_W * s, h * s, theme::R_PANEL * s, [24, 24, 28, 235]);
        let say = if edit.is_some() { "Choose a slot on the bar, then the emoji to put there." } else { "Send a reaction to the party." };
        t.draw(r, REGULAR, px(17.0, s), (x0 + 32.0) * s, (y0 + 44.0) * s, say, INK_DIM);
        // The bar: five slots (the one being filled ringed), then Edit bar / Done and Reset.
        let by = y0 + 66.0;
        let bar = self.react_bar(sv);
        for (i, e) in bar.iter().enumerate() {
            let x = x0 + 32.0 + i as f32 * CELL;
            let lit = row == 0 && col == i;
            r.rrect(x * s, by * s, (CELL - 12.0) * s, 64.0 * s, 14.0 * s, if lit { [255, 255, 255, 46] } else { [255, 255, 255, 18] });
            if edit == Some(i) {
                r.ring((x - 3.0) * s, (by - 3.0) * s, (CELL - 6.0) * s, 70.0 * s, 17.0 * s, 3.0 * s, theme::accent());
            }
            if lit {
                r.ring((x - 4.0) * s, (by - 4.0) * s, (CELL - 4.0) * s, 72.0 * s, 18.0 * s, 4.0 * s, WHITE);
            }
            let e = drawn(e);
            let w = t.width(SEMIBOLD, px(36.0, s), &e) / s;
            t.draw(r, SEMIBOLD, px(36.0, s), (x + (CELL - 12.0) / 2.0 - w / 2.0) * s, (by + 46.0) * s, &e, WHITE);
            pointer::spot(s, x, by, CELL - 12.0, 64.0, pointer::REACT, i);
        }
        let mut cx = x0 + 32.0 + 5.0 * CELL + 8.0;
        let edit_word = if edit.is_some() { "Done" } else { "Edit bar" };
        let cy = by + (64.0 - theme::CHIP_H) / 2.0;
        cx += theme::chip(r, t, s, cx, cy, edit_word, edit.is_some(), row == 0 && col == 5, Some(crate::point::id(pointer::REACT, 5))) + 10.0;
        if edit.is_some() {
            theme::chip(r, t, s, cx, cy, "Reset", false, row == 0 && col == 6, Some(crate::point::id(pointer::REACT, 6)));
        }
        // The 48.
        let gy = by + 64.0 + 20.0;
        for (i, e) in REACT_MORE.iter().enumerate() {
            let (gr, gc) = (i / COLS, i % COLS);
            let (x, y) = (x0 + 32.0 + gc as f32 * CELL, gy + gr as f32 * CELL);
            if row == gr + 1 && col == gc {
                r.rrect(x * s, y * s, (CELL - 8.0) * s, (CELL - 8.0) * s, 16.0 * s, [255, 255, 255, 46]);
                r.ring((x - 3.0) * s, (y - 3.0) * s, (CELL - 2.0) * s, (CELL - 2.0) * s, 19.0 * s, 3.0 * s, WHITE);
            }
            let e = drawn(e);
            let w = t.width(SEMIBOLD, px(40.0, s), &e) / s;
            t.draw(r, SEMIBOLD, px(40.0, s), (x + (CELL - 8.0) / 2.0 - w / 2.0) * s, (y + 58.0) * s, &e, WHITE);
            pointer::spot(s, x, y, CELL - 8.0, CELL - 8.0, pointer::REACT, (gr + 1) * 16 + gc);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_font_gets_the_emoji_without_colour_selectors() {
        assert_eq!(super::drawn("\u{2764}\u{fe0f}"), "\u{2764}");
        assert_eq!(super::drawn("\u{1f44d}"), "\u{1f44d}");
    }
}

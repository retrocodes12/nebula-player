//! The Filters panel over the streams (nebula-player#23): a line a category, its values as chips with how many rows
//! have each (filled while let through), All and None at its head; the seeders floor; Show all. Up and down move
//! between lines, left and right along one, OK switches a chip; Back puts the panel away.
use super::filter::{self, Line};
use super::{Focus, Streams, FILT};
use crate::render::{Renderer, WHITE};
use crate::text::{Text, KICKER, REGULAR, SEMIBOLD};
use crate::theme::{self, CHIP_H};
use crate::ui::{px, Button, Services, INK_DIM};

const X: f32 = 200.0;
const W: f32 = 1520.0;
const TOP: f32 = 190.0;
const BOTTOM: f32 = 990.0;
const GAP: f32 = 10.0;

impl Streams {
    /// The panel's lines for the rows on the list now (the row played last aside: the Filters never hide it).
    pub(super) fn panel_lines(&self) -> Vec<Line> {
        let rows: Vec<&filter::Facets> = self.order.iter().filter(|i| self.listed(**i) && !self.is_last(**i)).map(|i| &self.rows[*i].fx).collect();
        filter::lines(&rows, &self.filt)
    }

    pub(super) fn panel_open(&mut self) {
        (self.panel, self.panel_top) = (Some((0, 0)), 0.0);
    }

    pub(super) fn panel_key(&mut self, b: Button, sv: &Services) {
        let Some((line, col)) = self.panel else { return };
        let lines = self.panel_lines();
        let width = |l: usize| lines.get(l).map_or(1, |x| x.labels(&self.filt).len());
        let to = match b {
            Button::Back | Button::Exit => {
                self.panel = None;
                return;
            }
            Button::Up if line > 0 => (line - 1, col.min(width(line - 1) - 1)),
            Button::Down if line + 1 < lines.len() => (line + 1, col.min(width(line + 1) - 1)),
            Button::Left if col > 0 => (line, col - 1),
            Button::Right if col + 1 < width(line) => (line, col + 1),
            Button::Ok => {
                if let Some(l) = lines.get(line) {
                    self.panel_set(l.press(col, &self.filt), sv);
                }
                let n = self.panel_lines().len();
                let l = line.min(n.saturating_sub(1));
                (l, col.min(self.panel_lines().get(l).map_or(1, |x| x.labels(&self.filt).len()) - 1))
            }
            _ => (line, col),
        };
        self.panel = Some(to);
    }

    /// A new choice: in force here at once, kept as the setting (it follows the profile), the list's focus kept in range.
    fn panel_set(&mut self, st: filter::State, sv: &Services) {
        crate::prefs::set(&sv.agent, &sv.prefs, "streamFilt", st.to_value());
        self.filt = st;
        let n = self.shown().len();
        if let Focus::Card(at) = self.focus {
            self.focus = Focus::Card(at.min(n.saturating_sub(1)));
        }
        (self.scroll, self.target) = (0.0, 0.0);
    }

    pub(super) fn panel_hover(&mut self, n: usize) -> bool {
        let to = Some((n / 64, n % 64));
        let changed = to != self.panel;
        self.panel = to;
        changed
    }

    /// The chips of each line laid out across the panel, wrapping: (line's top, its height, each chip's x, y, label, on).
    fn panel_layout(&self, t: &mut Text, s: f32, lines: &[Line]) -> Vec<(f32, f32, Vec<(f32, f32, String, bool)>)> {
        let mut out = Vec::new();
        let mut y = 0.0;
        for l in lines {
            let head = if l.heading().is_empty() { 0.0 } else { 34.0 };
            let (mut x, mut cy) = (X + 50.0, y + head);
            let mut chips = Vec::new();
            for (label, on) in l.labels(&self.filt) {
                let w = theme::chip_w(t, s, &label);
                if x + w > X + W - 50.0 && x > X + 50.0 {
                    (x, cy) = (X + 50.0, cy + CHIP_H + GAP);
                }
                chips.push((x, cy, label, on));
                x += w + GAP;
            }
            let h = cy + CHIP_H - y + 28.0;
            out.push((y, h, chips));
            y += h;
        }
        out
    }

    pub(super) fn draw_panel(&mut self, r: &mut Renderer, t: &mut Text, s: f32) {
        let Some((line, col)) = self.panel else { return };
        let lines = self.panel_lines();
        r.fill(0.0, 0.0, 1920.0 * s, 1080.0 * s, [0, 0, 0, 225]);
        crate::point::cover_all(1920.0 * s, 1080.0 * s);
        r.rrect(X * s, 60.0 * s, W * s, 960.0 * s, theme::R_PANEL * s, [24, 24, 28, 255]);
        t.draw(r, SEMIBOLD, px(theme::HEAD, s), (X + 50.0) * s, 124.0 * s, "Filters", WHITE);
        let (hid, all) = (self.hidden(), self.order.iter().filter(|i| self.listed(**i) && !self.is_last(**i)).count());
        let say = if hid > 0 { format!("{hid} of {all} hidden. Your choices hold on every title.") } else { format!("Showing all {all}. Your choices hold on every title.") };
        t.draw(r, REGULAR, px(theme::SMALL, s), (X + 50.0) * s, 160.0 * s, &say, INK_DIM);
        let layout = self.panel_layout(t, s, &lines);
        // The lit line shows whole: the lines slide up under the panel's head.
        if let Some((top, h, _)) = layout.get(line) {
            self.panel_top = self.panel_top.max(top + h - (BOTTOM - TOP)).min(*top).max(0.0);
        }
        r.clip(Some([X * s, TOP * s, W * s, (BOTTOM - TOP) * s]));
        for (li, ((top, _, chips), l)) in layout.iter().zip(&lines).enumerate() {
            let oy = TOP + top - self.panel_top;
            if !l.heading().is_empty() {
                t.draw(r, KICKER, px(14.0, s), (X + 50.0) * s, (oy + 14.1) * s, &l.heading().to_uppercase(), INK_DIM);
            }
            for (ci, (x, y, label, on)) in chips.iter().enumerate() {
                let y = TOP + y - self.panel_top;
                let lit = li == line && ci == col;
                let visible = y >= TOP - 4.0 && y + CHIP_H <= BOTTOM + 4.0;
                theme::chip(r, t, s, *x, y, label, *on, lit, visible.then(|| crate::point::id(FILT, (li * 64 + ci) as u64)));
            }
        }
        r.clip(None);
    }
}
